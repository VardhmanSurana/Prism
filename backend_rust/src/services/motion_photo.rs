use sqlx::SqlitePool;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;

const KNOWN_FTYP_BRANDS: &[&[u8; 4]] = &[
    b"mp42", b"mp41", b"isom", b"iso2", b"avc1", b"M4V ", b"qt  ",
];

/// Detect an embedded MP4/MOV stream inside a Motion Photo (Samsung, Google Pixel, etc.).
/// Returns the byte offset where the MP4 container begins, if found.
pub fn detect_embedded_motion_video(path: &Path) -> Option<u64> {
    let mut file = File::open(path).ok()?;
    let file_len = file.metadata().ok()?.len();
    if file_len < 64 {
        return None;
    }

    // 1. Check header (first 64 KB) for Google/Samsung XMP MicroVideoOffset or Item:Length
    let header_len = file_len.min(65536) as usize;
    let mut header = vec![0u8; header_len];
    file.read_exact(&mut header).ok()?;

    if let Some(offset) = parse_xmp_motion_offset(&header, file_len) {
        if verify_ftyp_at(&mut file, offset) {
            return Some(offset);
        }
    }

    // 2. Fallback: scan tail (up to 32 MB) for an MP4 `ftyp` box
    let scan_window = file_len.min(32 * 1024 * 1024);
    let scan_start = file_len - scan_window;
    file.seek(SeekFrom::Start(scan_start)).ok()?;
    let mut buf = vec![0u8; scan_window as usize];
    file.read_exact(&mut buf).ok()?;

    // Search for `ftyp` preceded by a 4-byte big-endian box size (typically 16..=128)
    for i in 4..buf.len().saturating_sub(8) {
        if &buf[i..i + 4] == b"ftyp" {
            let box_size = u32::from_be_bytes([buf[i - 4], buf[i - 3], buf[i - 2], buf[i - 1]]);
            let brand: &[u8; 4] = buf[i + 4..i + 8].try_into().ok()?;
            if (16..=128).contains(&box_size) && KNOWN_FTYP_BRANDS.contains(&brand) {
                let offset = scan_start + (i as u64) - 4;
                // Ensure it's not at the very start of the file (which would just be a regular MP4/HEIC)
                if offset > 1024 {
                    return Some(offset);
                }
            }
        }
    }

    None
}

fn parse_xmp_motion_offset(header: &[u8], file_len: u64) -> Option<u64> {
    let text = String::from_utf8_lossy(header);
    for key in ["MicroVideoOffset=\"", "Item:Length=\""] {
        if let Some(idx) = text.find(key) {
            let rest = &text[idx + key.len()..];
            if let Some(end) = rest.find('"') {
                if let Ok(len) = rest[..end].trim().parse::<u64>() {
                    if len > 0 && len < file_len {
                        return Some(file_len - len);
                    }
                }
            }
        }
    }
    None
}

fn verify_ftyp_at(file: &mut File, offset: u64) -> bool {
    if file.seek(SeekFrom::Start(offset + 4)).is_err() {
        return false;
    }
    let mut sig = [0u8; 4];
    file.read_exact(&mut sig).is_ok() && &sig == b"ftyp"
}

/// Extract the embedded MP4 from `source_path` starting at `offset` into `dest_path`.
pub fn extract_motion_video(
    source_path: &Path,
    offset: u64,
    dest_path: &Path,
) -> std::io::Result<()> {
    if let Some(parent) = dest_path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut src = File::open(source_path)?;
    src.seek(SeekFrom::Start(offset))?;
    let mut dst = File::create(dest_path)?;
    std::io::copy(&mut src, &mut dst)?;
    dst.flush()?;
    Ok(())
}

