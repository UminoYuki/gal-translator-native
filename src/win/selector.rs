use super::theme;
use super::wide::wide;
use crate::db::settings::TextBounds;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreatePen, CreateSolidBrush, DeleteObject, DrawTextW, EndPaint, FillRect,
    FrameRect, SelectObject, SetBkMode, SetTextColor, DT_CENTER, DT_SINGLELINE, DT_VCENTER,
    PAINTSTRUCT, PS_SOLID, TRANSPARENT,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{SetFocus, VK_ESCAPE, VK_RETURN};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetClientRect, GetSystemMetrics,
    GetWindowLongPtrW, LoadCursorW, RegisterClassW, SetForegroundWindow, SetLayeredWindowAttributes,
    SetWindowLongPtrW, ShowWindow, CS_HREDRAW, CS_VREDRAW, GWLP_USERDATA, IDC_CROSS, LWA_ALPHA,
    SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, SW_SHOW,
    WM_DESTROY, WM_ERASEBKGND, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_PAINT,
    WNDCLASSW, WS_EX_LAYERED, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

const CLASS: windows::core::PCWSTR = windows::core::w!("GalTranslatorSelector");

pub type RegionCallback = Box<dyn Fn(Option<TextBounds>)>;

struct SelectorState {
    origin_x: i32,
    origin_y: i32,
    start: Option<(i32, i32)>,
    current: Option<(i32, i32)>,
    dragging: bool,
    callback: Option<RegionCallback>,
}

pub fn register(instance: windows::Win32::Foundation::HINSTANCE) {
    unsafe {
        let class = WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(wndproc),
            hInstance: instance,
            hCursor: LoadCursorW(None, IDC_CROSS).unwrap_or_default(),
            hbrBackground: theme::class_background_brush(),
            lpszClassName: CLASS,
            ..Default::default()
        };
        let _ = RegisterClassW(&class);
    }
}

pub fn open(instance: windows::Win32::Foundation::HINSTANCE, callback: RegionCallback) -> HWND {
    unsafe {
        let x = GetSystemMetrics(SM_XVIRTUALSCREEN);
        let y = GetSystemMetrics(SM_YVIRTUALSCREEN);
        let w = GetSystemMetrics(SM_CXVIRTUALSCREEN);
        let h = GetSystemMetrics(SM_CYVIRTUALSCREEN);
        let state = Box::new(SelectorState {
            origin_x: x,
            origin_y: y,
            start: None,
            current: None,
            dragging: false,
            callback: Some(callback),
        });
        let hwnd = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_LAYERED,
            CLASS,
            windows::core::w!("选择识别区域"),
            WS_POPUP,
            x,
            y,
            w,
            h,
            None,
            None,
            instance,
            Some(Box::into_raw(state) as *const core::ffi::c_void),
        )
        .unwrap_or_default();
        let _ = SetLayeredWindowAttributes(hwnd, windows::Win32::Foundation::COLORREF(0), 150, LWA_ALPHA);
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
        let _ = SetFocus(hwnd);
        hwnd
    }
}

fn current_rect(state: &SelectorState) -> Option<TextBounds> {
    let (sx, sy) = state.start?;
    let (cx, cy) = state.current?;
    let x = sx.min(cx) as f64;
    let y = sy.min(cy) as f64;
    let width = (sx - cx).abs() as f64;
    let height = (sy - cy).abs() as f64;
    if width < 8.0 || height < 8.0 {
        return None;
    }
    Some(TextBounds {
        x: x + state.origin_x as f64,
        y: y + state.origin_y as f64,
        width,
        height,
    })
}

fn finish(hwnd: HWND, region: Option<TextBounds>) {
    unsafe {
        let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut SelectorState;
        if !ptr.is_null() {
            if let Some(cb) = (&mut *ptr).callback.take() {
                cb(region);
            }
        }
        let _ = DestroyWindow(hwnd);
    }
}

