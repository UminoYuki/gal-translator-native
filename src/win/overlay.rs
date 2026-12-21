use super::wide::wide;
use crate::db::settings::OverlaySettings;
use std::sync::Once;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, CreateFontW, CreateSolidBrush, DeleteDC, DeleteObject,
    DrawTextW, FillRect, GetDC, ReleaseDC, SelectObject, SetBkMode, SetTextColor, AC_SRC_ALPHA,
    AC_SRC_OVER, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, BLENDFUNCTION, CLEARTYPE_QUALITY,
    DIB_RGB_COLORS, DT_LEFT, DT_NOPREFIX, DT_WORDBREAK, HBITMAP, HDC, TRANSPARENT,
};
use windows::Win32::Graphics::GdiPlus::{
    FlushIntentionSync, GdipCreateBitmapFromScan0, GdipCreateFont, GdipCreateFontFamilyFromName,
    GdipCreatePen1, GdipCreateSolidFill, GdipDeleteBrush, GdipDeleteFont, GdipDeleteFontFamily,
    GdipDeleteGraphics, GdipDeletePen, GdipDisposeImage, GdipDrawRectangleI, GdipDrawString,
    GdipFillRectangleI, GdipFlush, GdipGetImageGraphicsContext, GdipSetSmoothingMode,
    GdipSetTextRenderingHint, GdiplusStartup, GdiplusStartupInput, RectF, SmoothingModeAntiAlias,
    TextRenderingHintAntiAlias, UnitPixel,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, GetCursorPos, GetSystemMetrics, GetWindowLongPtrW,
    GetWindowRect, LoadCursorW, RegisterClassW, SetWindowDisplayAffinity, SetWindowLongPtrW, SetWindowPos, ShowWindow,
    SystemParametersInfoW, UpdateLayeredWindow, CS_HREDRAW, CS_VREDRAW, GWLP_USERDATA,
    GWL_EXSTYLE, HWND_TOPMOST, IDC_ARROW, SM_CXSCREEN, SM_CYSCREEN, SPI_GETWORKAREA,
    SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SW_HIDE,
    SW_SHOWNOACTIVATE, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, ULW_ALPHA, WDA_EXCLUDEFROMCAPTURE, WM_CAPTURECHANGED,
    WM_ERASEBKGND, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_PAINT, WNDCLASSW, WS_EX_LAYERED,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};

const CLASS: windows::core::PCWSTR = windows::core::w!("GalTranslatorOverlay");
const PIXELFORMAT_32BPP_PARGB: i32 = 0x000E_200B;
static GDIPLUS: Once = Once::new();

pub struct OverlayWindow {
    pub hwnd: HWND,
}

struct OverlayState {
    source: String,
    translated: String,
    settings: OverlaySettings,
    dragging: bool,
    drag_cursor: POINT,
    drag_win: POINT,
    on_move: Option<Box<dyn Fn(i32, i32)>>,
}

pub fn startup_gdiplus() {
    GDIPLUS.call_once(|| unsafe {
        let mut token = 0usize;
        let input = GdiplusStartupInput {
            GdiplusVersion: 1,
            ..Default::default()
        };
        let _ = GdiplusStartup(&mut token, &input, std::ptr::null_mut());
        let _ = token;
    });
}

pub fn register(instance: windows::Win32::Foundation::HINSTANCE) {
    unsafe {
        let class = WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(wndproc),
            hInstance: instance,
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            hbrBackground: super::theme::class_background_brush(),
            lpszClassName: CLASS,
            ..Default::default()
        };
        let _ = RegisterClassW(&class);
    }
}

