use super::theme::{self, Theme};
use super::wide::{get_text, send_msg, set_text, wide};
use crate::db::history::HistoryEntry;
use crate::timefmt::format_time;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, EndPaint, FillRect, GetStockObject, PAINTSTRUCT, DEFAULT_GUI_FONT,
};
use windows::Win32::UI::Controls::{
    InitCommonControlsEx, ICC_STANDARD_CLASSES, INITCOMMONCONTROLSEX,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, GetClientRect, GetDlgItem, GetWindowLongPtrW,
    LoadCursorW, MoveWindow, RegisterClassW, SetWindowLongPtrW, ShowWindow, CS_HREDRAW, CS_VREDRAW,
    GWLP_USERDATA, HMENU, IDC_ARROW, LBN_DBLCLK, LB_ADDSTRING, LB_RESETCONTENT, SW_HIDE, SW_SHOW,
    WINDOW_EX_STYLE, WM_CLOSE, WM_COMMAND, WM_CTLCOLOREDIT, WM_CTLCOLORLISTBOX, WM_CTLCOLORSTATIC,
    WM_DESTROY, WM_ERASEBKGND, WM_PAINT, WM_SIZE, WNDCLASSW, WS_BORDER, WS_CHILD, WS_CLIPCHILDREN,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_OVERLAPPEDWINDOW, WS_VISIBLE, WS_VSCROLL,
};

const CLASS: windows::core::PCWSTR = windows::core::w!("GalTranslatorHistory");
const ID_LIST: isize = 101;
const ID_INPUT: isize = 102;
const ID_SEND: isize = 103;
const ID_COPY: isize = 104;
const ID_RE: isize = 105;
const ID_SPEAK: isize = 106;
const ID_EXPORT: isize = 107;

pub type HistoryAction = Box<dyn Fn(HistoryCmd)>;

#[derive(Debug, Clone)]
pub enum HistoryCmd {
    Manual(String),
    Copy(i64),
    Retranslate(i64),
    Speak(i64),
    Export,
}

struct HistoryState {
    theme: Theme,
    list: HWND,
    input: HWND,
    ids: Vec<i64>,
    action: Option<HistoryAction>,
}

pub fn register(instance: windows::Win32::Foundation::HINSTANCE) {
    unsafe {
        let icc = INITCOMMONCONTROLSEX {
            dwSize: std::mem::size_of::<INITCOMMONCONTROLSEX>() as u32,
            dwICC: ICC_STANDARD_CLASSES,
        };
        let _ = InitCommonControlsEx(&icc);
        let class = WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(wndproc),
            hInstance: instance,
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            hbrBackground: theme::class_background_brush(),
            lpszClassName: CLASS,
            ..Default::default()
        };
        let _ = RegisterClassW(&class);
    }
}

pub fn create(
    instance: windows::Win32::Foundation::HINSTANCE,
    width: i32,
    height: i32,
    action: HistoryAction,
) -> HWND {
    unsafe {
        let hwnd = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            CLASS,
            windows::core::w!("GalTranslator 双语历史"),
            WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
            80,
            80,
            width.max(320),
            height.max(360),
            None,
            None,
            instance,
            None,
        )
        .unwrap_or_default();
        theme::apply_dark_frame(hwnd);
        let theme = Theme::new();
        let list = child(
            hwnd,
            instance,
            "LISTBOX",
            "",
            windows::Win32::UI::WindowsAndMessaging::WINDOW_STYLE(
                WS_CHILD.0
                    | WS_VISIBLE.0
                    | WS_VSCROLL.0
                    | WS_BORDER.0
                    | windows::Win32::UI::WindowsAndMessaging::LBS_NOTIFY as u32
                    | windows::Win32::UI::WindowsAndMessaging::LBS_HASSTRINGS as u32,
            ),
            8,
            8,
            width - 24,
            height - 120,
            ID_LIST,
        );
        let input = child(
            hwnd,
            instance,
            "EDIT",
            "",
            windows::Win32::UI::WindowsAndMessaging::WINDOW_STYLE(
                WS_CHILD.0
                    | WS_VISIBLE.0
                    | WS_BORDER.0
                    | windows::Win32::UI::WindowsAndMessaging::ES_AUTOHSCROLL as u32,
            ),
            8,
            height - 100,
            width - 90,
            26,
            ID_INPUT,
        );
        let _ = child(
            hwnd,
            instance,
            "BUTTON",
            "翻译",
            WS_CHILD | WS_VISIBLE,
            width - 76,
            height - 102,
            60,
            28,
            ID_SEND,
        );
        let _ = child(
            hwnd,
            instance,
            "BUTTON",
            "复制",
            WS_CHILD | WS_VISIBLE,
            8,
            height - 64,
            60,
            26,
            ID_COPY,
        );
        let _ = child(
            hwnd,
            instance,
            "BUTTON",
            "重译",
            WS_CHILD | WS_VISIBLE,
            74,
            height - 64,
            60,
            26,
            ID_RE,
        );
        let _ = child(
            hwnd,
            instance,
            "BUTTON",
            "朗读",
            WS_CHILD | WS_VISIBLE,
            140,
            height - 64,
            60,
            26,
            ID_SPEAK,
        );
        let _ = child(
            hwnd,
            instance,
            "BUTTON",
            "导出",
            WS_CHILD | WS_VISIBLE,
            206,
            height - 64,
            60,
            26,
            ID_EXPORT,
        );
        theme.apply_font(list);
        theme.apply_font(input);
        for id in [ID_SEND, ID_COPY, ID_RE, ID_SPEAK, ID_EXPORT] {
            if let Ok(ctrl) = GetDlgItem(hwnd, id as i32) {
                theme.apply_font(ctrl);
            }
        }
        let state = Box::new(HistoryState {
            theme,
            list,
            input,
            ids: Vec::new(),
            action: Some(action),
        });
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, Box::into_raw(state) as isize);
        layout(hwnd);
        hwnd
    }
}

