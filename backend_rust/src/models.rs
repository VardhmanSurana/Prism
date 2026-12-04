use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::FromRow;
use utoipa::ToSchema;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentChatRequest {
    pub message: String,
    pub session_id: Option<String>,
    pub image_path: Option<String>,
    /// Media-graph M4 (§3.7): the cluster id the client currently has active in
    /// the graph view. Absent/unknown → the turn runs unfocused (byte-identical
    /// to the pre-M4 behaviour), never an error — stale focus degrades
    /// gracefully.
    #[serde(default)]
    pub active_cluster_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentUploadResponse {
    pub image_path: String,
    pub image_url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, FromRow)]
pub struct AgentSession {
    pub id: i64,
    pub uuid: String,
    pub title: String,
    pub created_at: Option<DateTime<Utc>>,
    pub updated_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, FromRow)]
pub struct AgentMessageRow {
    pub id: i64,
    pub session_id: String,
    pub role: String,
    pub content: String,
    pub photos_json: Option<String>,
    pub plan_json: Option<String>,
    pub tools_json: Option<String>,
    pub attached_image_json: Option<String>,
    /// Versioned media-graph context (spec §3.6, column added additively,
    /// M2): NULL for clarify / ask-image turns.
    pub graph_context_json: Option<String>,
    pub created_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentMessage {
    pub id: Option<i64>,
    pub uuid: Option<String>,
    pub role: String,
    pub content: String,
    pub photos: Option<Vec<Photo>>,
    pub plan: Option<serde_json::Value>,
    pub tools: Option<Vec<serde_json::Value>>,
    pub total_candidates: Option<i64>,
    pub attached_image: Option<serde_json::Value>,
    /// Decoded `graph_context_json` (`serde_json::from_str(..).ok()` leniency,
    /// mirroring photos_json); absent/NULL/malformed → None.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub graph_context: Option<serde_json::Value>,
}

/// Column list for listing/feed projections of `photos`.
///
/// Deliberately narrower than `SELECT *`: `embedding` (768-float JSON),
/// `embedding_blob` (~3 KB f32), `ocr_bboxes` and `adjustments_json` are never
/// consumed by a grid/insight response, and naming the columns keeps SQLite from
/// reading their overflow pages per row. `ocr_text` stays — the lightbox info
/// panel reads it straight off the listing object.
pub const PHOTO_LIST_COLUMNS: &str = "id, uuid, filename, path, url, width, height, \
    aspect_ratio, hash, phash, caption, city, state, country, latitude, longitude, \
    location, date, date_taken, upload_date, is_favorite, is_locked, is_trash, \
    mime_type, file_type, device_id, is_external, ai_summary, auto_tags, ocr_text, \
    blur_score, file_size, content_type, exif_make, exif_model, exif_focal_length, \
    exif_iso, duration, fps, codec, audio_codec, rotation, video_faces_scanned, \
    animated_url, event_id, cull_status, rating, burst_group_id, missing_since, \
    last_verified";

#[derive(Debug, Clone, Serialize, Deserialize, FromRow, ToSchema)]
pub struct Photo {
    pub id: i64,
    pub uuid: Option<String>,
    pub filename: String,
    pub path: String,
    pub url: Option<String>,
    pub width: i64,
    pub height: i64,
    pub aspect_ratio: f64,
    pub hash: Option<String>,
    pub phash: Option<String>,
    pub caption: Option<String>,
    pub city: Option<String>,
    pub state: Option<String>,
    pub country: Option<String>,
    pub latitude: Option<f64>,
    pub longitude: Option<f64>,
    pub location: Option<String>,
    pub date: Option<DateTime<Utc>>,
    pub date_taken: Option<DateTime<Utc>>,
    pub upload_date: Option<DateTime<Utc>>,
    pub is_favorite: bool,
    pub is_locked: bool,
    pub is_trash: bool,
    pub mime_type: String,
    pub file_type: String,
    pub device_id: Option<String>,
    pub is_external: bool,
    pub ai_summary: Option<String>,
    pub auto_tags: Option<String>,
    pub ocr_text: Option<String>,
    // Absent from the gallery/explore projections: both payloads are large and
    // only the single-photo detail route needs to read them off disk.
    #[serde(default)]
    #[sqlx(default)]
    pub ocr_bboxes: Option<String>,
    #[serde(default)]
    #[sqlx(default)]
    pub adjustments_json: Option<String>,
    pub blur_score: Option<f64>,
    pub file_size: Option<i64>,
    pub content_type: String,
    pub exif_make: Option<String>,
    pub exif_model: Option<String>,
    pub exif_focal_length: Option<f64>,
    pub exif_iso: Option<i64>,
    pub duration: Option<f64>,
    pub fps: Option<f64>,
    pub codec: Option<String>,
    pub audio_codec: Option<String>,
    pub rotation: Option<i64>,
    pub video_faces_scanned: bool,
    pub animated_url: Option<String>,
    pub event_id: Option<i64>,
    #[serde(default)]
    #[sqlx(default)]
    pub cull_status: Option<String>,
    #[serde(default)]
    #[sqlx(default)]
    pub rating: Option<i64>,
    #[serde(default)]
    #[sqlx(default)]
    pub burst_group_id: Option<String>,
    #[serde(default)]
    #[sqlx(default)]
    pub missing_since: Option<DateTime<Utc>>,
    #[serde(default)]
    #[sqlx(default)]
    pub last_verified: Option<DateTime<Utc>>,
}

impl Photo {
    /// Returns the primary lookup key (UUID if present, otherwise integer ID string)
    pub fn key(&self) -> String {
        self.uuid
            .as_deref()
            .unwrap_or(&self.id.to_string())
            .to_string()
    }

