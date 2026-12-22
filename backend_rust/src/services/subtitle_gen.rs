use serde_json::{json, Value};
use std::process::Command;
use uuid::Uuid;

static WHISPER_MODEL_OVERRIDE: std::sync::OnceLock<String> = std::sync::OnceLock::new();

/// configure_whisper_model - Applies the DB-backed whisper model path at startup.
pub fn configure_whisper_model(model: Option<String>) {
    if let Some(model) = model {
        let trimmed = model.trim();
        if !trimmed.is_empty() {
            let _ = WHISPER_MODEL_OVERRIDE.set(trimmed.to_string());
        }
    }
}

/// Resolve the whisper.cpp model path: DB setting, then WHISPER_MODEL, then default.
fn whisper_model() -> String {
    if let Some(model) = WHISPER_MODEL_OVERRIDE.get() {
        return model.clone();
    }
    std::env::var("WHISPER_MODEL").unwrap_or_else(|_| "models/ggml-small.en.bin".to_string())
}

/// Parse Whisper timestamp strings (`"HH:MM:SS,mmm"`, `"HH:MM:SS.mmm"`,
/// `"MM:SS.mmm"`, or numeric seconds) into `f64` seconds.
pub fn parse_whisper_timestamp(raw: &Value) -> Option<f64> {
    if let Some(n) = raw.as_f64() {
        return n.is_finite().then_some(n.max(0.0));
    }
    let s = raw.as_str()?.trim();
    if s.is_empty() {
        return None;
    }
    let normalized = s.replace(',', ".");
    let parts: Vec<&str> = normalized.split(':').collect();
    let seconds = match parts.len() {
        1 => parts[0].parse::<f64>().ok()?,
        2 => {
            let mm = parts[0].parse::<f64>().ok()?;
            let ss = parts[1].parse::<f64>().ok()?;
            mm * 60.0 + ss
        }
        3 => {
            let hh = parts[0].parse::<f64>().ok()?;
            let mm = parts[1].parse::<f64>().ok()?;
            let ss = parts[2].parse::<f64>().ok()?;
            hh * 3600.0 + mm * 60.0 + ss
        }
        _ => return None,
    };
    seconds.is_finite().then_some(seconds.max(0.0))
}

/// Extract subtitle segments from parsed `whisper-cli` JSON output.
pub fn parse_whisper_segments(parsed: &Value) -> Vec<Value> {
    let mut result = Vec::new();
    let Some(segments) = parsed.get("transcription").and_then(Value::as_array) else {
        return result;
    };
    for seg in segments {
        let start = seg
            .get("timestamps")
            .and_then(|t| t.get("from"))
            .and_then(parse_whisper_timestamp)
            .or_else(|| {
                seg.get("offsets")
                    .and_then(|o| o.get("from"))
                    .and_then(Value::as_f64)
                    .map(|ms| (ms / 1000.0).max(0.0))
            })
            .unwrap_or(0.0);
        let end = seg
            .get("timestamps")
            .and_then(|t| t.get("to"))
            .and_then(parse_whisper_timestamp)
            .or_else(|| {
                seg.get("offsets")
                    .and_then(|o| o.get("to"))
                    .and_then(Value::as_f64)
                    .map(|ms| (ms / 1000.0).max(0.0))
            })
            .unwrap_or(start + 2.0);
        let text = seg
            .get("text")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string();
        if !text.is_empty() {
            result.push(json!({
                "start": start,
                "end": end.max(start + 0.1),
                "text": text
            }));
        }
    }
    result
}

/// generate_subtitles - Generates subtitles via FFmpeg audio extraction + whisper-cli.
pub async fn generate_subtitles(video_path: &str) -> Result<Vec<Value>, String> {
    let video_path = video_path.to_string();
    tokio::task::spawn_blocking(move || generate_subtitles_blocking(&video_path))
        .await
        .map_err(|e| format!("Subtitle task failed: {e}"))?
}

