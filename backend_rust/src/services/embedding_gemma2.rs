use image::imageops::FilterType;
use ort::session::Session;
use ort::value::Value;
use std::f32::consts::PI;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex, OnceLock};
use tokenizers::Tokenizer;
use tracing::info;

pub const EMBEDDING_DIM: usize = 768;

// Special token IDs from `onnx-community/embeddinggemma-2-ONNX/config.json`
const BOS_TOKEN_ID: i64 = 2;
const EOS_TOKEN_ID: i64 = 1;
const BOI_TOKEN_ID: i64 = 255_999; // <|image>
const BOA_TOKEN_ID: i64 = 256_000; // <|audio>
const IMAGE_TOKEN_ID: i64 = 258_880; // <|image|>
const AUDIO_TOKEN_ID: i64 = 258_881; // <|audio|>
const EOI_TOKEN_ID: i64 = 258_882; // <image|>
const EOA_TOKEN_ID: i64 = 258_883; // <audio|>
const VIDEO_TOKEN_ID: i64 = 258_884; // <|video|>

// Vision processor defaults from `processor_config.json`
const PATCH_SIZE: usize = 16;
const POOLING_KERNEL_SIZE: usize = 3;
const IMAGE_MAX_SOFT_TOKENS: usize = 280;
const VIDEO_MAX_SOFT_TOKENS: usize = 140;
const MAX_VIDEO_FRAMES: usize = 16;

// Audio feature extractor defaults from `preprocessor_config.json`
const AUDIO_SAMPLE_RATE: usize = 16_000;
const AUDIO_MAX_SAMPLES: usize = 480_000; // 30s @ 16kHz
const AUDIO_FRAME_LENGTH: usize = 320;
const AUDIO_HOP_LENGTH: usize = 160;
const AUDIO_FFT_LENGTH: usize = 512;
const AUDIO_NUM_MELS: usize = 128;
const AUDIO_MEL_FLOOR: f32 = 0.001;

pub struct EmbeddingGemma2Engine {
    text_session: Mutex<Session>,
    vision_session: Option<Mutex<Session>>,
    audio_session: Option<Mutex<Session>>,
    tokenizer: Tokenizer,
    mel_filters: Vec<f32>, // [257 * 128], row-major (freq_bin, mel_bin)
    hann_window: Vec<f32>, // [320]
}

static ENGINE: OnceLock<Mutex<Option<Arc<EmbeddingGemma2Engine>>>> = OnceLock::new();

fn engine_cell() -> &'static Mutex<Option<Arc<EmbeddingGemma2Engine>>> {
    ENGINE.get_or_init(|| Mutex::new(None))
}

pub fn is_loaded() -> bool {
    ENGINE
        .get()
        .and_then(|m| m.lock().ok())
        .map(|opt| opt.is_some())
        .unwrap_or(false)
}

pub fn unload() -> bool {
    ENGINE
        .get()
        .and_then(|m| m.lock().ok())
        .map(|mut opt| opt.take().is_some())
        .unwrap_or(false)
}

fn find_model_dir() -> Option<PathBuf> {
    let candidates = [
        PathBuf::from("models/llm/embeddinggemma2"),
        PathBuf::from("backend_rust/models/llm/embeddinggemma2"),
        PathBuf::from("models/embeddinggemma2"),
        PathBuf::from("backend_rust/models/embeddinggemma2"),
    ];
    for dir in candidates {
        if dir.join("tokenizer.json").exists() && pick_onnx(&dir, "model").is_some() {
            return Some(dir);
        }
    }
    None
}

fn pick_onnx(dir: &Path, stem: &str) -> Option<PathBuf> {
    for suffix in [
        "_q4.onnx",
        "_q4f16.onnx",
        "_quantized.onnx",
        "_fp16.onnx",
        ".onnx",
    ] {
        let p = dir.join(format!("{stem}{suffix}"));
        if p.exists() {
            return Some(p);
        }
    }
    None
}

pub fn is_installed() -> bool {
    find_model_dir().is_some()
}

