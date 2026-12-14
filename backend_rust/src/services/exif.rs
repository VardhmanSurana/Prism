#![allow(dead_code)]

use exif::{In, Reader, Tag, Value};
use std::fs::File;
use std::io::BufReader;
use std::path::Path;

#[derive(Debug, Default, Clone, serde::Serialize, serde::Deserialize)]
pub struct ExifMetadata {
    pub make: Option<String>,
    pub model: Option<String>,
    pub focal_length: Option<f64>,
    pub iso: Option<i32>,
    pub latitude: Option<f64>,
    pub longitude: Option<f64>,
    pub date_taken: Option<String>,
}

/// extract_exif - Performs extract exif.
pub fn extract_exif(path: &Path) -> ExifMetadata {
    let file = match File::open(path) {
        Ok(f) => f,
        Err(_) => return ExifMetadata::default(),
    };

    let mut buf = BufReader::new(file);
    let exif_reader = Reader::new();
    let exif = match exif_reader.read_from_container(&mut buf) {
        Ok(exif) => exif,
        Err(_) => return ExifMetadata::default(),
    };

    let mut metadata = ExifMetadata::default();

    if let Some(field) = exif.get_field(Tag::Make, In::PRIMARY) {
        metadata.make = Some(
            field
                .display_value()
                .to_string()
                .trim_matches('"')
                .to_string(),
        );
    }

    if let Some(field) = exif.get_field(Tag::Model, In::PRIMARY) {
        metadata.model = Some(
            field
                .display_value()
                .to_string()
                .trim_matches('"')
                .to_string(),
        );
    }

    if let Some(field) = exif.get_field(Tag::FocalLength, In::PRIMARY) {
        if let Value::Rational(ref vec) = field.value {
            if let Some(r) = vec.first() {
                if r.denom != 0 {
                    metadata.focal_length = Some(r.num as f64 / r.denom as f64);
                }
            }
        }
    }

    if let Some(field) = exif.get_field(Tag::PhotographicSensitivity, In::PRIMARY) {
        if let Value::Short(ref vec) = field.value {
            if let Some(&iso) = vec.first() {
                metadata.iso = Some(iso as i32);
            }
        }
    }

    if let Some(field) = exif.get_field(Tag::DateTimeOriginal, In::PRIMARY) {
        // EXIF stores "YYYY:MM:DD HH:MM:SS"; normalize to RFC 3339 so callers
        // can bind the value straight into a DATETIME column.
        let raw = field
            .display_value()
            .to_string()
            .trim_matches('"')
            .to_string();
        if let Ok(dt) = chrono::NaiveDateTime::parse_from_str(raw.trim(), "%Y:%m:%d %H:%M:%S") {
            metadata.date_taken = Some(dt.and_utc().to_rfc3339());
        } else {
            metadata.date_taken = Some(raw);
        }
    }

    // GPS coordinates (the reader exposes GPS-IFD tags in the primary
    // namespace). DMS rationals (deg/min/sec) plus a hemisphere ref decode
    // to signed decimal degrees.
    metadata.latitude = signed_degrees(
        exif.get_field(Tag::GPSLatitude, In::PRIMARY),
        exif.get_field(Tag::GPSLatitudeRef, In::PRIMARY),
        'S',
    );
    metadata.longitude = signed_degrees(
        exif.get_field(Tag::GPSLongitude, In::PRIMARY),
        exif.get_field(Tag::GPSLongitudeRef, In::PRIMARY),
        'W',
    );

    metadata
}

/// Decodes a GPS DMS coordinate to signed decimal degrees, negating when the
/// hemisphere ref matches `negative_ref` ('S' for latitude, 'W' for longitude).
fn signed_degrees(
    coord: Option<&exif::Field>,
    reference: Option<&exif::Field>,
    negative_ref: char,
) -> Option<f64> {
    let coord = coord?;
    let Value::Rational(ref vec) = coord.value else {
        return None;
    };
    if vec.len() != 3 {
        return None;
    }
    let dms: Vec<f64> = vec
        .iter()
        .map(|r| {
            if r.denom != 0 {
                r.num as f64 / r.denom as f64
            } else {
                0.0
            }
        })
        .collect();
    let degrees = dms[0] + dms[1] / 60.0 + dms[2] / 3600.0;
    let negative = reference
        .map(|r| r.display_value().to_string().contains(negative_ref))
        .unwrap_or(false);
    Some(if negative { -degrees } else { degrees })
}
