use image::imageops::FilterType;
use ort::session::Session;
use ort::value::Value;
use std::sync::{Arc, Mutex, OnceLock};
use tokenizers::Tokenizer;
use tracing::info;

pub struct SiglipEngine {
    vision_session: std::sync::Mutex<Session>,
    text_session: std::sync::Mutex<Session>,
    tokenizer: Tokenizer,
    /// Name of the 768-dim image embedding output on the vision session:
    /// `image_features` on the bundled custom export, `pooler_output` on the
    /// standard HuggingFace `vision_model.onnx` export.
    vision_output: String,
    /// Same for the text session: `text_features` or `pooler_output`.
    text_output: String,
}

/// Pick the embedding output name for a SigLIP session. Prefer the custom
/// export's projected-output names, fall back to the standard export's
/// `pooler_output` (the pooled joint-space embedding), and fail loudly when
/// neither exists instead of panicking on a missing key at inference time.
fn resolve_embedding_output(session: &Session, preferred: &str) -> Result<String, String> {
    for name in [preferred, "pooler_output"] {
        if session.outputs().iter().any(|o| o.name() == name) {
            return Ok(name.to_string());
        }
    }
    let available: Vec<&str> = session.outputs().iter().map(|o| o.name()).collect();
    Err(format!(
        "SigLIP session has no usable embedding output (expected '{preferred}' or \
         'pooler_output'; found: {})",
        available.join(", ")
    ))
}

static ENGINE: OnceLock<Mutex<Option<Arc<SiglipEngine>>>> = OnceLock::new();

fn engine_cell() -> &'static Mutex<Option<Arc<SiglipEngine>>> {
    ENGINE.get_or_init(|| Mutex::new(None))
}

pub fn is_loaded() -> bool {
    ENGINE
        .get()
        .and_then(|m| m.lock().ok())
        .map(|opt| opt.is_some())
        .unwrap_or(false)
}

/// True when the SigLIP 2 ONNX weights and tokenizer are present on disk.
pub fn is_installed() -> bool {
    ["models/llm", "backend_rust/models/llm"].iter().any(|dir| {
        let dir = std::path::Path::new(dir);
        dir.join("siglip2_image.onnx").exists()
            && dir.join("siglip2_text.onnx").exists()
            && dir.join("tokenizer.json").exists()
    })
}

pub fn unload() -> bool {
    ENGINE
        .get()
        .and_then(|m| m.lock().ok())
        .map(|mut opt| opt.take().is_some())
        .unwrap_or(false)
}

/// get_engine - Retrieves engine.
pub fn get_engine() -> Result<Arc<SiglipEngine>, String> {
    crate::services::model_idle::touch();
    let mut guard = engine_cell()
        .lock()
        .map_err(|_| "Siglip engine mutex poisoned".to_string())?;
    if let Some(engine) = guard.as_ref() {
        return Ok(Arc::clone(engine));
    }

    info!("[SiglipEngine] Initializing in-process Siglip inference engine...");

    let models_dir = if std::path::Path::new("models/llm/siglip2_image.onnx").exists() {
        std::path::PathBuf::from("models/llm")
    } else if std::path::Path::new("backend_rust/models/llm/siglip2_image.onnx").exists() {
        std::path::PathBuf::from("backend_rust/models/llm")
    } else {
        std::path::PathBuf::from("models/llm")
    };
    let vision_model_path = models_dir.join("siglip2_image.onnx");
    let text_model_path = models_dir.join("siglip2_text.onnx");
    let tokenizer_path = models_dir.join("tokenizer.json");

    if !vision_model_path.exists() || !text_model_path.exists() || !tokenizer_path.exists() {
        return Err("SigLIP models or tokenizer not found. Ensure siglip2_image.onnx, siglip2_text.onnx, and tokenizer.json are in models/llm.".into());
    }

    let vision_session =
        crate::services::onnx_helper::build_session(&vision_model_path, "SigLIP-Vision")
            .map_err(|e| format!("Failed to load vision model: {}", e))?;

    let text_session = crate::services::onnx_helper::build_session(&text_model_path, "SigLIP-Text")
        .map_err(|e| format!("Failed to load text model: {}", e))?;

    let tokenizer = Tokenizer::from_file(&tokenizer_path)
        .map_err(|e| format!("Failed to load tokenizer: {}", e))?;

    let vision_output_name = resolve_embedding_output(&vision_session, "image_features")?;
    let text_output_name = resolve_embedding_output(&text_session, "text_features")?;
    info!(
        "[SiglipEngine] embedding outputs: vision='{}', text='{}'",
        vision_output_name, text_output_name
    );

    let engine = Arc::new(SiglipEngine {
        vision_session: std::sync::Mutex::new(vision_session),
        text_session: std::sync::Mutex::new(text_session),
        tokenizer,
        vision_output: vision_output_name,
        text_output: text_output_name,
    });

    info!("[SiglipEngine] Siglip analyzer ready");
    *guard = Some(Arc::clone(&engine));
    Ok(engine)
}

