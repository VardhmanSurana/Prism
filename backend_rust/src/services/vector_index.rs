use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use hnsw_rs::prelude::*;
use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use sqlx::{Row, SqlitePool};
use tracing::{info, warn};

/// Decodes raw little-endian bytes into a Vec<f32>.
fn decode_blob_to_f32_vec(blob: &[u8]) -> Vec<f32> {
    blob.chunks_exact(4)
        .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]))
        .collect()
}

const EMBEDDING_DIM: usize = 768;
const MAX_NB_CONNECTION: usize = 16;
const MAX_LAYER: usize = 16;
const EF_CONSTRUCTION: usize = 200;
const DEFAULT_EF: usize = 100;

/// Rebuild instead of tombstoning once this share of the graph is dead.
const REBUILD_TOMBSTONE_PERCENT: usize = 10;

const DUMP_BASENAME: &str = "prism_hnsw";
const DUMP_VERSION: u32 = 1;

static VECTOR_INDEX: OnceLock<Arc<VectorIndex>> = OnceLock::new();

pub fn init_global(db: SqlitePool, data_dir: PathBuf) -> Arc<VectorIndex> {
    let vi = Arc::new(VectorIndex::new(db, data_dir));
    VECTOR_INDEX.get_or_init(|| vi.clone()).clone()
}

pub fn get_vector_index() -> Option<Arc<VectorIndex>> {
    VECTOR_INDEX.get().cloned()
}

/// Persisted alongside the HNSW dump. `basename` is whatever hnsw_rs chose
/// (it appends a suffix instead of overwriting if the old files are mapped).
#[derive(Serialize, Deserialize)]
struct DumpManifest {
    version: u32,
    basename: String,
    count: usize,
    max_photo_id: i64,
}

pub struct VectorIndex {
    inner: Arc<RwLock<VectorInner>>,
    db: SqlitePool,
    data_dir: PathBuf,
}

struct VectorInner {
    hnsw: Hnsw<'static, f32, DistCosine>,
    id_map: Vec<i64>,
    /// Guards against duplicate internal ids when a photo is re-embedded.
    indexed: HashSet<i64>,
    /// Photo ids whose rows were deleted (purge / reset). hnsw_rs has no
    /// delete, so vectors stay in the graph and are filtered on search; the
    /// set is rebuilt from the database on load and the index rebuilt once it
    /// grows past `REBUILD_TOMBSTONE_RATIO` of the graph.
    removed: HashSet<i64>,
}

impl VectorIndex {
    pub fn new(db: SqlitePool, data_dir: PathBuf) -> Self {
        let hnsw = Hnsw::<f32, DistCosine>::new(
            MAX_NB_CONNECTION,
            0,
            MAX_LAYER,
            EF_CONSTRUCTION,
            DistCosine {},
        );
        Self {
            inner: Arc::new(RwLock::new(VectorInner {
                hnsw,
                id_map: Vec::new(),
                indexed: HashSet::new(),
                removed: HashSet::new(),
            })),
            db,
            data_dir,
        }
    }

    /// Loads a persisted index when it is still consistent with the database,
    /// otherwise rebuilds from scratch. The persisted path is what makes boot
    /// O(delta) instead of O(library) — a 100k-photo rebuild is 300 MB of
    /// vectors and minutes of single-threaded insertion.
    pub async fn init(&self) {
        if self.try_load_from_disk().await {
            return;
        }
        self.rebuild_from_db().await;
    }

