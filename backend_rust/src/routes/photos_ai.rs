use axum::{
    extract::{Path, Query, State},
    http::StatusCode,
    response::Json,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::Arc;
use tracing::warn;

use crate::services::{auto_enhance, denoise, depth, enhance, florence2, inpaint, segmentation};
use crate::AppState;

/// POST /photos/:id/ocr-bboxes — Extract text + bounding boxes via PP-OCRv4.
/// Returns cached results if available; otherwise runs on-demand inference.
pub async fn trigger_ocr_bboxes(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let photo = crate::routes::photos::find_photo_by_id_or_uuid(&state.db, &id).await?;

    // Check for cached bboxes in DB
    let cached_bboxes: Option<String> =
        sqlx::query_scalar("SELECT ocr_bboxes FROM photos WHERE id = ?")
            .bind(photo.id)
            .fetch_optional(&state.db)
            .await
            .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    if let Some(ref bboxes_json) = cached_bboxes {
        if !bboxes_json.is_empty() {
            // Return cached result
            let ocr_text: String =
                sqlx::query_scalar("SELECT COALESCE(ocr_text, '') FROM photos WHERE id = ?")
                    .bind(photo.id)
                    .fetch_one(&state.db)
                    .await
                    .unwrap_or_default();

            let lines: Vec<crate::services::ocr_engine::OcrBbox> =
                serde_json::from_str(bboxes_json).unwrap_or_default();

            return Ok(Json(json!({
                "photo_id": photo.id,
                "ocr_text": ocr_text,
                "lines": lines,
                "cached": true,
                "status": "success"
            })));
        }
    }

    // Not cached — run on-demand inference
    if !crate::services::ocr_engine::is_available() {
        return Ok(Json(json!({
            "photo_id": photo.id,
            "ocr_text": null,
            "lines": [],
            "cached": false,
            "status": "error",
            "error": "PP-OCRv4 models not downloaded. Download them from Model Manager."
        })));
    }

    let path = photo.path.clone();
    let _slot = crate::services::inference_slot::acquire("ocr-bboxes").await;
    // The slot is held here, so the OCR sessions must not treat it as
    // contention from another job (that would pin them to CPU forever).
    let result = tokio::task::spawn_blocking(move || {
        crate::services::ocr_engine::recognize_with_slot(&path, true)
    })
    .await
    .map_err(|e| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("OCR task panicked: {}", e),
        )
    })?;

    match result {
        Ok(ocr_result) => {
            let bboxes_json = serde_json::to_string(&ocr_result.lines).unwrap_or_default();

            // Cache in DB
            let _ = sqlx::query(
                &format!("UPDATE photos SET ocr_text = ?, ocr_bboxes = ?, ocr_attempted_at = {} WHERE id = ?", crate::db::now())
            )
            .bind(&ocr_result.full_text)
            .bind(&bboxes_json)
            .bind(photo.id)
            .execute(&state.db)
            .await;

            Ok(Json(json!({
                "photo_id": photo.id,
                "ocr_text": ocr_result.full_text,
                "lines": ocr_result.lines,
                "cached": false,
                "status": "success"
            })))
        }
        Err(e) => {
            warn!("OCR bbox extraction failed: {}", e);
            Ok(Json(json!({
                "photo_id": photo.id,
                "ocr_text": null,
                "lines": [],
                "cached": false,
                "status": "error",
                "error": e
            })))
        }
    }
}

#[derive(Deserialize)]
#[allow(dead_code)]
pub struct InpaintRequest {
    pub photo_id: Option<Value>,
    pub image_data: Option<String>,
    pub mask_data: String,
    #[serde(default = "default_operation")]
    pub operation: String,
    #[serde(default = "default_model")]
    pub model: String,
    pub prompt: Option<String>,
    #[serde(default = "default_guidance")]
    pub guidance_scale: f64,
    #[serde(default = "default_steps")]
    pub num_inference_steps: i32,
    pub expand_pixels: Option<i32>,
}

#[allow(dead_code)]
/// default_operation - Performs default operation.
fn default_operation() -> String {
    "remove".to_string()
}
#[allow(dead_code)]
/// default_model - Performs default model.
fn default_model() -> String {
    "lama".to_string()
}
#[allow(dead_code)]
/// default_guidance - Performs default guidance.
fn default_guidance() -> f64 {
    7.5
}
#[allow(dead_code)]
/// default_steps - Performs default steps.
fn default_steps() -> i32 {
    50
}

/// process_inpaint - Performs process inpaint.
pub async fn process_inpaint(
    State(state): State<Arc<AppState>>,
    Json(payload): Json<InpaintRequest>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let source_path_or_data = if let Some(ref img_data) = payload.image_data {
        if !img_data.is_empty() {
            img_data.clone()
        } else if let Some(ref pid) = payload.photo_id {
            let id_str = photo_id_to_string(&Some(pid.clone()))?;
            let photo = crate::routes::photos::find_photo_by_id_or_uuid(&state.db, &id_str).await?;
            photo.path
        } else {
            return Err((
                StatusCode::BAD_REQUEST,
                "photo_id or image_data required".to_string(),
            ));
        }
    } else if let Some(ref pid) = payload.photo_id {
        let id_str = photo_id_to_string(&Some(pid.clone()))?;
        let photo = crate::routes::photos::find_photo_by_id_or_uuid(&state.db, &id_str).await?;
        photo.path
    } else {
        return Err((
            StatusCode::BAD_REQUEST,
            "photo_id or image_data required".to_string(),
        ));
    };

    let engine = inpaint::InpaintEngine::get();
    match engine
        .process_inpaint_async(
            &source_path_or_data,
            &payload.mask_data,
            &payload.operation,
            payload.prompt.as_deref(),
            payload.guidance_scale,
            payload.num_inference_steps,
        )
        .await
    {
        Ok(val) => Ok(Json(val)),
        Err(e) => {
            warn!("Inpaint failed: {}", e);
            Ok(Json(json!({ "success": false, "error": e })))
        }
    }
}