pub fn get_engine() -> Result<Arc<EmbeddingGemma2Engine>, String> {
    crate::services::model_idle::touch();
    let mut guard = engine_cell()
        .lock()
        .map_err(|_| "EmbeddingGemma2 engine mutex poisoned".to_string())?;
    if let Some(engine) = guard.as_ref() {
        return Ok(Arc::clone(engine));
    }

    let dir = find_model_dir().ok_or_else(|| {
        "EmbeddingGemma 2 models not found in models/llm/embeddinggemma2.".to_string()
    })?;

    info!("[EmbeddingGemma2] Loading ONNX sessions from {:?}", dir);

    let text_path = pick_onnx(&dir, "model")
        .ok_or_else(|| "Missing model*.onnx in embeddinggemma2 directory".to_string())?;
    let text_session =
        crate::services::onnx_helper::build_session(&text_path, "EmbeddingGemma2-Text")
            .map_err(|e| format!("Failed to load EmbeddingGemma 2 text model: {e}"))?;

    let vision_session = pick_onnx(&dir, "vision_encoder").and_then(|p| {
        match crate::services::onnx_helper::build_session(&p, "EmbeddingGemma2-Vision") {
            Ok(s) => Some(Mutex::new(s)),
            Err(e) => {
                tracing::warn!("[EmbeddingGemma2] Failed to load vision_encoder: {e}");
                None
            }
        }
    });

    let audio_session = pick_onnx(&dir, "audio_encoder").and_then(|p| {
        match crate::services::onnx_helper::build_session(&p, "EmbeddingGemma2-Audio") {
            Ok(s) => Some(Mutex::new(s)),
            Err(e) => {
                tracing::warn!("[EmbeddingGemma2] Failed to load audio_encoder: {e}");
                None
            }
        }
    });

    let tokenizer = Tokenizer::from_file(dir.join("tokenizer.json"))
        .map_err(|e| format!("Failed to load EmbeddingGemma 2 tokenizer: {e}"))?;

    let mel_filters = build_htk_mel_filterbank(
        AUDIO_FFT_LENGTH / 2 + 1,
        AUDIO_NUM_MELS,
        0.0,
        8000.0,
        AUDIO_SAMPLE_RATE as f32,
    );
    let hann_window = build_periodic_hann_window(AUDIO_FRAME_LENGTH);

    let engine = Arc::new(EmbeddingGemma2Engine {
        text_session: Mutex::new(text_session),
        vision_session,
        audio_session,
        tokenizer,
        mel_filters,
        hann_window,
    });

    info!(
        "[EmbeddingGemma2] Ready (vision={}, audio={})",
        engine.vision_session.is_some(),
        engine.audio_session.is_some()
    );
    *guard = Some(Arc::clone(&engine));
    Ok(engine)
}

impl EmbeddingGemma2Engine {
    /// Embed a search query with the recommended retrieval query task prefix.
    pub fn embed_query(&self, query: &str) -> Result<Vec<f32>, String> {
        let formatted = if query.starts_with("task:") || query.starts_with("title:") {
            query.to_string()
        } else {
            format!("task: search result | query: {query}")
        };
        self.embed_raw_text(&formatted)
    }

    /// Embed a document/caption string with the document task prefix.
    #[allow(dead_code)]
    pub fn embed_document(&self, text: &str, title: Option<&str>) -> Result<Vec<f32>, String> {
        let t = title.unwrap_or("none");
        let formatted = format!("title: {t} | text: {text}");
        self.embed_raw_text(&formatted)
    }

    /// Embed raw text without modifying prefixes.
    pub fn embed_raw_text(&self, text: &str) -> Result<Vec<f32>, String> {
        let enc = self
            .tokenizer
            .encode(text, true)
            .map_err(|e| format!("EmbeddingGemma2 tokenize failed: {e}"))?;
        let input_ids: Vec<i64> = enc.get_ids().iter().map(|&id| id as i64).collect();
        self.run_backbone(&input_ids, &[], 0, &[], 0, &[], 0)
    }

