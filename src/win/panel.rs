use super::theme::{self, Theme};
use super::wide::{get_text, send_msg, set_text, wide};
use crate::db::settings::PRESETS;
use windows::Win32::Foundation::{HWND, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, EndPaint, FillRect, GetStockObject, UpdateWindow, PAINTSTRUCT, DEFAULT_GUI_FONT,
};
use windows::Win32::UI::Controls::{
    InitCommonControlsEx, ICC_STANDARD_CLASSES, ICC_WIN95_CLASSES, INITCOMMONCONTROLSEX,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, GetClientRect, GetDlgItem, LoadCursorW, MoveWindow, RegisterClassW, ShowWindow,
    CBS_DROPDOWNLIST, CBS_HASSTRINGS, CS_HREDRAW, CS_VREDRAW, ES_AUTOHSCROLL,
    ES_MULTILINE, ES_PASSWORD, ES_READONLY, HMENU, IDC_ARROW, LBS_HASSTRINGS, LBS_NOTIFY, SW_HIDE,
    SW_SHOW, WINDOW_EX_STYLE, WINDOW_STYLE, WNDCLASSW, WS_BORDER, WS_CHILD, WS_CLIPCHILDREN,
    WS_EX_CLIENTEDGE, WS_OVERLAPPEDWINDOW, WS_TABSTOP, WS_VISIBLE, WS_VSCROLL,
};

pub const CLASS: windows::core::PCWSTR = windows::core::w!("GalTranslatorPanel");

pub const ID_NAV_DASH: isize = 1101;
pub const ID_NAV_GLOSS: isize = 1102;
pub const ID_NAV_REC: isize = 1103;
pub const ID_NAV_SET: isize = 1104;

pub const ID_START: isize = 1201;
pub const ID_STOP: isize = 1202;
pub const ID_REGION: isize = 1203;
pub const ID_FORCE: isize = 1204;
pub const ID_SPEAK: isize = 1205;
pub const ID_COPY: isize = 1206;
pub const ID_MANUAL: isize = 1207;
pub const ID_MANUAL_GO: isize = 1208;
pub const ID_PREVIEW_SRC: isize = 1209;
pub const ID_PREVIEW_DST: isize = 1210;
pub const ID_STATUS: isize = 1211;
pub const ID_OCR_STATUS: isize = 1212;
pub const ID_RECENT: isize = 1213;
pub const ID_LOCK: isize = 1214;
pub const ID_OVERLAY_VIS: isize = 1215;
pub const ID_HISTORY_VIS: isize = 1216;
pub const ID_TARGET_WIN: isize = 1217;
pub const ID_WIN_REFRESH: isize = 1218;

pub const ID_G_SEARCH: isize = 1301;
pub const ID_G_SRC: isize = 1302;
pub const ID_G_DST: isize = 1303;
pub const ID_G_NOTE: isize = 1304;
pub const ID_G_ADD: isize = 1305;
pub const ID_G_LIST: isize = 1306;
pub const ID_G_DEL: isize = 1307;
pub const ID_G_TOGGLE: isize = 1308;
pub const ID_G_IMPORT: isize = 1309;
pub const ID_G_EXPORT: isize = 1310;

pub const ID_R_SESSION: isize = 1401;
pub const ID_R_FORMAT: isize = 1402;
pub const ID_R_EXPORT: isize = 1403;
pub const ID_R_LIST: isize = 1404;
pub const ID_R_COPY: isize = 1405;
pub const ID_R_RE: isize = 1406;
pub const ID_R_SPEAK: isize = 1407;
pub const ID_R_REFRESH: isize = 1408;

pub const ID_S_PRESET: isize = 1501;
pub const ID_S_URL: isize = 1502;
pub const ID_S_MODEL: isize = 1503;
pub const ID_S_KEY: isize = 1504;
pub const ID_S_TEST: isize = 1505;
pub const ID_S_OCR: isize = 1506;
pub const ID_S_LANG: isize = 1507;
pub const ID_S_FPS: isize = 1508;
pub const ID_S_STAB: isize = 1509;
pub const ID_S_MIN: isize = 1510;
pub const ID_S_FONT: isize = 1511;
pub const ID_S_OPACITY: isize = 1512;
pub const ID_S_SHOWSRC: isize = 1513;
pub const ID_S_HK1: isize = 1515;
pub const ID_S_HK2: isize = 1516;
pub const ID_S_HK3: isize = 1517;
pub const ID_S_HK4: isize = 1518;
pub const ID_S_HK5: isize = 1519;
pub const ID_S_DATA: isize = 1520;
pub const ID_S_SAVE: isize = 1522;
pub const ID_S_DIAG: isize = 1523;
pub const ID_S_STYLE: isize = 1524;
pub const ID_S_CTX: isize = 1525;
pub const ID_S_OPEN: isize = 1526;
pub const ID_S_CLEAR: isize = 1527;