// -- Depth effects (Depth Anything V2 small) --

fn default_depth_mode() -> String {
    "map".to_string()
}
fn default_strength_px() -> f32 {
    6.0
}
fn default_focus() -> f32 {
    0.5
}

/// Accept numeric id or uuid string from the client.
fn photo_id_to_string(v: &Option<Value>) -> Result<String, (StatusCode, String)> {
    match v {
        Some(Value::Number(n)) => Ok(n.to_string()),
        Some(Value::String(s)) => Ok(s.clone()),
        _ => Err((StatusCode::BAD_REQUEST, "photo_id required".to_string())),
    }
}

#[derive(Deserialize)]
pub struct DepthRequest {
    pub photo_id: Option<Value>,
    #[serde(default = "default_depth_mode")]
    pub mode: String, // "map" | "bokeh"
    #[serde(default = "default_strength_px")]
    pub strength_px: f32,
    #[serde(default = "default_focus")]
    pub focus: f32,
}

fn invalidate_photo_thumbnails(thumbnails_dir: &std::path::Path, photo_id: i64) {
    if let Ok(entries) = std::fs::read_dir(thumbnails_dir) {
        let prefix = format!("{}_thumb", photo_id);
        for entry in entries.flatten() {
            if let Some(name) = entry.file_name().to_str() {
                if name.starts_with(&prefix) {
                    std::fs::remove_file(entry.path()).ok();
                }
            }
        }
    }
}

pub async fn process_depth(
    State(state): State<Arc<AppState>>,
    Json(payload): Json<DepthRequest>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let id_str = photo_id_to_string(&payload.photo_id)?;
    let photo = crate::routes::photos::find_photo_by_id_or_uuid(&state.db, &id_str).await?;

    match depth::DepthEngine::get()
        .process_async(
            &photo.path,
            &payload.mode,
            payload.strength_px,
            payload.focus,
        )
        .await
    {
        Ok(val) => {
            if payload.mode == "bokeh" {
                invalidate_photo_thumbnails(&state.config.thumbnails_dir, photo.id);
                let new_hash = chrono::Utc::now().timestamp_millis().to_string();
                let _ = sqlx::query("UPDATE photos SET hash = ? WHERE id = ?")
                    .bind(&new_hash)
                    .bind(photo.id)
                    .execute(&state.db)
                    .await;
            }
            Ok(Json(val))
        }
        Err(e) => {
            warn!("Depth processing failed: {}", e);
            Ok(Json(json!({ "success": false, "error": e })))
        }
    }
}

// -- AI Enhancement (Real-ESRGAN upscale + GFPGAN face restore) --

#[derive(Deserialize)]
pub struct UpscaleRequest {
    pub photo_id: Option<Value>,
    #[serde(default = "default_scale")]
    pub scale: i32,
}

fn default_scale() -> i32 {
    2
}

pub async fn upscale_photo(
    State(state): State<Arc<AppState>>,
    Json(payload): Json<UpscaleRequest>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let id_str = photo_id_to_string(&payload.photo_id)?;
    let photo = crate::routes::photos::find_photo_by_id_or_uuid(&state.db, &id_str).await?;

    match enhance::UpscaleEngine::get()
        .upscale_async(&photo.path, payload.scale)
        .await
    {
        Ok(val) => {
            invalidate_photo_thumbnails(&state.config.thumbnails_dir, photo.id);
            let new_hash = chrono::Utc::now().timestamp_millis().to_string();
            // Dimensions changed — keep the DB in sync.
            let _ = sqlx::query("UPDATE photos SET width = ?, height = ?, hash = ? WHERE id = ?")
                .bind(val["width"].as_i64().unwrap_or(photo.width as i64))
                .bind(val["height"].as_i64().unwrap_or(photo.height as i64))
                .bind(&new_hash)
                .bind(photo.id)
                .execute(&state.db)
                .await;
            Ok(Json(val))
        }
        Err(e) => {
            warn!("Upscale failed: {}", e);
            Ok(Json(json!({ "success": false, "error": e })))
        }
    }
}

#[derive(Deserialize)]
pub struct FaceRestoreRequest {
    pub photo_id: Option<Value>,
    #[serde(default = "default_restore_strength")]
    pub strength: f32,
}

fn default_restore_strength() -> f32 {
    1.0
}

