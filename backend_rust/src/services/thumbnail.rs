#![allow(dead_code)]

use image::GenericImageView;
use std::collections::hash_map::DefaultHasher;
use std::fs;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicU8, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

/// Thumbnail storage format (`jpeg` or `webp`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThumbFormat {
    Jpeg,
    Webp,
}

impl ThumbFormat {
    pub fn from_str(s: &str) -> Self {
        if s.trim().eq_ignore_ascii_case("webp") {
            Self::Webp
        } else {
            Self::Jpeg
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Jpeg => "jpeg",
            Self::Webp => "webp",
        }
    }

    pub fn ext(self) -> &'static str {
        match self {
            Self::Jpeg => "jpg",
            Self::Webp => "webp",
        }
    }

    pub fn content_type(self) -> &'static str {
        match self {
            Self::Jpeg => "image/jpeg",
            Self::Webp => "image/webp",
        }
    }
}

static RUNTIME_THUMB_FORMAT: AtomicU8 = AtomicU8::new(0); // 0 = Jpeg, 1 = Webp

/// Sets the active thumbnail storage format at runtime (takes effect immediately).
pub fn set_runtime_thumb_format(fmt: &str) {
    let val = if fmt.trim().eq_ignore_ascii_case("webp") {
        1
    } else {
        0
    };
    RUNTIME_THUMB_FORMAT.store(val, Ordering::Relaxed);
}

/// Returns the active thumbnail storage format.
pub fn runtime_thumb_format() -> ThumbFormat {
    if RUNTIME_THUMB_FORMAT.load(Ordering::Relaxed) == 1 {
        ThumbFormat::Webp
    } else {
        ThumbFormat::Jpeg
    }
}

/// Canonical cache filename for a plaintext thumbnail.
pub fn thumb_filename(photo_id: i64, max_dim: u32, format: ThumbFormat) -> String {
    let ext = format.ext();
    if max_dim == 400 {
        format!("{photo_id}_thumb.{ext}")
    } else {
        format!("{photo_id}_thumb_{max_dim}.{ext}")
    }
}

/// Canonical cache filename for an encrypted vault thumbnail.
pub fn vault_thumb_filename(photo_id: i64, max_dim: u32, format: ThumbFormat) -> String {
    format!("{}.thumb_enc", thumb_filename(photo_id, max_dim, format))
}

pub fn generate_cached_preview(
    source_path: &Path,
    thumb_dir: &Path,
    max_dim: u32,
) -> Result<PathBuf, String> {
    let meta = fs::metadata(source_path).map_err(|e| e.to_string())?;
    let modified = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_millis());
    let mut hasher = DefaultHasher::new();
    source_path.hash(&mut hasher);
    meta.len().hash(&mut hasher);
    modified.hash(&mut hasher);
    let key = hasher.finish();
    let thumb_path = thumb_dir.join(format!("local_{key:016x}_preview_{max_dim}.jpg"));
    if thumb_path.exists() {
        return Ok(thumb_path);
    }
    fs::create_dir_all(thumb_dir).map_err(|e| e.to_string())?;
    let img = load_image_sniffed(source_path)?;
    let resized = if img.width() > max_dim || img.height() > max_dim {
        img.thumbnail(max_dim, max_dim)
    } else {
        img
    };
    let encoded = encode_thumbnail(&resized, 72, ThumbFormat::Jpeg)?;
    let temp = temp_path(
        thumb_dir,
        i64::from_ne_bytes(key.to_ne_bytes()),
        "preview",
        "jpg",
    );
    fs::write(&temp, encoded).map_err(|e| {
        let _ = fs::remove_file(&temp);
        e.to_string()
    })?;
    if let Err(_e) = fs::rename(&temp, &thumb_path) {
        let _ = fs::copy(&temp, &thumb_path);
        let _ = fs::remove_file(&temp);
    }
    Ok(thumb_path)
}

/// Encodes `img` into JPEG or lossy WebP bytes at `quality` (0..=100).
fn encode_thumbnail(
    img: &image::DynamicImage,
    quality: u8,
    format: ThumbFormat,
) -> Result<Vec<u8>, String> {
    match format {
        ThumbFormat::Jpeg => {
            let mut buf = std::io::Cursor::new(Vec::new());
            let encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut buf, quality);
            img.write_with_encoder(encoder).map_err(|e| e.to_string())?;
            Ok(buf.into_inner())
        }
        ThumbFormat::Webp => {
            let encoder = match webp::Encoder::from_image(img) {
                Ok(enc) => enc,
                Err(_) => {
                    let rgb = image::DynamicImage::ImageRgb8(img.to_rgb8());
                    return encode_thumbnail(&rgb, quality, ThumbFormat::Webp);
                }
            };
            Ok(encoder.encode(quality as f32).to_vec())
        }
    }
}