    /// Embed a single image file path into the unified 768-dim space.
    pub fn embed_image(&self, photo_path: &str) -> Result<Vec<f32>, String> {
        let img = crate::services::image_decode::decode_file(Path::new(photo_path))
            .map_err(|e| format!("Failed to decode '{}': {e}", photo_path))?;
        let (img_feats, n_tokens) = self.encode_images(&[img], IMAGE_MAX_SOFT_TOKENS)?;
        let mut input_ids = Vec::with_capacity(n_tokens + 4);
        input_ids.push(BOS_TOKEN_ID);
        input_ids.push(BOI_TOKEN_ID);
        input_ids.extend(std::iter::repeat(IMAGE_TOKEN_ID).take(n_tokens));
        input_ids.push(EOI_TOKEN_ID);
        input_ids.push(EOS_TOKEN_ID);
        self.run_backbone(&input_ids, &img_feats, n_tokens, &[], 0, &[], 0)
    }

    /// Batch embed images (runs vision encoder per batch and backbone per image
    /// or padded batch).
    #[allow(dead_code)]
    pub fn embed_images_batch(&self, photo_paths: &[&str]) -> Result<Vec<Vec<f32>>, String> {
        let mut out = Vec::with_capacity(photo_paths.len());
        for &p in photo_paths {
            if let Ok(vec) = self.embed_image(p) {
                out.push(vec);
            }
        }
        Ok(out)
    }

    /// Embed a video using multi-frame vision encoding (up to 16 frames @ ~1fps)
    /// plus its audio track when `audio_encoder` is available.
    pub fn embed_video(
        &self,
        video_path: &str,
        duration_hint: Option<f64>,
    ) -> Result<Vec<f32>, String> {
        let frames = extract_video_frames(Path::new(video_path), duration_hint)?;
        if frames.is_empty() {
            return Err(format!("No video frames extracted from {video_path}"));
        }

        let num_frames = frames.len();
        let (video_feats, total_v_tokens) = self.encode_images(&frames, VIDEO_MAX_SOFT_TOKENS)?;
        let tokens_per_frame = total_v_tokens / num_frames;

        // Optionally extract and encode audio track (mono 16kHz PCM)
        let audio_encoded = if self.audio_session.is_some() {
            extract_audio_pcm_16k(Path::new(video_path))
                .ok()
                .filter(|pcm| pcm.len() >= AUDIO_FRAME_LENGTH)
                .and_then(|pcm| self.encode_audio(&pcm).ok())
        } else {
            None
        };

        let mut input_ids = Vec::with_capacity(total_v_tokens + num_frames * 2 + 512);
        input_ids.push(BOS_TOKEN_ID);
        for _ in 0..num_frames {
            input_ids.push(BOI_TOKEN_ID);
            input_ids.extend(std::iter::repeat(VIDEO_TOKEN_ID).take(tokens_per_frame));
            input_ids.push(EOI_TOKEN_ID);
        }

        let (audio_feats, total_a_tokens) = match audio_encoded {
            Some((feats, count)) if count > 0 => {
                input_ids.push(BOA_TOKEN_ID);
                input_ids.extend(std::iter::repeat(AUDIO_TOKEN_ID).take(count));
                input_ids.push(EOA_TOKEN_ID);
                (feats, count)
            }
            _ => (Vec::new(), 0),
        };
        input_ids.push(EOS_TOKEN_ID);

        self.run_backbone(
            &input_ids,
            &[],
            0,
            &video_feats,
            total_v_tokens,
            &audio_feats,
            total_a_tokens,
        )
    }

    /// Embed an audio clip (mono 16kHz f32 PCM samples in [-1, 1]).
    #[allow(dead_code)]
    pub fn embed_audio_pcm(&self, pcm_16k: &[f32]) -> Result<Vec<f32>, String> {
        let (audio_feats, n_tokens) = self.encode_audio(pcm_16k)?;
        let mut input_ids = Vec::with_capacity(n_tokens + 4);
        input_ids.push(BOS_TOKEN_ID);
        input_ids.push(BOA_TOKEN_ID);
        input_ids.extend(std::iter::repeat(AUDIO_TOKEN_ID).take(n_tokens));
        input_ids.push(EOA_TOKEN_ID);
        input_ids.push(EOS_TOKEN_ID);
        self.run_backbone(&input_ids, &[], 0, &[], 0, &audio_feats, n_tokens)
    }

