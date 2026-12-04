//! HEIC/HEIF-aware image decoding.
//!
//! The `image` crate has no HEVC decoder, so Apple HEIC photos fail with
//! "The image format could not be determined". Every consumer that loads a
//! photo from disk funnels through here instead: a decode is attempted
//! in-process first, and when the payload is HEIF the file is transcoded once
//! with whichever system converter is installed (`heif-convert`, ImageMagick,
//! ffmpeg, or macOS `sips`).
//!
//! Transcodes are cached as JPEG under `<THUMBNAILS_DIR>/.heic-cache`, keyed by
//! source path + size + mtime, so the five analyzers that touch the same photo
//! pay the (expensive) HEVC decode only once.

use std::io::{BufReader, Cursor, Read, Seek, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::OnceLock;

use exif::{In, Reader, Tag};
use image::DynamicImage;

/// Reads the primary EXIF Orientation tag (1..=8) from any seekable reader.
/// Returns `1` (normal) if missing or unreadable.
fn read_exif_orientation_from_reader<R: Read + Seek>(reader: &mut R) -> u16 {
    let mut buf = BufReader::new(reader);
    let Ok(exif_data) = Reader::new().read_from_container(&mut buf) else {
        return 1;
    };
    exif_data
        .get_field(Tag::Orientation, In::PRIMARY)
        .and_then(|f| f.value.get_uint(0))
        .map(|v| v as u16)
        .unwrap_or(1)
}

/// Reads the primary EXIF Orientation tag (1..=8) from in-memory image bytes.
pub fn read_exif_orientation(bytes: &[u8]) -> u16 {
    read_exif_orientation_from_reader(&mut Cursor::new(bytes))
}

/// Reads the primary EXIF Orientation tag (1..=8) from a file on disk without
/// loading the entire image into memory.
pub fn read_exif_orientation_from_path(path: &Path) -> u16 {
    let Ok(mut file) = std::fs::File::open(path) else {
        return 1;
    };
    read_exif_orientation_from_reader(&mut file)
}

/// Applies the given EXIF Orientation tag (1..=8) to `img` so pixel data is upright.
pub fn apply_exif_orientation(img: DynamicImage, orientation: u16) -> DynamicImage {
    match orientation {
        2 => img.fliph(),
        3 => img.rotate180(),
        4 => img.flipv(),
        5 => img.rotate90().fliph(),
        6 => img.rotate90(),
        7 => img.rotate270().fliph(),
        8 => img.rotate270(),
        _ => img,
    }
}

/// decode_file - Decodes an image file, transcoding HEIC/HEIF when needed and
/// applying EXIF orientation so the returned pixels are upright.
pub fn decode_file(path: &Path) -> Result<DynamicImage, String> {
    let bytes =
        std::fs::read(path).map_err(|e| format!("Failed to read {}: {}", path.display(), e))?;

    match image::load_from_memory(&bytes) {
        Ok(img) => Ok(apply_exif_orientation(img, read_exif_orientation(&bytes))),
        Err(err) => {
            if !is_heif(&bytes) {
                return Err(format!(
                    "Failed to decode image {}: {}",
                    path.display(),
                    err
                ));
            }
            let jpeg = transcode(Some(path), &bytes)?;
            let img = image::load_from_memory(&jpeg).map_err(|e| {
                format!("Failed to decode transcoded HEIC {}: {}", path.display(), e)
            })?;
            Ok(apply_exif_orientation(img, read_exif_orientation(&jpeg)))
        }
    }
}

/// decode_bytes - Decodes in-memory image bytes, transcoding HEIC/HEIF when needed
/// and applying EXIF orientation so the returned pixels are upright.
///
/// Used for vault photos, where plaintext never exists on disk and no stable
/// cache key is available.
pub fn decode_bytes(bytes: &[u8]) -> Result<DynamicImage, String> {
    match image::load_from_memory(bytes) {
        Ok(img) => Ok(apply_exif_orientation(img, read_exif_orientation(bytes))),
        Err(err) => {
            if !is_heif(bytes) {
                return Err(format!("Failed to decode image: {}", err));
            }
            let jpeg = transcode(None, bytes)?;
            let img = image::load_from_memory(&jpeg)
                .map_err(|e| format!("Failed to decode transcoded HEIC: {}", e))?;
            Ok(apply_exif_orientation(img, read_exif_orientation(&jpeg)))
        }
    }
}

/// is_heif - True when the payload is an ISO-BMFF HEIF file (HEIC or AVIF).
fn is_heif(bytes: &[u8]) -> bool {
    if bytes.len() < 12 || &bytes[4..8] != b"ftyp" {
        return false;
    }
    let brand = &bytes[8..12];
    [
        "heic", "heix", "heim", "heis", "hevc", "hevx", "hevm", "hevs", "mif1", "msf1", "avif",
        "avis",
    ]
    .iter()
    .any(|b| brand == b.as_bytes())
}

// ─── System converters ──────────────────────────────────────────────────────

/// Supported external HEIC decoders, in detection order.
#[derive(Clone, Copy)]
enum HeifConverter {
    HeifConvert,
    Magick,
    Convert,
    Ffmpeg,
    Sips,
}

impl HeifConverter {
    /// binary - Executable name probed on `PATH`.
    fn binary(self) -> &'static str {
        match self {
            HeifConverter::HeifConvert => "heif-convert",
            HeifConverter::Magick => "magick",
            HeifConverter::Convert => "convert",
            HeifConverter::Ffmpeg => "ffmpeg",
            HeifConverter::Sips => "sips",
        }
    }
}

