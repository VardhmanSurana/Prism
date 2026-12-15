use async_trait::async_trait;
use tracing::{info, warn};

use super::super::worker::{Analyzer, PhotoRecord, ResourceNeed, WorkerState};
use crate::db::DbPool;
use crate::services::ml_client::MlClient;

pub struct FaceAnalyzer;

#[async_trait]
impl Analyzer for FaceAnalyzer {
    /// name - Performs name.
    fn name(&self) -> &'static str {
        "face"
    }

    /// resource_need - Performs resource need.
    fn resource_need(&self) -> ResourceNeed {
        ResourceNeed::CpuHeavy
    }

    /// priority - Performs priority.
    fn priority(&self) -> u32 {
        200
    }

    /// should_run - Performs should run.
    fn should_run(&self, photo: &PhotoRecord) -> bool {
        !photo.has_faces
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
        match crate::services::face_engine::scan_faces(photo_path).await {
            Ok(mut faces) => {
                // Worker passes a downscaled working copy (for >2048px photos) or
                // extracted frame (for videos). Rescale detected boxes back into
                // the original asset's upright pixel space so crops and overlays
                // align 1:1 with the full image.
                if let Ok(Some((db_path, db_w, db_h))) =
                    sqlx::query_as::<_, (String, Option<i64>, Option<i64>)>(
                        "SELECT path, width, height FROM photos WHERE id = ?",
                    )
                    .bind(photo_id)
                    .fetch_optional(db)
                    .await
                {
                    let scanned_dims = if photo_path != db_path {
                        image::image_dimensions(photo_path).ok()
                    } else {
                        None
                    };
                    if let Some((scan_w, scan_h)) = scanned_dims {
                        if scan_w > 0 && scan_h > 0 {
                            let orig_dims = resolve_upright_dims(&db_path, db_w, db_h);
                            if let Some((orig_w, orig_h)) = orig_dims {
                                if orig_w > 0
                                    && orig_h > 0
                                    && (orig_w != scan_w || orig_h != scan_h)
                                {
                                    let sx = orig_w as f64 / scan_w as f64;
                                    let sy = orig_h as f64 / scan_h as f64;
                                    for face in &mut faces {
                                        if let Ok(arr) =
                                            serde_json::from_str::<[i64; 4]>(&face.box_json)
                                        {
                                            let scaled = [
                                                ((arr[0] as f64) * sx).round() as i64,
                                                ((arr[1] as f64) * sy).round() as i64,
                                                ((arr[2] as f64) * sx).round().max(1.0) as i64,
                                                ((arr[3] as f64) * sy).round().max(1.0) as i64,
                                            ];
                                            if let Ok(json) = serde_json::to_string(&scaled) {
                                                face.box_json = json;
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                // All-or-nothing: a partially written face set would leave the
                // photo looking scanned (`has_faces`) with missing detections.
                let mut tx = match crate::db::begin_write(db).await {
                    Ok(tx) => tx,
                    Err(e) => {
                        warn!(
                            "[Scheduler] Face DB transaction failed for photo_id={}: {}",
                            photo_id, e
                        );
                        return false;
                    }
                };
                for face in &faces {
                    if let Err(e) = sqlx::query(&crate::db::insert_ignore(
                        "INSERT OR IGNORE INTO faces (photo_id, confidence, box_json, embedding_json) VALUES (?, ?, ?, ?)"
                    ))
                    .bind(photo_id)
                    .bind(face.confidence)
                    .bind(&face.box_json)
                    .bind(&face.embedding_json)
                    .execute(&mut *tx)
                    .await
                    {
                        warn!(
                            "[Scheduler] Face DB insert failed for photo_id={}: {}",
                            photo_id, e
                        );
                        return false;
                    }
                }
                if let Err(e) = tx.commit().await {
                    warn!(
                        "[Scheduler] Face DB commit failed for photo_id={}: {}",
                        photo_id, e
                    );
                    return false;
                }
                worker.increment_counter("face");
                info!(
                    "[Scheduler] Face scan done for photo_id={}, {} face(s)",
                    photo_id,
                    faces.len()
                );
                if !faces.is_empty() {
                    let _ = crate::services::face_clustering::cluster_unassigned_faces(db).await;
                }
                true
            }
            Err(e) => {
                warn!(
                    "[Scheduler] Face scan failed for photo_id={}: {}",
                    photo_id, e
                );
                false
            }
        }
    }
}

/// Returns upright `(width, height)` for an asset, honoring EXIF orientation
/// 5..=8 swaps on images and falling back to stored DB dimensions for videos.
fn resolve_upright_dims(path: &str, db_w: Option<i64>, db_h: Option<i64>) -> Option<(u32, u32)> {
    let p = std::path::Path::new(path);
    if let Ok((w, h)) = image::image_dimensions(p) {
        let orientation = crate::services::image_decode::read_exif_orientation_from_path(p);
        if matches!(orientation, 5..=8) {
            return Some((h, w));
        }
        return Some((w, h));
    }
    match (db_w, db_h) {
        (Some(w), Some(h)) if w > 0 && h > 0 => Some((w as u32, h as u32)),
        _ => None,
    }
}