    async fn try_load_from_disk(&self) -> bool {
        let manifest_path = self.data_dir.join(format!("{DUMP_BASENAME}.json"));
        let idmap_path = self.data_dir.join(format!("{DUMP_BASENAME}.idmap"));

        let Ok(raw) = std::fs::read_to_string(&manifest_path) else {
            return false;
        };
        let Ok(manifest) = serde_json::from_str::<DumpManifest>(&raw) else {
            return false;
        };
        if manifest.version != DUMP_VERSION || manifest.count == 0 {
            return false;
        }
        let graph_path = self
            .data_dir
            .join(format!("{}.hnsw.graph", manifest.basename));
        if !graph_path.exists() {
            return false;
        }

        let Ok(idmap_bytes) = std::fs::read(&idmap_path) else {
            return false;
        };
        if idmap_bytes.len() % 8 != 0 {
            return false;
        }
        let mut id_map: Vec<i64> = idmap_bytes
            .chunks_exact(8)
            .map(|chunk| i64::from_le_bytes(chunk.try_into().expect("8-byte chunk")))
            .collect();
        if id_map.len() != manifest.count {
            warn!(
                "[VectorIndex] id map length {} != manifest {}; rebuilding",
                id_map.len(),
                manifest.count
            );
            return false;
        }

        // Shrinking the library invalidates the dump; appends are applied below.
        let (db_count, db_max_id): (i64, i64) = sqlx::query_as(
            "SELECT COUNT(*), COALESCE(MAX(id), 0) FROM photos \
             WHERE is_trash = 0 AND embedding_blob IS NOT NULL",
        )
        .fetch_one(&self.db)
        .await
        .unwrap_or((0, 0));
        if (db_count as usize) < manifest.count || db_max_id < manifest.max_photo_id {
            info!(
                "[VectorIndex] persisted index stale (db {} rows / max id {} vs dump {} / {}); rebuilding",
                db_count, db_max_id, manifest.count, manifest.max_photo_id
            );
            return false;
        }

        // Id-level reconciliation. The count/max-id guard above cannot see a
        // photo deleted and another added (net zero), a photo re-embedded
        // under the same id, or a lower id embedded after the dump (backfill
        // or retry). Compare the dump's id set with the live one:
        // - a live id <= max_photo_id missing from the dump means the dump is
        //   incomplete → rebuild;
        // - dump ids no longer live are tombstoned (filtered from search);
        //   if too many, a rebuild is cheaper than carrying the dead vectors.
        let live_ids: HashSet<i64> = sqlx::query_scalar::<_, i64>(
            "SELECT id FROM photos WHERE is_trash = 0 AND embedding_blob IS NOT NULL",
        )
        .fetch_all(&self.db)
        .await
        .unwrap_or_default()
        .into_iter()
        .collect();
        let dumped: HashSet<i64> = id_map.iter().copied().collect();
        if live_ids
            .iter()
            .any(|id| *id <= manifest.max_photo_id && !dumped.contains(id))
        {
            info!(
                "[VectorIndex] persisted index misses embedded ids (backfill/retry since dump); rebuilding"
            );
            return false;
        }
        let stale: HashSet<i64> = dumped.difference(&live_ids).copied().collect();
        if stale.len() * 100 > id_map.len() * REBUILD_TOMBSTONE_PERCENT {
            info!(
                "[VectorIndex] {} of {} persisted vectors are stale; rebuilding",
                stale.len(),
                id_map.len()
            );
            return false;
        }

        let dir = self.data_dir.clone();
        let basename = manifest.basename.clone();
        let loaded = tokio::task::spawn_blocking(move || {
            let io = HnswIo::new(&dir, &basename);
            // The graph borrows file handles owned by `HnswIo`; leaking one
            // small object per process keeps the `'static` lifetime honest.
            let io: &'static mut HnswIo = Box::leak(Box::new(io));
            io.load_hnsw::<f32, DistCosine>().map_err(|e| e.to_string())
        })
        .await;

        let hnsw = match loaded {
            Ok(Ok(hnsw)) => hnsw,
            Ok(Err(e)) => {
                warn!("[VectorIndex] failed to load persisted index: {e}");
                return false;
            }
            Err(e) => {
                warn!("[VectorIndex] load task failed: {e}");
                return false;
            }
        };

        let mut indexed: HashSet<i64> = id_map.iter().copied().collect();
        let removed = stale;
        let mut appended = 0usize;

        // Apply the append delta — photos embedded since the last dump.
        if let Ok(rows) = sqlx::query(
            "SELECT id, embedding_blob FROM photos \
             WHERE is_trash = 0 AND embedding_blob IS NOT NULL AND id > ?",
        )
        .bind(manifest.max_photo_id)
        .fetch_all(&self.db)
        .await
        {
            for row in rows {
                let photo_id: i64 = row.get("id");
                if indexed.contains(&photo_id) {
                    continue;
                }
                let Some(blob) = row.get::<Option<Vec<u8>>, _>("embedding_blob") else {
                    continue;
                };
                let embedding = decode_blob_to_f32_vec(&blob);
                if embedding.len() != EMBEDDING_DIM {
                    continue;
                }
                let internal_id = id_map.len();
                id_map.push(photo_id);
                indexed.insert(photo_id);
                hnsw.insert((&embedding, internal_id));
                appended += 1;
            }
        }

        let loaded_count = id_map.len();
        let stale_count = removed.len();
        {
            let mut w = self.inner.write();
            w.hnsw = hnsw;
            w.id_map = id_map;
            w.indexed = indexed;
            w.removed = removed;
        }
        info!(
            "[VectorIndex] Loaded persisted index: {} vectors ({} from dump, {} appended, {} tombstoned)",
            loaded_count, manifest.count, appended, stale_count
        );
        true
    }

