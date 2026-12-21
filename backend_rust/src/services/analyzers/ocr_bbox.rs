use async_trait::async_trait;
use serde_json;
use tracing::{info, warn};

use super::super::worker::{Analyzer, PhotoRecord, ResourceNeed, WorkerState};
use crate::db::DbPool;
use crate::services::ml_client::MlClient;
use crate::services::ocr_engine;

/// Background analyzer that runs PP-OCRv4 to extract text AND bounding boxes.
///
/// Replaces the old `OcrAnalyzer` which used PaddleOCR-VL via llama-server
/// (text only, no spatial data). This analyzer produces both `ocr_text` and
/// `ocr_bboxes` in a single inference pass.
pub struct OcrBboxAnalyzer;

#[async_trait]
impl Analyzer for OcrBboxAnalyzer {
    fn name(&self) -> &'static str {
        "ocr_bbox"
    }

    fn resource_need(&self) -> ResourceNeed {
        ResourceNeed::CpuLight
    }

    /// Priority 0 — runs last in the pipeline (after siglip, face, vision, florence2).
    fn priority(&self) -> u32 {
        0
    }

    fn should_run(&self, photo: &PhotoRecord) -> bool {
        // Skip if we already ran OCR on this photo or text is already present
        !photo.has_ocr && !photo.ocr_attempted
    }

    async fn execute(
        &self,
        _ml_client: &MlClient,
        db: &DbPool,
        worker: &WorkerState,
        photo_id: i64,
        photo_path: &str,
    ) -> bool {
        // Check if models are available
        if !ocr_engine::is_available() {
            warn!(
                "[Scheduler] OCR bbox skipped for photo_id={}: PP-OCRv4 models not downloaded",
                photo_id
            );
            return true; // Not a failure — models not available yet
        }

        // Hold the inference slot across the load *and* the run. That is the
        // whole fix for the load race: the sessions are built while we own the
        // slot, so no other job can grab VRAM between the busy check and the
        // CUDA allocation. It also stops OCR from sharing the GPU with SAM or
        // LaMa mid-inference, which the old best-effort check allowed.
        let _slot = crate::services::inference_slot::acquire("ocr-bboxes").await;
        // Run the PP-OCRv4 pipeline (blocking ONNX inference, offloaded to spawn_blocking)
        let path = photo_path.to_string();
        let result =
            match tokio::task::spawn_blocking(move || ocr_engine::recognize_with_slot(&path, true))
                .await
            {
                Ok(Ok(result)) => result,
                Ok(Err(e)) => {
                    // Do NOT stamp `ocr_attempted_at` here: a transient recognition
                    // failure must stay retryable (bounded by the job's MAX_RETRIES).
                    warn!(
                        "[Scheduler] OCR bbox failed for photo_id={}: {}",
                        photo_id, e
                    );
                    return false;
                }
                Err(e) => {
                    warn!(
                        "[Scheduler] OCR bbox task panicked for photo_id={}: {}",
                        photo_id, e
                    );
                    return false;
                }
            };

        // Store results in DB
        if !result.full_text.is_empty() {
            let bboxes_json = serde_json::to_string(&result.lines).unwrap_or_default();

            if let Err(e) = sqlx::query(
                &format!("UPDATE photos SET ocr_text = ?, ocr_bboxes = ?, ocr_attempted_at = {} WHERE id = ?", crate::db::now()),
            )
            .bind(&result.full_text)
            .bind(&bboxes_json)
            .bind(photo_id)
            .execute(db)
            .await
            {
                warn!(
                    "[Scheduler] OCR bbox DB write failed for photo_id={}: {}",
                    photo_id, e
                );
                return false;
            }

            worker.increment_counter("ocr_bbox");
            info!(
                "[Scheduler] OCR bbox done for photo_id={} ({} chars, {} lines)",
                photo_id,
                result.full_text.len(),
                result.lines.len()
            );
        } else if let Err(e) = sqlx::query(&format!(
            "UPDATE photos SET ocr_attempted_at = {} WHERE id = ?",
            crate::db::now()
        ))
        .bind(photo_id)
        .execute(db)
        .await
        {
            // A genuine "no text found" result is final, but only once the
            // stamp actually lands.
            warn!(
                "[Scheduler] OCR bbox DB write failed for photo_id={}: {}",
                photo_id, e
            );
            return false;
        }

        true
    }
}