/// converter - The first available HEIC converter, detected once per process.
fn converter() -> Option<HeifConverter> {
    static CONVERTER: OnceLock<Option<HeifConverter>> = OnceLock::new();
    *CONVERTER.get_or_init(|| {
        [
            HeifConverter::HeifConvert,
            HeifConverter::Magick,
            HeifConverter::Convert,
            HeifConverter::Ffmpeg,
            HeifConverter::Sips,
        ]
        .into_iter()
        .find(|c| find_in_path(c.binary()).is_some())
    })
}

/// find_in_path - Resolves `binary` against `PATH`.
fn find_in_path(binary: &str) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    std::env::split_paths(&path_var)
        .map(|dir| dir.join(format!("{}{}", binary, std::env::consts::EXE_SUFFIX)))
        .find(|candidate| candidate.is_file())
}

/// run_converter - Transcodes `input` to a JPEG at `output`.
fn run_converter(converter: HeifConverter, input: &Path, output: &Path) -> Result<(), String> {
    let mut command = Command::new(converter.binary());
    match converter {
        HeifConverter::Ffmpeg => {
            command
                .arg("-y")
                .arg("-loglevel")
                .arg("error")
                .arg("-i")
                .arg(input)
                .arg("-frames:v")
                .arg("1")
                .arg(output);
        }
        HeifConverter::Sips => {
            command
                .arg("-s")
                .arg("format")
                .arg("jpeg")
                .arg(input)
                .arg("--out")
                .arg(output);
        }
        _ => {
            command.arg(input).arg(output);
        }
    }

    let result = command
        .output()
        .map_err(|e| format!("Failed to run {}: {}", converter.binary(), e))?;
    if !result.status.success() {
        let stderr = String::from_utf8_lossy(&result.stderr);
        let tail = stderr
            .lines()
            .filter(|line| !line.trim().is_empty())
            .rev()
            .take(2)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect::<Vec<_>>()
            .join(" | ");
        return Err(format!(
            "{} failed ({}){}",
            converter.binary(),
            result.status,
            if tail.is_empty() {
                String::new()
            } else {
                format!(": {}", tail)
            }
        ));
    }
    Ok(())
}

// ─── Transcode + cache ──────────────────────────────────────────────────────