impl SiglipEngine {
    /// High-throughput batch inference for multiple photos.
    ///
    /// 1. Accepts a slice of photo file paths.
    /// 2. Decodes and resizes each valid image to 224x224 RGB.
    /// 3. Packs all N images into a contiguous flat vector with NCHW shape [N, 3, 224, 224].
    /// 4. Executes a single vision ONNX inference call.
    /// 5. Extracts the output tensor [N, 768] and returns N L2-normalized embeddings.
    /// 6. Handles edge cases gracefully (empty slice returns empty vector, decoding failures are skipped).
    pub fn embed_images_batch(&self, photo_paths: &[&str]) -> Result<Vec<Vec<f32>>, String> {
        if photo_paths.is_empty() {
            return Ok(Vec::new());
        }

        let valid_images: Vec<image::RgbImage> = if photo_paths.len() == 1 {
            let path = photo_paths[0];
            match crate::services::image_decode::decode_file(std::path::Path::new(path)) {
                Ok(img) => vec![img.resize_exact(224, 224, FilterType::Triangle).to_rgb8()],
                Err(e) => {
                    tracing::warn!(
                        "[SiglipEngine] Skipping '{}': failed to decode: {}",
                        path,
                        e
                    );
                    Vec::new()
                }
            }
        } else {
            use rayon::prelude::*;
            photo_paths
                .par_iter()
                .filter_map(|&path| {
                    match crate::services::image_decode::decode_file(std::path::Path::new(path)) {
                        Ok(img) => Some(img.resize_exact(224, 224, FilterType::Triangle).to_rgb8()),
                        Err(e) => {
                            tracing::warn!(
                                "[SiglipEngine] Skipping '{}': failed to decode: {}",
                                path,
                                e
                            );
                            None
                        }
                    }
                })
                .collect()
        };

        if valid_images.is_empty() {
            return Ok(Vec::new());
        }

        let n = valid_images.len();
        let channel_size = 224 * 224;
        let image_size = 3 * channel_size;
        let mut pixel_values = vec![0.0f32; n * image_size];

        for (b, resized) in valid_images.iter().enumerate() {
            let b_offset = b * image_size;
            let c0 = b_offset;
            let c1 = b_offset + channel_size;
            let c2 = b_offset + 2 * channel_size;

            let raw = resized.as_raw();
            for i in 0..channel_size {
                let r = raw[i * 3];
                let g = raw[i * 3 + 1];
                let b_val = raw[i * 3 + 2];

                pixel_values[c0 + i] = (r as f32 / 255.0 - 0.5) / 0.5;
                pixel_values[c1 + i] = (g as f32 / 255.0 - 0.5) / 0.5;
                pixel_values[c2 + i] = (b_val as f32 / 255.0 - 0.5) / 0.5;
            }
        }

        let pixel_values_tensor = Value::from_array(([n, 3, 224, 224], pixel_values))
            .map_err(|e| format!("Failed to convert batch array to Value: {}", e))?;
        let inputs = ort::inputs!["pixel_values" => pixel_values_tensor];

        let mut session_guard = self
            .vision_session
            .lock()
            .map_err(|_| "Failed to lock vision session Mutex".to_string())?;
        let outputs = session_guard
            .run(inputs)
            .map_err(|e| format!("Vision ONNX batch inference failed: {}", e))?;

        let output = outputs[self.vision_output.as_str()]
            .try_extract_tensor::<f32>()
            .map_err(|e| format!("Failed to extract tensor: {}", e))?;

        let raw_features = output.1;
        if raw_features.len() != n * 768 {
            return Err(format!(
                "Unexpected output tensor size: expected {} ({}x768), got {}",
                n * 768,
                n,
                raw_features.len()
            ));
        }

        let mut embeddings = Vec::with_capacity(n);
        for i in 0..n {
            let mut embedding = raw_features[i * 768..(i + 1) * 768].to_vec();
            l2_normalize(&mut embedding);
            embeddings.push(embedding);
        }

        Ok(embeddings)
    }

    /// Generate 768-dimensional L2-normalized image embeddings
    pub fn embed_image(&self, photo_path: &str) -> Result<Vec<f32>, String> {
        let mut results = self.embed_images_batch(&[photo_path])?;
        results
            .pop()
            .ok_or_else(|| format!("Failed to embed image: {}", photo_path))
    }