fn work_area() -> RECT {
    unsafe {
        let mut rc = RECT::default();
        if SystemParametersInfoW(
            SPI_GETWORKAREA,
            0,
            Some(&mut rc as *mut RECT as *mut core::ffi::c_void),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
        .is_ok()
            && rc.right > rc.left
            && rc.bottom > rc.top
        {
            return rc;
        }
        RECT {
            left: 0,
            top: 0,
            right: GetSystemMetrics(SM_CXSCREEN).max(1280),
            bottom: GetSystemMetrics(SM_CYSCREEN).max(720),
        }
    }
}

fn initial_position(settings: &OverlaySettings, width: i32, height: i32) -> (i32, i32) {
    let work = work_area();
    let work_w = (work.right - work.left).max(320);
    let work_h = (work.bottom - work.top).max(240);
    let has_saved = settings.offset_x.abs() > 0.5 || settings.offset_y.abs() > 0.5;
    let (raw_x, raw_y) = if has_saved {
        (settings.offset_x.round() as i32, settings.offset_y.round() as i32)
    } else {
        (
            work.left + ((work_w - width) / 2).max(20),
            work.bottom - height - 72,
        )
    };
    let max_x = (work.right - width.min(work_w)).max(work.left);
    let max_y = (work.bottom - height.min(work_h)).max(work.top);
    (raw_x.clamp(work.left, max_x), raw_y.clamp(work.top, max_y))
}

pub fn create(
    instance: windows::Win32::Foundation::HINSTANCE,
    settings: &OverlaySettings,
) -> OverlayWindow {
    startup_gdiplus();
    let width = settings.width.round().clamp(240.0, 1600.0) as i32;
    let height = 96;
    let (x, y) = initial_position(settings, width, height);
    unsafe {
        let hwnd = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT,
            CLASS,
            windows::core::w!("GalTranslator 叠加层"),
            WS_POPUP,
            x,
            y,
            width,
            height,
            None,
            None,
            instance,
            None,
        )
        .unwrap_or_default();
        let state = Box::new(OverlayState {
            source: String::new(),
            translated: String::new(),
            settings: settings.clone(),
            dragging: false,
            drag_cursor: POINT::default(),
            drag_win: POINT::default(),
            on_move: None,
        });
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, Box::into_raw(state) as isize);
        let _ = SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE);
        apply_lock(hwnd, settings.locked);
        render(hwnd);
        // Stay hidden until there is source/translated text, matching the original overlay.
        let _ = ShowWindow(hwnd, SW_HIDE);
        OverlayWindow { hwnd }
    }
}

pub fn set_on_move(hwnd: HWND, cb: Box<dyn Fn(i32, i32)>) {
    unsafe {
        let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut OverlayState;
        if !ptr.is_null() {
            (&mut *ptr).on_move = Some(cb);
        }
    }
}

pub fn apply_lock(hwnd: HWND, locked: bool) {
    unsafe {
        let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut OverlayState;
        if !ptr.is_null() {
            (&mut *ptr).settings.locked = locked;
            if locked {
                (&mut *ptr).dragging = false;
            }
        }
        let mut ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
        if locked {
            ex |= WS_EX_TRANSPARENT.0;
        } else {
            ex &= !WS_EX_TRANSPARENT.0;
        }
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex as isize);
        let _ = SetWindowPos(
            hwnd,
            HWND_TOPMOST,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
        );
        render(hwnd);
    }
}

pub fn set_visible(hwnd: HWND, visible: bool) {
    unsafe {
        let _ = ShowWindow(hwnd, if visible { SW_SHOWNOACTIVATE } else { SW_HIDE });
        if visible {
            render(hwnd);
        }
    }
}

pub fn update_text(hwnd: HWND, source: &str, translated: &str, settings: &OverlaySettings) {
    unsafe {
        let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut OverlayState;
        if ptr.is_null() {
            return;
        }
        (&mut *ptr).source = source.to_string();
        (&mut *ptr).translated = translated.to_string();
        (&mut *ptr).settings = settings.clone();
        apply_lock(hwnd, settings.locked);
        let has_text = !source.trim().is_empty() || !translated.trim().is_empty();
        if settings.visible && settings.enabled && has_text {
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        } else if !has_text {
            let _ = ShowWindow(hwnd, SW_HIDE);
        }
    }
}

pub fn follow_rect(
    hwnd: HWND,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    overlay_w: i32,
    overlay_h: i32,
) {
    unsafe {
        let mut rc = RECT::default();
        let (cur_w, cur_h) = if GetWindowRect(hwnd, &mut rc).is_ok()
            && (rc.right - rc.left) > 40
            && (rc.bottom - rc.top) > 40
        {
            (rc.right - rc.left, rc.bottom - rc.top)
        } else {
            (overlay_w.max(560), overlay_h.max(110))
        };
        let wa = work_area();
        let max_x = (wa.right - cur_w - 8).max(wa.left + 8);
        let px = (x + (width - cur_w) / 2).clamp(wa.left + 8, max_x);
        // Prefer docking right below the game window so it never covers game UI;
        // if the game window reaches the bottom of the screen, align cleanly inside its bottom edge.
        let below_y = y + height + 8;
        let py = if below_y + cur_h <= wa.bottom - 4 {
            below_y
        } else {
            (y + height - cur_h - 14).clamp(wa.top + 8, (wa.bottom - cur_h - 8).max(wa.top + 8))
        };
        let _ = SetWindowPos(
            hwnd,
            HWND_TOPMOST,
            px,
            py,
            0,
            0,
            SWP_NOSIZE | SWP_NOACTIVATE,
        );
    }
}