    /// Embed an interleaved text + image query (e.g., `"red dress <|image|>"`
    /// or reference image + refinement text).
    pub fn embed_composed(&self, text: &str, image_paths: &[&str]) -> Result<Vec<f32>, String> {
        if image_paths.is_empty() {
            return self.embed_query(text);
        }

        let mut decoded = Vec::with_capacity(image_paths.len());
        for &p in image_paths {
            decoded.push(
                crate::services::image_decode::decode_file(Path::new(p))
                    .map_err(|e| format!("Failed to decode '{p}': {e}"))?,
            );
        }
        let (img_feats, total_tokens) = self.encode_images(&decoded, IMAGE_MAX_SOFT_TOKENS)?;
        let tokens_per_img = total_tokens / decoded.len();

        // Build prompt containing `<|image|>` placeholders for each image.
        let mut prompt = if text.contains("<|image|>") {
            text.to_string()
        } else if text.trim().is_empty() {
            vec!["<|image|>"; decoded.len()].join(" ")
        } else {
            format!(
                "{} {}",
                vec!["<|image|>"; decoded.len()].join(" "),
                text.trim()
            )
        };

        let mut input_ids = vec![BOS_TOKEN_ID];
        // Split on `<|image|>` and expand each occurrence into BOI + N*IMAGE + EOI
        let parts: Vec<&str> = prompt.split("<|image|>").collect();
        for (i, part) in parts.iter().enumerate() {
            if !part.is_empty() {
                let enc = self
                    .tokenizer
                    .encode(*part, false)
                    .map_err(|e| format!("Tokenize failed: {e}"))?;
                input_ids.extend(enc.get_ids().iter().map(|&id| id as i64));
            }
            if i + 1 < parts.len() {
                input_ids.push(BOI_TOKEN_ID);
                input_ids.extend(std::iter::repeat(IMAGE_TOKEN_ID).take(tokens_per_img));
                input_ids.push(EOI_TOKEN_ID);
            }
        }
        input_ids.push(EOS_TOKEN_ID);
        let _ = &mut prompt;

        self.run_backbone(&input_ids, &img_feats, total_tokens, &[], 0, &[], 0)
    }

    fn encode_images(
        &self,
        images: &[image::DynamicImage],
        max_soft_tokens: usize,
    ) -> Result<(Vec<f32>, usize), String> {
        let vision = self
            .vision_session
            .as_ref()
            .ok_or_else(|| "EmbeddingGemma 2 vision_encoder is not loaded".to_string())?;

        let max_patches = max_soft_tokens * POOLING_KERNEL_SIZE * POOLING_KERNEL_SIZE;
        let patch_dim = PATCH_SIZE * PATCH_SIZE * 3;
        let n = images.len();

        let mut pixel_values = vec![0.0f32; n * max_patches * patch_dim];
        let mut pos_ids = vec![-1i64; n * max_patches * 2];

        for (b, img) in images.iter().enumerate() {
            let (target_h, target_w) = get_aspect_ratio_preserving_size(
                img.height() as usize,
                img.width() as usize,
                PATCH_SIZE,
                max_patches,
                POOLING_KERNEL_SIZE,
            );
            let resized = img
                .resize_exact(target_w as u32, target_h as u32, FilterType::CatmullRom)
                .to_rgb8();
            let raw = resized.as_raw();

            let patch_h = target_h / PATCH_SIZE;
            let patch_w = target_w / PATCH_SIZE;
            let pv_base = b * max_patches * patch_dim;
            let pos_base = b * max_patches * 2;

            for py in 0..patch_h {
                for px in 0..patch_w {
                    let patch_idx = py * patch_w + px;
                    pos_ids[pos_base + patch_idx * 2] = px as i64;
                    pos_ids[pos_base + patch_idx * 2 + 1] = py as i64;

                    let patch_out = pv_base + patch_idx * patch_dim;
                    for dy in 0..PATCH_SIZE {
                        let y = py * PATCH_SIZE + dy;
                        for dx in 0..PATCH_SIZE {
                            let x = px * PATCH_SIZE + dx;
                            let src_idx = (y * target_w + x) * 3;
                            let dst_idx = patch_out + (dy * PATCH_SIZE + dx) * 3;
                            pixel_values[dst_idx] = raw[src_idx] as f32 / 255.0;
                            pixel_values[dst_idx + 1] = raw[src_idx + 1] as f32 / 255.0;
                            pixel_values[dst_idx + 2] = raw[src_idx + 2] as f32 / 255.0;
                        }
                    }
                }
            }
        }

        let pv_val = Value::from_array(([n, max_patches, patch_dim], pixel_values))
            .map_err(|e| format!("vision pixel_values tensor error: {e}"))?;
        let pos_val = Value::from_array(([n, max_patches, 2usize], pos_ids))
            .map_err(|e| format!("vision pixel_position_ids tensor error: {e}"))?;

        let mut guard = vision
            .lock()
            .map_err(|_| "vision_session mutex poisoned".to_string())?;
        let outputs = guard
            .run(ort::inputs![
                "pixel_values" => pv_val,
                "pixel_position_ids" => pos_val,
            ])
            .map_err(|e| format!("vision_encoder inference failed: {e}"))?;

        let (shape, data) = outputs["image_features"]
            .try_extract_tensor::<f32>()
            .map_err(|e| format!("vision_encoder output extract failed: {e}"))?;
        let num_tokens = shape[0] as usize;
        Ok((data.to_vec(), num_tokens))
    }