/// temp_counter - Disambiguates concurrent temp files within this process.
static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// cache_dir - Directory holding transcoded HEIC JPEGs.
fn cache_dir() -> PathBuf {
    let base = std::env::var("THUMBNAILS_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("thumbnails"));
    base.join(".heic-cache")
}

/// cache_key - Stable identity for a source file's current contents.
fn cache_key(source: &Path) -> String {
    use std::hash::{Hash, Hasher};

    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    source.to_string_lossy().hash(&mut hasher);
    if let Ok(meta) = std::fs::metadata(source) {
        meta.len().hash(&mut hasher);
        if let Ok(modified) = meta.modified() {
            if let Ok(since_epoch) = modified.duration_since(std::time::UNIX_EPOCH) {
                since_epoch.as_secs().hash(&mut hasher);
            }
        }
    }
    format!("{:016x}", hasher.finish())
}

/// temp_path - A unique scratch path inside `dir`.
fn temp_path(dir: &Path, tag: &str, ext: &str) -> PathBuf {
    let n = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    dir.join(format!(".{}-{}-{}.{}", tag, std::process::id(), n, ext))
}

/// transcode - Converts HEIF `bytes` to JPEG, reusing the cache when possible.
fn transcode(source: Option<&Path>, bytes: &[u8]) -> Result<Vec<u8>, String> {
    let converter = converter().ok_or_else(|| {
        "HEIC/HEIF decoding requires heif-convert (libheif), ImageMagick, or ffmpeg on PATH"
            .to_string()
    })?;

    // Transcodes are cached next to the thumbnails; read-only installs and
    // in-memory (vault) decodes fall back to the system temp directory.
    let cache_root = source.and_then(|_| {
        let dir = cache_dir();
        std::fs::create_dir_all(&dir).ok().map(|_| dir)
    });
    let work_dir = cache_root.clone().unwrap_or_else(std::env::temp_dir);
    std::fs::create_dir_all(&work_dir)
        .map_err(|e| format!("Failed to create {}: {}", work_dir.display(), e))?;

    let cached = match (cache_root, source) {
        (Some(dir), Some(source)) => Some(dir.join(format!("{}.jpg", cache_key(source)))),
        _ => None,
    };
    if let Some(cached) = cached.as_ref() {
        if let Ok(existing) = std::fs::read(cached) {
            return Ok(existing);
        }
    }

    let input = temp_path(&work_dir, "heic-in", "heic");
    std::fs::write(&input, bytes)
        .map_err(|e| format!("Failed to write {}: {}", input.display(), e))?;
    let output = temp_path(&work_dir, "heic-out", "jpg");

    let converted = run_converter(converter, &input, &output);
    let _ = std::fs::remove_file(&input);
    converted?;

    let jpeg = std::fs::read(&output)
        .map_err(|e| format!("{} produced no output: {}", converter.binary(), e))?;

    match cached {
        // Publish via rename so concurrent readers never see a partial file.
        Some(cached) => {
            if std::fs::rename(&output, &cached).is_err() {
                let _ = std::fs::remove_file(&output);
                if let Ok(mut file) = std::fs::File::create(&cached) {
                    let _ = file.write_all(&jpeg);
                }
            }
        }
        None => {
            let _ = std::fs::remove_file(&output);
        }
    }

    Ok(jpeg)
}

#[cfg(test)]
mod tests {
    use super::{apply_exif_orientation, is_heif, read_exif_orientation};
    use image::{DynamicImage, GenericImageView, Rgba, RgbaImage};

    /// HEIC files carry an `ftyp` box whose major brand names the codec.
    #[test]
    fn detects_heif_ftyp_brands() {
        let mut heic = b"\0\0\0\x18ftypheic".to_vec();
        heic.extend_from_slice(&[0u8; 8]);
        assert!(is_heif(&heic));

        let mut avif = b"\0\0\0\x18ftypavif".to_vec();
        avif.extend_from_slice(&[0u8; 8]);
        assert!(is_heif(&avif));

        assert!(!is_heif(b"\xff\xd8\xff\xe0\x00\x10JFIF"));
        assert!(!is_heif(b"\x89PNG\r\n\x1a\n"));
    }

    /// Verifies EXIF orientation 1..=8 transforms on an asymmetric 2x3 image.
    #[test]
    fn applies_all_exif_orientations() {
        // 2 wide x 3 tall, with a distinct pixel at (0, 0) = Red, (1, 0) = Green, (0, 2) = Blue.
        let mut raw = RgbaImage::new(2, 3);
        let red = Rgba([255, 0, 0, 255]);
        let green = Rgba([0, 255, 0, 255]);
        let blue = Rgba([0, 0, 255, 255]);
        raw.put_pixel(0, 0, red);
        raw.put_pixel(1, 0, green);
        raw.put_pixel(0, 2, blue);
        let img = DynamicImage::ImageRgba8(raw);

        // 1: Normal -> 2x3, (0,0) = Red
        let o1 = apply_exif_orientation(img.clone(), 1);
        assert_eq!(o1.dimensions(), (2, 3));
        assert_eq!(o1.get_pixel(0, 0), red);

        // 2: FlipH -> 2x3, (1,0) = Red, (0,0) = Green
        let o2 = apply_exif_orientation(img.clone(), 2);
        assert_eq!(o2.dimensions(), (2, 3));
        assert_eq!(o2.get_pixel(1, 0), red);
        assert_eq!(o2.get_pixel(0, 0), green);

        // 3: Rotate 180 -> 2x3, (1,2) = Red
        let o3 = apply_exif_orientation(img.clone(), 3);
        assert_eq!(o3.dimensions(), (2, 3));
        assert_eq!(o3.get_pixel(1, 2), red);

        // 4: FlipV -> 2x3, (0,2) = Red, (0,0) = Blue
        let o4 = apply_exif_orientation(img.clone(), 4);
        assert_eq!(o4.dimensions(), (2, 3));
        assert_eq!(o4.get_pixel(0, 2), red);
        assert_eq!(o4.get_pixel(0, 0), blue);

        // 5: Transpose -> 3x2, (0,0) = Red, (2,0) = Blue, (0,1) = Green
        let o5 = apply_exif_orientation(img.clone(), 5);
        assert_eq!(o5.dimensions(), (3, 2));
        assert_eq!(o5.get_pixel(0, 0), red);
        assert_eq!(o5.get_pixel(2, 0), blue);
        assert_eq!(o5.get_pixel(0, 1), green);

        // 6: Rotate 90 CW -> 3x2, (2,0) = Red, (0,0) = Blue
        let o6 = apply_exif_orientation(img.clone(), 6);
        assert_eq!(o6.dimensions(), (3, 2));
        assert_eq!(o6.get_pixel(2, 0), red);
        assert_eq!(o6.get_pixel(0, 0), blue);

        // 7: Transverse -> 3x2, (2,1) = Red
        let o7 = apply_exif_orientation(img.clone(), 7);
        assert_eq!(o7.dimensions(), (3, 2));
        assert_eq!(o7.get_pixel(2, 1), red);

        // 8: Rotate 270 CW (90 CCW) -> 3x2, (0,1) = Red
        let o8 = apply_exif_orientation(img, 8);
        assert_eq!(o8.dimensions(), (3, 2));
        assert_eq!(o8.get_pixel(0, 1), red);
    }

    /// Missing or non-EXIF payloads default to orientation 1 (no-op).
    #[test]
    fn missing_exif_defaults_to_normal_orientation() {
        assert_eq!(read_exif_orientation(b"not an image"), 1);
    }
}
