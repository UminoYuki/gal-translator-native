use crate::db::settings::HotkeySettings;
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    RegisterHotKey, UnregisterHotKey, HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT,
    MOD_SHIFT, MOD_WIN,
};

pub const HK_CAPTURE: i32 = 1;
pub const HK_OVERLAY: i32 = 2;
pub const HK_FORCE: i32 = 3;
pub const HK_SPEAK: i32 = 4;
pub const HK_HISTORY: i32 = 5;

pub fn parse_hotkey(spec: &str) -> Option<(HOT_KEY_MODIFIERS, u32)> {
    let mut mods = MOD_NOREPEAT;
    let mut key = None;
    for part in spec.split('+') {
        let token = part.trim();
        match token.to_ascii_lowercase().as_str() {
            "alt" => mods |= MOD_ALT,
            "ctrl" | "control" => mods |= MOD_CONTROL,
            "shift" => mods |= MOD_SHIFT,
            "win" | "meta" => mods |= MOD_WIN,
            other if other.len() == 1 => {
                key = Some(other.chars().next().unwrap().to_ascii_uppercase() as u32);
            }
            other if other.starts_with('f') => {
                if let Ok(n) = other[1..].parse::<u32>() {
                    if (1..=24).contains(&n) {
                        key = Some(0x70 + n - 1);
                    }
                }
            }
            _ => {}
        }
    }
    key.map(|k| (mods, k))
}

pub fn register_all(hwnd: HWND, hotkeys: &HotkeySettings) -> Vec<String> {
    unregister_all(hwnd);
    let pairs = [
        (HK_CAPTURE, hotkeys.toggle_capture.as_str()),
        (HK_OVERLAY, hotkeys.toggle_overlay.as_str()),
        (HK_FORCE, hotkeys.force_translate.as_str()),
        (HK_SPEAK, hotkeys.speak.as_str()),
        (HK_HISTORY, hotkeys.toggle_history.as_str()),
    ];
    let mut conflicts = Vec::new();
    for (id, spec) in pairs {
        if spec.trim().is_empty() {
            continue;
        }
        if let Some((mods, vk)) = parse_hotkey(spec) {
            let ok = unsafe { RegisterHotKey(hwnd, id, mods, vk) };
            if ok.is_err() {
                conflicts.push(spec.to_string());
            }
        } else {
            conflicts.push(spec.to_string());
        }
    }
    conflicts
}

pub fn unregister_all(hwnd: HWND) {
    unsafe {
        for id in [HK_CAPTURE, HK_OVERLAY, HK_FORCE, HK_SPEAK, HK_HISTORY] {
            let _ = UnregisterHotKey(hwnd, id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_alt_letter() {
        let (mods, vk) = parse_hotkey("Alt+T").unwrap();
        assert!(mods.0 & MOD_ALT.0 != 0);
        assert_eq!(vk, b'T' as u32);
    }
}