pub async fn face_restore_photo(
    State(state): State<Arc<AppState>>,
    Json(payload): Json<FaceRestoreRequest>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let id_str = photo_id_to_string(&payload.photo_id)?;
    let photo = crate::routes::photos::find_photo_by_id_or_uuid(&state.db, &id_str).await?;

    // Detect faces with the existing SCRFD engine, then restore each crop.
    let faces = crate::services::face_engine::scan_faces(&photo.path)
        .await
        .map_err(|e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("Face detection failed: {}", e),
            )
        })?;
    let boxes: Vec<[i64; 4]> = faces
        .iter()
        .filter_map(|f| serde_json::from_str::<[i64; 4]>(&f.box_json).ok())
        .collect();

    match enhance::FaceRestoreEngine::get()
        .restore_async(&photo.path, boxes, payload.strength)
        .await
    {
        Ok(val) => {
            invalidate_photo_thumbnails(&state.config.thumbnails_dir, photo.id);
            let new_hash = chrono::Utc::now().timestamp_millis().to_string();
            let _ = sqlx::query("UPDATE photos SET hash = ? WHERE id = ?")
                .bind(&new_hash)
                .bind(photo.id)
                .execute(&state.db)
                .await;
            Ok(Json(val))
        }
        Err(e) => {
            warn!("Face restore failed: {}", e);
            Ok(Json(json!({ "success": false, "error": e })))
        }
    }
}

// -- SCUNet blind denoise --

#[derive(Deserialize)]
pub struct DenoiseRequest {
    pub photo_id: Option<Value>,
}

pub async fn denoise_photo(
    State(state): State<Arc<AppState>>,
    Json(payload): Json<DenoiseRequest>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let id_str = photo_id_to_string(&payload.photo_id)?;
    let photo = crate::routes::photos::find_photo_by_id_or_uuid(&state.db, &id_str).await?;

    match denoise::DenoiseEngine::get()
        .denoise_async(&photo.path)
        .await
    {
        Ok(val) => {
            invalidate_photo_thumbnails(&state.config.thumbnails_dir, photo.id);
            let new_hash = chrono::Utc::now().timestamp_millis().to_string();
            let _ = sqlx::query("UPDATE photos SET hash = ? WHERE id = ?")
                .bind(&new_hash)
                .bind(photo.id)
                .execute(&state.db)
                .await;
            Ok(Json(val))
        }
        Err(e) => {
            warn!("Denoise failed: {}", e);
            Ok(Json(json!({ "success": false, "error": e })))
        }
    }
}

// -- Florence-2 image captioning --

#[derive(Deserialize)]
pub struct CaptionRequest {
    pub photo_id: Option<Value>,
    #[serde(default = "default_caption_task")]
    pub task: String,
}

fn default_caption_task() -> String {
    "caption".to_string()
}

/// POST /photos/caption — Florence-2 image captioning.
/// Returns a text caption for the given photo using the Florence-2 model.
pub async fn caption_photo(
    State(state): State<Arc<AppState>>,
    Json(payload): Json<CaptionRequest>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let id_str = photo_id_to_string(&payload.photo_id)?;
    let photo = crate::routes::photos::find_photo_by_id_or_uuid(&state.db, &id_str).await?;

    let task = florence2::Florence2Task::from_str(&payload.task);
    // On <= 4.5 GB VRAM GPUs, resident SigLIP2 can starve Florence-2 of cuBLAS workspace.
    let hw = crate::services::hardware::detect(&state.config.gpu_mode);
    if hw.vram_mb > 0 && hw.vram_mb <= 4608 && crate::services::embeddings::is_loaded() {
        let _ = crate::services::embeddings::unload();
    }
    let mut result = florence2::Florence2Engine::get()
        .caption_async(&photo.path, task)
        .await;
    if let Err(ref e) = result {
        let lower = e.to_lowercase();
        if lower.contains("cublas")
            || lower.contains("resource allocation")
            || lower.contains("out of memory")
        {
            let _ = crate::services::embeddings::unload();
            let _ = crate::services::face_engine::unload();
            let _ = crate::services::ocr_engine::unload();
            result = florence2::Florence2Engine::get()
                .caption_async(&photo.path, florence2::Florence2Task::from_str(&payload.task))
                .await;
        }
    }
    match result {
        Ok(val) => {
            // Store caption in DB if non-empty
            if let Some(caption) = val.get("caption").and_then(|c| c.as_str()) {
                if !caption.is_empty() {
                    let _ = sqlx::query(
                        "UPDATE photos SET ai_summary = COALESCE(ai_summary, ?), updated_at = ? WHERE id = ?",
                    )
                    .bind(caption)
                    .bind(chrono::Utc::now())
                    .bind(photo.id)
                    .execute(&state.db)
                    .await;
                }
            }
            Ok(Json(val))
        }
        Err(e) => {
            warn!("Caption failed: {}", e);
            Ok(Json(json!({ "success": false, "error": e })))
        }
    }
}

// -- Florence-2 object detection / phrase grounding --

#[derive(Deserialize)]
pub struct DetectRequest {
    pub photo_id: Option<Value>,
    #[serde(default = "default_caption_task")]
    pub task: String,
    /// For phrase grounding: the caption text to locate phrases in.
    pub input_text: Option<String>,
}

/// POST /photos/detect — Florence-2 object detection or phrase grounding.
/// Returns structured bounding boxes + labels.
pub async fn detect_photo(
    State(state): State<Arc<AppState>>,
    Json(payload): Json<DetectRequest>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let id_str = photo_id_to_string(&payload.photo_id)?;
    let photo = crate::routes::photos::find_photo_by_id_or_uuid(&state.db, &id_str).await?;

    let task = florence2::Florence2Task::from_str(&payload.task);
    match florence2::Florence2Engine::get()
        .detect_async(&photo.path, task, payload.input_text)
        .await
    {
        Ok(val) => Ok(Json(val)),
        Err(e) => {
            warn!("Detect failed: {}", e);
            Ok(Json(json!({ "success": false, "error": e })))
        }
    }
}

