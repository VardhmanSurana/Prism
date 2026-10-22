#![allow(dead_code)]

use image::GenericImageView;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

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

    let (jpeg_quality, effective_max_dim) = resolve_quality_and_dim(quality, max_dim);

    let thumb_filename = if effective_max_dim == 400 {
        format!("{}_thumb.jpg", photo_id)
    } else {
        format!("{}_thumb_{}.jpg", photo_id, effective_max_dim)
    };
    let thumb_path = thumb_dir.join(&thumb_filename);

    if thumb_path.exists() {
        return Ok(thumb_path);
    }

    let img = load_image_sniffed(source_path)?;
    let resized = img.thumbnail(effective_max_dim, effective_max_dim);

    let temp = temp_path(thumb_dir, photo_id, "thumb", "jpg");
    {
        let file = fs::File::create(&temp).map_err(|e| e.to_string())?;
        let mut writer = std::io::BufWriter::with_capacity(32 * 1024, file);
        let encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut writer, jpeg_quality);
        resized
            .write_with_encoder(encoder)
            .map_err(|e| {
                let _ = fs::remove_file(&temp);
                e.to_string()
            })?;
    }

    if let Err(_e) = fs::rename(&temp, &thumb_path) {
        let _ = fs::copy(&temp, &thumb_path);
        let _ = fs::remove_file(&temp);
    }

    Ok(thumb_path)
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

    let (jpeg_quality, effective_max_dim) = resolve_quality_and_dim(quality, max_dim);

    let thumb_filename = if effective_max_dim == 400 {
        format!("{}_thumb.jpg", photo_id)
    } else {
        format!("{}_thumb_{}.jpg", photo_id, effective_max_dim)
    };
    let thumb_path = thumb_dir.join(&thumb_filename);

    if thumb_path.exists() {
        return Ok(thumb_path);
    }

    let img = crate::services::image_decode::decode_bytes(bytes).map_err(|e| e.to_string())?;
    let resized = img.thumbnail(effective_max_dim, effective_max_dim);

    let temp = temp_path(thumb_dir, photo_id, "thumb", "jpg");
    {
        let file = fs::File::create(&temp).map_err(|e| e.to_string())?;
        let mut writer = std::io::BufWriter::with_capacity(32 * 1024, file);
        let encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut writer, jpeg_quality);
        resized
            .write_with_encoder(encoder)
            .map_err(|e| {
                let _ = fs::remove_file(&temp);
                e.to_string()
            })?;
    }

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

    let (jpeg_quality, effective_max_dim) = resolve_quality_and_dim(quality, max_dim);

    let thumb_filename = if effective_max_dim == 400 {
        format!("{}_thumb.jpg.thumb_enc", photo_id)
    } else {
        format!("{}_thumb_{}.jpg.thumb_enc", photo_id, effective_max_dim)
    };
    let thumb_path = thumb_dir.join(&thumb_filename);

    if thumb_path.exists() {
        return Ok(thumb_path);
    }

    let img = crate::services::image_decode::decode_bytes(decrypted_bytes).map_err(|e| e.to_string())?;
    let resized = img.thumbnail(effective_max_dim, effective_max_dim);
    let mut jpeg_buf = std::io::Cursor::new(Vec::new());
    let encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg_buf, jpeg_quality);
    resized
        .write_with_encoder(encoder)
        .map_err(|e| e.to_string())?;

    let ciphertext =
        crate::services::vault_crypto::VaultManager::encrypt_bytes(jpeg_buf.get_ref(), key)?;

    let temp = temp_path(thumb_dir, photo_id, "venc", "tmp");
    fs::write(&temp, ciphertext).map_err(|e| e.to_string())?;
    if let Err(_e) = fs::rename(&temp, &thumb_path) {
        let _ = fs::copy(&temp, &thumb_path);
        let _ = fs::remove_file(&temp);
    }

    Ok(thumb_path)
}