pub const ID_LBL_SRC: isize = 1601;
pub const ID_LBL_DST: isize = 1602;
pub const ID_LBL_RECENT: isize = 1603;
pub const ID_LBL_G_SEARCH: isize = 1611;
pub const ID_LBL_G_SRC: isize = 1612;
pub const ID_LBL_G_DST: isize = 1613;
pub const ID_LBL_G_NOTE: isize = 1614;
pub const ID_LBL_R_SESSION: isize = 1621;
pub const ID_LBL_R_FORMAT: isize = 1622;
pub const ID_LBL_S_PRESET: isize = 1631;
pub const ID_LBL_S_URL: isize = 1632;
pub const ID_LBL_S_MODEL: isize = 1633;
pub const ID_LBL_S_KEY: isize = 1634;
pub const ID_LBL_S_OCR: isize = 1635;
pub const ID_LBL_S_LANG: isize = 1636;
pub const ID_LBL_S_FPS: isize = 1637;
pub const ID_LBL_S_STAB: isize = 1638;
pub const ID_LBL_S_MIN: isize = 1639;
pub const ID_LBL_S_FONT: isize = 1640;
pub const ID_LBL_S_OPACITY: isize = 1641;
pub const ID_LBL_S_CTX: isize = 1642;
pub const ID_LBL_S_STYLE: isize = 1643;
pub const ID_LBL_S_HK: isize = 1644;
pub const ID_LBL_S_DATA: isize = 1645;
pub const ID_LBL_S_DIAG: isize = 1646;

pub fn register(
    instance: windows::Win32::Foundation::HINSTANCE,
    wndproc: windows::Win32::UI::WindowsAndMessaging::WNDPROC,
) {
    unsafe {
        let icc = INITCOMMONCONTROLSEX {
            dwSize: std::mem::size_of::<INITCOMMONCONTROLSEX>() as u32,
            dwICC: ICC_STANDARD_CLASSES | ICC_WIN95_CLASSES,
        };
        let _ = InitCommonControlsEx(&icc);
        let class = WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: wndproc,
            hInstance: instance,
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            hbrBackground: theme::class_background_brush(),
            lpszClassName: CLASS,
            ..Default::default()
        };
        let _ = RegisterClassW(&class);
    }
}

pub fn create(instance: windows::Win32::Foundation::HINSTANCE) -> HWND {
    unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            CLASS,
            windows::core::w!("GalTranslator Native · 游戏双语翻译器（原生版）"),
            WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
            80,
            60,
            1180,
            760,
            None,
            None,
            instance,
            None,
        )
        .unwrap_or_default()
    }
}

pub fn reveal(hwnd: HWND) {
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = UpdateWindow(hwnd);
    }
}