// -- SAM interactive click-to-select --

#[derive(Deserialize)]
pub struct SamPoint {
    pub x: f32,
    pub y: f32,
    /// true = include region (left click), false = exclude (right click).
    #[serde(default = "default_positive")]
    pub positive: bool,
}

fn default_positive() -> bool {
    true
}

#[derive(Deserialize)]
pub struct SamSelectRequest {
    pub photo_id: Option<Value>,
    pub points: Vec<SamPoint>,
}

/// POST /photos/sam/select — point-prompted MobileSAM. Returns a PNG mask
/// (data URI) at the photo's original resolution, ready to feed the Magic
/// Eraser mask pipeline or overlay directly.
pub async fn sam_select(
    State(state): State<Arc<AppState>>,
    Json(payload): Json<SamSelectRequest>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let id_str = photo_id_to_string(&payload.photo_id)?;
    let photo = crate::routes::photos::find_photo_by_id_or_uuid(&state.db, &id_str).await?;

    let points: Vec<(f32, f32)> = payload.points.iter().map(|p| (p.x, p.y)).collect();
    let positive: Vec<bool> = payload.points.iter().map(|p| p.positive).collect();

    let _slot = crate::services::inference_slot::acquire("sam-select").await;
    let path = photo.path.clone();
    let result = tokio::task::spawn_blocking(move || {
        let engine = crate::services::sam::get_sam()?;
        engine.segment_points(&path, &points, &positive)
    })
    .await
    .map_err(|e| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("SAM task panicked: {}", e),
        )
    })?;

    match result {
        Ok(png) => {
            use base64::Engine as _;
            let b64 = base64::engine::general_purpose::STANDARD.encode(&png);
            Ok(Json(json!({
                "success": true,
                "mask_data": format!("data:image/png;base64,{}", b64),
                "width": photo.width,
                "height": photo.height,
            })))
        }
        Err(e) => {
            warn!("SAM select failed: {}", e);
            Ok(Json(json!({ "success": false, "error": e })))
        }
    }
}

/// GET /api/v1/photos/:id/embedding
///
/// Returns the stored semantic embedding for one photo so a paired phone can
/// reuse the server's vectors instead of re-embedding the same image locally.
/// The vector is returned as a plain f32 array plus the model that produced
/// it, so a client can tell whether its own model would even be comparable.
/// A vaulted photo has no embedding (its fields never leave this device) and
/// answers 404, same as a photo that was never embedded.
pub async fn get_embedding(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let photo = crate::routes::photos::find_photo_by_id_or_uuid(&state.db, &id).await?;
    if photo.is_locked {
        return Err((StatusCode::NOT_FOUND, "No embedding for this photo".to_string()));
    }
    let blob: Option<Vec<u8>> = sqlx::query_scalar(
        "SELECT embedding_blob FROM photos WHERE id = ? AND embedding_blob IS NOT NULL",
    )
    .bind(photo.id)
    .fetch_optional(&state.db)
    .await
    .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
    .flatten();
    let Some(blob) = blob else {
        return Err((StatusCode::NOT_FOUND, "No embedding for this photo".to_string()));
    };
    let vector: Vec<f32> = blob
        .chunks_exact(4)
        .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]))
        .collect();
    Ok(Json(json!({
        "photo_id": photo.id,
        "uuid": photo.uuid,
        "engine": crate::services::embeddings::active_engine().as_str(),
        "dim": vector.len(),
        "embedding": vector,
    })))
}

pub async fn get_summary(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let photo = crate::routes::photos::find_photo_by_id_or_uuid(&state.db, &id).await?;
    let message = if photo.ai_summary.is_none() {
        Some("No summary found".to_string())
    } else {
        None
    };
    Ok(Json(
        json!({ "photo_id": photo.id, "summary": photo.ai_summary, "message": message }),
    ))
}

/// generate_summary - Performs generate summary.
pub async fn generate_summary(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let photo = crate::routes::photos::find_photo_by_id_or_uuid(&state.db, &id).await?;
    match state.ml_client.get_vision_caption(&photo.path).await {
        Ok(resp) => {
            let summary = resp.summary.or(resp.caption).unwrap_or_default();
            sqlx::query("UPDATE photos SET ai_summary = ?, updated_at = ? WHERE id = ?")
                .bind(&summary)
                .bind(chrono::Utc::now())
                .bind(photo.id)
                .execute(&state.db)
                .await
                .ok();
            Ok(Json(json!({ "photo_id": photo.id, "summary": summary })))
        }
        Err(e) => {
            warn!("Vision ML call failed for summary: {}", e);
            Ok(Json(
                json!({ "photo_id": photo.id, "summary": null, "error": e }),
            ))
        }
    }
}

#[derive(Deserialize)]
pub struct XmpRequest {
    #[serde(default)]
    pub action: Option<String>,
}

