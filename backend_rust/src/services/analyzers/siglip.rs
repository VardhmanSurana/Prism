use async_trait::async_trait;
use tracing::{info, warn};

use super::super::worker::{Analyzer, PhotoRecord, ResourceNeed, WorkerState};
use crate::db::DbPool;
use crate::services::embeddings;
use crate::services::ml_client::MlClient;
use crate::services::vector_index::get_vector_index;

pub struct SiglipAnalyzer;

#[async_trait]
impl Analyzer for SiglipAnalyzer {
    /// name - Performs name.
    fn name(&self) -> &'static str {
        "siglip"
    }

    /// resource_need - Performs resource need.
    fn resource_need(&self) -> ResourceNeed {
        ResourceNeed::CpuHeavy
    }

    /// priority - Performs priority.
    fn priority(&self) -> u32 {
        300
    }

    /// should_run - Performs should run.
    fn should_run(&self, photo: &PhotoRecord) -> bool {
        !photo.has_embedding
    }

    /// execute - Performs execute.
    async fn execute(
        &self,
        _ml_client: &MlClient,
        db: &DbPool,
        worker: &WorkerState,
        photo_id: i64,
        photo_path: &str,
    ) -> bool {
        let frame_path = photo_path.to_string();
        let meta: Option<(String, String, String, Option<f64>)> =
            sqlx::query_as("SELECT path, file_type, mime_type, duration FROM photos WHERE id = ?")
                .bind(photo_id)
                .fetch_optional(db)
                .await
                .ok()
                .flatten();

        let is_video = meta
            .as_ref()
            .map(|(_, ft, mime, _)| ft == "video" || mime.starts_with("video/"))
            .unwrap_or(false);

        let result = tokio::task::spawn_blocking(move || {
            if is_video {
                // is_video is only true when the `.map(...)` above ran on a
                // `Some(meta)`, so meta is guaranteed Some here.
                let (orig_path, _, _, duration) = meta.expect("is_video implies meta is Some");
                embeddings::embed_video(&orig_path, &frame_path, duration)
            } else {
                embeddings::embed_image(&frame_path)
            }
        })
        .await;

        match result {
            Ok(Ok(embedding)) if !embedding.is_empty() => {
                let blob: Vec<u8> = embedding.iter().flat_map(|f| f.to_le_bytes()).collect();
                let write = sqlx::query("UPDATE photos SET embedding_blob = ? WHERE id = ?")
                    .bind(&blob)
                    .bind(photo_id)
                    .execute(db)
                    .await;
                if let Err(e) = write {
                    warn!(
                        "[Scheduler] SigLIP DB write failed for photo_id={}: {}",
                        photo_id, e
                    );
                    return false;
                }
                // Insert into HNSW index for fast vector search only after the
                // row is durably updated — otherwise the in-memory index would
                // advertise a vector SQLite doesn't have.
                if let Some(vi) = get_vector_index() {
                    vi.insert(photo_id, &embedding);
                }
                worker.increment_counter("siglip");
                info!("[Scheduler] SigLIP done for photo_id={}", photo_id);
                true
            }

            Ok(Ok(_)) => {
                warn!(
                    "[Scheduler] SigLIP returned empty embedding for photo_id={}",
                    photo_id
                );
                false
            }
            Ok(Err(e)) => {
                warn!("[Scheduler] SigLIP error for photo_id={}: {}", photo_id, e);
                false
            }
            Err(e) => {
                warn!(
                    "[Scheduler] SigLIP task panicked for photo_id={}: {}",
                    photo_id, e
                );
                false
            }
        }
    }
}
