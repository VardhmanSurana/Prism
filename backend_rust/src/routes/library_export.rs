//! Full open library metadata export endpoint for data portability.

use axum::{
    extract::State,
    http::{header, StatusCode},
    response::{IntoResponse, Response},
};
use chrono::Utc;
use serde_json::{json, Value};
use sqlx::Row;
use std::io::{Cursor, Write};
use std::sync::Arc;
use zip::write::SimpleFileOptions;
use zip::ZipWriter;

use crate::AppState;

/// Convert a `faces.box_json` value ([x, y, w, h] array, or a legacy
/// `{x, y, w, h}` object) into the manifest's `bbox` shape.
fn bbox_from_box_json(raw: Option<&str>) -> Value {
    let parsed: Value = match raw.and_then(|s| serde_json::from_str(s).ok()) {
        Some(v) => v,
        None => return Value::Null,
    };

    if let Some(arr) = parsed.as_array() {
        if arr.len() >= 4 {
            return json!({
                "x": arr[0],
                "y": arr[1],
                "w": arr[2],
                "h": arr[3],
            });
        }
    }

    if parsed.is_object() {
        return json!({
            "x": parsed.get("x").cloned().unwrap_or(Value::Null),
            "y": parsed.get("y").cloned().unwrap_or(Value::Null),
            "w": parsed.get("w").cloned().unwrap_or(Value::Null),
            "h": parsed.get("h").cloned().unwrap_or(Value::Null),
        });
    }

    Value::Null
}