/// xmp_operation - Performs xmp operation.
pub async fn xmp_operation(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    Json(payload): Json<XmpRequest>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let photo = crate::routes::photos::find_photo_by_id_or_uuid(&state.db, &id).await?;
    let xmp_path = format!("{}.xmp", photo.path);
    match payload.action.as_deref() {
        Some("export") => {
            let desc = photo.ai_summary.as_deref().unwrap_or("");
            let xmp = format!(
                "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<x:xmpmeta xmlns:x=\"adobe:ns:meta/\">\n<rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\">\n<rdf:Description rdf:about=\"\" xmlns:dc=\"http://purl.org/dc/elements/1.1/\">\n  <dc:description>{}</dc:description>\n</rdf:Description>\n</rdf:RDF>\n</x:xmpmeta>", desc
            );
            std::fs::write(&xmp_path, &xmp).ok();
            Ok(Json(
                json!({ "photo_id": photo.id, "status": "exported", "xmp_path": xmp_path }),
            ))
        }
        Some("import") => {
            let exists = std::path::Path::new(&xmp_path).exists();
            Ok(Json(
                json!({ "photo_id": photo.id, "status": if exists { "imported" } else { "no_xmp" }, "xmp_path": xmp_path }),
            ))
        }
        _ => Ok(Json(
            json!({ "photo_id": photo.id, "status": "todo", "action": payload.action }),
        )),
    }
}

#[derive(Deserialize)]
#[allow(dead_code)]
pub struct LockRequest {
    #[serde(default)]
    pub lock: bool,
    #[serde(default)]
    pub passcode: Option<String>,
}

/// toggle_lock - Locks a photo into the encrypted vault or unlocks it.
///
/// Locking: encrypts the original file (AES-256-GCM → `.prism_enc`), removes
/// cached plaintext thumbnails, then flips `is_locked` in the DB.
/// Unlocking: decrypts the `.prism_enc` file back to the original path, then
/// clears `is_locked`. If the vault is not initialized (no password set),
/// locking falls back to DB-flag-only mode for backward compatibility.
pub async fn toggle_lock(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    Json(payload): Json<LockRequest>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let photo = crate::routes::photos::find_photo_by_id_or_uuid(&state.db, &id).await?;

    // Resolve BOTH plaintext and `.prism_enc` ciphertext locations. For locked
    // photos the plaintext is shredded, so the ciphertext sibling is the only
    // thing on disk and the legacy resolver alone would 404 here.
    let resolved = crate::routes::photos::resolve_photo_content_paths(&photo.path);
    let plaintext_path = resolved
        .plaintext
        .ok_or((StatusCode::NOT_FOUND, "Source file missing".to_string()))?;

    if payload.lock {
        // Only encrypt when the vault is initialized (a master key is configured).
        // Otherwise keep the legacy behavior: DB flag gating only.
        let vault_initialized: Option<String> =
            sqlx::query_scalar("SELECT value FROM settings WHERE key = 'vault_initialized'")
                .fetch_optional(&state.db)
                .await
                .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
                .flatten();

        if vault_initialized.as_deref() == Some("true") {
            if resolved.encrypted.is_some() {
                return Ok(Json(json!({
                    "photo_id": photo.id,
                    "is_locked": true,
                    "status": "already_encrypted"
                })));
            }

            let key = crate::routes::settings::vault_key_with_timeout(
                crate::routes::settings::vault_idle_timeout_secs(&state).await,
            )
            .ok_or((
                StatusCode::LOCKED,
                "Vault is locked. Unlock the vault before adding photos.".to_string(),
            ))?;

            let enc_path = format!("{}.prism_enc", plaintext_path.display());
            let real_path_clone = plaintext_path.clone();
            let enc_path_clone = enc_path.clone();
            tokio::task::spawn_blocking(move || {
                crate::services::vault_crypto::VaultManager::encrypt_file(
                    &real_path_clone,
                    std::path::Path::new(&enc_path_clone),
                    &key,
                )
            })
            .await
            .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
            .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;

            // Shred the plaintext original only after a successful encryption.
            std::fs::remove_file(&plaintext_path)
                .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

            // Remove cached plaintext thumbnails for this photo.
            for entry in std::fs::read_dir(&state.config.thumbnails_dir)
                .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
                .flatten()
            {
                let name = entry.file_name().to_string_lossy().to_string();
                if name.starts_with(&format!("{}_thumb", photo.id)) && !name.ends_with(".thumb_enc")
                {
                    let _ = std::fs::remove_file(entry.path());
                }
            }
        }
    } else {
        // Unlock path: decrypt `.prism_enc` back to the original plaintext path.
        if let Some(enc_path) = resolved.encrypted {
            let key = crate::routes::settings::vault_key_with_timeout(
                crate::routes::settings::vault_idle_timeout_secs(&state).await,
            )
            .ok_or((
                StatusCode::LOCKED,
                "Vault is locked. Unlock the vault first.".to_string(),
            ))?;

            let enc_path_clone = enc_path.clone();
            let real_path_clone = plaintext_path.clone();
            let decrypted = tokio::task::spawn_blocking(move || {
                crate::services::vault_crypto::VaultManager::decrypt_file(
                    std::path::Path::new(&enc_path_clone),
                    &key,
                )
                .map(|bytes| {
                    use std::io::Write;
                    let mut f =
                        std::fs::File::create(&real_path_clone).map_err(|e| e.to_string())?;
                    f.write_all(&bytes).map_err(|e| e.to_string())?;
                    Ok(())
                })
                .and_then(|r| r)
            })
            .await
            .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

            decrypted.map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;

            // Only remove the ciphertext after the plaintext is fully restored.
            let _ = std::fs::remove_file(&enc_path);
        }
    }

    sqlx::query("UPDATE photos SET is_locked = ? WHERE id = ?")
        .bind(payload.lock)
        .bind(photo.id)
        .execute(&state.db)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    // Locking a photo puts it out of sync's reach. Drop any versioned records
    // it already had so a peer cannot pull a vaulted item's fields, and so a
    // later unlock starts from a clean slate rather than replaying old edits.
    if payload.lock {
        let sync_id = crate::services::sync::entity_id_for(
            photo.uuid.as_deref().unwrap_or(&photo.id.to_string()),
        );
        let _ = crate::services::sync::purge_entity(
            state.db.as_sqlite(),
            crate::services::sync::ENTITY_PHOTO,
            &sync_id,
        )
        .await;
    }

    Ok(Json(
        json!({ "photo_id": photo.id, "is_locked": payload.lock }),
    ))
}