    /// True when this row is a video; MIME is the fallback for legacy rows that
    /// predate `file_type`.
    pub fn is_video(&self) -> bool {
        self.file_type == "video" || self.mime_type.starts_with("video/")
    }

    /// Normalizes display fields: ensures standard thumbnail URL, date_taken fallback, and date synchronization
    pub fn normalize_display_fields(&mut self) {
        let p_key = self.key();
        if self.url.as_deref().unwrap_or("").is_empty() {
            self.url = Some(format!("/api/v1/photos/{}/thumbnail", p_key));
        }
        if self.is_video() && self.animated_url.as_deref().unwrap_or("").is_empty() {
            self.animated_url = Some(format!("/api/v1/photos/{}/animated", p_key));
        }
        if self.date_taken.is_none() {
            self.date_taken = self.upload_date.or(Some(Utc::now()));
        }
        if self.date.is_none() {
            self.date = self.date_taken;
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, FromRow, ToSchema)]

pub struct LibraryBackup {
    pub id: i64,
    pub filename: String,
    pub path: String,
    pub size_bytes: i64,
    pub integrity_status: String,
    pub created_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, FromRow, ToSchema)]
pub struct Album {
    pub id: i64,
    pub uuid: Option<String>,
    pub name: String,
    pub r#type: String,
    pub is_smart: bool,
    pub smart_type: Option<String>,
    pub cover_url: Option<String>,
    pub photo_count: i64,
    pub metadata_json: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, FromRow)]
pub struct Event {
    pub id: i64,
    pub title: String,
    pub event_type: String,
    pub start_date: Option<DateTime<Utc>>,
    pub end_date: Option<DateTime<Utc>>,
    pub location: Option<String>,
    pub cover_photo_id: Option<i64>,
    pub summary: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, FromRow, ToSchema)]
pub struct Person {
    pub id: i64,
    pub uuid: Option<String>,
    pub name: String,
    pub cover_face_thumbnail: Option<String>,
    pub face_embedding: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct HealthStatus {
    pub status: String,
    pub service: String,
    pub version: String,
    pub database: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct PhotoStatsResponse {
    pub total_photos: i64,
    pub total_videos: i64,
    pub favorites_count: i64,
    pub trash_count: i64,
    pub locked_count: i64,
    pub storage_used_bytes: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, FromRow, ToSchema)]
pub struct SyncPeer {
    pub peer_id: String,
    pub hostname: Option<String>,
    pub device_type: Option<String>,
    pub paired_at: Option<DateTime<Utc>>,
    pub status: Option<String>,
}

// ponytail: Lean data model for resource sharing links with expiration, download limits, and EXIF/GPS privacy toggles.
#[derive(Debug, Clone, Serialize, Deserialize, FromRow, ToSchema)]
pub struct ResourceShare {
    pub id: i64,
    pub share_token: String,
    pub resource_type: String,
    pub resource_id: String,
    pub password_hash: Option<String>,
    pub expires_at: Option<DateTime<Utc>>,
    pub max_downloads: Option<i64>,
    pub download_count: i64,
    pub hide_exif: bool,
    pub hide_gps: bool,
    pub download_original: bool,
    pub created_at: Option<DateTime<Utc>>,
}
