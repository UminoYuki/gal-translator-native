use super::{OcrEngine, OcrResult};
use crate::error::{AppError, Result};

/// Non-Windows stub so the core library and tests can compile on Linux CI.
pub struct StubOcr;

impl OcrEngine for StubOcr {
    fn id(&self) -> &'static str {
        "stub"
    }

    fn list_languages(&self) -> Result<Vec<String>> {
        Ok(vec!["ja".into(), "en-US".into()])
    }

    fn recognize_bgra(
        &self,
        _width: u32,
        _height: u32,
        _bgra: &[u8],
        _lang: &str,
    ) -> Result<OcrResult> {
        Err(AppError::new("当前平台不支持 Windows OCR"))
    }
}