fn estimate_wrapped_lines(text: &str, max_px: f32, font_px: f32) -> i32 {
    if text.is_empty() || max_px <= 1.0 || font_px <= 1.0 {
        return 1;
    }
    let mut total = 0i32;
    for raw_line in text.split('\n') {
        let mut line_px = 0.0f32;
        for ch in raw_line.chars() {
            let w = if ch.is_ascii() {
                font_px * 0.58
            } else {
                font_px * 1.02
            };
            line_px += w;
        }
        let wrapped = ((line_px / max_px).ceil() as i32).max(1);
        total += wrapped;
    }
    total.max(1)
}

fn compute_layout(state: &OverlayState, width: i32) -> (i32, i32, i32) {
    let avail_w = (width - 32).max(120) as f32;
    let source_h = if state.settings.show_source && !state.source.trim().is_empty() {
        let lines = estimate_wrapped_lines(&state.source, avail_w, 13.0).clamp(1, 4);
        lines * 18 + 6
    } else {
        0
    };
    let font_px = state.settings.font_size.clamp(12.0, 48.0) as f32;
    let translated_lines = if state.translated.trim().is_empty() {
        1
    } else {
        estimate_wrapped_lines(&state.translated, avail_w, font_px).clamp(1, 10)
    };
    let trans_line_h = (font_px * 1.48).ceil() as i32;
    let translated_h = translated_lines * trans_line_h + 8;
    let gap = if source_h > 0 { 8 } else { 0 };
    let total_h = (12 + source_h + gap + translated_h + 14).clamp(72, 520);
    (source_h, gap, total_h)
}

