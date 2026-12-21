use crate::error::{AppError, Result};
use crate::ocr::normalize::post_process;
use crate::ocr::{OcrEngine, OcrResult, RawOcrLine};
use crate::timefmt::now_ms;
use windows::core::HSTRING;
use windows::Globalization::Language;
use windows::Graphics::Imaging::{BitmapAlphaMode, BitmapPixelFormat, SoftwareBitmap};
use windows::Media::Ocr::OcrEngine as WinRtOcr;
use windows::Storage::Streams::DataWriter;
use windows::Win32::System::WinRT::{RoInitialize, RO_INIT_MULTITHREADED};

pub struct WindowsOcr;

impl WindowsOcr {
    pub fn new() -> Result<Self> {
        unsafe {
            let _ = RoInitialize(RO_INIT_MULTITHREADED);
        }
        Ok(Self)
    }
}

impl OcrEngine for WindowsOcr {
    fn id(&self) -> &'static str {
        "windows"
    }

    fn list_languages(&self) -> Result<Vec<String>> {
        let langs = WinRtOcr::AvailableRecognizerLanguages()
            .map_err(|e| AppError::new(format!("无法枚举 OCR 语言：{e}")))?;
        let size = langs.Size().unwrap_or(0);
        let mut tags = Vec::new();
        for i in 0..size {
            if let Ok(lang) = langs.GetAt(i) {
                if let Ok(tag) = lang.LanguageTag() {
                    tags.push(tag.to_string());
                }
            }
        }
        Ok(tags)
    }

    fn recognize_bgra(
        &self,
        width: u32,
        height: u32,
        bgra: &[u8],
        lang: &str,
    ) -> Result<OcrResult> {
        let started = now_ms();
        let writer = DataWriter::new().map_err(|e| AppError::new(format!("OCR 缓冲失败：{e}")))?;
        writer
            .WriteBytes(bgra)
            .map_err(|e| AppError::new(format!("OCR 写入像素失败：{e}")))?;
        let buffer = writer
            .DetachBuffer()
            .map_err(|e| AppError::new(format!("OCR 分离缓冲失败：{e}")))?;
        let bitmap = SoftwareBitmap::CreateWithAlpha(
            BitmapPixelFormat::Bgra8,
            width as i32,
            height as i32,
            BitmapAlphaMode::Ignore,
        )
        .map_err(|e| AppError::new(format!("无法创建 OCR 位图：{e}")))?;
        bitmap
            .CopyFromBuffer(&buffer)
            .map_err(|e| AppError::new(format!("无法填充 OCR 位图：{e}")))?;

        let engine = create_engine(lang)?;
        let result = engine
            .RecognizeAsync(&bitmap)
            .map_err(|e| AppError::new(format!("OCR 识别启动失败：{e}")))?
            .get()
            .map_err(|e| AppError::new(format!("OCR 识别失败：{e}")))?;

        let text = result.Text().map(|s| s.to_string()).unwrap_or_default();
        let mut lines = Vec::new();
        if let Ok(ocr_lines) = result.Lines() {
            let size = ocr_lines.Size().unwrap_or(0);
            for i in 0..size {
                if let Ok(line) = ocr_lines.GetAt(i) {
                    let line_text = line.Text().map(|s| s.to_string()).unwrap_or_default();
                    let mut x = 0.0;
                    let mut y = 0.0;
                    let mut w = 0.0;
                    let mut h = 0.0;
                    if let Ok(words) = line.Words() {
                        let wsize = words.Size().unwrap_or(0);
                        if wsize > 0 {
                            if let (Ok(first), Ok(last)) = (words.GetAt(0), words.GetAt(wsize - 1))
                            {
                                if let (Ok(a), Ok(b)) = (first.BoundingRect(), last.BoundingRect())
                                {
                                    x = a.X as f64;
                                    y = a.Y as f64;
                                    w = (b.X + b.Width - a.X) as f64;
                                    h = a.Height.max(b.Height) as f64;
                                }
                            }
                        }
                    }
                    lines.push(RawOcrLine {
                        text: line_text,
                        x,
                        y,
                        width: w,
                        height: h,
                    });
                }
            }
        }
        Ok(post_process(
            &text,
            &lines,
            "windows",
            now_ms() - started,
            1,
        ))
    }
}

fn create_engine(lang: &str) -> Result<WinRtOcr> {
    if !lang.trim().is_empty() {
        if let Ok(language) = Language::CreateLanguage(&HSTRING::from(lang)) {
            if let Ok(engine) = WinRtOcr::TryCreateFromLanguage(&language) {
                return Ok(engine);
            }
        }
    }
    if let Ok(engine) = WinRtOcr::TryCreateFromUserProfileLanguages() {
        return Ok(engine);
    }
    if let Ok(language) = Language::CreateLanguage(&HSTRING::from("en-US")) {
        if let Ok(engine) = WinRtOcr::TryCreateFromLanguage(&language) {
            return Ok(engine);
        }
    }
    Err(AppError::new(
        "没有可用的 Windows OCR 引擎。请安装日语 OCR 语言包，或在设置中改用 Tesseract。",
    ))
}

/// Query OCR languages on the current thread. Call only from an MTA worker, never the STA UI thread.
pub fn japanese_status() -> (bool, Vec<String>, Option<String>) {
    match WindowsOcr::new().and_then(|ocr| ocr.list_languages()) {
        Ok(langs) => {
            let has = crate::ocr::has_japanese(&langs);
            (has, langs, None)
        }
        Err(err) => (false, Vec::new(), Some(err.message)),
    }
}