#[derive(Deserialize)]
pub struct ExportPhotosRequest {
    pub photo_ids: Vec<Value>,
}

/// export_photos - Performs export photos.
pub async fn export_photos(
    State(state): State<Arc<AppState>>,
    Json(payload): Json<ExportPhotosRequest>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let mut paths = Vec::new();
    for item in &payload.photo_ids {
        if let Some(n) = item.as_i64() {
            if let Ok(Some(photo)) =
                sqlx::query_as::<_, crate::models::Photo>("SELECT * FROM photos WHERE id = ?")
                    .bind(n)
                    .fetch_optional(&state.db)
                    .await
            {
                if std::path::Path::new(&photo.path).exists() {
                    paths.push(photo.path);
                }
            }
        }
    }
    Ok(Json(
        json!({ "status": "ready", "photo_count": paths.len(), "paths": paths }),
    ))
}

#[derive(Deserialize)]
pub struct DirectoryRequest {
    pub path: String,
    #[serde(default)]
    pub show_hidden: bool,
}

/// list_directory - Retrieves list directory.
pub async fn list_directory(
    Json(payload): Json<DirectoryRequest>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let dir = std::path::Path::new(&payload.path);
    if !dir.is_dir() {
        return Ok(Json(
            json!({ "path": payload.path, "folders": [], "files": [], "error": "Not a directory" }),
        ));
    }
    let mut folders = Vec::new();
    let mut files = Vec::new();
    if let Ok(entries) = std::fs::read_dir(dir) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if !payload.show_hidden && name.starts_with('.') {
                continue;
            }
            let metadata = entry.metadata().ok();
            if let Some(ref meta) = metadata {
                if meta.is_dir() {
                    folders.push(json!({ "name": name, "path": entry.path().to_string_lossy() }));
                } else {
                    files.push(json!({ "name": name, "path": entry.path().to_string_lossy(), "size": meta.len() }));
                }
            }
        }
    }
    Ok(Json(
        json!({ "path": payload.path, "folders": folders, "files": files }),
    ))
}

// -- New implementations for Python-parity endpoints --

#[derive(Deserialize)]
pub struct UpdateMetadataRequest {
    pub date_taken: Option<String>,
    pub caption: Option<String>,
    pub city: Option<String>,
    pub state: Option<String>,
    pub country: Option<String>,
    pub exif_make: Option<String>,
    pub exif_model: Option<String>,
    pub exif_focal_length: Option<f64>,
    pub exif_iso: Option<i32>,
}

/// update_photo_metadata - Updates update photo metadata.
pub async fn update_photo_metadata(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    Json(payload): Json<UpdateMetadataRequest>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let photo = crate::routes::photos::find_photo_by_id_or_uuid(&state.db, &id).await?;
    let mut sets = Vec::new();
    if payload.date_taken.is_some() {
        sets.push("date_taken = ?");
    }
    if payload.caption.is_some() {
        sets.push("caption = ?");
    }
    if payload.city.is_some() {
        sets.push("city = ?");
    }
    if payload.state.is_some() {
        sets.push("state = ?");
    }
    if payload.country.is_some() {
        sets.push("country = ?");
    }
    if payload.exif_make.is_some() {
        sets.push("exif_make = ?");
    }
    if payload.exif_model.is_some() {
        sets.push("exif_model = ?");
    }
    if payload.exif_focal_length.is_some() {
        sets.push("exif_focal_length = ?");
    }
    if payload.exif_iso.is_some() {
        sets.push("exif_iso = ?");
    }
    if sets.is_empty() {
        return Ok(Json(
            json!({ "photo_id": photo.id, "message": "No fields to update" }),
        ));
    }
    // Stamp the change so two-way sync sees this edit as newer than any
    // cached copy on the phone (caption/date/location all sync).
    sets.push("updated_at = ?");
    let sql = format!("UPDATE photos SET {} WHERE id = ?", sets.join(", "));
    let mut query = sqlx::query(&sql);
    if let Some(ref v) = payload.date_taken {
        query = query.bind(v);
    }
    if let Some(ref v) = payload.caption {
        query = query.bind(v);
    }
    if let Some(ref v) = payload.city {
        query = query.bind(v);
    }
    if let Some(ref v) = payload.state {
        query = query.bind(v);
    }
    if let Some(ref v) = payload.country {
        query = query.bind(v);
    }
    if let Some(ref v) = payload.exif_make {
        query = query.bind(v);
    }
    if let Some(ref v) = payload.exif_model {
        query = query.bind(v);
    }
    if let Some(ref v) = payload.exif_focal_length {
        query = query.bind(v);
    }
    if let Some(ref v) = payload.exif_iso {
        query = query.bind(v);
    }
    query = query.bind(chrono::Utc::now());
    query = query.bind(photo.id);
    query
        .execute(&state.db)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    // Versioned records so caption/date/location edits reach peers.
    let sync_id = crate::services::sync::entity_id_for(
        photo.uuid.as_deref().unwrap_or(&photo.id.to_string()),
    );
    for (field, value) in [
        ("caption", payload.caption.as_deref().map(|v| json!(v))),
        (
            "date_taken",
            payload.date_taken.as_deref().map(|v| json!(v)),
        ),
        ("city", payload.city.as_deref().map(|v| json!(v))),
        ("state", payload.state.as_deref().map(|v| json!(v))),
        ("country", payload.country.as_deref().map(|v| json!(v))),
    ] {
        if let Some(value) = value {
            let _ = crate::services::sync::record_local(
                state.db.as_sqlite(),
                state.sync_device.id(),
                crate::services::sync::ENTITY_PHOTO,
                &sync_id,
                field,
                &value.to_string(),
                false,
            )
            .await;
        }
    }
    Ok(Json(
        json!({ "photo_id": photo.id, "status": "success", "updated_fields": sets.len() }),
    ))
}