fn client_point(hwnd: HWND, lparam: LPARAM) -> (i32, i32) {
    let x = (lparam.0 & 0xFFFF) as i16 as i32;
    let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
    let _ = hwnd;
    (x, y)
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if msg == windows::Win32::UI::WindowsAndMessaging::WM_NCCREATE {
        let createstruct = lparam.0 as *const windows::Win32::UI::WindowsAndMessaging::CREATESTRUCTW;
        if !createstruct.is_null() {
            let ptr = (*createstruct).lpCreateParams as isize;
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, ptr);
        }
    }
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut SelectorState;
    match msg {
        WM_LBUTTONDOWN => {
            if !ptr.is_null() {
                let (x, y) = client_point(hwnd, lparam);
                (&mut *ptr).start = Some((x, y));
                (&mut *ptr).current = Some((x, y));
                (&mut *ptr).dragging = true;
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            if !ptr.is_null() && (&mut *ptr).dragging {
                let (x, y) = client_point(hwnd, lparam);
                (&mut *ptr).current = Some((x, y));
                let _ = windows::Win32::Graphics::Gdi::InvalidateRect(hwnd, None, true);
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            if !ptr.is_null() {
                (&mut *ptr).dragging = false;
                let (x, y) = client_point(hwnd, lparam);
                (&mut *ptr).current = Some((x, y));
                if let Some(rect) = current_rect(&*ptr) {
                    finish(hwnd, Some(rect));
                    return LRESULT(0);
                }
                let _ = windows::Win32::Graphics::Gdi::InvalidateRect(hwnd, None, true);
            }
            LRESULT(0)
        }
        WM_KEYDOWN => {
            if wparam.0 as u16 == VK_ESCAPE.0 {
                finish(hwnd, None);
            } else if wparam.0 as u16 == VK_RETURN.0 && !ptr.is_null() {
                finish(hwnd, current_rect(&*ptr));
            }
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let hdc = BeginPaint(hwnd, &mut ps);
            let mut client = RECT::default();
            let _ = GetClientRect(hwnd, &mut client);
            let bg = CreateSolidBrush(windows::Win32::Foundation::COLORREF(0x00201814));
            FillRect(hdc, &client, bg);
            let _ = DeleteObject(bg);
            SetBkMode(hdc, TRANSPARENT);
            SetTextColor(hdc, windows::Win32::Foundation::COLORREF(0x00ECE4DC));
            let mut hint = client;
            hint.bottom = 48;
            let mut text = wide("拖出游戏文本所在的区域 · 松开鼠标或按 Enter 确认 · Esc 取消");
            DrawTextW(
                hdc,
                &mut text,
                &mut hint,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE,
            );
            if !ptr.is_null() {
                if let (Some((sx, sy)), Some((cx, cy))) = ((&*ptr).start, (&*ptr).current) {
                    let r = RECT {
                        left: sx.min(cx),
                        top: sy.min(cy),
                        right: sx.max(cx),
                        bottom: sy.max(cy),
                    };
                    let pen = CreatePen(PS_SOLID, 2, windows::Win32::Foundation::COLORREF(0x00E8D635));
                    let old = SelectObject(hdc, pen);
                    let fill = CreateSolidBrush(windows::Win32::Foundation::COLORREF(0x00302820));
                    FrameRect(hdc, &r, fill);
                    SelectObject(hdc, old);
                    let _ = DeleteObject(pen);
                    let _ = DeleteObject(fill);
                    let mut label = wide(&format!(
                        "{} × {}",
                        (r.right - r.left).max(0),
                        (r.bottom - r.top).max(0)
                    ));
                    let mut lr = RECT {
                        left: r.left,
                        top: (r.top - 22).max(0),
                        right: r.left + 160,
                        bottom: r.top.max(22),
                    };
                    SetTextColor(hdc, windows::Win32::Foundation::COLORREF(0x00E8D635));
                    DrawTextW(hdc, &mut label, &mut lr, DT_SINGLELINE);
                }
            }
            let _ = EndPaint(hwnd, &ps);
            LRESULT(0)
        }
        WM_DESTROY => {
            if !ptr.is_null() {
                drop(Box::from_raw(ptr));
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}
