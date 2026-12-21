use crate::db::settings::TtsSettings;
use crate::error::{AppError, Result};
use windows::core::PCWSTR;
use windows::Win32::Media::Speech::{ISpVoice, SpVoice, SPF_ASYNC, SPF_PURGEBEFORESPEAK};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CLSCTX_ALL, COINIT_APARTMENTTHREADED,
};

pub struct Tts {
    voice: Option<ISpVoice>,
}

impl Tts {
    pub fn new() -> Self {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let voice = CoCreateInstance::<_, ISpVoice>(&SpVoice, None, CLSCTX_ALL).ok();
            Self { voice }
        }
    }

    pub fn speak(&self, text: &str, settings: &TtsSettings) -> Result<()> {
        if !settings.enabled {
            return Ok(());
        }
        let Some(voice) = self.voice.as_ref() else {
            return Err(AppError::new("无法初始化 Windows 语音引擎"));
        };
        unsafe {
            let _ = voice.SetVolume(settings.volume.round().clamp(0.0, 100.0) as u16);
            let _ = voice.SetRate(settings.rate.round().clamp(-10.0, 10.0) as i32);
            let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
            voice
                .Speak(
                    PCWSTR(wide.as_ptr()),
                    (SPF_ASYNC.0 | SPF_PURGEBEFORESPEAK.0) as u32,
                    None,
                )
                .map_err(|e| AppError::new(format!("朗读失败：{e}")))?;
        }
        Ok(())
    }

    pub fn stop(&self) {
        if let Some(voice) = self.voice.as_ref() {
            unsafe {
                let _ = voice.Speak(PCWSTR::null(), SPF_PURGEBEFORESPEAK.0 as u32, None);
            }
        }
    }
}