    fn encode_audio(&self, pcm_16k: &[f32]) -> Result<(Vec<f32>, usize), String> {
        let audio = self
            .audio_session
            .as_ref()
            .ok_or_else(|| "EmbeddingGemma 2 audio_encoder is not loaded".to_string())?;

        let capped_len = pcm_16k.len().min(AUDIO_MAX_SAMPLES);
        let (mel_frames, mask, num_frames) = extract_log_mel_spectrogram(
            &pcm_16k[..capped_len],
            &self.hann_window,
            &self.mel_filters,
        );
        if num_frames == 0 {
            return Ok((Vec::new(), 0));
        }

        let feat_val = Value::from_array(([1usize, num_frames, AUDIO_NUM_MELS], mel_frames))
            .map_err(|e| format!("audio input_features tensor error: {e}"))?;
        let mask_val = Value::from_array(([1usize, num_frames], mask))
            .map_err(|e| format!("audio input_features_mask tensor error: {e}"))?;

        let mut guard = audio
            .lock()
            .map_err(|_| "audio_session mutex poisoned".to_string())?;
        let outputs = guard
            .run(ort::inputs![
                "input_features" => feat_val,
                "input_features_mask" => mask_val,
            ])
            .map_err(|e| format!("audio_encoder inference failed: {e}"))?;

        let (shape, data) = outputs["audio_features"]
            .try_extract_tensor::<f32>()
            .map_err(|e| format!("audio_encoder output extract failed: {e}"))?;
        let num_tokens = shape[0] as usize;
        Ok((data.to_vec(), num_tokens))
    }

    #[allow(clippy::too_many_arguments)]
    fn run_backbone(
        &self,
        input_ids: &[i64],
        image_features: &[f32],
        num_image_tokens: usize,
        video_features: &[f32],
        num_video_tokens: usize,
        audio_features: &[f32],
        num_audio_tokens: usize,
    ) -> Result<Vec<f32>, String> {
        let seq_len = input_ids.len();
        let attention_mask = vec![1i64; seq_len];

        let ids_val = Value::from_array(([1usize, seq_len], input_ids.to_vec()))
            .map_err(|e| format!("input_ids tensor error: {e}"))?;
        let mask_val = Value::from_array(([1usize, seq_len], attention_mask))
            .map_err(|e| format!("attention_mask tensor error: {e}"))?;
        let img_val = Value::from_array(([num_image_tokens, 512usize], image_features.to_vec()))
            .map_err(|e| format!("image_features tensor error: {e}"))?;
        let vid_val = Value::from_array(([num_video_tokens, 512usize], video_features.to_vec()))
            .map_err(|e| format!("video_features tensor error: {e}"))?;
        let aud_val = Value::from_array(([num_audio_tokens, 512usize], audio_features.to_vec()))
            .map_err(|e| format!("audio_features tensor error: {e}"))?;

        let mut guard = self
            .text_session
            .lock()
            .map_err(|_| "text_session mutex poisoned".to_string())?;
        let outputs = guard
            .run(ort::inputs![
                "input_ids" => ids_val,
                "attention_mask" => mask_val,
                "image_features" => img_val,
                "video_features" => vid_val,
                "audio_features" => aud_val,
            ])
            .map_err(|e| format!("EmbeddingGemma2 backbone inference failed: {e}"))?;

        let (_shape, data) = outputs["sentence_embedding"]
            .try_extract_tensor::<f32>()
            .map_err(|e| format!("sentence_embedding extract failed: {e}"))?;

        let mut vec = data[..EMBEDDING_DIM.min(data.len())].to_vec();
        l2_normalize(&mut vec);
        Ok(vec)
    }
}