pub struct ImageInfo {
    pub width: u32,
    pub height: u32,
    pub aspect_ratio: f64,
}

static TEMP_SEQ: AtomicU64 = AtomicU64::new(0);

fn temp_path(dir: &Path, photo_id: i64, tag: &str, ext: &str) -> PathBuf {
    let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let pid = std::process::id();
    dir.join(format!(".{photo_id}_{tag}_{pid}_{seq}_{nanos}.{ext}"))
}

/// Thumbnail quality preset mapping: (jpeg_quality, default_max_dim).
/// - "fast":     60% quality, 256px — smallest files, fastest generation
/// - "balanced": 85% quality, 400px — good default
/// - "quality":  95% quality, 800px — sharpest, largest files
pub fn quality_preset(preset: &str) -> (u8, u32) {
    match preset {
        "fast" => (60, 256),
        "quality" => (95, 800),
        _ => (85, 400), // "balanced" or unknown → balanced
    }
}

/// Resolves compression quality and dimension. If `max_dim > 0`, it preserves
/// the explicit requested dimension while extracting compression quality from the preset.
fn resolve_quality_and_dim(quality: Option<&str>, max_dim: u32) -> (u8, u32) {
    let (jpeg_quality, preset_dim) = match quality {
        Some(q) => quality_preset(q),
        None => (85, 400),
    };
    let effective_max_dim = if max_dim > 0 { max_dim } else { preset_dim };
    (jpeg_quality, effective_max_dim)
}

/// Size estimate per thumbnail in bytes for a given quality preset.
pub fn thumb_size_estimate(preset: &str) -> usize {
    match preset {
        "fast" => 8_192,     // ~8 KB
        "quality" => 40_960, // ~40 KB
        _ => 15_360,         // ~15 KB (balanced)
    }
}

fn load_image_sniffed(path: &Path) -> Result<image::DynamicImage, String> {
    crate::services::image_decode::decode_file(path)
}

pub fn get_image_info(path: &Path) -> Result<ImageInfo, String> {
    let img = load_image_sniffed(path)?;
    let (width, height) = img.dimensions();
    let aspect_ratio = if height > 0 {
        width as f64 / height as f64
    } else {
        1.0
    };

    Ok(ImageInfo {
        width,
        height,
        aspect_ratio,
    })
}

/// generate_thumbnail - Generates thumbnail with optional quality preset.
/// `quality` is one of "fast", "balanced", "quality" (default: "balanced").
/// When max_dim is provided (> 0), it is respected rather than overridden by preset defaults.
pub fn generate_thumbnail(
    source_path: &Path,
    thumb_dir: &Path,
    photo_id: i64,
    max_dim: u32,
    quality: Option<&str>,
) -> Result<PathBuf, String> {
    fs::create_dir_all(thumb_dir).map_err(|e| e.to_string())?;

    let (quality_val, effective_max_dim) = resolve_quality_and_dim(quality, max_dim);
    let format = runtime_thumb_format();

    let filename = thumb_filename(photo_id, effective_max_dim, format);
    let thumb_path = thumb_dir.join(&filename);

    if thumb_path.exists() {
        return Ok(thumb_path);
    }

    let img = load_image_sniffed(source_path)?;
    let resized = img.thumbnail(effective_max_dim, effective_max_dim);
    let encoded = encode_thumbnail(&resized, quality_val, format)?;

    let temp = temp_path(thumb_dir, photo_id, "thumb", format.ext());
    fs::write(&temp, encoded).map_err(|e| {
        let _ = fs::remove_file(&temp);
        e.to_string()
    })?;

    if let Err(_e) = fs::rename(&temp, &thumb_path) {
        let _ = fs::copy(&temp, &thumb_path);
        let _ = fs::remove_file(&temp);
    }

    Ok(thumb_path)
}