unsafe fn child(
    parent: HWND,
    instance: windows::Win32::Foundation::HINSTANCE,
    class: &str,
    text: &str,
    style: WINDOW_STYLE,
    id: isize,
) -> HWND {
    let cls = wide(class);
    let txt = wide(text);
    let hwnd = CreateWindowExW(
        if class == "EDIT" || class == "LISTBOX" || class == "COMBOBOX" {
            WS_EX_CLIENTEDGE
        } else {
            WINDOW_EX_STYLE(0)
        },
        windows::core::PCWSTR(cls.as_ptr()),
        windows::core::PCWSTR(txt.as_ptr()),
        WS_CHILD | WS_VISIBLE | style,
        0,
        0,
        10,
        10,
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

pub fn build_controls(hwnd: HWND, instance: windows::Win32::Foundation::HINSTANCE, theme: &Theme) {
    unsafe {
        let btn = WS_TABSTOP;
        let edit = WINDOW_STYLE(WS_TABSTOP.0 | ES_AUTOHSCROLL as u32 | WS_BORDER.0);
        let multi = WINDOW_STYLE(
            WS_TABSTOP.0 | ES_MULTILINE as u32 | ES_READONLY as u32 | WS_VSCROLL.0 | WS_BORDER.0,
        );
        child(hwnd, instance, "BUTTON", "控制台", btn, ID_NAV_DASH);
        child(hwnd, instance, "BUTTON", "术语表", btn, ID_NAV_GLOSS);
        child(hwnd, instance, "BUTTON", "双语历史", btn, ID_NAV_REC);
        child(hwnd, instance, "BUTTON", "设置", btn, ID_NAV_SET);

        child(
            hwnd,
            instance,
            "STATIC",
            "待机中",
            WINDOW_STYLE(0),
            ID_STATUS,
        );
        child(
            hwnd,
            instance,
            "STATIC",
            "OCR / Hook",
            WINDOW_STYLE(0),
            ID_OCR_STATUS,
        );
        child(hwnd, instance, "BUTTON", "开始识别", btn, ID_START);
        child(hwnd, instance, "BUTTON", "停止识别", btn, ID_STOP);
        child(hwnd, instance, "BUTTON", "选择区域", btn, ID_REGION);
        child(hwnd, instance, "BUTTON", "强制翻译", btn, ID_FORCE);
        child(hwnd, instance, "BUTTON", "朗读原文", btn, ID_SPEAK);
        child(hwnd, instance, "BUTTON", "复制译文", btn, ID_COPY);
        child(hwnd, instance, "BUTTON", "锁定叠加层", btn, ID_LOCK);
        child(hwnd, instance, "BUTTON", "叠加层", btn, ID_OVERLAY_VIS);
        child(hwnd, instance, "BUTTON", "历史窗", btn, ID_HISTORY_VIS);
        child(
            hwnd,
            instance,
            "COMBOBOX",
            "",
            WINDOW_STYLE(
                CBS_DROPDOWNLIST as u32 | CBS_HASSTRINGS as u32 | WS_VSCROLL.0 | WS_TABSTOP.0,
            ),
            ID_TARGET_WIN,
        );
        child(hwnd, instance, "BUTTON", "刷新窗口", btn, ID_WIN_REFRESH);
        child(hwnd, instance, "EDIT", "", edit, ID_MANUAL);
        child(hwnd, instance, "BUTTON", "翻译", btn, ID_MANUAL_GO);
        child(hwnd, instance, "EDIT", "", multi, ID_PREVIEW_SRC);
        child(hwnd, instance, "EDIT", "", multi, ID_PREVIEW_DST);
        child(
            hwnd,
            instance,
            "LISTBOX",
            "",
            WINDOW_STYLE(WS_VSCROLL.0 | WS_BORDER.0 | LBS_NOTIFY as u32 | LBS_HASSTRINGS as u32),
            ID_RECENT,
        );
        label(hwnd, instance, "原文", ID_LBL_SRC);
        label(hwnd, instance, "译文", ID_LBL_DST);
        label(hwnd, instance, "最近记录", ID_LBL_RECENT);

        label(hwnd, instance, "搜索术语", ID_LBL_G_SEARCH);
        label(hwnd, instance, "原文", ID_LBL_G_SRC);
        label(hwnd, instance, "译文", ID_LBL_G_DST);
        label(hwnd, instance, "备注", ID_LBL_G_NOTE);
        child(hwnd, instance, "EDIT", "", edit, ID_G_SEARCH);
        child(hwnd, instance, "EDIT", "", edit, ID_G_SRC);
        child(hwnd, instance, "EDIT", "", edit, ID_G_DST);
        child(hwnd, instance, "EDIT", "", edit, ID_G_NOTE);
        child(hwnd, instance, "BUTTON", "添加术语", btn, ID_G_ADD);
        child(
            hwnd,
            instance,
            "LISTBOX",
            "",
            WINDOW_STYLE(WS_VSCROLL.0 | WS_BORDER.0 | LBS_NOTIFY as u32 | LBS_HASSTRINGS as u32),
            ID_G_LIST,
        );
        child(hwnd, instance, "BUTTON", "删除", btn, ID_G_DEL);
        child(hwnd, instance, "BUTTON", "启用/停用", btn, ID_G_TOGGLE);
        child(hwnd, instance, "BUTTON", "导入 CSV", btn, ID_G_IMPORT);
        child(hwnd, instance, "BUTTON", "导出 CSV", btn, ID_G_EXPORT);

        label(hwnd, instance, "会话", ID_LBL_R_SESSION);
        label(hwnd, instance, "格式", ID_LBL_R_FORMAT);
        child(
            hwnd,
            instance,
            "COMBOBOX",
            "",
            WINDOW_STYLE(
                CBS_DROPDOWNLIST as u32 | CBS_HASSTRINGS as u32 | WS_VSCROLL.0 | WS_TABSTOP.0,
            ),
            ID_R_SESSION,
        );
        child(
            hwnd,
            instance,
            "COMBOBOX",
            "",
            WINDOW_STYLE(
                CBS_DROPDOWNLIST as u32 | CBS_HASSTRINGS as u32 | WS_VSCROLL.0 | WS_TABSTOP.0,
            ),
            ID_R_FORMAT,
        );
        child(hwnd, instance, "BUTTON", "导出", btn, ID_R_EXPORT);
        child(hwnd, instance, "BUTTON", "刷新", btn, ID_R_REFRESH);
        child(
            hwnd,
            instance,
            "LISTBOX",
            "",
            WINDOW_STYLE(WS_VSCROLL.0 | WS_BORDER.0 | LBS_NOTIFY as u32 | LBS_HASSTRINGS as u32),
            ID_R_LIST,
        );
        child(hwnd, instance, "BUTTON", "复制", btn, ID_R_COPY);
        child(hwnd, instance, "BUTTON", "重译", btn, ID_R_RE);
        child(hwnd, instance, "BUTTON", "朗读", btn, ID_R_SPEAK);

        label(hwnd, instance, "接口预设", ID_LBL_S_PRESET);
        label(hwnd, instance, "Base URL", ID_LBL_S_URL);
        label(hwnd, instance, "模型", ID_LBL_S_MODEL);
        label(hwnd, instance, "API Key", ID_LBL_S_KEY);
        label(hwnd, instance, "OCR 引擎", ID_LBL_S_OCR);
        label(hwnd, instance, "语言", ID_LBL_S_LANG);
        label(hwnd, instance, "FPS", ID_LBL_S_FPS);
        label(hwnd, instance, "稳定帧", ID_LBL_S_STAB);
        label(hwnd, instance, "最少字数", ID_LBL_S_MIN);
        label(hwnd, instance, "字号", ID_LBL_S_FONT);
        label(hwnd, instance, "透明度", ID_LBL_S_OPACITY);
        label(hwnd, instance, "上下文", ID_LBL_S_CTX);
        label(hwnd, instance, "文风", ID_LBL_S_STYLE);
        label(hwnd, instance, "快捷键", ID_LBL_S_HK);
        label(hwnd, instance, "数据目录", ID_LBL_S_DATA);
        label(hwnd, instance, "诊断信息", ID_LBL_S_DIAG);
        child(
            hwnd,
            instance,
            "COMBOBOX",
            "",
            WINDOW_STYLE(
                CBS_DROPDOWNLIST as u32 | CBS_HASSTRINGS as u32 | WS_VSCROLL.0 | WS_TABSTOP.0,
            ),
            ID_S_PRESET,
        );
        child(hwnd, instance, "EDIT", "", edit, ID_S_URL);
        child(hwnd, instance, "EDIT", "", edit, ID_S_MODEL);
        child(
            hwnd,
            instance,
            "EDIT",
            "",
            WINDOW_STYLE(edit.0 | ES_PASSWORD as u32),
            ID_S_KEY,
        );
        child(hwnd, instance, "BUTTON", "清除 Key", btn, ID_S_CLEAR);
        child(hwnd, instance, "BUTTON", "测试连接", btn, ID_S_TEST);
        child(
            hwnd,
            instance,
            "COMBOBOX",
            "",
            WINDOW_STYLE(
                CBS_DROPDOWNLIST as u32 | CBS_HASSTRINGS as u32 | WS_VSCROLL.0 | WS_TABSTOP.0,
            ),
            ID_S_OCR,
        );
        child(hwnd, instance, "EDIT", "", edit, ID_S_LANG);
        child(hwnd, instance, "EDIT", "", edit, ID_S_FPS);
        child(hwnd, instance, "EDIT", "", edit, ID_S_STAB);
        child(hwnd, instance, "EDIT", "", edit, ID_S_MIN);
        child(hwnd, instance, "EDIT", "", edit, ID_S_FONT);
        child(hwnd, instance, "EDIT", "", edit, ID_S_OPACITY);
        child(hwnd, instance, "BUTTON", "显示原文", btn, ID_S_SHOWSRC);
        child(hwnd, instance, "EDIT", "", edit, ID_S_HK1);
        child(hwnd, instance, "EDIT", "", edit, ID_S_HK2);
        child(hwnd, instance, "EDIT", "", edit, ID_S_HK3);
        child(hwnd, instance, "EDIT", "", edit, ID_S_HK4);
        child(hwnd, instance, "EDIT", "", edit, ID_S_HK5);
        child(hwnd, instance, "EDIT", "", edit, ID_S_DATA);
        child(hwnd, instance, "BUTTON", "保存设置", btn, ID_S_SAVE);
        child(hwnd, instance, "EDIT", "", multi, ID_S_DIAG);
        child(hwnd, instance, "EDIT", "", edit, ID_S_STYLE);
        child(hwnd, instance, "EDIT", "", edit, ID_S_CTX);
        child(hwnd, instance, "BUTTON", "打开数据目录", btn, ID_S_OPEN);

        for id in [
            ID_NAV_DASH,
            ID_NAV_GLOSS,
            ID_NAV_REC,
            ID_NAV_SET,
            ID_START,
            ID_STOP,
            ID_REGION,
            ID_FORCE,
            ID_SPEAK,
            ID_COPY,
            ID_LOCK,
            ID_OVERLAY_VIS,
            ID_HISTORY_VIS,
            ID_TARGET_WIN,
            ID_WIN_REFRESH,
            ID_MANUAL,
            ID_MANUAL_GO,
            ID_PREVIEW_SRC,
            ID_PREVIEW_DST,
            ID_RECENT,
            ID_G_SEARCH,
            ID_G_SRC,
            ID_G_DST,
            ID_G_NOTE,
            ID_G_ADD,
            ID_G_LIST,
            ID_G_DEL,
            ID_G_TOGGLE,
            ID_G_IMPORT,
            ID_G_EXPORT,
            ID_R_SESSION,
            ID_R_FORMAT,
            ID_R_EXPORT,
            ID_R_REFRESH,
            ID_R_LIST,
            ID_R_COPY,
            ID_R_RE,
            ID_R_SPEAK,
            ID_S_PRESET,
            ID_S_URL,
            ID_S_MODEL,
            ID_S_KEY,
            ID_S_CLEAR,
            ID_S_TEST,
            ID_S_OCR,
            ID_S_LANG,
            ID_S_FPS,
            ID_S_STAB,
            ID_S_MIN,
            ID_S_FONT,
            ID_S_OPACITY,
            ID_S_SHOWSRC,
            ID_S_HK1,
            ID_S_HK2,
            ID_S_HK3,
            ID_S_HK4,
            ID_S_HK5,
            ID_S_DATA,
            ID_S_SAVE,
            ID_S_DIAG,
            ID_S_STYLE,
            ID_S_CTX,
            ID_S_OPEN,
            ID_STATUS,
            ID_OCR_STATUS,
            ID_LBL_SRC,
            ID_LBL_DST,
            ID_LBL_RECENT,
            ID_LBL_G_SEARCH,
            ID_LBL_G_SRC,
            ID_LBL_G_DST,
            ID_LBL_G_NOTE,
            ID_LBL_R_SESSION,
            ID_LBL_R_FORMAT,
            ID_LBL_S_PRESET,
            ID_LBL_S_URL,
            ID_LBL_S_MODEL,
            ID_LBL_S_KEY,
            ID_LBL_S_OCR,
            ID_LBL_S_LANG,
            ID_LBL_S_FPS,
            ID_LBL_S_STAB,
            ID_LBL_S_MIN,
            ID_LBL_S_FONT,
            ID_LBL_S_OPACITY,
            ID_LBL_S_CTX,
            ID_LBL_S_STYLE,
            ID_LBL_S_HK,
            ID_LBL_S_DATA,
            ID_LBL_S_DIAG,
        ] {
            if let Ok(ctrl) = GetDlgItem(hwnd, id as i32) {
                if id == ID_STATUS {
                    theme.apply_title_font(ctrl);
                } else if (1601..=1646).contains(&id) {
                    theme.apply_small_font(ctrl);
                } else {
                    theme.apply_font(ctrl);
                }
            }
        }

        fill_combo(hwnd, ID_S_PRESET, PRESETS.iter().map(|p| p.name));
        fill_combo(
            hwnd,
            ID_S_OCR,
            ["Windows OCR（推荐）", "Tesseract CLI"].into_iter(),
        );
        fill_combo(hwnd, ID_R_FORMAT, ["TXT", "CSV", "SRT"].into_iter());
        style_combo(hwnd, ID_S_PRESET);
        style_combo(hwnd, ID_S_OCR);
        style_combo(hwnd, ID_R_SESSION);
        style_combo(hwnd, ID_R_FORMAT);
        style_combo(hwnd, ID_TARGET_WIN);
        set_text(GetDlgItem(hwnd, ID_MANUAL as i32).unwrap_or_default(), "");
        let _ = send_msg(
            GetDlgItem(hwnd, ID_MANUAL as i32).unwrap_or_default(),
            windows::Win32::UI::Controls::EM_SETCUEBANNER,
            1,
            wide("粘贴日文原文，回车或点翻译").as_ptr() as isize,
        );
    }
}

pub fn fill_combo<'a>(hwnd: HWND, id: isize, items: impl IntoIterator<Item = &'a str>) {
    unsafe {
        let combo = GetDlgItem(hwnd, id as i32).unwrap_or_default();
        send_msg(
            combo,
            windows::Win32::UI::WindowsAndMessaging::CB_RESETCONTENT,
            0,
            0,
        );
        for item in items {
            let w = wide(item);
            send_msg(
                combo,
                windows::Win32::UI::WindowsAndMessaging::CB_ADDSTRING,
                0,
                w.as_ptr() as isize,
            );
        }
        send_msg(
            combo,
            windows::Win32::UI::WindowsAndMessaging::CB_SETCURSEL,
            0,
            0,
        );
    }
}

pub fn style_combo(hwnd: HWND, id: isize) {
    unsafe {
        let combo = GetDlgItem(hwnd, id as i32).unwrap_or_default();
        // Closed combo stays compact; dropdown list stays >= 220px (12 * 22).
        send_msg(combo, windows::Win32::UI::Controls::CB_SETMINVISIBLE, 12, 0);
        send_msg(
            combo,
            windows::Win32::UI::WindowsAndMessaging::CB_SETITEMHEIGHT,
            usize::MAX,
            22,
        );
        send_msg(
            combo,
            windows::Win32::UI::WindowsAndMessaging::CB_SETITEMHEIGHT,
            0,
            22,
        );
    }
}

pub fn combo_sel(hwnd: HWND, id: isize) -> i32 {
    unsafe {
        send_msg(
            GetDlgItem(hwnd, id as i32).unwrap_or_default(),
            windows::Win32::UI::WindowsAndMessaging::CB_GETCURSEL,
            0,
            0,
        )
        .0 as i32
    }
}

pub fn set_combo(hwnd: HWND, id: isize, index: i32) {
    unsafe {
        send_msg(
            GetDlgItem(hwnd, id as i32).unwrap_or_default(),
            windows::Win32::UI::WindowsAndMessaging::CB_SETCURSEL,
            index as usize,
            0,
        );
    }
}

pub fn list_sel(hwnd: HWND, id: isize) -> i32 {
    unsafe {
        send_msg(
            GetDlgItem(hwnd, id as i32).unwrap_or_default(),
            windows::Win32::UI::WindowsAndMessaging::LB_GETCURSEL,
            0,
            0,
        )
        .0 as i32
    }
}

pub fn fill_list(hwnd: HWND, id: isize, items: &[String]) {
    unsafe {
        let list = GetDlgItem(hwnd, id as i32).unwrap_or_default();
        send_msg(
            list,
            windows::Win32::UI::WindowsAndMessaging::LB_RESETCONTENT,
            0,
            0,
        );
        for item in items {
            let w = wide(item);
            send_msg(
                list,
                windows::Win32::UI::WindowsAndMessaging::LB_ADDSTRING,
                0,
                w.as_ptr() as isize,
            );
        }
    }
}

pub fn ctrl_text(hwnd: HWND, id: isize) -> String {
    unsafe { get_text(GetDlgItem(hwnd, id as i32).unwrap_or_default()) }
}

pub fn set_ctrl(hwnd: HWND, id: isize, text: &str) {
    unsafe { set_text(GetDlgItem(hwnd, id as i32).unwrap_or_default(), text) }
}

fn show_ids(hwnd: HWND, ids: &[isize], show: bool) {
    unsafe {
        for id in ids {
            if let Ok(ctrl) = GetDlgItem(hwnd, *id as i32) {
                let _ = ShowWindow(ctrl, if show { SW_SHOW } else { SW_HIDE });
            }
        }
    }
}

const DASH: &[isize] = &[
    ID_STATUS,
    ID_OCR_STATUS,
    ID_START,
    ID_STOP,
    ID_REGION,
    ID_FORCE,
    ID_SPEAK,
    ID_COPY,
    ID_LOCK,
    ID_OVERLAY_VIS,
    ID_HISTORY_VIS,
    ID_TARGET_WIN,
    ID_WIN_REFRESH,
    ID_MANUAL,
    ID_MANUAL_GO,
    ID_PREVIEW_SRC,
    ID_PREVIEW_DST,
    ID_RECENT,
    ID_LBL_SRC,
    ID_LBL_DST,
    ID_LBL_RECENT,
];
const GLOSS: &[isize] = &[
    ID_LBL_G_SEARCH,
    ID_LBL_G_SRC,
    ID_LBL_G_DST,
    ID_LBL_G_NOTE,
    ID_G_SEARCH,
    ID_G_SRC,
    ID_G_DST,
    ID_G_NOTE,
    ID_G_ADD,
    ID_G_LIST,
    ID_G_DEL,
    ID_G_TOGGLE,
    ID_G_IMPORT,
    ID_G_EXPORT,
];
const REC: &[isize] = &[
    ID_LBL_R_SESSION,
    ID_LBL_R_FORMAT,
    ID_R_SESSION,
    ID_R_FORMAT,
    ID_R_EXPORT,
    ID_R_REFRESH,
    ID_R_LIST,
    ID_R_COPY,
    ID_R_RE,
    ID_R_SPEAK,
];
const SET: &[isize] = &[
    ID_LBL_S_PRESET,
    ID_LBL_S_URL,
    ID_LBL_S_MODEL,
    ID_LBL_S_KEY,
    ID_LBL_S_OCR,
    ID_LBL_S_LANG,
    ID_LBL_S_FPS,
    ID_LBL_S_STAB,
    ID_LBL_S_MIN,
    ID_LBL_S_FONT,
    ID_LBL_S_OPACITY,
    ID_LBL_S_CTX,
    ID_LBL_S_STYLE,
    ID_LBL_S_HK,
    ID_LBL_S_DATA,
    ID_LBL_S_DIAG,
    ID_S_PRESET,
    ID_S_URL,
    ID_S_MODEL,
    ID_S_KEY,
    ID_S_CLEAR,
    ID_S_TEST,
    ID_S_OCR,
    ID_S_LANG,
    ID_S_FPS,
    ID_S_STAB,
    ID_S_MIN,
    ID_S_FONT,
    ID_S_OPACITY,
    ID_S_SHOWSRC,
    ID_S_HK1,
    ID_S_HK2,
    ID_S_HK3,
    ID_S_HK4,
    ID_S_HK5,
    ID_S_DATA,
    ID_S_SAVE,
    ID_S_DIAG,
    ID_S_STYLE,
    ID_S_CTX,
    ID_S_OPEN,
];

pub fn show_tab(hwnd: HWND, tab: i32) {
    show_ids(hwnd, DASH, tab == 0);
    show_ids(hwnd, GLOSS, tab == 1);
    show_ids(hwnd, REC, tab == 2);
    show_ids(hwnd, SET, tab == 3);
    layout(hwnd, tab);
}

pub fn layout(hwnd: HWND, tab: i32) {
    unsafe {
        let mut rc = RECT::default();
        let _ = GetClientRect(hwnd, &mut rc);
        let w = rc.right.max(640);
        let h = rc.bottom.max(480);
        let nav_w = 168;
        place(hwnd, ID_NAV_DASH, 12, 20, nav_w - 24, 34);
        place(hwnd, ID_NAV_GLOSS, 12, 60, nav_w - 24, 34);
        place(hwnd, ID_NAV_REC, 12, 100, nav_w - 24, 34);
        place(hwnd, ID_NAV_SET, 12, 140, nav_w - 24, 34);
        let x = nav_w + 16;
        let cw = (w - x - 16).max(320);
        match tab {
            0 => {
                place(hwnd, ID_STATUS, x, 16, cw / 2, 22);
                place(hwnd, ID_OCR_STATUS, x + cw / 2, 16, cw / 2, 22);
                place(hwnd, ID_START, x, 46, 100, 30);
                place(hwnd, ID_STOP, x + 108, 46, 100, 30);
                place(hwnd, ID_REGION, x + 216, 46, 100, 30);
                place(hwnd, ID_FORCE, x + 324, 46, 100, 30);
                place(hwnd, ID_SPEAK, x + 432, 46, 100, 30);
                place(hwnd, ID_COPY, x + 540, 46, 100, 30);
                place(hwnd, ID_LOCK, x, 84, 110, 28);
                place(hwnd, ID_OVERLAY_VIS, x + 118, 84, 90, 28);
                place(hwnd, ID_HISTORY_VIS, x + 216, 84, 90, 28);
                place(hwnd, ID_TARGET_WIN, x + 314, 84, (cw - 394).max(160), 28);
                place(hwnd, ID_WIN_REFRESH, x + cw - 72, 84, 72, 28);
                place(hwnd, ID_MANUAL, x, 122, cw - 90, 28);
                place(hwnd, ID_MANUAL_GO, x + cw - 82, 122, 82, 28);
                place(hwnd, ID_LBL_SRC, x, 156, 80, 18);
                place(hwnd, ID_PREVIEW_SRC, x, 176, cw, 78);
                place(hwnd, ID_LBL_DST, x, 260, 80, 18);
                place(hwnd, ID_PREVIEW_DST, x, 280, cw, 100);
                place(hwnd, ID_LBL_RECENT, x, 388, 120, 18);
                place(hwnd, ID_RECENT, x, 408, cw, (h - 424).max(80));
            }
            1 => {
                place(hwnd, ID_LBL_G_SEARCH, x, 12, 120, 18);
                place(hwnd, ID_G_SEARCH, x, 32, 220, 28);
                place(hwnd, ID_G_IMPORT, x + 230, 32, 90, 28);
                place(hwnd, ID_G_EXPORT, x + 328, 32, 90, 28);
                place(hwnd, ID_LBL_G_SRC, x, 68, 80, 18);
                place(hwnd, ID_LBL_G_DST, x + 188, 68, 80, 18);
                place(hwnd, ID_LBL_G_NOTE, x + 376, 68, 80, 18);
                place(hwnd, ID_G_SRC, x, 88, 180, 28);
                place(hwnd, ID_G_DST, x + 188, 88, 180, 28);
                place(hwnd, ID_G_NOTE, x + 376, 88, 160, 28);
                place(hwnd, ID_G_ADD, x + 544, 88, 90, 28);
                place(hwnd, ID_G_LIST, x, 128, cw, (h - 184).max(80));
                place(hwnd, ID_G_DEL, x, h - 46, 80, 28);
                place(hwnd, ID_G_TOGGLE, x + 88, h - 46, 100, 28);
            }
            2 => {
                place(hwnd, ID_LBL_R_SESSION, x, 12, 80, 18);
                place(hwnd, ID_LBL_R_FORMAT, x + 290, 12, 80, 18);
                place(hwnd, ID_R_SESSION, x, 32, 280, 28);
                place(hwnd, ID_R_FORMAT, x + 290, 32, 90, 28);
                place(hwnd, ID_R_EXPORT, x + 388, 32, 80, 28);
                place(hwnd, ID_R_REFRESH, x + 476, 32, 80, 28);
                place(hwnd, ID_R_LIST, x, 72, cw, (h - 126).max(80));
                place(hwnd, ID_R_COPY, x, h - 46, 80, 28);
                place(hwnd, ID_R_RE, x + 88, h - 46, 80, 28);
                place(hwnd, ID_R_SPEAK, x + 176, h - 46, 80, 28);
            }
            _ => {
                place(hwnd, ID_LBL_S_PRESET, x, 10, 120, 18);
                place(hwnd, ID_LBL_S_URL, x + 230, 10, 120, 18);
                place(hwnd, ID_S_PRESET, x, 30, 220, 28);
                place(hwnd, ID_S_URL, x + 230, 30, cw - 230, 28);
                place(hwnd, ID_LBL_S_MODEL, x, 64, 80, 18);
                place(hwnd, ID_LBL_S_KEY, x + 230, 64, 80, 18);
                place(hwnd, ID_S_MODEL, x, 84, 220, 28);
                place(hwnd, ID_S_KEY, x + 230, 84, (cw - 450).max(80), 28);
                place(hwnd, ID_S_CLEAR, x + cw - 210, 84, 100, 28);
                place(hwnd, ID_S_TEST, x + cw - 100, 84, 100, 28);
                place(hwnd, ID_LBL_S_OCR, x, 118, 100, 18);
                place(hwnd, ID_LBL_S_LANG, x + 230, 118, 50, 18);
                place(hwnd, ID_LBL_S_FPS, x + 318, 118, 40, 18);
                place(hwnd, ID_LBL_S_STAB, x + 386, 118, 56, 18);
                place(hwnd, ID_LBL_S_MIN, x + 454, 118, 70, 18);
                place(hwnd, ID_S_OCR, x, 138, 220, 28);
                place(hwnd, ID_S_LANG, x + 230, 138, 80, 28);
                place(hwnd, ID_S_FPS, x + 318, 138, 60, 28);
                place(hwnd, ID_S_STAB, x + 386, 138, 60, 28);
                place(hwnd, ID_S_MIN, x + 454, 138, 60, 28);
                place(hwnd, ID_LBL_S_FONT, x, 172, 50, 18);
                place(hwnd, ID_LBL_S_OPACITY, x + 78, 172, 60, 18);
                place(hwnd, ID_LBL_S_CTX, x + 264, 172, 56, 18);
                place(hwnd, ID_LBL_S_STYLE, x + 332, 172, 80, 18);
                place(hwnd, ID_S_FONT, x, 192, 70, 28);
                place(hwnd, ID_S_OPACITY, x + 78, 192, 70, 28);
                place(hwnd, ID_S_SHOWSRC, x + 156, 192, 100, 28);
                place(hwnd, ID_S_CTX, x + 264, 192, 60, 28);
                place(hwnd, ID_S_STYLE, x + 332, 192, (cw - 332).max(80), 28);
                place(hwnd, ID_LBL_S_HK, x, 226, 80, 18);
                place(hwnd, ID_S_HK1, x, 246, 90, 28);
                place(hwnd, ID_S_HK2, x + 98, 246, 90, 28);
                place(hwnd, ID_S_HK3, x + 196, 246, 90, 28);
                place(hwnd, ID_S_HK4, x + 294, 246, 90, 28);
                place(hwnd, ID_S_HK5, x + 392, 246, 90, 28);
                place(hwnd, ID_LBL_S_DATA, x, 280, 80, 18);
                place(hwnd, ID_S_DATA, x, 300, (cw - 220).max(80), 28);
                place(hwnd, ID_S_OPEN, x + cw - 210, 300, 100, 28);
                place(hwnd, ID_S_SAVE, x + cw - 102, 300, 102, 28);
                place(hwnd, ID_LBL_S_DIAG, x, 336, 80, 18);
                place(hwnd, ID_S_DIAG, x, 356, cw, (h - 372).max(80));
            }
        }
    }
}

fn place(hwnd: HWND, id: isize, x: i32, y: i32, w: i32, h: i32) {
    unsafe {
        if let Ok(ctrl) = GetDlgItem(hwnd, id as i32) {
            let _ = MoveWindow(ctrl, x, y, w, h, true);
        }
    }
}

pub fn paint_background(hwnd: HWND, theme: &Theme) {
    unsafe {
        let mut ps = PAINTSTRUCT::default();
        let hdc = BeginPaint(hwnd, &mut ps);
        fill_client(hdc, hwnd, theme);
        let _ = EndPaint(hwnd, &ps);
    }
}

pub fn erase_background(hwnd: HWND, hdc: windows::Win32::Graphics::Gdi::HDC, theme: &Theme) {
    unsafe {
        fill_client(hdc, hwnd, theme);
    }
}

unsafe fn fill_client(hdc: windows::Win32::Graphics::Gdi::HDC, hwnd: HWND, theme: &Theme) {
    let mut rc = RECT::default();
    let _ = GetClientRect(hwnd, &mut rc);
    FillRect(hdc, &rc, theme.bg);
    let nav = RECT {
        left: 0,
        top: 0,
        right: 168,
        bottom: rc.bottom,
    };
    FillRect(hdc, &nav, theme.surface);
    theme::draw_nav_accent(hdc, rc.bottom);
}

pub fn ctl_color(theme: &Theme, wparam: WPARAM, edit: bool) -> LRESULT {
    let hdc = windows::Win32::Graphics::Gdi::HDC(wparam.0 as *mut _);
    if edit {
        theme::paint_ctl_colors(hdc, true);
        LRESULT(theme.field.0 as isize)
    } else {
        theme::paint_label_colors(hdc);
        LRESULT(theme.bg.0 as isize)
    }
}

unsafe fn label(
    parent: HWND,
    instance: windows::Win32::Foundation::HINSTANCE,
    text: &str,
    id: isize,
) {
    child(parent, instance, "STATIC", text, WINDOW_STYLE(0), id);
}