/// Detect Motion Photo (embedded MP4) or pair Apple Live Photo (`.heic`/`.jpg` + `.mov`)
/// and update the `photos` table accordingly.
pub async fn process_motion_and_live_photo(
    db: &SqlitePool,
    thumbnails_dir: &Path,
    photo_id: i64,
    photo_uuid: &str,
    filename: &str,
    file_path: &Path,
    is_video: bool,
) {
    let stem = Path::new(filename)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_lowercase();

    if !is_video {
        // 1. Check for embedded Motion Photo (Samsung / Google)
        let path_clone = file_path.to_path_buf();
        let dest_path = thumbnails_dir
            .join("motion")
            .join(format!("{}.mp4", photo_uuid));
        let dest_clone = dest_path.clone();

        let extracted = tokio::task::spawn_blocking(move || {
            if let Some(offset) = detect_embedded_motion_video(&path_clone) {
                extract_motion_video(&path_clone, offset, &dest_clone).is_ok()
            } else {
                false
            }
        })
        .await
        .unwrap_or(false);

        if extracted {
            let dest_str = dest_path.to_string_lossy().to_string();
            let _ = sqlx::query(
                "UPDATE photos SET is_motion_photo = 1, motion_video_path = ? WHERE id = ?",
            )
            .bind(&dest_str)
            .bind(photo_id)
            .execute(db)
            .await;
            return;
        }

        // 2. Check for an already-uploaded Apple Live Photo `.mov` with matching stem
        if !stem.is_empty() {
            let mov_pattern = format!("{}.mov", stem);
            if let Ok(Some((vid_id, vid_path))) = sqlx::query_as::<_, (i64, String)>(
                "SELECT id, path FROM photos WHERE LOWER(filename) = ? AND file_type = 'video' AND COALESCE(is_live_video, 0) = 0 AND is_trash = 0 LIMIT 1",
            )
            .bind(&mov_pattern)
            .fetch_optional(db)
            .await
            {
                let _ = sqlx::query(
                    "UPDATE photos SET is_motion_photo = 1, motion_video_path = ? WHERE id = ?",
                )
                .bind(&vid_path)
                .bind(photo_id)
                .execute(db)
                .await;
                let _ = sqlx::query("UPDATE photos SET is_live_video = 1 WHERE id = ?")
                    .bind(vid_id)
                    .execute(db)
                    .await;
            }
        }
    } else if filename.to_lowercase().ends_with(".mov") && !stem.is_empty() {
        // 3. A `.mov` was uploaded after its still photo — link it to the matching still image
        let like_pattern = format!("{}.%", stem);
        if let Ok(Some((still_id,))) = sqlx::query_as::<_, (i64,)>(
            &format!(
        "SELECT id FROM photos WHERE LOWER(filename) {} ? AND file_type = 'image' AND COALESCE(is_motion_photo, 0) = 0 AND is_trash = 0 LIMIT 1",
        crate::db::like()
    ),
        )
        .bind(&like_pattern)
        .fetch_optional(db)
        .await
        {
            let vid_path = file_path.to_string_lossy().to_string();
            let _ = sqlx::query(
                "UPDATE photos SET is_motion_photo = 1, motion_video_path = ? WHERE id = ?",
            )
            .bind(&vid_path)
            .bind(still_id)
            .execute(db)
            .await;
            let _ = sqlx::query("UPDATE photos SET is_live_video = 1 WHERE id = ?")
                .bind(photo_id)
                .execute(db)
                .await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn test_detect_embedded_motion_video_ftyp_fallback() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("motion.jpg");
        let mut f = File::create(&path).unwrap();
        // Fake JPEG header + padding (> 1024 bytes)
        f.write_all(&[0xFF, 0xD8, 0xFF, 0xE0]).unwrap();
        f.write_all(&vec![0u8; 2048]).unwrap();
        // Fake JPEG EOI
        f.write_all(&[0xFF, 0xD9]).unwrap();
        let expected_offset = f.stream_position().unwrap();
        // Fake MP4 ftyp box: size=24, type="ftyp", brand="mp42"
        f.write_all(&24u32.to_be_bytes()).unwrap();
        f.write_all(b"ftypmp42").unwrap();
        f.write_all(&[0u8; 12]).unwrap();
        f.flush().unwrap();

        let detected = detect_embedded_motion_video(&path);
        assert_eq!(detected, Some(expected_offset));

        let out = dir.path().join("out.mp4");
        extract_motion_video(&path, expected_offset, &out).unwrap();
        let out_bytes = std::fs::read(&out).unwrap();
        assert_eq!(&out_bytes[4..12], b"ftypmp42");
    }
}
