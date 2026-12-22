//! Unified multimodal embedding dispatcher.
//!
//! Uses Google EmbeddingGemma 2 (`embedding_gemma2`) whenever its ONNX weights
//! are installed, providing unified text + image + multi-frame video + audio
//! + composed search in 768-dim space. Falls back seamlessly to SigLIP 2
//! (`siglip`) when only SigLIP 2 weights are present.

use crate::services::{embedding_gemma2, siglip};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActiveEmbeddingEngine {
    EmbeddingGemma2,
    Siglip2,
}

impl ActiveEmbeddingEngine {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::EmbeddingGemma2 => "embeddinggemma2",
            Self::Siglip2 => "siglip2",
        }
    }
}

pub fn active_engine() -> ActiveEmbeddingEngine {
    let preferred = PREFERRED_MODEL
        .get()
        .cloned()
        .or_else(|| std::env::var("PRISM_EMBEDDING_MODEL").ok());
    if let Some(pref) = preferred {
        if pref.eq_ignore_ascii_case("siglip2") || pref.eq_ignore_ascii_case("siglip") {
            return ActiveEmbeddingEngine::Siglip2;
        }
        if pref.eq_ignore_ascii_case("embeddinggemma2") && embedding_gemma2::is_installed() {
            return ActiveEmbeddingEngine::EmbeddingGemma2;
        }
    }
    if embedding_gemma2::is_installed() {
        ActiveEmbeddingEngine::EmbeddingGemma2
    } else {
        ActiveEmbeddingEngine::Siglip2
    }
}

/// Engine chosen in Settings (DB-backed). Set once at startup; env is the
/// fallback when unset.
static PREFERRED_MODEL: std::sync::OnceLock<String> = std::sync::OnceLock::new();

/// configure_preferred_model - Applies the DB-backed embedding engine choice.
pub fn configure_preferred_model(model: Option<String>) {
    if let Some(model) = model {
        let trimmed = model.trim().to_ascii_lowercase();
        if !trimmed.is_empty() {
            let _ = PREFERRED_MODEL.set(trimmed);
        }
    }
}

pub fn is_loaded() -> bool {
    embedding_gemma2::is_loaded() || siglip::is_loaded()
}

pub fn unload() -> bool {
    let a = embedding_gemma2::unload();
    let b = siglip::unload();
    a || b
}

pub fn embed_text_query(query: &str) -> Result<Vec<f32>, String> {
    match active_engine() {
        ActiveEmbeddingEngine::EmbeddingGemma2 => {
            embedding_gemma2::get_engine()?.embed_query(query)
        }
        ActiveEmbeddingEngine::Siglip2 => siglip::get_engine()?.embed_text(query),
    }
}

pub fn embed_image(photo_path: &str) -> Result<Vec<f32>, String> {
    match active_engine() {
        ActiveEmbeddingEngine::EmbeddingGemma2 => {
            embedding_gemma2::get_engine()?.embed_image(photo_path)
        }
        ActiveEmbeddingEngine::Siglip2 => siglip::get_engine()?.embed_image(photo_path),
    }
}

pub fn embed_video(
    video_path: &str,
    fallback_frame_path: &str,
    duration_hint: Option<f64>,
) -> Result<Vec<f32>, String> {
    match active_engine() {
        ActiveEmbeddingEngine::EmbeddingGemma2 => {
            let eng = embedding_gemma2::get_engine()?;
            match eng.embed_video(video_path, duration_hint) {
                Ok(v) => Ok(v),
                Err(_) => eng.embed_image(fallback_frame_path),
            }
        }
        ActiveEmbeddingEngine::Siglip2 => siglip::get_engine()?.embed_image(fallback_frame_path),
    }
}

pub fn embed_composed(text: &str, image_paths: &[&str]) -> Result<Vec<f32>, String> {
    match active_engine() {
        ActiveEmbeddingEngine::EmbeddingGemma2 => {
            embedding_gemma2::get_engine()?.embed_composed(text, image_paths)
        }
        ActiveEmbeddingEngine::Siglip2 => {
            if let Some(first) = image_paths.first() {
                siglip::get_engine()?.embed_image(first)
            } else {
                siglip::get_engine()?.embed_text(text)
            }
        }
    }
}