/// get_semantic_masks - Retrieves get semantic masks.
pub async fn get_semantic_masks(
    State(state): State<Arc<AppState>>,
    Path(photo_id): Path<String>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let _slot = crate::services::inference_slot::acquire("semantic-segmentation").await;
    let photo = crate::routes::photos::find_photo_by_id_or_uuid(&state.db, &photo_id).await?;
    let masks_dir = state.config.thumbnails_dir.join("masks");
    let engine = segmentation::SegmentationEngine::get();
    match engine.get_semantic_masks(&photo.path, photo.id, &masks_dir) {
        Ok(resp) => Ok(Json(serde_json::to_value(resp).unwrap_or_default())),
        Err(e) => {
            warn!("Semantic masks failed: {}", e);
            Ok(Json(
                json!({ "photo_id": photo.id, "regions": [], "error": e }),
            ))
        }
    }
}

#[derive(Deserialize)]
pub struct BackgroundMaskQuery {
    pub model: Option<String>,
}

pub async fn get_background_mask(
    State(state): State<Arc<AppState>>,
    Path(photo_id): Path<String>,
    Query(params): Query<BackgroundMaskQuery>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let _slot = crate::services::inference_slot::acquire("background-segmentation").await;
    let photo = crate::routes::photos::find_photo_by_id_or_uuid(&state.db, &photo_id).await?;
    let masks_dir = state.config.thumbnails_dir.join("masks");
    let model_id_str = params.model.as_deref();

    let engine = segmentation::SegmentationEngine::get();
    match engine.get_background_mask(
        &photo.path,
        photo.id,
        &masks_dir,
        model_id_str,
        Some(&state.pack_manager),
    ) {
        Ok(resp) => Ok(Json(serde_json::to_value(resp).unwrap_or_default())),
        Err(e) => {
            warn!("Background mask failed: {}", e);
            if e.contains("not installed") || e.contains("not found") {
                return Err((StatusCode::CONFLICT, e));
            }
            Ok(Json(
                json!({ "photo_id": photo.id, "mask_url": null, "error": e }),
            ))
        }
    }
}

/// get_portrait_masks - Retrieves get portrait masks.
pub async fn get_portrait_masks(
    State(state): State<Arc<AppState>>,
    Path(photo_id): Path<String>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let _slot = crate::services::inference_slot::acquire("portrait-segmentation").await;
    let photo = crate::routes::photos::find_photo_by_id_or_uuid(&state.db, &photo_id).await?;
    let masks_dir = state.config.thumbnails_dir.join("masks");
    let engine = segmentation::SegmentationEngine::get();
    match engine.get_portrait_masks(&photo.path, photo.id, &masks_dir) {
        Ok(resp) => Ok(Json(serde_json::to_value(resp).unwrap_or_default())),
        Err(e) => {
            warn!("Portrait masks failed: {}", e);
            Ok(Json(
                json!({ "photo_id": photo.id, "faces": [], "error": e }),
            ))
        }
    }
}

/// get_auto_enhance - Retrieves get auto enhance.
pub async fn get_auto_enhance(
    State(_state): State<Arc<AppState>>,
    Path(photo_id): Path<String>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let photo = crate::routes::photos::find_photo_by_id_or_uuid(&_state.db, &photo_id).await?;
    let img_res = match std::fs::read(&photo.path) {
        Ok(bytes) => image::load_from_memory(&bytes).map_err(|e| e.to_string()),
        Err(e) => Err(e.to_string()),
    };
    match img_res {
        Ok(img) => {
            let params = auto_enhance::calculate_auto_enhance(&img);
            Ok(Json(serde_json::to_value(params).unwrap_or_default()))
        }
        Err(e) => {
            warn!("Auto-enhance image load failed: {}", e);
            Ok(Json(json!({ "photo_id": photo.id, "error": e })))
        }
    }
}

