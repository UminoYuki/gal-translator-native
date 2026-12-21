use crate::db::settings::TextBounds;
use crate::error::{AppError, Result};
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_EXTENDED_FRAME_BOUNDS};
use windows::Win32::Graphics::Gdi::{
    BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, GetDC, GetDIBits,
    ReleaseDC, SelectObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, SRCCOPY,
};
use windows::Win32::Storage::Xps::{PrintWindow, PRINT_WINDOW_FLAGS};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetForegroundWindow, GetWindowRect, GetWindowTextLengthW, GetWindowTextW,
    IsWindowVisible,
};

#[derive(Clone, Debug)]
pub struct WindowInfo {
    pub handle: isize,
    pub title: String,
    pub rect: TextBounds,
}

pub fn foreground_handle() -> isize {
    unsafe { GetForegroundWindow().0 as isize }
}

pub fn window_rect(handle: isize) -> Option<TextBounds> {
    if handle == 0 {
        return None;
    }
    unsafe {
        let hwnd = HWND(handle as *mut _);
        let mut rect = RECT::default();
        let dwm_ok = DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            &mut rect as *mut RECT as *mut _,
            std::mem::size_of::<RECT>() as u32,
        )
        .is_ok();
        if !dwm_ok && GetWindowRect(hwnd, &mut rect).is_err() {
            return None;
        }
        let width = (rect.right - rect.left) as f64;
        let height = (rect.bottom - rect.top) as f64;
        if width < 8.0 || height < 8.0 {
            return None;
        }
        Some(TextBounds {
            x: rect.left as f64,
            y: rect.top as f64,
            width,
            height,
        })
    }
}

pub fn bottom_thirty_percent(rect: &TextBounds) -> TextBounds {
    let height = (rect.height * 0.3).round().max(60.0);
    TextBounds {
        x: rect.x,
        y: rect.y + rect.height - height,
        width: rect.width,
        height,
    }
}

pub fn list_windows() -> Vec<WindowInfo> {
    let mut out: Vec<WindowInfo> = Vec::new();
    unsafe {
        let _ = EnumWindows(
            Some(enum_proc),
            windows::Win32::Foundation::LPARAM(&mut out as *mut _ as isize),
        );
    }
    out
}

unsafe extern "system" fn enum_proc(
    hwnd: HWND,
    lparam: windows::Win32::Foundation::LPARAM,
) -> windows::Win32::Foundation::BOOL {
    let list = &mut *(lparam.0 as *mut Vec<WindowInfo>);
    if !IsWindowVisible(hwnd).as_bool() {
        return true.into();
    }
    let len = GetWindowTextLengthW(hwnd);
    if len <= 0 {
        return true.into();
    }
    let mut buf = vec![0u16; (len + 1) as usize];
    let read = GetWindowTextW(hwnd, &mut buf);
    let title = String::from_utf16_lossy(&buf[..read as usize]);
    if title.trim().is_empty() {
        return true.into();
    }
    if let Some(rect) = window_rect(hwnd.0 as isize) {
        if rect.width >= 80.0 && rect.height >= 60.0 {
            list.push(WindowInfo {
                handle: hwnd.0 as isize,
                title,
                rect,
            });
        }
    }
    true.into()
}

pub struct Frame {
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
}

pub fn grab_region(region: &TextBounds) -> Result<Frame> {
    let x = region.x.round() as i32;
    let y = region.y.round() as i32;
    let width = region.width.round().max(8.0) as i32;
    let height = region.height.round().max(8.0) as i32;
    unsafe { grab_screen(x, y, width, height) }
}

unsafe fn grab_screen(x: i32, y: i32, width: i32, height: i32) -> Result<Frame> {
    let hdc_screen = GetDC(HWND::default());
    if hdc_screen.0.is_null() {
        return Err(AppError::new("无法获取屏幕 DC"));
    }
    let hdc_mem = CreateCompatibleDC(hdc_screen);
    let hbmp = CreateCompatibleBitmap(hdc_screen, width, height);
    let old = SelectObject(hdc_mem, hbmp);
    let ok = BitBlt(hdc_mem, 0, 0, width, height, hdc_screen, x, y, SRCCOPY);
    let mut info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            biHeight: -height,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0 as u32,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bgra = vec![0u8; (width * height * 4) as usize];
    let got = GetDIBits(
        hdc_mem,
        hbmp,
        0,
        height as u32,
        Some(bgra.as_mut_ptr() as *mut _),
        &mut info,
        DIB_RGB_COLORS,
    );
    SelectObject(hdc_mem, old);
    let _ = DeleteObject(hbmp);
    let _ = DeleteDC(hdc_mem);
    ReleaseDC(HWND::default(), hdc_screen);
    if ok.is_err() || got == 0 {
        return Err(AppError::new("截屏失败"));
    }
    Ok(Frame {
        width: width as u32,
        height: height as u32,
        bgra,
    })
}

/// Optional PrintWindow path for occluded game windows.
pub fn grab_window(handle: isize) -> Result<Frame> {
    let rect = window_rect(handle).ok_or_else(|| AppError::new("无法读取窗口矩形"))?;
    unsafe {
        let hwnd = HWND(handle as *mut _);
        let width = rect.width.round() as i32;
        let height = rect.height.round() as i32;
        let hdc_screen = GetDC(HWND::default());
        let hdc_mem = CreateCompatibleDC(hdc_screen);
        let hbmp = CreateCompatibleBitmap(hdc_screen, width, height);
        let old = SelectObject(hdc_mem, hbmp);
        let printed = PrintWindow(hwnd, hdc_mem, PRINT_WINDOW_FLAGS(2));
        if !printed.as_bool() {
            SelectObject(hdc_mem, old);
            let _ = DeleteObject(hbmp);
            let _ = DeleteDC(hdc_mem);
            ReleaseDC(HWND::default(), hdc_screen);
            return grab_region(&rect);
        }
        let mut info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                biHeight: -height,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0 as u32,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bgra = vec![0u8; (width * height * 4) as usize];
        let _ = GetDIBits(
            hdc_mem,
            hbmp,
            0,
            height as u32,
            Some(bgra.as_mut_ptr() as *mut _),
            &mut info,
            DIB_RGB_COLORS,
        );
        SelectObject(hdc_mem, old);
        let _ = DeleteObject(hbmp);
        let _ = DeleteDC(hdc_mem);
        ReleaseDC(HWND::default(), hdc_screen);
        Ok(Frame {
            width: width as u32,
            height: height as u32,
            bgra,
        })
    }
}

/// 2D sampled fingerprint across the whole frame. Identical frames skip OCR
/// only after the stabilizer has settled.
pub fn fingerprint(frame: &Frame) -> u64 {
    crate::framehash::fingerprint_bgra(frame.width, frame.height, &frame.bgra)
}
