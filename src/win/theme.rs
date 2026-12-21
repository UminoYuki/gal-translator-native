use super::wide::send_msg;
use std::sync::OnceLock;
use windows::Win32::Foundation::{COLORREF, HWND};
use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_USE_IMMERSIVE_DARK_MODE};
use windows::Win32::Graphics::Gdi::{
    CreateFontW, CreatePen, CreateSolidBrush, DeleteObject, GetStockObject, SelectObject, SetBkColor,
    SetBkMode, SetTextColor, CLEARTYPE_QUALITY, DEFAULT_GUI_FONT, HBRUSH, HDC, HFONT, PS_SOLID,
    TRANSPARENT,
};
use windows::Win32::UI::WindowsAndMessaging::WM_SETFONT;

pub const BG: COLORREF = COLORREF(0x002C201C); // #1C202C BGR
pub const SURFACE: COLORREF = COLORREF(0x003C2C26);
pub const FIELD: COLORREF = COLORREF(0x0048362E);
pub const TEXT: COLORREF = COLORREF(0x00ECE4DC);
pub const TEXT_DIM: COLORREF = COLORREF(0x00B5A39A);
pub const ACCENT: COLORREF = COLORREF(0x00DC8C78);
pub const BORDER: COLORREF = COLORREF(0x0050443C);

const GB2312_CHARSET: u32 = 134;

static CLASS_BRUSH: OnceLock<isize> = OnceLock::new();

pub fn class_background_brush() -> HBRUSH {
    let raw = *CLASS_BRUSH.get_or_init(|| unsafe { CreateSolidBrush(BG).0 as isize });
    HBRUSH(raw as *mut _)
}

pub struct Theme {
    pub bg: HBRUSH,
    pub surface: HBRUSH,
    pub field: HBRUSH,
    pub font: HFONT,
    pub font_small: HFONT,
    pub font_title: HFONT,
}

impl Theme {
    pub fn new() -> Self {
        unsafe {
            let font = yahei(-16, 400);
            let font_small = yahei(-13, 400);
            let font_title = yahei(-22, 600);
            Self {
                bg: CreateSolidBrush(BG),
                surface: CreateSolidBrush(SURFACE),
                field: CreateSolidBrush(FIELD),
                font: if font.0.is_null() {
                    HFONT(GetStockObject(DEFAULT_GUI_FONT).0)
                } else {
                    font
                },
                font_small: if font_small.0.is_null() {
                    HFONT(GetStockObject(DEFAULT_GUI_FONT).0)
                } else {
                    font_small
                },
                font_title: if font_title.0.is_null() {
                    HFONT(GetStockObject(DEFAULT_GUI_FONT).0)
                } else {
                    font_title
                },
            }
        }
    }

    pub fn apply_font(&self, hwnd: HWND) {
        unsafe {
            send_msg(hwnd, WM_SETFONT, self.font.0 as usize, 1);
        }
    }

    pub fn apply_small_font(&self, hwnd: HWND) {
        unsafe {
            send_msg(hwnd, WM_SETFONT, self.font_small.0 as usize, 1);
        }
    }

    pub fn apply_title_font(&self, hwnd: HWND) {
        unsafe {
            send_msg(hwnd, WM_SETFONT, self.font_title.0 as usize, 1);
        }
    }
}

impl Drop for Theme {
    fn drop(&mut self) {
        unsafe {
            let _ = DeleteObject(self.bg);
            let _ = DeleteObject(self.surface);
            let _ = DeleteObject(self.field);
            let _ = DeleteObject(self.font);
            let _ = DeleteObject(self.font_small);
            let _ = DeleteObject(self.font_title);
        }
    }
}

unsafe fn yahei(height: i32, weight: i32) -> HFONT {
    CreateFontW(
        height,
        0,
        0,
        0,
        weight,
        0,
        0,
        0,
        GB2312_CHARSET,
        0,
        0,
        CLEARTYPE_QUALITY.0 as u32,
        0,
        windows::core::w!("Microsoft YaHei UI"),
    )
}

pub fn paint_ctl_colors(hdc: HDC, field: bool) -> isize {
    unsafe {
        SetTextColor(hdc, TEXT);
        SetBkMode(hdc, TRANSPARENT);
        if field {
            SetBkColor(hdc, FIELD);
        } else {
            SetBkColor(hdc, BG);
        }
    }
    0
}

pub fn paint_label_colors(hdc: HDC) {
    unsafe {
        SetTextColor(hdc, TEXT_DIM);
        SetBkMode(hdc, TRANSPARENT);
        SetBkColor(hdc, BG);
    }
}

pub fn draw_nav_accent(hdc: HDC, height: i32) {
    unsafe {
        let pen = CreatePen(PS_SOLID, 2, ACCENT);
        let old = SelectObject(hdc, pen);
        let _ = windows::Win32::Graphics::Gdi::MoveToEx(hdc, 166, 0, None);
        let _ = windows::Win32::Graphics::Gdi::LineTo(hdc, 166, height);
        SelectObject(hdc, old);
        let _ = DeleteObject(pen);
        let border = CreatePen(PS_SOLID, 1, BORDER);
        let old = SelectObject(hdc, border);
        let _ = windows::Win32::Graphics::Gdi::MoveToEx(hdc, 168, 0, None);
        let _ = windows::Win32::Graphics::Gdi::LineTo(hdc, 168, height);
        SelectObject(hdc, old);
        let _ = DeleteObject(border);
    }
}

pub fn apply_dark_frame(hwnd: HWND) {
    unsafe {
        let enabled: i32 = 1;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            &enabled as *const i32 as *const core::ffi::c_void,
            std::mem::size_of::<i32>() as u32,
        );
    }
}