unsafe fn child(
    parent: HWND,
    instance: windows::Win32::Foundation::HINSTANCE,
    class: &str,
    text: &str,
    style: windows::Win32::UI::WindowsAndMessaging::WINDOW_STYLE,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    id: isize,
) -> HWND {
    let cls = wide(class);
    let txt = wide(text);
    let hwnd = CreateWindowExW(
        WINDOW_EX_STYLE(0),
        windows::core::PCWSTR(cls.as_ptr()),
        windows::core::PCWSTR(txt.as_ptr()),
        style,
        x,
        y,
        w,
        h,
        parent,
        HMENU(id as *mut _),
        instance,
        None,
    )
    .unwrap_or_default();
    send_msg(
        hwnd,
        windows::Win32::UI::WindowsAndMessaging::WM_SETFONT,
        GetStockObject(DEFAULT_GUI_FONT).0 as usize,
        1,
    );
    hwnd
}

pub fn set_visible(hwnd: HWND, visible: bool) {
    unsafe {
        if visible {
            layout(hwnd);
            let _ = ShowWindow(hwnd, SW_SHOW);
        } else {
            let _ = ShowWindow(hwnd, SW_HIDE);
        }
    }
}

pub fn refresh(hwnd: HWND, items: &[HistoryEntry]) {
    unsafe {
        let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut HistoryState;
        if ptr.is_null() {
            return;
        }
        send_msg((&mut *ptr).list, LB_RESETCONTENT, 0, 0);
        (&mut *ptr).ids.clear();
        for item in items {
            let line = format!(
                "#{} {}  {}  |  {}",
                item.seq,
                format_time(item.created_at),
                item.source_text.replace('\n', " "),
                if item.translated_text.is_empty() {
                    "未翻译"
                } else {
                    item.translated_text.as_str()
                }
            );
            let w = wide(&line);
            send_msg((&mut *ptr).list, LB_ADDSTRING, 0, w.as_ptr() as isize);
            (&mut *ptr).ids.push(item.id);
        }
        let count = items.len() as isize;
        if count > 0 {
            send_msg(
                (&mut *ptr).list,
                windows::Win32::UI::WindowsAndMessaging::LB_SETTOPINDEX,
                (count - 1) as usize,
                0,
            );
        }
    }
}

fn selected_id(state: &HistoryState) -> Option<i64> {
    unsafe {
        let idx = send_msg(
            state.list,
            windows::Win32::UI::WindowsAndMessaging::LB_GETCURSEL,
            0,
            0,
        )
        .0;
        if idx < 0 {
            None
        } else {
            state.ids.get(idx as usize).copied()
        }
    }
}