/// Truncate an EmbeddingGemma 2 vector to an MRL target dimension (128, 256, 512, 768)
/// and re-normalize to unit length.
#[allow(dead_code)]
pub fn truncate_mrl_and_normalize(vec: &[f32], dim: usize) -> Vec<f32> {
    let keep = dim.min(vec.len()).max(1);
    let mut out = vec[..keep].to_vec();
    l2_normalize(&mut out);
    out
}

fn l2_normalize(vec: &mut [f32]) {
    let sum_sq: f32 = vec.iter().map(|&x| x * x).sum();
    let norm = sum_sq.sqrt().max(1e-12);
    for x in vec.iter_mut() {
        *x /= norm;
    }
}

/// Aspect-ratio-preserving resize dimensions matching `Gemma4ImageProcessor`.
pub fn get_aspect_ratio_preserving_size(
    height: usize,
    width: usize,
    patch_size: usize,
    max_patches: usize,
    pooling_kernel_size: usize,
) -> (usize, usize) {
    let h = height.max(1) as f64;
    let w = width.max(1) as f64;
    let total_px = h * w;
    let target_px = (max_patches * patch_size * patch_size) as f64;
    let factor = (target_px / total_px).sqrt();
    let side_mult = (pooling_kernel_size * patch_size) as f64;

    let mut target_h = ((factor * h / side_mult).floor() * side_mult) as usize;
    let mut target_w = ((factor * w / side_mult).floor() * side_mult) as usize;

    let side_mult_u = pooling_kernel_size * patch_size;
    let max_side = (max_patches / (pooling_kernel_size * pooling_kernel_size)) * side_mult_u;

    if target_h == 0 && target_w == 0 {
        return (side_mult_u, side_mult_u);
    }
    if target_h == 0 {
        target_h = side_mult_u;
        target_w = (((w / h).floor() as usize) * side_mult_u).clamp(side_mult_u, max_side);
    } else if target_w == 0 {
        target_w = side_mult_u;
        target_h = (((h / w).floor() as usize) * side_mult_u).clamp(side_mult_u, max_side);
    }
    (target_h, target_w)
}