    pub async fn rebuild_from_db(&self) {
        info!("[VectorIndex] Rebuilding HNSW index from database...");
        let rows = sqlx::query(
            "SELECT id, embedding_blob FROM photos WHERE is_trash = 0 AND embedding_blob IS NOT NULL",
        )
        .fetch_all(&self.db)
        .await
        .unwrap_or_default();

        let total = rows.len();

        let built = tokio::task::spawn_blocking(move || {
            let new_hnsw = Hnsw::<f32, DistCosine>::new(
                MAX_NB_CONNECTION,
                total.max(1),
                MAX_LAYER,
                EF_CONSTRUCTION,
                DistCosine {},
            );
            let mut id_map = Vec::with_capacity(total);
            let mut indexed = HashSet::with_capacity(total);

            for row in &rows {
                let photo_id: i64 = row.get("id");
                let blob: Option<Vec<u8>> = row.get("embedding_blob");
                if let Some(blob) = blob {
                    let embedding = decode_blob_to_f32_vec(&blob);
                    if embedding.len() == EMBEDDING_DIM && indexed.insert(photo_id) {
                        let internal_id = id_map.len();
                        id_map.push(photo_id);
                        new_hnsw.insert((&embedding, internal_id));
                    }
                }
            }
            (new_hnsw, id_map, indexed)
        })
        .await;

        let Ok((hnsw, id_map, indexed)) = built else {
            warn!("[VectorIndex] rebuild task failed; semantic search unavailable");
            return;
        };

        let loaded = id_map.len();
        {
            let mut w = self.inner.write();
            w.hnsw = hnsw;
            w.id_map = id_map;
            w.indexed = indexed;
            w.removed = HashSet::new();
        }
        info!(
            "[VectorIndex] Rebuilt with {} vectors (total rows with embeddings: {})",
            loaded, total
        );

        if loaded > 0 {
            self.persist_snapshot().await;
        } else {
            // Nothing left to index: drop the old dump so the next boot does
            // not resurrect vectors for deleted photos.
            clear_persisted_index(&self.data_dir);
        }
    }

