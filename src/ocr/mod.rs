pub mod normalize;
pub mod stub;
pub mod tesseract;

use crate::db::settings::TextBounds;
use crate::error::Result;

#[derive(Debug, Clone)]
pub struct OcrLine {
    pub text: String,
    pub bounds: TextBounds,
}

#[derive(Debug, Clone)]
pub struct OcrResult {
    pub text: String,
    pub lines: Vec<OcrLine>,
    pub engine: String,
    pub latency_ms: i64,
}

#[derive(Debug, Clone)]
pub struct RawOcrLine {
    pub text: String,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

pub trait OcrEngine: Send {
    fn id(&self) -> &'static str;
    fn list_languages(&self) -> Result<Vec<String>>;
    fn recognize_bgra(&self, width: u32, height: u32, bgra: &[u8], lang: &str)
        -> Result<OcrResult>;
}

pub fn has_japanese(languages: &[String]) -> bool {
    languages
        .iter()
        .any(|tag| tag.to_ascii_lowercase().starts_with("ja"))
}