fn extract_video_frames(
    video_path: &Path,
    duration_hint: Option<f64>,
) -> Result<Vec<image::DynamicImage>, String> {
    let dur = match duration_hint {
        Some(d) if d > 0.0 => d,
        _ => crate::services::video_probe::probe_video_blocking(&video_path.to_string_lossy())
            .map(|p| p.duration)
            .unwrap_or(1.0),
    };

    // Sample 1 fps up to MAX_VIDEO_FRAMES uniformly
    let num_frames = (dur.ceil() as usize).clamp(1, MAX_VIDEO_FRAMES);
    let fps_expr = if dur > MAX_VIDEO_FRAMES as f64 {
        format!("fps={}/{}", MAX_VIDEO_FRAMES, dur.max(1.0))
    } else {
        "fps=1".to_string()
    };

    let tmp_dir = std::env::temp_dir().join(format!("prism_eg2_{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&tmp_dir).map_err(|e| e.to_string())?;
    let pattern = tmp_dir.join("frame_%03d.jpg");

    let status = Command::new("ffmpeg")
        .args(["-nostdin", "-y", "-i"])
        .arg(video_path)
        .args(["-vf", &format!("{fps_expr},scale=min(672\\,iw):-2")])
        .args(["-frames:v", &num_frames.to_string(), "-q:v", "3"])
        .arg(&pattern)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status();

    let mut frames = Vec::new();
    if status.map(|s| s.success()).unwrap_or(false) {
        if let Ok(entries) = std::fs::read_dir(&tmp_dir) {
            let mut paths: Vec<PathBuf> = entries
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.extension().and_then(|s| s.to_str()) == Some("jpg"))
                .collect();
            paths.sort();
            for p in paths.into_iter().take(MAX_VIDEO_FRAMES) {
                if let Ok(img) = image::open(&p) {
                    frames.push(img);
                }
            }
        }
    }
    let _ = std::fs::remove_dir_all(&tmp_dir);
    Ok(frames)
}

fn extract_audio_pcm_16k(media_path: &Path) -> Result<Vec<f32>, String> {
    let output = Command::new("ffmpeg")
        .args(["-nostdin", "-i"])
        .arg(media_path)
        .args([
            "-t", "30", "-vn", "-ac", "1", "-ar", "16000", "-f", "f32le", "pipe:1",
        ])
        .stderr(std::process::Stdio::null())
        .output()
        .map_err(|e| format!("ffmpeg audio extract failed: {e}"))?;

    if !output.status.success() || output.stdout.len() < 4 {
        return Err("No audio stream".to_string());
    }

    let pcm: Vec<f32> = output
        .stdout
        .chunks_exact(4)
        .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]))
        .collect();
    Ok(pcm)
}

// ── Audio Mel Spectrogram (Gemma4AudioFeatureExtractor) ───────────────────────

fn build_periodic_hann_window(length: usize) -> Vec<f32> {
    (0..length)
        .map(|n| 0.5 - 0.5 * (2.0 * PI * n as f32 / length as f32).cos())
        .collect()
}

fn hz_to_mel_htk(hz: f32) -> f32 {
    2595.0 * (1.0 + hz / 700.0).log10()
}

fn mel_to_hz_htk(mel: f32) -> f32 {
    700.0 * (10.0f32.powf(mel / 2595.0) - 1.0)
}

fn build_htk_mel_filterbank(
    num_freq_bins: usize,
    num_mel_filters: usize,
    min_freq: f32,
    max_freq: f32,
    sample_rate: f32,
) -> Vec<f32> {
    let mel_min = hz_to_mel_htk(min_freq);
    let mel_max = hz_to_mel_htk(max_freq);
    let mut mel_pts = Vec::with_capacity(num_mel_filters + 2);
    for i in 0..=(num_mel_filters + 1) {
        let m = mel_min + (mel_max - mel_min) * (i as f32 / (num_mel_filters + 1) as f32);
        mel_pts.push(mel_to_hz_htk(m));
    }

    let fft_freqs: Vec<f32> = (0..num_freq_bins)
        .map(|k| (sample_rate * 0.5) * (k as f32 / (num_freq_bins - 1) as f32))
        .collect();

    let mut bank = vec![0.0f32; num_freq_bins * num_mel_filters];
    for m in 0..num_mel_filters {
        let f_left = mel_pts[m];
        let f_center = mel_pts[m + 1];
        let f_right = mel_pts[m + 2];
        for (k, &f) in fft_freqs.iter().enumerate() {
            let up = if f_center > f_left {
                (f - f_left) / (f_center - f_left)
            } else {
                0.0
            };
            let down = if f_right > f_center {
                (f_right - f) / (f_right - f_center)
            } else {
                0.0
            };
            bank[k * num_mel_filters + m] = up.min(down).max(0.0);
        }
    }
    bank
}

