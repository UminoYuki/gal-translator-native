use super::normalize::post_process;
use super::{OcrEngine, OcrResult};
use crate::error::{AppError, Result};
use crate::timefmt::now_ms;
use std::fs;
use std::path::PathBuf;
use std::process::Command;

/// Optional Tesseract CLI fallback. Invokes `tesseract` on PATH; never PowerShell.
pub struct TesseractCli {
    pub tmp_dir: PathBuf,
}

impl TesseractCli {
    pub fn new(tmp_dir: PathBuf) -> Self {
        Self { tmp_dir }
    }
}

impl OcrEngine for TesseractCli {
    fn id(&self) -> &'static str {
        "tesseract"
    }

    fn list_languages(&self) -> Result<Vec<String>> {
        let output = Command::new("tesseract")
            .arg("--list-langs")
            .output()
            .map_err(|e| {
                AppError::new(format!(
                    "未找到 Tesseract CLI：{e}。请安装 Tesseract 并确保 tesseract 在 PATH 中"
                ))
            })?;
        let text = String::from_utf8_lossy(&output.stdout);
        let langs = text
            .lines()
            .skip(1)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned)
            .collect::<Vec<_>>();
        Ok(if langs.is_empty() {
            vec!["eng".into()]
        } else {
            langs
        })
    }

    fn recognize_bgra(
        &self,
        width: u32,
        height: u32,
        bgra: &[u8],
        lang: &str,
    ) -> Result<OcrResult> {
        fs::create_dir_all(&self.tmp_dir)?;
        let bmp = self.tmp_dir.join(format!("ocr-{}.bmp", std::process::id()));
        write_bmp(&bmp, width, height, bgra)?;
        let started = now_ms();
        let lang = map_lang(lang);
        let output = Command::new("tesseract")
            .arg(&bmp)
            .arg("stdout")
            .arg("-l")
            .arg(&lang)
            .arg("--psm")
            .arg("6")
            .output()
            .map_err(|e| AppError::new(format!("无法启动 Tesseract：{e}")))?;
        let _ = fs::remove_file(&bmp);
        if !output.status.success() {
            let err = String::from_utf8_lossy(&output.stderr);
            return Err(AppError::new(format!("Tesseract 识别失败：{err}")));
        }
        let text = String::from_utf8_lossy(&output.stdout).to_string();
        Ok(post_process(&text, &[], "tesseract", now_ms() - started, 1))
    }
}

fn map_lang(lang: &str) -> String {
    let lower = lang.to_ascii_lowercase();
    if lower.starts_with("ja") {
        "jpn".into()
    } else if lower.starts_with("zh") {
        "chi_sim".into()
    } else if lower.starts_with("en") {
        "eng".into()
    } else {
        lang.to_string()
    }
}

pub fn write_bmp(path: &std::path::Path, width: u32, height: u32, bgra: &[u8]) -> Result<()> {
    let stride = width * 4;
    let expected = (stride * height) as usize;
    if bgra.len() < expected {
        return Err(AppError::new("截图像素数据不完整"));
    }
    let pixel_bytes = expected as u32;
    let file_size = 54 + pixel_bytes;
    let mut out = Vec::with_capacity(file_size as usize);
    out.extend_from_slice(b"BM");
    out.extend_from_slice(&file_size.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&54u32.to_le_bytes());
    out.extend_from_slice(&40u32.to_le_bytes());
    out.extend_from_slice(&(width as i32).to_le_bytes());
    out.extend_from_slice(&(-(height as i32)).to_le_bytes()); // top-down
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&32u16.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&pixel_bytes.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&bgra[..expected]);
    fs::write(path, out)?;
    Ok(())
}