fn generate_subtitles_blocking(video_path: &str) -> Result<Vec<Value>, String> {
    let job_id = Uuid::new_v4();
    let temp_dir = std::env::temp_dir();
    let temp_audio = temp_dir.join(format!("prism_subtitle_audio_{job_id}.wav"));
    let temp_prefix = temp_dir.join(format!("prism_subtitle_out_{job_id}"));
    let temp_json_prefix = temp_dir.join(format!("prism_subtitle_out_{job_id}.json"));
    let temp_json_audio = temp_dir.join(format!("prism_subtitle_audio_{job_id}.wav.json"));

    let ffmpeg_status = Command::new("ffmpeg")
        .args([
            "-nostdin",
            "-y",
            "-i",
            video_path,
            "-vn",
            "-acodec",
            "pcm_s16le",
            "-ar",
            "16000",
            "-ac",
            "1",
        ])
        .arg(&temp_audio)
        .output()
        .map_err(|e| format!("Failed to run ffmpeg: {e}"))?;

    if !ffmpeg_status.status.success() {
        let _ = std::fs::remove_file(&temp_audio);
        return Err(format!(
            "ffmpeg failed: {}",
            String::from_utf8_lossy(&ffmpeg_status.stderr)
        ));
    }

    let whisper_model = whisper_model();

    let whisper_status = Command::new("whisper-cli")
        .args(["-m", &whisper_model, "-oj", "-of"])
        .arg(&temp_prefix)
        .arg("-f")
        .arg(&temp_audio)
        .output();

    let mut result = Vec::new();
    match whisper_status {
        Ok(out) if out.status.success() => {
            let json_contents = std::fs::read_to_string(&temp_json_prefix)
                .or_else(|_| std::fs::read_to_string(&temp_json_audio));
            if let Ok(contents) = json_contents {
                if let Ok(parsed) = serde_json::from_str::<Value>(&contents) {
                    result = parse_whisper_segments(&parsed);
                }
            }
        }
        _ => {
            result.push(json!({
                "start": 0.0,
                "end": 5.0,
                "text": "Subtitles generation requested, but whisper-cli failed or is not installed."
            }));
        }
    }

    let _ = std::fs::remove_file(&temp_audio);
    let _ = std::fs::remove_file(&temp_json_prefix);
    let _ = std::fs::remove_file(&temp_json_audio);

    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_whisper_comma_and_dot_timestamps() {
        assert!((parse_whisper_timestamp(&json!("00:00:01,500")).unwrap() - 1.5).abs() < 1e-6);
        assert!((parse_whisper_timestamp(&json!("01:02:03.250")).unwrap() - 3723.25).abs() < 1e-6);
        assert!((parse_whisper_timestamp(&json!("02:30.5")).unwrap() - 150.5).abs() < 1e-6);
        assert!((parse_whisper_timestamp(&json!(12.75)).unwrap() - 12.75).abs() < 1e-6);
        assert!(parse_whisper_timestamp(&json!("")).is_none());
    }

    #[test]
    fn parses_whisper_transcription_json_to_numeric_segments() {
        let raw = json!({
            "transcription": [
                {
                    "timestamps": { "from": "00:00:00,250", "to": "00:00:03,750" },
                    "text": " Hello world "
                },
                {
                    "timestamps": { "from": "00:00:04.000", "to": "00:00:06.500" },
                    "text": "Second line"
                }
            ]
        });

        let segs = parse_whisper_segments(&raw);
        assert_eq!(segs.len(), 2);
        assert!((segs[0]["start"].as_f64().unwrap() - 0.25).abs() < 1e-6);
        assert!((segs[0]["end"].as_f64().unwrap() - 3.75).abs() < 1e-6);
        assert_eq!(segs[0]["text"], "Hello world");
        assert!((segs[1]["start"].as_f64().unwrap() - 4.0).abs() < 1e-6);
        assert!((segs[1]["end"].as_f64().unwrap() - 6.5).abs() < 1e-6);
    }
}
