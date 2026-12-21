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
    GdipCreateBitmapFromScan0, GdipCreateFont, GdipCreateFontFamilyFromName, GdipCreateSolidFill,
    GdipDeleteBrush, GdipDeleteFont, GdipDeleteFontFamily, GdipDeleteGraphics, GdipDisposeImage,
    GdipDrawString, GdipFillRectangleI, GdipFlush, GdipGetImageGraphicsContext,
    GdipSetSmoothingMode, GdipSetTextRenderingHint, GdiplusStartup, FlushIntentionSync,
    GdiplusStartupInput, RectF, SmoothingModeAntiAlias, TextRenderingHintAntiAlias, UnitPixel,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, GetWindowLongPtrW, GetWindowRect, LoadCursorW, RegisterClassW,
    SetWindowLongPtrW, SetWindowPos, ShowWindow, UpdateLayeredWindow, CS_HREDRAW, CS_VREDRAW,
    GWLP_USERDATA, HWND_TOPMOST, IDC_ARROW, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE,
    SWP_NOSIZE, SWP_NOZORDER, SW_HIDE, SW_SHOWNOACTIVATE, ULW_ALPHA, WM_ERASEBKGND, WM_LBUTTONDOWN,
    WM_LBUTTONUP, WM_MOUSEMOVE, WM_PAINT, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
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
    last: POINT,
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

pub fn create(
    instance: windows::Win32::Foundation::HINSTANCE,
    settings: &OverlaySettings,
) -> OverlayWindow {
    startup_gdiplus();
    let width = settings.width.round().clamp(240.0, 1600.0) as i32;
    let height = 96;
    unsafe {
        let hwnd = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT,
            CLASS,
            windows::core::w!("GalTranslator 叠加层"),
            WS_POPUP,
            200,
            600,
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
            last: POINT::default(),
        });
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, Box::into_raw(state) as isize);
        apply_lock(hwnd, settings.locked);
        render(hwnd);
        // Stay hidden until there is source/translated text, matching the original overlay.
        let _ = ShowWindow(hwnd, SW_HIDE);
        OverlayWindow { hwnd }
    }
}

pub fn apply_lock(hwnd: HWND, locked: bool) {
    unsafe {
        let mut ex =
            GetWindowLongPtrW(hwnd, windows::Win32::UI::WindowsAndMessaging::GWL_EXSTYLE) as u32;
        if locked {
            ex |= WS_EX_TRANSPARENT.0;
        } else {
            ex &= !WS_EX_TRANSPARENT.0;
        }
        SetWindowLongPtrW(
            hwnd,
            windows::Win32::UI::WindowsAndMessaging::GWL_EXSTYLE,
            ex as isize,
        );
        let _ = SetWindowPos(
            hwnd,
            HWND_TOPMOST,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
        );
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
        render(hwnd);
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
    let px = x + ((width - overlay_w) / 2).max(0);
    let py = y + height - overlay_h - ((height as f64) * 0.06).round() as i32;
    unsafe {
        let _ = SetWindowPos(
            hwnd,
            HWND_TOPMOST,
            px.max(x),
            py.max(y),
            0,
            0,
            SWP_NOSIZE | SWP_NOACTIVATE,
        );
    }
}

fn render(hwnd: HWND) {
    unsafe {
        let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut OverlayState;
        if ptr.is_null() {
            return;
        }
        let state = &*ptr;
        let width = state.settings.width.round().clamp(240.0, 1600.0) as i32;
        let mut height = 28;
        if state.settings.show_source && !state.source.is_empty() {
            height += 24 + (state.source.lines().count() as i32 * 18);
        }
        let translated_lines = if state.translated.is_empty() {
            1
        } else {
            state.translated.lines().count() as i32
        };
        height += translated_lines * (state.settings.font_size as i32 + 10) + 16;
        height = height.clamp(72, 420);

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

        if !draw_gdiplus(bits as *mut u8, width, height, state) {
            draw_gdi_fallback(mem, width, height, state, pixels);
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

fn draw_gdiplus(bits: *mut u8, width: i32, height: i32, state: &OverlayState) -> bool {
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

        let family_name = wide("Microsoft YaHei UI");
        let mut family = std::ptr::null_mut();
        let _ = GdipCreateFontFamilyFromName(
            PCWSTR(family_name.as_ptr()),
            std::ptr::null_mut(),
            &mut family,
        );

        let mut y = 12.0f32;
        if state.settings.show_source && !state.source.is_empty() {
            let mut font = std::ptr::null_mut();
            let _ = GdipCreateFont(family, 13.0, 0, UnitPixel, &mut font);
            let mut text_brush = std::ptr::null_mut();
            let _ = GdipCreateSolidFill(0xFFC9D0DC, &mut text_brush);
            let layout = RectF {
                X: 16.0,
                Y: y,
                Width: (width - 32) as f32,
                Height: 48.0,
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
            y += 36.0;
        }

        let translated = if state.translated.is_empty() {
            " "
        } else {
            state.translated.as_str()
        };
        let mut font = std::ptr::null_mut();
        let _ = GdipCreateFont(
            family,
            state.settings.font_size as f32,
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
            Height: (height as f32) - y - 8.0,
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

fn draw_gdi_fallback(hdc: HDC, width: i32, height: i32, state: &OverlayState, pixels: &mut [u8]) {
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
        let mut y = 10;
        if state.settings.show_source && !state.source.is_empty() {
            SetTextColor(hdc, COLORREF(0x00DCD0C9));
            let mut text = wide(&state.source);
            let mut layout = RECT {
                left: 16,
                top: y,
                right: width - 16,
                bottom: y + 40,
            };
            DrawTextW(
                hdc,
                &mut text,
                &mut layout,
                DT_LEFT | DT_WORDBREAK | DT_NOPREFIX,
            );
            y += 36;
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
    // GDI writes BGR with alpha 0; force an opaque-enough premultiplied backdrop.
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
                (&mut *ptr).dragging = true;
                (&mut *ptr).last = POINT {
                    x: (lparam.0 & 0xFFFF) as i16 as i32,
                    y: ((lparam.0 >> 16) & 0xFFFF) as i16 as i32,
                };
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            if !ptr.is_null() && (&mut *ptr).dragging {
                let x = (lparam.0 & 0xFFFF) as i16 as i32;
                let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
                let dx = x - (&mut *ptr).last.x;
                let dy = y - (&mut *ptr).last.y;
                let mut rect = RECT::default();
                let _ = GetWindowRect(hwnd, &mut rect);
                let _ = SetWindowPos(
                    hwnd,
                    HWND_TOPMOST,
                    rect.left + dx,
                    rect.top + dy,
                    0,
                    0,
                    SWP_NOSIZE | SWP_NOACTIVATE,
                );
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            if !ptr.is_null() {
                (&mut *ptr).dragging = false;
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}