/// POST /api/v1/utilities/export-metadata
/// Queries all albums, photo records, face assignments, and adjustments,
/// producing a zip archive containing prism_library_manifest.json.
pub async fn export_metadata(
    State(state): State<Arc<AppState>>,
) -> Result<Response, (StatusCode, String)> {
    // 1. Query Photos
    let photos_rows = sqlx::query(
        r#"
        SELECT id, uuid, filename, path, width, height, aspect_ratio,
               hash, phash, caption, city, state, country, latitude, longitude,
               date_taken, is_favorite, is_trash, mime_type, file_type,
               ai_summary, auto_tags, adjustments_json, blur_score, file_size,
               exif_make, exif_model, duration, fps
        FROM photos
        WHERE is_trash = 0 AND is_locked = 0
        ORDER BY id ASC
        "#,
    )
    .fetch_all(&state.db)
    .await
    .map_err(|e| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Failed to query photos: {}", e),
        )
    })?;

    let photos: Vec<Value> = photos_rows.into_iter().map(|r| {
        json!({
            "id": r.get::<i64, _>("id"),
            "uuid": r.get::<Option<String>, _>("uuid"),
            "filename": r.get::<String, _>("filename"),
            "path": r.get::<String, _>("path"),
            "width": r.get::<i64, _>("width"),
            "height": r.get::<i64, _>("height"),
            "aspect_ratio": r.get::<f64, _>("aspect_ratio"),
            "hash": r.get::<Option<String>, _>("hash"),
            "phash": r.get::<Option<String>, _>("phash"),
            "caption": r.get::<Option<String>, _>("caption"),
            "city": r.get::<Option<String>, _>("city"),
            "state": r.get::<Option<String>, _>("state"),
            "country": r.get::<Option<String>, _>("country"),
            "latitude": r.get::<Option<f64>, _>("latitude"),
            "longitude": r.get::<Option<f64>, _>("longitude"),
            "date_taken": r.get::<Option<chrono::DateTime<Utc>>, _>("date_taken").map(|d| d.to_rfc3339()),
            "is_favorite": r.get::<bool, _>("is_favorite"),
            "mime_type": r.get::<String, _>("mime_type"),
            "file_type": r.get::<String, _>("file_type"),
            "ai_summary": r.get::<Option<String>, _>("ai_summary"),
            "auto_tags": r.get::<Option<String>, _>("auto_tags"),
            "adjustments": r.get::<Option<String>, _>("adjustments_json").and_then(|s| serde_json::from_str::<Value>(&s).ok()),
            "blur_score": r.get::<Option<f64>, _>("blur_score"),
            "file_size": r.get::<Option<i64>, _>("file_size"),
            "exif_make": r.get::<Option<String>, _>("exif_make"),
            "exif_model": r.get::<Option<String>, _>("exif_model"),
        })
    }).collect();

    // 2. Query Albums. The schema is (id, uuid, name, type, is_smart,
    // smart_type, cover_url, photo_count, metadata_json); expose `title` = name
    // so the manifest shape stays compatible for existing consumers.
    let albums_rows = sqlx::query(
        r#"
        SELECT id, uuid, name, type, is_smart, smart_type, cover_url,
               photo_count, metadata_json
        FROM albums
        ORDER BY id ASC
        "#,
    )
    .fetch_all(&state.db)
    .await
    .map_err(|e| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Failed to query albums: {}", e),
        )
    })?;

    let albums: Vec<Value> = albums_rows.into_iter().map(|r| {
        json!({
            "id": r.get::<i64, _>("id"),
            "uuid": r.get::<Option<String>, _>("uuid"),
            "title": r.get::<String, _>("name"),
            "name": r.get::<String, _>("name"),
            "type": r.get::<String, _>("type"),
            // Legacy manifest keys retained (the real schema has no
            // description / cover_photo_id / smart_rules / created_at).
            "description": Value::Null,
            "cover_photo_id": Value::Null,
            "smart_rules": Value::Null,
            "created_at": Value::Null,
            "is_smart": r.get::<Option<bool>, _>("is_smart").unwrap_or(false),
            "smart_type": r.get::<Option<String>, _>("smart_type"),
            "cover_url": r.get::<Option<String>, _>("cover_url"),
            "photo_count": r.get::<Option<i64>, _>("photo_count"),
            "metadata": r.get::<Option<String>, _>("metadata_json").and_then(|s| serde_json::from_str::<Value>(&s).ok()),
        })
    }).collect();

    // 3. Query Photo-Album mappings
    let pa_rows = sqlx::query("SELECT photo_id, album_id FROM photo_albums")
        .fetch_all(&state.db)
        .await
        .map_err(|e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("Failed to query photo_albums: {}", e),
            )
        })?;

    let photo_albums: Vec<Value> = pa_rows
        .into_iter()
        .map(|r| {
            json!({
                "photo_id": r.get::<i64, _>("photo_id"),
                "album_id": r.get::<i64, _>("album_id"),
            })
        })
        .collect();

    // 4. Query Faces & People. Faces carry the bounding box as `box_json`
    // (a JSON [x, y, w, h] array); people are linked through `photo_people`,
    // matched on the same bbox when it was recorded.
    let face_rows = sqlx::query(
        r#"
        SELECT f.id, f.photo_id, f.confidence, f.box_json,
               pp.person_id, p.name AS person_name
        FROM faces f
        LEFT JOIN photo_people pp
               ON pp.photo_id = f.photo_id AND pp.face_box_json = f.box_json
        LEFT JOIN people p ON p.id = pp.person_id
        ORDER BY f.id ASC
        "#,
    )
    .fetch_all(&state.db)
    .await
    .map_err(|e| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Failed to query faces: {}", e),
        )
    })?;

    let faces: Vec<Value> = face_rows
        .into_iter()
        .map(|r| {
            let box_json = r.get::<Option<String>, _>("box_json");
            json!({
                "face_id": r.get::<i64, _>("id"),
                "photo_id": r.get::<i64, _>("photo_id"),
                "confidence": r.get::<Option<f64>, _>("confidence"),
                "person_id": r.get::<Option<i64>, _>("person_id"),
                "person_name": r.get::<Option<String>, _>("person_name"),
                "bbox": bbox_from_box_json(box_json.as_deref()),
            })
        })
        .collect();

    // 5. Build Complete Manifest
    let manifest = json!({
        "manifest_version": "1.0.0",
        "app": "Prism Photo Manager",
        "exported_at": Utc::now().to_rfc3339(),
        "stats": {
            "total_photos": photos.len(),
            "total_albums": albums.len(),
            "total_faces": faces.len(),
        },
        "photos": photos,
        "albums": albums,
        "photo_albums": photo_albums,
        "faces": faces,
    });

    let manifest_bytes = serde_json::to_vec_pretty(&manifest).map_err(|e| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Failed to serialize manifest: {}", e),
        )
    })?;

    // 6. Create ZIP archive in memory
    let mut buffer = Cursor::new(Vec::new());
    {
        let mut zip = ZipWriter::new(&mut buffer);
        let options =
            SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);

        zip.start_file("prism_library_manifest.json", options)
            .map_err(|e| {
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    format!("Failed to add file to ZIP: {}", e),
                )
            })?;

        zip.write_all(&manifest_bytes).map_err(|e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("Failed to write ZIP content: {}", e),
            )
        })?;

        zip.finish().map_err(|e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("Failed to finalize ZIP archive: {}", e),
            )
        })?;
    }

    let zip_data = buffer.into_inner();
    let filename = format!(
        "prism_library_manifest_{}.zip",
        Utc::now().format("%Y%m%d_%H%M%S")
    );

    let headers = [
        (header::CONTENT_TYPE, "application/zip"),
        (
            header::CONTENT_DISPOSITION,
            &format!("attachment; filename=\"{}\"", filename),
        ),
    ];

    Ok((headers, zip_data).into_response())
}