/// Generates a temporary downscaled copy for the AI analyzers.
///
/// Every analyzer otherwise opens and decodes the full-resolution source
/// independently (up to six times per photo). A 24 MP JPEG decodes to ~96 MB;
/// this turns each of those decodes into a ~16 MB 2048 px image. The caller
/// owns the returned path and is responsible for deleting it.
pub fn generate_working_copy(
    source_path: &Path,
    work_dir: &Path,
    photo_id: i64,
    max_dim: u32,
) -> Result<PathBuf, String> {
    fs::create_dir_all(work_dir).map_err(|e| e.to_string())?;

    let img = load_image_sniffed(source_path)?;
    let resized = if img.width() > max_dim || img.height() > max_dim {
        img.thumbnail(max_dim, max_dim)
    } else {
        img
    };

    let path = temp_path(work_dir, photo_id, "work", "jpg");
    {
        let file = fs::File::create(&path).map_err(|e| e.to_string())?;
        let mut writer = std::io::BufWriter::with_capacity(32 * 1024, file);
        let encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut writer, 90);
        resized.write_with_encoder(encoder).map_err(|e| {
            let _ = fs::remove_file(&path);
            e.to_string()
        })?;
    }

    // Warm the lightbox's canonical mid-tier cache: same pixels (source
    // downscaled to max_dim), so a copy under the thumbnail endpoint's cache
    // name lets the first open serve from disk instead of re-decoding the
    // full original in the request path. Only meaningful for the default
    // JPEG runtime format; the endpoint regenerates for other formats.
    if max_dim >= 1024 {
        let cache = work_dir.join(thumb_filename(photo_id, max_dim, ThumbFormat::Jpeg));
        if !cache.exists() {
            let _ = fs::copy(&path, &cache);
        }
    }

    Ok(path)
}

/// Generates a thumbnail from in-memory image bytes (used for decrypted vault
/// photos so plaintext never needs to exist on disk again).
/// Returns the path of the written thumbnail.
pub fn generate_thumbnail_from_bytes(
    bytes: &[u8],
    thumb_dir: &Path,
    photo_id: i64,
    max_dim: u32,
    quality: Option<&str>,
) -> Result<PathBuf, String> {
    fs::create_dir_all(thumb_dir).map_err(|e| e.to_string())?;

    let (quality_val, effective_max_dim) = resolve_quality_and_dim(quality, max_dim);
    let format = runtime_thumb_format();

    let filename = thumb_filename(photo_id, effective_max_dim, format);
    let thumb_path = thumb_dir.join(&filename);

    if thumb_path.exists() {
        return Ok(thumb_path);
    }

    let img = crate::services::image_decode::decode_bytes(bytes).map_err(|e| e.to_string())?;
    let resized = img.thumbnail(effective_max_dim, effective_max_dim);
    let encoded = encode_thumbnail(&resized, quality_val, format)?;

    let temp = temp_path(thumb_dir, photo_id, "thumb", format.ext());
    fs::write(&temp, encoded).map_err(|e| {
        let _ = fs::remove_file(&temp);
        e.to_string()
    })?;

    if let Err(_e) = fs::rename(&temp, &thumb_path) {
        let _ = fs::copy(&temp, &thumb_path);
        let _ = fs::remove_file(&temp);
    }

    Ok(thumb_path)
}

/// Generates (and caches) an **encrypted** thumbnail for a vaulted photo.
///
/// The resized JPEG is rendered from in-memory decrypted bytes and stored as
/// `<id>_thumb[_<max>].jpg.thumb_enc` (AES-256-GCM, fresh nonce) so that no
/// plaintext image of a locked photo ever persists on disk. Returns the
/// ciphertext path; callers decrypt it back into memory for serving.
/// When the cached ciphertext already exists, generation is skipped.
pub fn generate_vault_thumbnail(
    decrypted_bytes: &[u8],
    thumb_dir: &Path,
    photo_id: i64,
    max_dim: u32,
    key: &[u8; 32],
    quality: Option<&str>,
) -> Result<PathBuf, String> {
    fs::create_dir_all(thumb_dir).map_err(|e| e.to_string())?;

    let (quality_val, effective_max_dim) = resolve_quality_and_dim(quality, max_dim);
    let format = runtime_thumb_format();

    let filename = vault_thumb_filename(photo_id, effective_max_dim, format);
    let thumb_path = thumb_dir.join(&filename);

    if thumb_path.exists() {
        return Ok(thumb_path);
    }

    let img =
        crate::services::image_decode::decode_bytes(decrypted_bytes).map_err(|e| e.to_string())?;
    let resized = img.thumbnail(effective_max_dim, effective_max_dim);
    let encoded = encode_thumbnail(&resized, quality_val, format)?;

    let ciphertext = crate::services::vault_crypto::VaultManager::encrypt_bytes(&encoded, key)?;

    let temp = temp_path(thumb_dir, photo_id, "venc", "tmp");
    fs::write(&temp, ciphertext).map_err(|e| e.to_string())?;
    if let Err(_e) = fs::rename(&temp, &thumb_path) {
        let _ = fs::copy(&temp, &thumb_path);
        let _ = fs::remove_file(&temp);
    }

    Ok(thumb_path)
}