    /// Generate 768-dimensional L2-normalized text embeddings
    pub fn embed_text(&self, text: &str) -> Result<Vec<f32>, String> {
        let encoding = self
            .tokenizer
            .encode(text, true)
            .map_err(|e| format!("Failed to tokenize text: {}", e))?;

        let ids = encoding.get_ids();
        let input_ids: Vec<i64> = ids.iter().map(|&x| x as i64).collect();

        let seq_len = input_ids.len();
        let input_ids_tensor = Value::from_array(([1, seq_len], input_ids))
            .map_err(|e| format!("Failed to convert array to Value: {}", e))?;
        let inputs = ort::inputs!["input_ids" => input_ids_tensor];

        let mut session_guard = self
            .text_session
            .lock()
            .map_err(|_| "Failed to lock text session Mutex".to_string())?;
        let outputs = session_guard
            .run(inputs)
            .map_err(|e| format!("Text ONNX inference failed: {}", e))?;

        let output = outputs[self.text_output.as_str()]
            .try_extract_tensor::<f32>()
            .map_err(|e| format!("Failed to extract tensor: {}", e))?;

        let mut embedding: Vec<f32> = output.1.to_vec();
        l2_normalize(&mut embedding);

        Ok(embedding)
    }
}

/// l2_normalize - Performs l2 normalize.
fn l2_normalize(vec: &mut [f32]) {
    let sum_sq: f32 = vec.iter().map(|&x| x * x).sum();
    let norm = sum_sq.sqrt().max(1e-12);
    for x in vec.iter_mut() {
        *x /= norm;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    /// test_siglip_embeddings - Performs test siglip embeddings.
    fn test_siglip_embeddings() {
        let engine = get_engine().expect("Failed to get SigLIP engine");

        let text_emb = engine
            .embed_text("a dog in the forest")
            .expect("Failed to embed text");
        assert_eq!(text_emb.len(), 768);

        let norm: f32 = text_emb.iter().map(|&x| x * x).sum::<f32>().sqrt();
        assert!(
            (norm - 1.0).abs() < 1e-5,
            "Text embedding is not L2-normalized: {}",
            norm
        );

        let image_paths = [
            "../frontend/public/sample_images/pet.png",
            "../sample_images/pet.png",
            "frontend/public/sample_images/pet.png",
            "sample_images/pet.png",
        ];
        let image_path = image_paths
            .iter()
            .find(|p| std::path::Path::new(p).exists())
            .expect("pet.png sample image not found in any standard path");
        let img_emb = engine
            .embed_image(image_path)
            .expect("Failed to embed image");
        assert_eq!(img_emb.len(), 768);

        let img_norm: f32 = img_emb.iter().map(|&x| x * x).sum::<f32>().sqrt();
        assert!(
            (img_norm - 1.0).abs() < 1e-5,
            "Image embedding is not L2-normalized: {}",
            img_norm
        );

        let similarity: f32 = text_emb
            .iter()
            .zip(img_emb.iter())
            .map(|(a, b)| a * b)
            .sum();
        println!("Test similarity: {:.4}", similarity);
        assert!(similarity > 0.0, "Similarity should be positive");
    }

    #[test]
    /// test_siglip_batch_embeddings - Verifies batch inference with embed_images_batch.
    fn test_siglip_batch_embeddings() {
        let engine = get_engine().expect("Failed to get SigLIP engine");

        // Edge case: empty batch returns empty vector
        let empty_res = engine
            .embed_images_batch(&[])
            .expect("Empty batch should succeed");
        assert!(
            empty_res.is_empty(),
            "Empty input should return empty vector"
        );

        let pet_paths = [
            "../frontend/public/sample_images/pet.png",
            "../sample_images/pet.png",
            "frontend/public/sample_images/pet.png",
            "sample_images/pet.png",
        ];
        let pet_path = pet_paths
            .iter()
            .find(|p| std::path::Path::new(p).exists())
            .expect("pet.png sample image not found");

        let nature_paths = [
            "../frontend/public/sample_images/nature.png",
            "../sample_images/nature.png",
            "frontend/public/sample_images/nature.png",
            "sample_images/nature.png",
        ];
        let nature_path = nature_paths
            .iter()
            .find(|p| std::path::Path::new(p).exists());

        let batch_paths: Vec<&str> = if let Some(np) = nature_path {
            vec![*pet_path, *np, "non_existent_file_test.png"]
        } else {
            vec![*pet_path, *pet_path, "non_existent_file_test.png"]
        };

        let embeddings = engine
            .embed_images_batch(&batch_paths)
            .expect("Batch inference failed");
        assert_eq!(
            embeddings.len(),
            2,
            "Should return embeddings for the 2 valid images (skipping the invalid one)"
        );

        for (idx, emb) in embeddings.iter().enumerate() {
            assert_eq!(emb.len(), 768, "Embedding {} length should be 768", idx);
            let norm: f32 = emb.iter().map(|&x| x * x).sum::<f32>().sqrt();
            assert!(
                (norm - 1.0).abs() < 1e-4,
                "Embedding {} is not L2-normalized: {}",
                idx,
                norm
            );
        }

        // Verify batch embedding matches single embed_image
        let single_emb = engine.embed_image(pet_path).expect("embed_image failed");
        let diff: f32 = single_emb
            .iter()
            .zip(embeddings[0].iter())
            .map(|(a, b)| (a - b).abs())
            .sum();
        assert!(
            diff < 1e-4,
            "Batch embedding does not match single embed_image: diff = {}",
            diff
        );
    }
}
