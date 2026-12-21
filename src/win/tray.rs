use super::wide::wide;
use windows::Win32::Foundation::{HWND, LPARAM, POINT, WPARAM};
use windows::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, DestroyMenu, GetCursorPos, LoadIconW, SetForegroundWindow,
    TrackPopupMenu, IDI_APPLICATION, MF_SEPARATOR, MF_STRING, TPM_BOTTOMALIGN, TPM_LEFTALIGN,
    WM_APP, WM_LBUTTONDBLCLK, WM_RBUTTONUP,
};

pub const TRAY_MSG: u32 = WM_APP + 20;
pub const TRAY_SHOW: usize = 4001;
pub const TRAY_CAPTURE: usize = 4002;
pub const TRAY_OVERLAY: usize = 4003;
pub const TRAY_QUIT: usize = 4004;

pub fn add(hwnd: HWND) {
    unsafe {
        let mut data = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: 1,
            uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
            uCallbackMessage: TRAY_MSG,
            hIcon: LoadIconW(None, IDI_APPLICATION).unwrap_or_default(),
            ..Default::default()
        };
        let tip = wide("GalTranslator 双语翻译器");
        for (i, ch) in tip.iter().take(data.szTip.len() - 1).enumerate() {
            data.szTip[i] = *ch;
        }
        let _ = Shell_NotifyIconW(NIM_ADD, &data);
    }
}

pub fn remove(hwnd: HWND) {
    unsafe {
        let data = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: 1,
            ..Default::default()
        };
        let _ = Shell_NotifyIconW(NIM_DELETE, &data);
    }
}

pub fn handle(hwnd: HWND, lparam: LPARAM) -> Option<usize> {
    let event = lparam.0 as u32;
    if event == WM_LBUTTONDBLCLK {
        return Some(TRAY_SHOW);
    }
    if event == WM_RBUTTONUP {
        unsafe {
            let menu = CreatePopupMenu().ok()?;
            let show = wide("显示面板");
            let cap = wide("开始/停止识别");
            let ov = wide("显示/隐藏叠加层");
            let quit = wide("退出");
            let _ = AppendMenuW(
                menu,
                MF_STRING,
                TRAY_SHOW,
                windows::core::PCWSTR(show.as_ptr()),
            );
            let _ = AppendMenuW(
                menu,
                MF_STRING,
                TRAY_CAPTURE,
                windows::core::PCWSTR(cap.as_ptr()),
            );
            let _ = AppendMenuW(
                menu,
                MF_STRING,
                TRAY_OVERLAY,
                windows::core::PCWSTR(ov.as_ptr()),
            );
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, windows::core::PCWSTR::null());
            let _ = AppendMenuW(
                menu,
                MF_STRING,
                TRAY_QUIT,
                windows::core::PCWSTR(quit.as_ptr()),
            );
            let mut pt = POINT::default();
            let _ = GetCursorPos(&mut pt);
            let _ = SetForegroundWindow(hwnd);
            let _ = TrackPopupMenu(
                menu,
                TPM_LEFTALIGN | TPM_BOTTOMALIGN,
                pt.x,
                pt.y,
                0,
                hwnd,
                None,
            );
            let _ = DestroyMenu(menu);
        }
    }
    let _ = WPARAM(0);
    None
}