/// Removes all cached thumbnail variants for `photo_id` in `thumb_dir`.
fn remove_cached_thumbnails(thumb_dir: &Path, photo_id: i64) {
    let prefix = format!("{photo_id}_thumb");
    let Ok(entries) = fs::read_dir(thumb_dir) else {
        return;
    };
    for entry in entries.flatten() {
        if let Some(name) = entry.file_name().to_str() {
            if name.starts_with(&prefix)
                && (name.ends_with(".jpg")
                    || name.ends_with(".webp")
                    || name.ends_with(".thumb_enc"))
            {
                let _ = fs::remove_file(entry.path());
            }
        }
    }
}

/// One-time startup repair for existing photos imported before EXIF orientation
/// auto-rotation was applied:
/// - Invalidates cached thumbnails for any photo with EXIF orientation 2..=8.
/// - Updates stored `width`, `height`, and `aspect_ratio` for photos whose
///   orientation swaps axes (5..=8).
pub async fn repair_exif_orientations_once(db: crate::db::DbPool, thumb_dir: PathBuf) {
    let already_done = sqlx::query_scalar::<_, String>(
        "SELECT value FROM settings WHERE key = 'exif_orientation_migrated'",
    )
    .fetch_optional(&db)
    .await
    .ok()
    .flatten()
    .is_some_and(|v| v == "1");

    if already_done {
        return;
    }

    let rows: Vec<(i64, String, i64, i64)> = match sqlx::query_as(
        "SELECT id, path, width, height FROM photos \
         WHERE (file_type IS NULL OR file_type = 'image') AND COALESCE(is_locked, 0) = 0",
    )
    .fetch_all(&db)
    .await
    {
        Ok(r) => r,
        Err(e) => {
            tracing::warn!("[EXIF Repair] Failed to query photos: {}", e);
            return;
        }
    };

    let thumb_dir_clone = thumb_dir.clone();
    let updates = tokio::task::spawn_blocking(move || {
        let mut dim_updates: Vec<(i64, i64, i64, f64)> = Vec::new();
        let mut invalidated = 0usize;

        for (id, path_str, db_w, db_h) in rows {
            let path = Path::new(&path_str);
            if !path.exists() {
                continue;
            }
            let orientation = crate::services::image_decode::read_exif_orientation_from_path(path);
            if !(2..=8).contains(&orientation) {
                continue;
            }

            remove_cached_thumbnails(&thumb_dir_clone, id);
            invalidated += 1;

            if (5..=8).contains(&orientation) {
                if let Ok(info) = get_image_info(path) {
                    if info.width as i64 != db_w || info.height as i64 != db_h {
                        dim_updates.push((
                            id,
                            info.width as i64,
                            info.height as i64,
                            info.aspect_ratio,
                        ));
                    }
                }
            }
        }

        (invalidated, dim_updates)
    })
    .await;

    let Ok((invalidated, dim_updates)) = updates else {
        return;
    };

    let updated_dims = dim_updates.len();
    for (id, w, h, ar) in dim_updates {
        if let Err(e) =
            sqlx::query("UPDATE photos SET width = ?, height = ?, aspect_ratio = ? WHERE id = ?")
                .bind(w)
                .bind(h)
                .bind(ar)
                .bind(id)
                .execute(&db)
                .await
        {
            tracing::warn!("[EXIF Repair] Failed to update photo {}: {}", id, e);
        }
    }

    let _ = sqlx::query(&crate::db::insert_replace(
        "INSERT OR REPLACE INTO settings (key, value) VALUES ('exif_orientation_migrated', '1')",
    ))
    .execute(&db)
    .await;

    if invalidated > 0 || updated_dims > 0 {
        tracing::info!(
            "[EXIF Repair] Invalidated {} cached thumbnail(s) and updated dimensions for {} rotated photo(s)",
            invalidated,
            updated_dims
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cached_preview_is_downscaled_and_reused() {
        let temp = tempfile::tempdir().unwrap();
        let source = temp.path().join("source.png");
        let thumbs = temp.path().join("thumbs");
        image::DynamicImage::new_rgb8(160, 120)
            .save(&source)
            .unwrap();

        let first = generate_cached_preview(&source, &thumbs, 48).unwrap();
        let second = generate_cached_preview(&source, &thumbs, 48).unwrap();

        assert_eq!(first, second);
        assert!(first.exists());
        let decoded = image::open(&first).unwrap();
        assert!(decoded.width() <= 48);
        assert!(decoded.height() <= 48);
    }
}
