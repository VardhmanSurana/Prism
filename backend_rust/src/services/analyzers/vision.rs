use async_trait::async_trait;
use tracing::{info, warn};

use super::super::worker::{Analyzer, PhotoRecord, ResourceNeed, WorkerState};
use crate::db::DbPool;
use crate::services::ml_client::MlClient;

pub struct VisionAnalyzer;

#[async_trait]
impl Analyzer for VisionAnalyzer {
    /// name - Performs name.
    fn name(&self) -> &'static str {
        "vision"
    }

    /// resource_need - Performs resource need.
    fn resource_need(&self) -> ResourceNeed {
        ResourceNeed::Gpu
    }

    /// priority - Performs priority.
    fn priority(&self) -> u32 {
        100
    }

    /// should_run - Performs should run.
    fn should_run(&self, photo: &PhotoRecord) -> bool {
        !photo.has_summary
    }

    /// execute - Performs execute.
    async fn execute(
        &self,
        ml_client: &MlClient,
        db: &DbPool,
        worker: &WorkerState,
        photo_id: i64,
        photo_path: &str,
    ) -> bool {
        match ml_client.get_vision_caption(photo_path).await {
            Ok(resp) if resp.status == "success" => {
                let mut updated = false;
                if let Some(ref summary) = resp.summary {
                    if let Err(e) =
                        sqlx::query("UPDATE photos SET ai_summary = ?, updated_at = ? WHERE id = ?")
                            .bind(summary)
                            .bind(chrono::Utc::now())
                            .bind(photo_id)
                            .execute(db)
                            .await
                    {
                        warn!(
                            "[Scheduler] Vision DB write failed for photo_id={} (ai_summary): {}",
                            photo_id, e
                        );
                        return false;
                    }
                    updated = true;
                }
                if let Some(ref caption) = resp.caption {
                    if let Err(e) =
                        sqlx::query("UPDATE photos SET caption = ?, updated_at = ? WHERE id = ?")
                            .bind(caption)
                            .bind(chrono::Utc::now())
                            .bind(photo_id)
                            .execute(db)
                            .await
                    {
                        warn!(
                            "[Scheduler] Vision DB write failed for photo_id={} (caption): {}",
                            photo_id, e
                        );
                        return false;
                    }
                    updated = true;
                }
                if !resp.tags.is_empty() {
                    let tags_json = serde_json::to_string(&resp.tags).unwrap_or_default();
                    if let Err(e) =
                        sqlx::query("UPDATE photos SET auto_tags = ?, updated_at = ? WHERE id = ?")
                            .bind(&tags_json)
                            .bind(chrono::Utc::now())
                            .bind(photo_id)
                            .execute(db)
                            .await
                    {
                        warn!(
                            "[Scheduler] Vision DB write failed for photo_id={} (auto_tags): {}",
                            photo_id, e
                        );
                        return false;
                    }
                    updated = true;
                }
                if updated {
                    worker.increment_counter("vision");
                    info!("[Scheduler] Vision done for photo_id={}", photo_id);
                }
                updated
            }
            Ok(resp) => {
                warn!(
                    "[Scheduler] Vision error for photo_id={}: {:?}",
                    photo_id, resp.status
                );
                false
            }
            Err(e) => {
                warn!("[Scheduler] Vision failed for photo_id={}: {}", photo_id, e);
                false
            }
        }
    }
}