fn fft_radix2_512(re: &mut [f32; 512], im: &mut [f32; 512]) {
    let n = 512usize;
    let mut j = 0usize;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j ^= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2usize;
    while len <= n {
        let half = len >> 1;
        let ang = -2.0 * PI / len as f32;
        let wlen_re = ang.cos();
        let wlen_im = ang.sin();
        let mut i = 0;
        while i < n {
            let mut w_re = 1.0f32;
            let mut w_im = 0.0f32;
            for k in 0..half {
                let u_re = re[i + k];
                let u_im = im[i + k];
                let v_re = re[i + k + half] * w_re - im[i + k + half] * w_im;
                let v_im = re[i + k + half] * w_im + im[i + k + half] * w_re;
                re[i + k] = u_re + v_re;
                im[i + k] = u_im + v_im;
                re[i + k + half] = u_re - v_re;
                im[i + k + half] = u_im - v_im;
                let next_re = w_re * wlen_re - w_im * wlen_im;
                w_im = w_re * wlen_im + w_im * wlen_re;
                w_re = next_re;
            }
            i += len;
        }
        len <<= 1;
    }
}

pub fn extract_log_mel_spectrogram(
    pcm: &[f32],
    hann_window: &[f32],
    mel_filters: &[f32],
) -> (Vec<f32>, Vec<bool>, usize) {
    let pad_left = AUDIO_FRAME_LENGTH / 2;
    let total_samples = pad_left + pcm.len();
    let frame_size_unfold = AUDIO_FRAME_LENGTH + 1;
    if total_samples < frame_size_unfold {
        return (Vec::new(), Vec::new(), 0);
    }

    let raw_frames = (total_samples - frame_size_unfold) / AUDIO_HOP_LENGTH + 1;
    let padded_frames = ((raw_frames + 127) / 128) * 128;

    let mut features = vec![0.0f32; padded_frames * AUDIO_NUM_MELS];
    let mut mask = vec![false; padded_frames];

    let num_freq_bins = AUDIO_FFT_LENGTH / 2 + 1;

    for f_idx in 0..raw_frames {
        let start = f_idx * AUDIO_HOP_LENGTH;
        let mut re = [0.0f32; 512];
        let mut im = [0.0f32; 512];

        for n in 0..AUDIO_FRAME_LENGTH {
            let pos = start + n;
            let sample = if pos < pad_left {
                0.0
            } else {
                pcm[pos - pad_left]
            };
            re[n] = sample * hann_window[n];
        }

        fft_radix2_512(&mut re, &mut im);

        let out_row = &mut features[f_idx * AUDIO_NUM_MELS..(f_idx + 1) * AUDIO_NUM_MELS];
        for m in 0..AUDIO_NUM_MELS {
            let mut sum = 0.0f32;
            for k in 0..num_freq_bins {
                let mag = (re[k] * re[k] + im[k] * im[k]).sqrt();
                sum += mag * mel_filters[k * AUDIO_NUM_MELS + m];
            }
            out_row[m] = (sum + AUDIO_MEL_FLOOR).ln();
        }

        let end_idx = f_idx * AUDIO_HOP_LENGTH + frame_size_unfold - 1;
        mask[f_idx] = end_idx >= pad_left;
    }

    (features, mask, padded_frames)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_aspect_ratio_preserving_size_fits_budget() {
        let (h, w) = get_aspect_ratio_preserving_size(1080, 1920, 16, 2520, 3);
        assert_eq!(h % 48, 0);
        assert_eq!(w % 48, 0);
        assert!((h / 16) * (w / 16) <= 2520);
        assert!(w > h);
    }

    #[test]
    fn test_log_mel_spectrogram_shape_and_mask() {
        let hann = build_periodic_hann_window(AUDIO_FRAME_LENGTH);
        let filters = build_htk_mel_filterbank(257, AUDIO_NUM_MELS, 0.0, 8000.0, 16000.0);
        let pcm = vec![0.1f32; 16_000]; // 1 second @ 16kHz
        let (feats, mask, n_frames) = extract_log_mel_spectrogram(&pcm, &hann, &filters);
        assert_eq!(n_frames % 128, 0);
        assert_eq!(feats.len(), n_frames * AUDIO_NUM_MELS);
        assert_eq!(mask.len(), n_frames);
        assert!(mask.iter().any(|&m| m));
    }

    #[test]
    fn test_truncate_mrl_renormalizes() {
        let v = vec![1.0f32; 768];
        let t = truncate_mrl_and_normalize(&v, 256);
        assert_eq!(t.len(), 256);
        let norm: f32 = t.iter().map(|x| x * x).sum::<f32>().sqrt();
        assert!((norm - 1.0).abs() < 1e-5);
    }
}
