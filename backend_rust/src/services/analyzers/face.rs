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
            Ok(faces) => {
                // All-or-nothing: a partially written face set would leave the
                // photo looking scanned (`has_faces`) with missing detections.
                let mut tx = match db.begin().await {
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
                    if let Err(e) = sqlx::query(
                        "INSERT OR IGNORE INTO faces (photo_id, confidence, box_json, embedding_json) VALUES (?, ?, ?, ?)"
                    )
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