fn render(hwnd: HWND) {
    unsafe {
        let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut OverlayState;
        if ptr.is_null() {
            return;
        }
        let state = &*ptr;
        let width = state.settings.width.round().clamp(240.0, 1600.0) as i32;
        let (source_h, gap, height) = compute_layout(state, width);

        let screen = GetDC(HWND::default());
        let mem = CreateCompatibleDC(screen);
        let info = BITMAPINFO {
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
        let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
        let hbmp = CreateDIBSection(mem, &info, DIB_RGB_COLORS, &mut bits, None, 0)
            .unwrap_or(HBITMAP::default());
        if hbmp.0.is_null() || bits.is_null() {
            let _ = DeleteDC(mem);
            ReleaseDC(HWND::default(), screen);
            return;
        }
        let old = SelectObject(mem, hbmp);
        let pixels = std::slice::from_raw_parts_mut(bits as *mut u8, (width * height * 4) as usize);
        pixels.fill(0);

        if !draw_gdiplus(bits as *mut u8, width, height, source_h, gap, state) {
            draw_gdi_fallback(mem, width, height, source_h, gap, state, pixels);
        }

        let pt_src = POINT { x: 0, y: 0 };
        let size = SIZE {
            cx: width,
            cy: height,
        };
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: (state.settings.opacity.clamp(0.2, 1.0) * 255.0) as u8,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        let mut rect = RECT::default();
        let _ = GetWindowRect(hwnd, &mut rect);
        let dst = POINT {
            x: rect.left,
            y: rect.top,
        };
        let _ = UpdateLayeredWindow(
            hwnd,
            screen,
            Some(&dst),
            Some(&size),
            mem,
            Some(&pt_src),
            COLORREF(0),
            Some(&blend),
            ULW_ALPHA,
        );

        SelectObject(mem, old);
        let _ = DeleteObject(hbmp);
        let _ = DeleteDC(mem);
        ReleaseDC(HWND::default(), screen);
    }
}

fn draw_gdiplus(
    bits: *mut u8,
    width: i32,
    height: i32,
    source_h: i32,
    gap: i32,
    state: &OverlayState,
) -> bool {
    startup_gdiplus();
    unsafe {
        let mut bitmap = std::ptr::null_mut();
        let status = GdipCreateBitmapFromScan0(
            width,
            height,
            width * 4,
            PIXELFORMAT_32BPP_PARGB,
            Some(bits as *const u8),
            &mut bitmap,
        );
        if status.0 != 0 || bitmap.is_null() {
            return false;
        }
        let mut graphics = std::ptr::null_mut();
        let status = GdipGetImageGraphicsContext(bitmap as *mut _, &mut graphics);
        if status.0 != 0 || graphics.is_null() {
            let _ = GdipDisposeImage(bitmap as *mut _);
            return false;
        }
        let _ = GdipSetSmoothingMode(graphics, SmoothingModeAntiAlias);
        let _ = GdipSetTextRenderingHint(graphics, TextRenderingHintAntiAlias);

        let mut brush = std::ptr::null_mut();
        let _ = GdipCreateSolidFill(0xE61C2433, &mut brush);
        let _ = GdipFillRectangleI(graphics, brush as *mut _, 0, 0, width, height);
        let _ = GdipDeleteBrush(brush as *mut _);

        let border_color = if state.settings.locked {
            0x55475569
        } else {
            0xCC60A5FA
        };
        let mut pen = std::ptr::null_mut();
        let _ = GdipCreatePen1(
            border_color,
            if state.settings.locked { 1.0 } else { 2.0 },
            UnitPixel,
            &mut pen,
        );
        if !pen.is_null() {
            let _ = GdipDrawRectangleI(graphics, pen, 0, 0, width - 1, height - 1);
            let _ = GdipDeletePen(pen);
        }

        let family_name = wide("Microsoft YaHei UI");
        let mut family = std::ptr::null_mut();
        let _ = GdipCreateFontFamilyFromName(
            PCWSTR(family_name.as_ptr()),
            std::ptr::null_mut(),
            &mut family,
        );

        let mut y = 12.0f32;
        if source_h > 0 {
            let mut font = std::ptr::null_mut();
            let _ = GdipCreateFont(family, 13.0, 0, UnitPixel, &mut font);
            let mut text_brush = std::ptr::null_mut();
            let _ = GdipCreateSolidFill(0xFFB8C4D8, &mut text_brush);
            let layout = RectF {
                X: 16.0,
                Y: y,
                Width: (width - 32) as f32,
                Height: source_h as f32,
            };
            let text = wide(&state.source);
            let _ = GdipDrawString(
                graphics,
                PCWSTR(text.as_ptr()),
                -1,
                font,
                &layout,
                std::ptr::null_mut(),
                text_brush as *mut _,
            );
            let _ = GdipDeleteBrush(text_brush as *mut _);
            let _ = GdipDeleteFont(font);
            y += (source_h + gap) as f32;
        }

        let translated = if state.translated.is_empty() {
            if state.settings.locked {
                " "
            } else {
                "叠加层已解锁：按住此处拖动位置，放好后点「锁定叠加层」"
            }
        } else {
            state.translated.as_str()
        };
        let mut font = std::ptr::null_mut();
        let _ = GdipCreateFont(
            family,
            state.settings.font_size.clamp(12.0, 48.0) as f32,
            1,
            UnitPixel,
            &mut font,
        );
        let mut text_brush = std::ptr::null_mut();
        let _ = GdipCreateSolidFill(0xFFF2F5FA, &mut text_brush);
        let layout = RectF {
            X: 16.0,
            Y: y,
            Width: (width - 32) as f32,
            Height: ((height as f32) - y - 10.0).max(20.0),
        };
        let text = wide(translated);
        let _ = GdipDrawString(
            graphics,
            PCWSTR(text.as_ptr()),
            -1,
            font,
            &layout,
            std::ptr::null_mut(),
            text_brush as *mut _,
        );
        let _ = GdipDeleteBrush(text_brush as *mut _);
        let _ = GdipDeleteFont(font);
        let _ = GdipDeleteFontFamily(family);
        let _ = GdipFlush(graphics, FlushIntentionSync);
        let _ = GdipDeleteGraphics(graphics);
        let _ = GdipDisposeImage(bitmap as *mut _);
        true
    }
}

fn draw_gdi_fallback(
    hdc: HDC,
    width: i32,
    height: i32,
    source_h: i32,
    gap: i32,
    state: &OverlayState,
    pixels: &mut [u8],
) {
    unsafe {
        let brush = CreateSolidBrush(COLORREF(0x0033241C));
        let rc = RECT {
            left: 0,
            top: 0,
            right: width,
            bottom: height,
        };
        FillRect(hdc, &rc, brush);
        let _ = DeleteObject(brush);
        SetBkMode(hdc, TRANSPARENT);
        let font = CreateFontW(
            -(state.settings.font_size as i32),
            0,
            0,
            0,
            600,
            0,
            0,
            0,
            134,
            0,
            0,
            CLEARTYPE_QUALITY.0 as u32,
            0,
            windows::core::w!("Microsoft YaHei UI"),
        );
        let old = SelectObject(hdc, font);
        let mut y = 12;
        if source_h > 0 {
            SetTextColor(hdc, COLORREF(0x00D8C4B8));
            let mut text = wide(&state.source);
            let mut layout = RECT {
                left: 16,
                top: y,
                right: width - 16,
                bottom: y + source_h,
            };
            DrawTextW(
                hdc,
                &mut text,
                &mut layout,
                DT_LEFT | DT_WORDBREAK | DT_NOPREFIX,
            );
            y += source_h + gap;
        }
        SetTextColor(hdc, COLORREF(0x00FAF5F2));
        let shown = if state.translated.is_empty() {
            " "
        } else {
            state.translated.as_str()
        };
        let mut text = wide(shown);
        let mut layout = RECT {
            left: 16,
            top: y,
            right: width - 16,
            bottom: height - 8,
        };
        DrawTextW(
            hdc,
            &mut text,
            &mut layout,
            DT_LEFT | DT_WORDBREAK | DT_NOPREFIX,
        );
        SelectObject(hdc, old);
        let _ = DeleteObject(font);
    }
    for px in pixels.chunks_exact_mut(4) {
        if px[3] == 0 {
            let a = 0xE6u16;
            px[0] = ((px[0] as u16 * a) / 255) as u8;
            px[1] = ((px[1] as u16 * a) / 255) as u8;
            px[2] = ((px[2] as u16 * a) / 255) as u8;
            px[3] = 0xE6;
        }
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut OverlayState;
    match msg {
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            let mut ps = windows::Win32::Graphics::Gdi::PAINTSTRUCT::default();
            let _ = windows::Win32::Graphics::Gdi::BeginPaint(hwnd, &mut ps);
            let _ = windows::Win32::Graphics::Gdi::EndPaint(hwnd, &ps);
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            if !ptr.is_null() && !(&mut *ptr).settings.locked {
                let mut cur = POINT::default();
                let _ = GetCursorPos(&mut cur);
                let mut rect = RECT::default();
                let _ = GetWindowRect(hwnd, &mut rect);
                (&mut *ptr).dragging = true;
                (&mut *ptr).drag_cursor = cur;
                (&mut *ptr).drag_win = POINT {
                    x: rect.left,
                    y: rect.top,
                };
                SetCapture(hwnd);
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            if !ptr.is_null() && (&mut *ptr).dragging {
                let mut cur = POINT::default();
                let _ = GetCursorPos(&mut cur);
                let dx = cur.x - (&*ptr).drag_cursor.x;
                let dy = cur.y - (&*ptr).drag_cursor.y;
                let new_x = (&*ptr).drag_win.x + dx;
                let new_y = (&*ptr).drag_win.y + dy;
                let _ = SetWindowPos(
                    hwnd,
                    HWND_TOPMOST,
                    new_x,
                    new_y,
                    0,
                    0,
                    SWP_NOSIZE | SWP_NOACTIVATE,
                );
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            if !ptr.is_null() && (&*ptr).dragging {
                (&mut *ptr).dragging = false;
                let _ = ReleaseCapture();
                let mut rect = RECT::default();
                let _ = GetWindowRect(hwnd, &mut rect);
                if let Some(cb) = &(&*ptr).on_move {
                    cb(rect.left, rect.top);
                }
            }
            LRESULT(0)
        }
        WM_CAPTURECHANGED => {
            if !ptr.is_null() {
                (&mut *ptr).dragging = false;
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}