    /// Writes the graph, id map, and manifest. Called after a full rebuild
    /// only: incremental inserts are recovered on boot through the delta query
    /// (`id > max_photo_id`), so there is no per-photo dump cost.
    async fn persist_snapshot(&self) {
        let inner = Arc::clone(&self.inner);
        let dir = self.data_dir.clone();

        let result = tokio::task::spawn_blocking(move || -> Result<(), String> {
            let (id_map, count) = {
                let r = inner.read();
                (r.id_map.clone(), r.id_map.len())
            };
            if count == 0 {
                return Ok(());
            }
            let max_photo_id = id_map.iter().copied().max().unwrap_or(0);

            let basename = {
                let r = inner.read();
                r.hnsw
                    .file_dump(&dir, DUMP_BASENAME)
                    .map_err(|e| e.to_string())?
            };

            let mut bytes = Vec::with_capacity(id_map.len() * 8);
            for id in &id_map {
                bytes.extend_from_slice(&id.to_le_bytes());
            }
            std::fs::write(dir.join(format!("{DUMP_BASENAME}.idmap")), bytes)
                .map_err(|e| e.to_string())?;

            let manifest = DumpManifest {
                version: DUMP_VERSION,
                basename,
                count: id_map.len(),
                max_photo_id,
            };
            let manifest_json = serde_json::to_vec(&manifest).map_err(|e| e.to_string())?;
            std::fs::write(dir.join(format!("{DUMP_BASENAME}.json")), manifest_json)
                .map_err(|e| e.to_string())?;
            Ok(())
        })
        .await;

        match result {
            Ok(Ok(())) => info!(
                "[VectorIndex] Persisted HNSW snapshot to {:?}",
                self.data_dir
            ),
            Ok(Err(e)) => warn!("[VectorIndex] failed to persist HNSW snapshot: {e}"),
            Err(e) => warn!("[VectorIndex] persist task failed: {e}"),
        }
    }

    pub fn insert(&self, photo_id: i64, embedding: &[f32]) {
        if embedding.len() != EMBEDDING_DIM {
            return;
        }
        let mut w = self.inner.write();
        if w.removed.contains(&photo_id) {
            // The row was deleted; its old vector is still in the graph and
            // cannot be updated. A rebuild reconciles it.
            return;
        }
        if !w.indexed.insert(photo_id) {
            // Already indexed. The DB blob is newer, but hnsw_rs has no update;
            // the next full rebuild (or delta recovery) picks it up.
            return;
        }
        let internal_id = w.id_map.len();
        w.id_map.push(photo_id);
        w.hnsw.insert((embedding, internal_id));
    }

    /// Marks a photo's vectors as deleted. Cheap (no graph surgery); search
    /// skips them and the next load/rebuild drops them for good.
    pub fn remove(&self, photo_id: i64) {
        let mut w = self.inner.write();
        if w.indexed.contains(&photo_id) {
            w.removed.insert(photo_id);
        }
    }

    pub fn search(&self, query: &[f32], k: usize) -> Vec<(i64, f32)> {
        if query.len() != EMBEDDING_DIM {
            return vec![];
        }
        let r = self.inner.read();
        let nb = r.hnsw.get_nb_point();
        if nb == 0 {
            return vec![];
        }
        let neighbours = r.hnsw.search(query, k.min(nb), DEFAULT_EF);
        neighbours
            .iter()
            .filter_map(|n| {
                let photo_id = *r.id_map.get(n.d_id)?;
                if r.removed.contains(&photo_id) {
                    return None;
                }
                Some((photo_id, n.distance))
            })
            .collect()
    }

    pub fn is_loaded(&self) -> bool {
        self.inner.read().hnsw.get_nb_point() > 0
    }

    /// Number of searchable vectors (the graph minus tombstones).
    pub fn len(&self) -> usize {
        let r = self.inner.read();
        r.hnsw.get_nb_point().saturating_sub(r.removed.len())
    }
}

/// Removes persisted index files. Used when the library is reset so the next
/// boot cannot resurrect vectors for deleted photos.
pub fn clear_persisted_index(data_dir: &Path) {
    for suffix in [".json", ".idmap", ".hnsw.graph", ".hnsw.data"] {
        let path = data_dir.join(format!("{DUMP_BASENAME}{suffix}"));
        if path.exists() {
            let _ = std::fs::remove_file(path);
        }
    }
}