unsafe fn layout(hwnd: HWND) {
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut HistoryState;
    let mut rc = RECT::default();
    let _ = GetClientRect(hwnd, &mut rc);
    let w = rc.right.max(280);
    let h = rc.bottom.max(240);
    let list = if ptr.is_null() {
        GetDlgItem(hwnd, ID_LIST as i32).unwrap_or_default()
    } else {
        (&mut *ptr).list
    };
    let input = if ptr.is_null() {
        GetDlgItem(hwnd, ID_INPUT as i32).unwrap_or_default()
    } else {
        (&mut *ptr).input
    };
    let _ = MoveWindow(list, 8, 8, w - 16, (h - 110).max(40), true);
    let _ = MoveWindow(input, 8, h - 92, (w - 86).max(80), 26, true);
    if let Ok(send) = GetDlgItem(hwnd, ID_SEND as i32) {
        let _ = MoveWindow(send, w - 72, h - 94, 60, 28, true);
    }
    if let Ok(copy) = GetDlgItem(hwnd, ID_COPY as i32) {
        let _ = MoveWindow(copy, 8, h - 56, 60, 26, true);
    }
    if let Ok(re) = GetDlgItem(hwnd, ID_RE as i32) {
        let _ = MoveWindow(re, 74, h - 56, 60, 26, true);
    }
    if let Ok(speak) = GetDlgItem(hwnd, ID_SPEAK as i32) {
        let _ = MoveWindow(speak, 140, h - 56, 60, 26, true);
    }
    if let Ok(export) = GetDlgItem(hwnd, ID_EXPORT as i32) {
        let _ = MoveWindow(export, 206, h - 56, 60, 26, true);
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut HistoryState;
    match msg {
        WM_ERASEBKGND => {
            if !ptr.is_null() {
                let mut rc = RECT::default();
                let _ = GetClientRect(hwnd, &mut rc);
                let hdc = windows::Win32::Graphics::Gdi::HDC(wparam.0 as *mut _);
                FillRect(hdc, &rc, (&mut *ptr).theme.bg);
                return LRESULT(1);
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_PAINT => {
            if !ptr.is_null() {
                let mut ps = PAINTSTRUCT::default();
                let hdc = BeginPaint(hwnd, &mut ps);
                let mut rc = RECT::default();
                let _ = GetClientRect(hwnd, &mut rc);
                FillRect(hdc, &rc, (&mut *ptr).theme.bg);
                let _ = EndPaint(hwnd, &ps);
                return LRESULT(0);
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_CTLCOLORSTATIC | WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX => {
            if !ptr.is_null() {
                let hdc = windows::Win32::Graphics::Gdi::HDC(wparam.0 as *mut _);
                let edit = msg != WM_CTLCOLORSTATIC;
                theme::paint_ctl_colors(hdc, edit);
                return LRESULT(if edit {
                    (&mut *ptr).theme.field.0 as isize
                } else {
                    (&mut *ptr).theme.bg.0 as isize
                });
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_SIZE => {
            layout(hwnd);
            LRESULT(0)
        }
        WM_COMMAND => {
            if ptr.is_null() {
                return LRESULT(0);
            }
            let id = (wparam.0 & 0xFFFF) as isize;
            let notify = ((wparam.0 >> 16) & 0xFFFF) as u32;
            let action = (&mut *ptr).action.as_ref();
            if id == ID_SEND {
                let text = get_text((&mut *ptr).input);
                if let Some(cb) = action {
                    cb(HistoryCmd::Manual(text));
                }
                set_text((&mut *ptr).input, "");
            } else if id == ID_COPY {
                if let (Some(hid), Some(cb)) = (selected_id(&*ptr), action) {
                    cb(HistoryCmd::Copy(hid));
                }
            } else if id == ID_RE {
                if let (Some(hid), Some(cb)) = (selected_id(&*ptr), action) {
                    cb(HistoryCmd::Retranslate(hid));
                }
            } else if id == ID_SPEAK {
                if let (Some(hid), Some(cb)) = (selected_id(&*ptr), action) {
                    cb(HistoryCmd::Speak(hid));
                }
            } else if id == ID_EXPORT {
                if let Some(cb) = action {
                    cb(HistoryCmd::Export);
                }
            } else if id == ID_LIST && notify == LBN_DBLCLK {
                if let (Some(hid), Some(cb)) = (selected_id(&*ptr), action) {
                    cb(HistoryCmd::Copy(hid));
                }
            }
            LRESULT(0)
        }
        WM_CLOSE => {
            let _ = ShowWindow(hwnd, SW_HIDE);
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