/// unlock_photo - Decrypts and restores a vaulted photo to plaintext, clearing is_locked.
pub async fn unlock_photo(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let photo = crate::routes::photos::find_photo_by_id_or_uuid(&state.db, &id).await?;
    if !photo.is_locked {
        return Ok(Json(
            json!({ "photo_id": photo.id, "status": "already_unlocked" }),
        ));
    }

    // Resolve BOTH plaintext and ciphertext locations — for a locked photo the
    // plaintext is gone, so the `.prism_enc` sibling is what must be found.
    let resolved = crate::routes::photos::resolve_photo_content_paths(&photo.path);

    // If a `.prism_enc` ciphertext exists, decrypt it back to the original path.
    if let Some(enc_path) = resolved.encrypted {
        let key = crate::routes::settings::vault_key_with_timeout(
            crate::routes::settings::vault_idle_timeout_secs(&state).await,
        )
        .ok_or((
            StatusCode::LOCKED,
            "Vault is locked. Unlock the vault first.".to_string(),
        ))?;

        // Restore plaintext at the original recorded path (ciphertext minus the
        // `.prism_enc` suffix), not wherever resolution happened to land.
        let restored_path = enc_path
            .to_string_lossy()
            .strip_suffix(".prism_enc")
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                resolved.plaintext.clone().unwrap_or_else(|| {
                    PathBuf::from(
                        format!("{}.prism_enc", photo.path).trim_end_matches(".prism_enc"),
                    )
                })
            });

        let enc_path_clone = enc_path.clone();
        let restored_clone = restored_path.clone();
        let decrypted = tokio::task::spawn_blocking(move || {
            crate::services::vault_crypto::VaultManager::decrypt_file(
                std::path::Path::new(&enc_path_clone),
                &key,
            )
            .map(|bytes| {
                use std::io::Write;
                if let Some(parent) = restored_clone.parent() {
                    let _ = std::fs::create_dir_all(parent);
                }
                let mut f = std::fs::File::create(&restored_clone).map_err(|e| e.to_string())?;
                f.write_all(&bytes).map_err(|e| e.to_string())?;
                Ok(())
            })
            .and_then(|r| r)
        })
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

        decrypted.map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;
        let _ = std::fs::remove_file(&enc_path);
    }

    sqlx::query("UPDATE photos SET is_locked = 0 WHERE id = ?")
        .bind(photo.id)
        .execute(&state.db)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(
        json!({ "photo_id": photo.id, "status": "success", "is_locked": false }),
    ))
}

// -- XMP sub-endpoints --

#[derive(Deserialize)]
pub struct XmpExportRequest {
    pub photo_ids: Option<Vec<Value>>,
}

/// xmp_export - Performs xmp export.
pub async fn xmp_export(
    State(state): State<Arc<AppState>>,
    Json(payload): Json<XmpExportRequest>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let ids = payload.photo_ids.unwrap_or_default();
    let mut exported = 0;
    for item in &ids {
        if let Some(n) = item.as_i64() {
            if let Ok(Some(photo)) =
                sqlx::query_as::<_, crate::models::Photo>("SELECT * FROM photos WHERE id = ?")
                    .bind(n)
                    .fetch_optional(&state.db)
                    .await
            {
                let xmp_path = format!("{}.xmp", photo.path);
                let desc = photo.ai_summary.as_deref().unwrap_or("");
                let xmp = format!(
                    "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<x:xmpmeta xmlns:x=\"adobe:ns:meta/\">\n<rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\">\n<rdf:Description rdf:about=\"\" xmlns:dc=\"http://purl.org/dc/elements/1.1/\">\n  <dc:description>{}</dc:description>\n</rdf:Description>\n</rdf:RDF>\n</x:xmpmeta>", desc
                );
                if std::fs::write(&xmp_path, &xmp).is_ok() {
                    exported += 1;
                }
            }
        }
    }
    Ok(Json(json!({ "status": "success", "exported": exported })))
}

#[derive(Deserialize)]
pub struct XmpImportRequest {
    pub directory: Option<String>,
}

/// xmp_import - Performs xmp import.
pub async fn xmp_import(
    Json(payload): Json<XmpImportRequest>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let dir = payload.directory.unwrap_or_else(|| ".".to_string());
    let mut imported = 0;
    if let Ok(entries) = std::fs::read_dir(&dir) {
        for entry in entries.flatten() {
            if entry.path().extension().and_then(|e| e.to_str()) == Some("xmp") {
                imported += 1;
            }
        }
    }
    Ok(Json(
        json!({ "status": "success", "imported": imported, "directory": dir }),
    ))
}

#[derive(Deserialize)]
#[allow(dead_code)]
pub struct XmpUploadImportRequest {
    pub photo_id: Option<String>,
}

/// xmp_upload_import - Performs xmp upload import.
pub async fn xmp_upload_import(
    Json(_payload): Json<XmpUploadImportRequest>,
) -> Result<Json<Value>, (StatusCode, String)> {
    Ok(Json(
        json!({ "status": "success", "message": "XMP upload-import received" }),
    ))
}

/// xmp_check - Performs xmp check.
pub async fn xmp_check(
    State(state): State<Arc<AppState>>,
    Path(photo_id): Path<String>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let photo = crate::routes::photos::find_photo_by_id_or_uuid(&state.db, &photo_id).await?;
    let xmp_path = format!("{}.xmp", photo.path);
    let exists = std::path::Path::new(&xmp_path).exists();
    Ok(Json(json!({ "photo_id": photo.id, "has_xmp": exists })))
}
