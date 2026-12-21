use super::capture::{self, fingerprint, grab_region};
use super::history_win::{self, HistoryCmd};
use super::hotkeys::{self, HK_CAPTURE, HK_FORCE, HK_HISTORY, HK_OVERLAY, HK_SPEAK};
use super::ocr::WindowsOcr;
use super::overlay;
use super::panel::{self, *};
use super::selector;
use super::theme::Theme;
use super::tray::{self, TRAY_CAPTURE, TRAY_MSG, TRAY_OVERLAY, TRAY_QUIT, TRAY_SHOW};
use super::tts::Tts;
use crate::config::{self, ResolvedPaths};
use crate::db::cache::cache_stats;
use crate::db::glossary::{
    delete_glossary, export_glossary_csv, import_glossary_csv, list_glossary, set_glossary_enabled,
    upsert_glossary, UpsertGlossaryInput,
};
use crate::db::history::{
    ensure_active_session, get_history_entry, get_session, list_history, list_sessions,
};
use crate::db::settings::{
    apply_engine_edit, get_settings, key_for_origin, mask_api_key, save_settings, AppSettings,
    TextBounds, MASKED_API_KEY, PRESETS,
};
use crate::framehash::{FrameDecision, StaticFrameGate};
use crate::db::Database;
use crate::error::{AppError, Result};
use crate::exporter::{save_export, ExportFormat};
use crate::hook::{HookHandler, HookServer, SourceTextBody};
use crate::logger;
use crate::ocr::tesseract::TesseractCli;
use crate::ocr::OcrEngine;
use crate::pipeline::{Pipeline, PipelineEvent, PipelineStage, TextSourceKind};
use crate::translator::test_engine_connection;
use serde_json::json;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;
use windows::Win32::Foundation::{GetLastError, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
use windows::Win32::System::Ole::CF_UNICODETEXT;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::HiDpi::{
    SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, GetMessageW, GetWindowLongPtrW, IsDialogMessageW, PostMessageW, PostQuitMessage,
    SetWindowLongPtrW, ShowWindow, TranslateMessage, GWLP_USERDATA, MINMAXINFO, MSG, SW_HIDE,
    SW_SHOW, WM_APP, WM_CLOSE, WM_COMMAND, WM_CTLCOLORBTN, WM_CTLCOLOREDIT, WM_CTLCOLORLISTBOX,
    WM_CTLCOLORSTATIC, WM_DESTROY, WM_ERASEBKGND, WM_GETMINMAXINFO, WM_HOTKEY, WM_PAINT, WM_SIZE,
    WM_TIMER, BN_CLICKED, CBN_SELCHANGE, EN_CHANGE,
};

const WM_PIPELINE: u32 = WM_APP + 1;
const WM_DIAG: u32 = WM_APP + 2;
const WM_DIAG_DONE: u32 = WM_APP + 3;
const WM_WORK_DONE: u32 = WM_APP + 4;
const TIMER_FOLLOW: usize = 1;

struct DiagResult {
    has_ja: bool,
    langs: Vec<String>,
    err: Option<String>,
}

struct WorkResult {
    message: String,
    refresh: bool,
}

struct Shared {
    paths: ResolvedPaths,
    db: Database,
    pipeline: Pipeline,
    capturing: AtomicBool,
    capture_cancel: Mutex<Arc<AtomicBool>>,
    capture_generation: AtomicU64,
    frame_gate: Mutex<StaticFrameGate>,
    region: Mutex<Option<TextBounds>>,
    relative_region: Mutex<Option<TextBounds>>,
    target_hwnd: Mutex<isize>,
    window_handles: Mutex<Vec<isize>>,
    overlay: Mutex<isize>,
    history: Mutex<isize>,
    panel: Mutex<isize>,
    tab: Mutex<i32>,
    glossary_ids: Mutex<Vec<i64>>,
    history_ids: Mutex<Vec<i64>>,
    session_ids: Mutex<Vec<i64>>,
    selected_session: Mutex<Option<i64>>,
    key_dirty: AtomicBool,
    loading: AtomicBool,
}

struct UiState {
    theme: Theme,
    shared: Arc<Shared>,
    _tts: Tts,
}

pub fn run() -> Result<()> {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let mutex_name = super::wide::wide("GalTranslatorNativeSingleInstance");
        let mutex = CreateMutexW(None, true, windows::core::PCWSTR(mutex_name.as_ptr()));
        if mutex.is_err() {
            return Err(AppError::new("无法创建单实例锁"));
        }
    }

    let paths = config::resolve_paths()?;
    logger::init(&paths.log_file);
    logger::info("GalTranslator Native 启动");
    if let Some(reason) = &paths.fallback_reason {
        logger::warn(reason);
    }

    let db = Database::open(&paths)?;
    logger::info("数据库已打开");
    let pipeline = Pipeline::new();
    let shared = Arc::new(Shared {
        paths,
        db,
        pipeline,
        capturing: AtomicBool::new(false),
        capture_cancel: Mutex::new(Arc::new(AtomicBool::new(true))),
        capture_generation: AtomicU64::new(0),
        frame_gate: Mutex::new(StaticFrameGate::new()),
        region: Mutex::new(None),
        relative_region: Mutex::new(None),
        target_hwnd: Mutex::new(0),
        window_handles: Mutex::new(vec![0]),
        overlay: Mutex::new(0),
        history: Mutex::new(0),
        panel: Mutex::new(0),
        tab: Mutex::new(0),
        glossary_ids: Mutex::new(Vec::new()),
        history_ids: Mutex::new(Vec::new()),
        session_ids: Mutex::new(Vec::new()),
        selected_session: Mutex::new(None),
        key_dirty: AtomicBool::new(false),
        loading: AtomicBool::new(false),
    });

    {
        let conn = shared.db.lock()?;
        let settings = get_settings(&conn)?;
        if let Some(region) = settings.capture.region.clone() {
            *shared.region.lock().unwrap() = Some(region);
        }
    }

    let instance = unsafe { GetModuleHandleW(None).unwrap_or_default() };
    let hinst = windows::Win32::Foundation::HINSTANCE(instance.0);
    logger::info("启动 GDI+");
    overlay::startup_gdiplus();
    logger::info("注册窗口类");
    panel::register(hinst, Some(panel_proc));
    overlay::register(hinst);
    selector::register(hinst);
    history_win::register(hinst);

    logger::info("创建主窗口");
    let panel_hwnd = panel::create(hinst);
    if panel_hwnd.0.is_null() {
        let code = unsafe { GetLastError().0 };
        logger::error(&format!("创建主窗口失败，GetLastError={code}"));
        return Err(AppError::new(format!("创建主窗口失败，GetLastError={code}")));
    }
    logger::info(&format!("主窗口已创建 hwnd={:p}", panel_hwnd.0));
    *shared.panel.lock().unwrap() = panel_hwnd.0 as isize;
    super::theme::apply_dark_frame(panel_hwnd);

    let settings = {
        let conn = shared.db.lock()?;
        get_settings(&conn)?
    };

    logger::info("创建主题与控件");
    let theme = Theme::new();
    panel::build_controls(panel_hwnd, hinst, &theme);
    logger::info("初始化语音引擎");
    let ui = Box::new(UiState {
        theme,
        shared: shared.clone(),
        _tts: Tts::new(),
    });
    unsafe {
        SetWindowLongPtrW(panel_hwnd, GWLP_USERDATA, Box::into_raw(ui) as isize);
    }
    panel::show_tab(panel_hwnd, 0);
    logger::info("显示主窗口");
    panel::reveal(panel_hwnd);

    logger::info("创建叠加层");
    let overlay_win = overlay::create(hinst, &settings.overlay);
    if overlay_win.hwnd.0.is_null() {
        let code = unsafe { GetLastError().0 };
        logger::error(&format!("创建叠加层失败，GetLastError={code}"));
    } else {
        logger::info(&format!("叠加层已创建 hwnd={:p}", overlay_win.hwnd.0));
    }
    *shared.overlay.lock().unwrap() = overlay_win.hwnd.0 as isize;
    let shared_overlay_move = shared.clone();
    overlay::set_on_move(
        overlay_win.hwnd,
        Box::new(move |x, y| {
            if let Ok(conn) = shared_overlay_move.db.lock() {
                if let Ok(mut s) = get_settings(&conn) {
                    s.overlay.offset_x = x as f64;
                    s.overlay.offset_y = y as f64;
                    let _ = save_settings(&conn, &s);
                }
            }
        }),
    );

    logger::info("创建历史窗口");
    let shared_hist = shared.clone();
    let history_hwnd = history_win::create(
        hinst,
        settings.history_window.width as i32,
        settings.history_window.height as i32,
        Box::new(move |cmd| handle_history_cmd(&shared_hist, cmd)),
    );
    if history_hwnd.0.is_null() {
        let code = unsafe { GetLastError().0 };
        logger::error(&format!("创建历史窗口失败，GetLastError={code}"));
    } else {
        logger::info(&format!("历史窗口已创建 hwnd={:p}", history_hwnd.0));
    }
    *shared.history.lock().unwrap() = history_hwnd.0 as isize;
    history_win::set_visible(history_hwnd, settings.history_window.visible);

    let sink_hwnd = panel_hwnd.0 as isize;
    shared.pipeline.set_sink(Arc::new(move |event| {
        post_event(sink_hwnd, event);
    }));

    logger::info("启动 Hook 服务");
    start_hook(shared.clone());
    tray::add(panel_hwnd);
    let conflicts = hotkeys::register_all(panel_hwnd, &settings.hotkeys);
    if !conflicts.is_empty() {
        logger::warn(&format!("快捷键注册失败：{}", conflicts.join("、")));
    }

    logger::info("载入设置与面板数据");
    load_settings_into_ui(panel_hwnd, &shared);
    refresh_dashboard(panel_hwnd, &shared);
    refresh_window_list(panel_hwnd, &shared);
    set_ctrl(panel_hwnd, ID_LOCK, if settings.overlay.locked { "解锁字幕拖动" } else { "锁定字幕位置" });
    logger::info("进入消息循环");

    unsafe {
        let _ =
            windows::Win32::UI::WindowsAndMessaging::SetTimer(panel_hwnd, TIMER_FOLLOW, 2000, None);
        let _ = PostMessageW(panel_hwnd, WM_DIAG, WPARAM(0), LPARAM(0));
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            if IsDialogMessageW(panel_hwnd, &msg).as_bool() {
                continue;
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    logger::info("消息循环结束");
    Ok(())
}

fn post_event(hwnd: isize, event: PipelineEvent) {
    let boxed = Box::new(event);
    unsafe {
        let _ = PostMessageW(
            HWND(hwnd as *mut _),
            WM_PIPELINE,
            WPARAM(0),
            LPARAM(Box::into_raw(boxed) as isize),
        );
    }
}

fn post_work(shared: &Shared, message: String, refresh: bool) {
    let hwnd = *shared.panel.lock().unwrap();
    let payload = Box::new(WorkResult { message, refresh });
    unsafe {
        let _ = PostMessageW(
            HWND(hwnd as *mut _),
            WM_WORK_DONE,
            WPARAM(0),
            LPARAM(Box::into_raw(payload) as isize),
        );
    }
}

fn spawn_submit(shared: &Arc<Shared>, text: String, source: TextSourceKind) {
    let shared = shared.clone();
    thread::spawn(move || {
        let outcome = shared.pipeline.submit_text(&shared.db, &text, source);
        let message = outcome
            .reason
            .unwrap_or_else(|| "翻译完成".into());
        post_work(&shared, message, true);
    });
}

fn spawn_force(shared: &Arc<Shared>, text: String) {
    let shared = shared.clone();
    thread::spawn(move || {
        let message = match shared.pipeline.force_translate(&shared.db, &text) {
            Ok((_, translated)) => translated,
            Err(err) => err.message,
        };
        post_work(&shared, message, true);
    });
}

fn spawn_retranslate(shared: &Arc<Shared>, id: i64) {
    let shared = shared.clone();
    thread::spawn(move || {
        let message = match shared.pipeline.retranslate_entry(&shared.db, id) {
            Ok((_, translated)) => translated,
            Err(err) => err.message,
        };
        post_work(&shared, message, true);
    });
}

fn spawn_test_connection(hwnd: HWND, shared: &Arc<Shared>) {
    let key = ctrl_text(hwnd, ID_S_KEY);
    let url = ctrl_text(hwnd, ID_S_URL);
    let model = ctrl_text(hwnd, ID_S_MODEL);
    let dirty = shared.key_dirty.load(Ordering::SeqCst);
    let settings = {
        let Ok(conn) = shared.db.lock() else { return };
        let Ok(mut settings) = get_settings(&conn) else {
            return;
        };
        apply_engine_edit(&mut settings, &url, &model, &key, dirty, false);
        settings
    };
    let shared = shared.clone();
    thread::spawn(move || {
        let result = test_engine_connection(&settings.engine);
        post_work(&shared, result.message, false);
    });
}

fn start_hook(shared: Arc<Shared>) {
    let cfg = config::load_config(&shared.paths.config_dir);
    let handler: HookHandler = {
        let shared = shared.clone();
        Arc::new(move |body: SourceTextBody| {
            let source = match body.source.as_deref() {
                Some("manual") => TextSourceKind::Manual,
                _ => TextSourceKind::Hook,
            };
            let outcome = shared.pipeline.submit_text(&shared.db, &body.text, source);
            json!({
                "accepted": outcome.accepted,
                "id": outcome.id,
                "translated": outcome.translated,
                "reason": outcome.reason,
            })
        })
    };
    match HookServer::start(&cfg.hook_host, cfg.hook_port, handler) {
        Ok(_) => logger::info(&format!(
            "Hook 桥接已监听 {}:{}",
            cfg.hook_host, cfg.hook_port
        )),
        Err(err) => logger::warn(&err.message),
    }
}

fn handle_history_cmd(shared: &Arc<Shared>, cmd: HistoryCmd) {
    match cmd {
        HistoryCmd::Manual(text) => {
            spawn_submit(shared, text, TextSourceKind::Manual);
        }
        HistoryCmd::Copy(id) => {
            let text = shared.db.lock().ok().and_then(|conn| {
                get_history_entry(&conn, id).ok().flatten().map(|entry| {
                    if entry.translated_text.is_empty() {
                        entry.source_text
                    } else {
                        entry.translated_text
                    }
                })
            });
            if let Some(text) = text {
                copy_clipboard(&text);
            }
        }
        HistoryCmd::Retranslate(id) => {
            spawn_retranslate(shared, id);
        }
        HistoryCmd::Speak(id) => {
            let payload = shared.db.lock().ok().and_then(|conn| {
                let entry = get_history_entry(&conn, id).ok().flatten()?;
                let settings = get_settings(&conn).ok()?;
                Some((entry.source_text, settings.tts))
            });
            if let Some((text, tts)) = payload {
                let _ = Tts::new().speak(&text, &tts);
            }
        }
        HistoryCmd::Export => {
            export_current(shared, ExportFormat::Txt);
        }
    }
}

fn copy_clipboard(text: &str) {
    unsafe {
        if OpenClipboard(HWND::default()).is_err() {
            return;
        }
        let _ = EmptyClipboard();
        let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
        let bytes = wide.len() * 2;
        if let Ok(handle) = GlobalAlloc(GMEM_MOVEABLE, bytes) {
            let ptr = GlobalLock(handle);
            if !ptr.is_null() {
                std::ptr::copy_nonoverlapping(wide.as_ptr() as *const u8, ptr as *mut u8, bytes);
                let _ = GlobalUnlock(handle);
                let _ = SetClipboardData(
                    CF_UNICODETEXT.0 as u32,
                    windows::Win32::Foundation::HANDLE(handle.0),
                );
            }
        }
        let _ = CloseClipboard();
    }
}

fn export_current(shared: &Shared, format: ExportFormat) {
    if let Ok(conn) = shared.db.lock() {
        let selected = *shared.selected_session.lock().unwrap();
        let session = selected
            .and_then(|id| get_session(&conn, id).ok().flatten())
            .or_else(|| {
                get_settings(&conn)
                    .ok()
                    .and_then(|settings| ensure_active_session(&conn, &settings.game_title).ok())
            });
        if let Some(session) = session {
            match save_export(
                &conn,
                &shared.paths.exports_dir,
                session.id,
                format,
                Some(&session),
            ) {
                Ok(path) => logger::info(&format!("已导出 {}", path.display())),
                Err(err) => logger::warn(&err.message),
            }
        }
    }
}

fn load_settings_into_ui(hwnd: HWND, shared: &Shared) {
    let settings = {
        let Ok(conn) = shared.db.lock() else { return };
        let Ok(settings) = get_settings(&conn) else {
            return;
        };
        settings
    };
    shared.loading.store(true, Ordering::SeqCst);
    set_ctrl(hwnd, ID_S_URL, &settings.engine.base_url);
    set_ctrl(hwnd, ID_S_MODEL, &settings.engine.model);
    let origin_key = key_for_origin(&settings, &settings.engine.base_url);
    set_ctrl(
        hwnd,
        ID_S_KEY,
        if origin_key.is_empty() {
            ""
        } else {
            MASKED_API_KEY
        },
    );
    shared.key_dirty.store(false, Ordering::SeqCst);
    let preset_idx = PRESETS
        .iter()
        .position(|p| p.id == settings.engine.preset)
        .unwrap_or(0) as i32;
    set_combo(hwnd, ID_S_PRESET, preset_idx);
    set_combo(
        hwnd,
        ID_S_OCR,
        if settings.ocr.engine == "tesseract" {
            1
        } else {
            0
        },
    );
    set_ctrl(hwnd, ID_S_LANG, &settings.ocr.language);
    set_ctrl(hwnd, ID_S_FPS, &settings.ocr.fps.to_string());
    set_ctrl(
        hwnd,
        ID_S_STAB,
        &settings.ocr.stability_threshold.to_string(),
    );
    set_ctrl(hwnd, ID_S_MIN, &settings.ocr.min_chars.to_string());
    set_ctrl(hwnd, ID_S_FONT, &settings.overlay.font_size.to_string());
    set_ctrl(hwnd, ID_S_OPACITY, &settings.overlay.opacity.to_string());
    set_ctrl(hwnd, ID_S_CTX, &settings.prompt.context_size.to_string());
    set_ctrl(hwnd, ID_S_STYLE, &settings.prompt.style);
    set_ctrl(hwnd, ID_S_HK1, &settings.hotkeys.toggle_capture);
    set_ctrl(hwnd, ID_S_HK2, &settings.hotkeys.toggle_overlay);
    set_ctrl(hwnd, ID_S_HK3, &settings.hotkeys.force_translate);
    set_ctrl(hwnd, ID_S_HK4, &settings.hotkeys.speak);
    set_ctrl(hwnd, ID_S_HK5, &settings.hotkeys.toggle_history);
    set_ctrl(hwnd, ID_S_DATA, &shared.paths.data_dir.to_string_lossy());
    set_ctrl(hwnd, ID_S_DIAG, "正在检测 OCR 与缓存…");
    shared.loading.store(false, Ordering::SeqCst);
}

fn start_diagnostics(hwnd: HWND) {
    let hwnd_bits = hwnd.0 as isize;
    thread::spawn(move || {
        let (has_ja, langs, err) = super::ocr::japanese_status();
        let payload = Box::new(DiagResult { has_ja, langs, err });
        unsafe {
            let _ = PostMessageW(
                HWND(hwnd_bits as *mut _),
                WM_DIAG_DONE,
                WPARAM(0),
                LPARAM(Box::into_raw(payload) as isize),
            );
        }
    });
}

fn refresh_diagnostics(hwnd: HWND, shared: &Shared, settings: &AppSettings, diag: &DiagResult) {
    let has_ja = diag.has_ja;
    let langs = &diag.langs;
    let err = diag.err.clone();
    let stats = shared
        .db
        .lock()
        .ok()
        .and_then(|c| cache_stats(&c).ok())
        .unwrap_or((0, 0));
    let mut lines = vec![
        format!("数据目录：{}", shared.paths.data_dir.display()),
        format!("数据库：{}", shared.paths.db_path.display()),
        format!("Hook：127.0.0.1:8790  POST /api/source/text"),
        format!("OCR 引擎：{}", settings.ocr.engine),
        format!("日语 OCR：{}", if has_ja { "已安装" } else { "未安装" }),
        format!(
            "可用语言：{}",
            if langs.is_empty() {
                "—".into()
            } else {
                langs.join(", ")
            }
        ),
        {
            let windows = capture::list_windows();
            let fg = capture::foreground_handle();
            let foreground = windows.iter().find(|w| w.handle == fg);
            let title = foreground.map(|w| w.title.as_str()).unwrap_or("—");
            let size = foreground
                .map(|w| {
                    format!(
                        "{}×{} @ {},{}",
                        w.rect.width.round() as i32,
                        w.rect.height.round() as i32,
                        w.rect.x.round() as i32,
                        w.rect.y.round() as i32
                    )
                })
                .unwrap_or_else(|| "—".into());
            format!(
                "可见窗口：{} 个 · 前台：{} ({})",
                windows.len(),
                title,
                size
            )
        },
        format!("缓存 {} 条 · 命中 {} 次", stats.0, stats.1),
        format!(
            "API Key：{}",
            if settings.engine.api_key.is_empty() {
                "未设置".to_string()
            } else {
                mask_api_key(&settings.engine.api_key)
            }
        ),
    ];
    if let Some(err) = err {
        lines.push(format!("OCR 诊断：{err}"));
    }
    if !has_ja {
        lines.push(
            "未检测到日语 OCR。请在 Windows 设置中添加日本語并勾选光学字符识别，或改用 Tesseract。"
                .into(),
        );
    }
    shared.loading.store(true, Ordering::SeqCst);
    set_ctrl(hwnd, ID_S_DIAG, &lines.join("\r\n"));
    set_ctrl(
        hwnd,
        ID_OCR_STATUS,
        &format!(
            "OCR：{} · Hook：127.0.0.1:8790 · {}",
            settings.ocr.engine,
            if has_ja {
                "日语包就绪"
            } else {
                "日语包缺失"
            }
        ),
    );
    shared.loading.store(false, Ordering::SeqCst);
}

fn refresh_dashboard(hwnd: HWND, shared: &Shared) {
    let lines = {
        let Ok(conn) = shared.db.lock() else { return };
        let settings = get_settings(&conn).unwrap_or_default();
        let session = ensure_active_session(&conn, &settings.game_title).ok();
        let items = session
            .as_ref()
            .and_then(|s| list_history(&conn, s.id, 8, None).ok())
            .unwrap_or_default();
        items
            .iter()
            .rev()
            .map(|item| {
                format!(
                    "{}  |  {}",
                    item.source_text.replace('\n', " "),
                    item.translated_text
                )
            })
            .collect::<Vec<_>>()
    };
    shared.loading.store(true, Ordering::SeqCst);
    fill_list(hwnd, ID_RECENT, &lines);
    let src = shared
        .pipeline
        .current_source
        .lock()
        .ok()
        .map(|s| s.clone())
        .unwrap_or_default();
    let dst = shared
        .pipeline
        .current_translated
        .lock()
        .ok()
        .map(|s| s.clone())
        .unwrap_or_default();
    if !src.is_empty() {
        set_ctrl(hwnd, ID_PREVIEW_SRC, &src);
    }
    if !dst.is_empty() {
        set_ctrl(hwnd, ID_PREVIEW_DST, &dst);
    }
    refresh_history_window(shared);
    refresh_records(hwnd, shared);
    refresh_glossary(hwnd, shared);
    shared.loading.store(false, Ordering::SeqCst);
}

fn refresh_history_window(shared: &Shared) {
    let hwnd = HWND(*shared.history.lock().unwrap() as *mut _);
    if hwnd.0.is_null() {
        return;
    }
    let items = {
        let Ok(conn) = shared.db.lock() else { return };
        let Ok(settings) = get_settings(&conn) else {
            return;
        };
        let Ok(session) = ensure_active_session(&conn, &settings.game_title) else {
            return;
        };
        list_history(&conn, session.id, 200, None).unwrap_or_default()
    };
    history_win::refresh(hwnd, &items);
}

fn refresh_glossary(hwnd: HWND, shared: &Shared) {
    let keyword = ctrl_text(hwnd, ID_G_SEARCH);
    let items = {
        let Ok(conn) = shared.db.lock() else { return };
        list_glossary(&conn, Some(&keyword)).unwrap_or_default()
    };
    *shared.glossary_ids.lock().unwrap() = items.iter().map(|i| i.id).collect();
    let lines: Vec<String> = items
        .iter()
        .map(|item| {
            format!(
                "{} → {}  {}{}",
                item.source,
                item.target,
                if item.note.is_empty() {
                    String::new()
                } else {
                    format!("（{}） ", item.note)
                },
                if item.enabled { "" } else { "[停用]" }
            )
        })
        .collect();
    let was_loading = shared.loading.swap(true, Ordering::SeqCst);
    fill_list(hwnd, ID_G_LIST, &lines);
    shared.loading.store(was_loading, Ordering::SeqCst);
}

fn refresh_records(hwnd: HWND, shared: &Shared) {
    let (names, lines, history_ids, selected_index) = {
        let Ok(conn) = shared.db.lock() else { return };
        let sessions = list_sessions(&conn).unwrap_or_default();
        *shared.session_ids.lock().unwrap() = sessions.iter().map(|s| s.id).collect();
        let names: Vec<String> = sessions.iter().map(|s| s.name.clone()).collect();
        let mut selected = *shared.selected_session.lock().unwrap();
        if selected.is_none() || !sessions.iter().any(|s| Some(s.id) == selected) {
            selected = sessions.first().map(|s| s.id);
            *shared.selected_session.lock().unwrap() = selected;
        }
        let selected_index = selected
            .and_then(|id| sessions.iter().position(|s| s.id == id))
            .unwrap_or(0) as i32;
        let items = selected
            .and_then(|id| list_history(&conn, id, 200, None).ok())
            .unwrap_or_default();
        let history_ids: Vec<i64> = items.iter().map(|i| i.id).collect();
        let lines: Vec<String> = items
            .iter()
            .map(|item| {
                format!(
                    "#{} {} | {}",
                    item.seq,
                    item.source_text.replace('\n', " "),
                    item.translated_text
                )
            })
            .collect();
        (names, lines, history_ids, selected_index)
    };
    *shared.history_ids.lock().unwrap() = history_ids;
    let was_loading = shared.loading.swap(true, Ordering::SeqCst);
    if names.is_empty() {
        fill_combo(hwnd, ID_R_SESSION, std::iter::empty());
    } else {
        fill_combo(hwnd, ID_R_SESSION, names.iter().map(|s| s.as_str()));
        set_combo(hwnd, ID_R_SESSION, selected_index);
    }
    fill_list(hwnd, ID_R_LIST, &lines);
    shared.loading.store(was_loading, Ordering::SeqCst);
}

fn save_settings_from_ui(hwnd: HWND, shared: &Shared) {
    let preset_idx = combo_sel(hwnd, ID_S_PRESET).max(0) as usize;
    let url = ctrl_text(hwnd, ID_S_URL);
    let model = ctrl_text(hwnd, ID_S_MODEL);
    let key = ctrl_text(hwnd, ID_S_KEY);
    let ocr_engine = combo_sel(hwnd, ID_S_OCR);
    let language = ctrl_text(hwnd, ID_S_LANG);
    let fps = ctrl_text(hwnd, ID_S_FPS);
    let stab = ctrl_text(hwnd, ID_S_STAB);
    let min_chars = ctrl_text(hwnd, ID_S_MIN);
    let font = ctrl_text(hwnd, ID_S_FONT);
    let opacity = ctrl_text(hwnd, ID_S_OPACITY);
    let ctx = ctrl_text(hwnd, ID_S_CTX);
    let style = ctrl_text(hwnd, ID_S_STYLE);
    let hk1 = ctrl_text(hwnd, ID_S_HK1);
    let hk2 = ctrl_text(hwnd, ID_S_HK2);
    let hk3 = ctrl_text(hwnd, ID_S_HK3);
    let hk4 = ctrl_text(hwnd, ID_S_HK4);
    let hk5 = ctrl_text(hwnd, ID_S_HK5);
    let data_dir = ctrl_text(hwnd, ID_S_DATA);

    let Ok(conn) = shared.db.lock() else { return };
    let mut settings = get_settings(&conn).unwrap_or_default();
    if let Some(preset) = PRESETS.get(preset_idx) {
        settings.engine.preset = preset.id.to_string();
        if preset.id != "custom" {
            if !preset.base_url.is_empty() {
                settings.engine.base_url = preset.base_url.to_string();
            }
            if !preset.model.is_empty() {
                settings.engine.model = preset.model.to_string();
            }
        }
    }
    let resolved_url = if !url.trim().is_empty() {
        url
    } else {
        settings.engine.base_url.clone()
    };
    let resolved_model = if !model.trim().is_empty() {
        model
    } else {
        settings.engine.model.clone()
    };
    apply_engine_edit(
        &mut settings,
        &resolved_url,
        &resolved_model,
        &key,
        shared.key_dirty.load(Ordering::SeqCst),
        false,
    );
    shared.key_dirty.store(false, Ordering::SeqCst);
    settings.ocr.engine = if ocr_engine == 1 {
        "tesseract".into()
    } else {
        "windows".into()
    };
    settings.ocr.language = language;
    settings.ocr.fps = fps.parse().unwrap_or(settings.ocr.fps).clamp(1.0, 5.0);
    settings.ocr.stability_threshold = stab
        .parse()
        .unwrap_or(settings.ocr.stability_threshold)
        .clamp(1, 5);
    settings.ocr.min_chars = min_chars
        .parse()
        .unwrap_or(settings.ocr.min_chars)
        .clamp(1, 20);
    settings.overlay.font_size = font
        .parse()
        .unwrap_or(settings.overlay.font_size)
        .clamp(12.0, 40.0);
    settings.overlay.opacity = opacity
        .parse()
        .unwrap_or(settings.overlay.opacity)
        .clamp(0.2, 1.0);
    settings.prompt.context_size = ctx
        .parse()
        .unwrap_or(settings.prompt.context_size)
        .clamp(0, 20);
    settings.prompt.style = style;
    settings.hotkeys.toggle_capture = hk1;
    settings.hotkeys.toggle_overlay = hk2;
    settings.hotkeys.force_translate = hk3;
    settings.hotkeys.speak = hk4;
    settings.hotkeys.toggle_history = hk5;
    let _ = save_settings(&conn, &settings);
    drop(conn);

    if !data_dir.trim().is_empty() && data_dir != shared.paths.data_dir.to_string_lossy() {
        let _ = config::set_data_dir(&shared.paths.config_dir, std::path::Path::new(&data_dir));
    }
    let _ = hotkeys::register_all(hwnd, &settings.hotkeys);
    load_settings_into_ui(hwnd, shared);
}

fn reset_capture_state(shared: &Shared) {
    if let Ok(mut gate) = shared.frame_gate.lock() {
        gate.reset();
    }
    shared.pipeline.reset();
}

fn start_capture(shared: &Arc<Shared>) {
    if shared.capturing.swap(true, Ordering::SeqCst) {
        return;
    }
    let bound_handle = *shared.target_hwnd.lock().unwrap();
    let has_bound = !is_own_window(shared, bound_handle) && capture::window_rect(bound_handle).is_some();
    let mut region = shared.region.lock().unwrap().clone();
    if !has_bound && region.is_none() {
        let handle = capture::foreground_handle();
        if !is_own_window(shared, handle) {
            *shared.target_hwnd.lock().unwrap() = handle;
            if let Some(rect) = capture::window_rect(handle) {
                let fallback = capture::bottom_thirty_percent(&rect);
                region = Some(fallback.clone());
                *shared.region.lock().unwrap() = Some(fallback.clone());
                if let Ok(conn) = shared.db.lock() {
                    if let Ok(mut settings) = get_settings(&conn) {
                        settings.capture.region = Some(fallback);
                        let _ = save_settings(&conn, &settings);
                    }
                }
            }
        }
    }
    if !has_bound && region.is_none() {
        shared.capturing.store(false, Ordering::SeqCst);
        logger::warn("请先绑定游戏窗口或选择识别区域");
        return;
    }
    if let Ok(previous) = shared.capture_cancel.lock() {
        previous.store(true, Ordering::SeqCst);
    }
    let token = Arc::new(AtomicBool::new(false));
    *shared.capture_cancel.lock().unwrap() = token.clone();
    let generation = shared.capture_generation.fetch_add(1, Ordering::SeqCst) + 1;
    reset_capture_state(shared);
    let shared_cap = shared.clone();
    thread::spawn(move || capture_loop(shared_cap, token, generation));
    let overlay = HWND(*shared.overlay.lock().unwrap() as *mut _);
    overlay::set_visible(overlay, true);
}

fn stop_capture(shared: &Shared) {
    shared.capturing.store(false, Ordering::SeqCst);
    if let Ok(token) = shared.capture_cancel.lock() {
        token.store(true, Ordering::SeqCst);
    }
    shared.capture_generation.fetch_add(1, Ordering::SeqCst);
    reset_capture_state(shared);
}

fn capture_loop(shared: Arc<Shared>, cancel: Arc<AtomicBool>, generation: u64) {
    let windows_ocr = WindowsOcr::new().ok();
    let tess = TesseractCli::new(shared.paths.tmp_dir.clone());
    while !cancel.load(Ordering::SeqCst)
        && shared.capture_generation.load(Ordering::SeqCst) == generation
    {
        let settings = shared
            .db
            .lock()
            .ok()
            .and_then(|c| get_settings(&c).ok())
            .unwrap_or_default();
        let fps = settings.ocr.fps.clamp(1.0, 5.0);
        let region = {
            let bound = *shared.target_hwnd.lock().unwrap();
            if !is_own_window(&shared, bound) {
                if let Some(win_rect) = capture::window_rect(bound) {
                    if let Some(rel) = shared.relative_region.lock().unwrap().clone() {
                        Some(TextBounds {
                            x: win_rect.x + rel.x,
                            y: win_rect.y + rel.y,
                            width: rel.width,
                            height: rel.height,
                        })
                    } else {
                        Some(capture::bottom_thirty_percent(&win_rect))
                    }
                } else {
                    shared.region.lock().unwrap().clone()
                }
            } else {
                shared.region.lock().unwrap().clone()
            }
        };
        if let Some(region) = region {
            let grabbed = grab_region(&region).or_else(|_| {
                let handle = *shared.target_hwnd.lock().unwrap();
                capture::grab_window(handle)
            });
            if let Ok(frame) = grabbed {
                if cancel.load(Ordering::SeqCst)
                    || shared.capture_generation.load(Ordering::SeqCst) != generation
                {
                    break;
                }
                let hash = fingerprint(&frame);
                let decision = shared
                    .frame_gate
                    .lock()
                    .map(|mut gate| gate.decide(hash))
                    .unwrap_or(FrameDecision::Skip);
                let ocr_text = match decision {
                    FrameDecision::Skip => None,
                    FrameDecision::Reuse(text) => Some(Ok(crate::ocr::OcrResult {
                        text,
                        lines: Vec::new(),
                        engine: settings.ocr.engine.clone(),
                        latency_ms: 0,
                    })),
                    FrameDecision::RunOcr => Some(if settings.ocr.engine == "tesseract" {
                        tess.recognize_bgra(
                            frame.width,
                            frame.height,
                            &frame.bgra,
                            &settings.ocr.language,
                        )
                    } else if let Some(ocr) = windows_ocr.as_ref() {
                        ocr.recognize_bgra(
                            frame.width,
                            frame.height,
                            &frame.bgra,
                            &settings.ocr.language,
                        )
                    } else {
                        Err(AppError::new("Windows OCR 不可用"))
                    }),
                };
                if let Some(result) = ocr_text {
                    match result {
                        Ok(ocr) => {
                            if let Ok(mut gate) = shared.frame_gate.lock() {
                                gate.remember_ocr(&ocr.text);
                            }
                            if cancel.load(Ordering::SeqCst)
                                || shared.capture_generation.load(Ordering::SeqCst) != generation
                            {
                                break;
                            }
                            let outcome = shared.pipeline.handle_ocr_result(&shared.db, ocr);
                            let settled = outcome.accepted
                                || matches!(
                                    outcome.reason.as_deref(),
                                    Some("与上一句重复") | Some("未识别到文字")
                                );
                            if settled {
                                if let Ok(mut gate) = shared.frame_gate.lock() {
                                    gate.mark_settled();
                                }
                            }
                        }
                        Err(err) => logger::warn(&err.message),
                    }
                }
            }
        }
        thread::sleep(Duration::from_millis((1000.0 / fps) as u64));
    }
}

fn pick_region(shared: &Arc<Shared>, instance: windows::Win32::Foundation::HINSTANCE) {
    let shared_cb = shared.clone();
    selector::open(
        instance,
        Box::new(move |region| {
            if let Some(region) = region {
                let bound = *shared_cb.target_hwnd.lock().unwrap();
                if !is_own_window(&shared_cb, bound) {
                    if let Some(win_rect) = capture::window_rect(bound) {
                        *shared_cb.relative_region.lock().unwrap() = Some(TextBounds {
                            x: region.x - win_rect.x,
                            y: region.y - win_rect.y,
                            width: region.width,
                            height: region.height,
                        });
                    }
                } else {
                    *shared_cb.relative_region.lock().unwrap() = None;
                }
                *shared_cb.region.lock().unwrap() = Some(region.clone());
                reset_capture_state(&shared_cb);
                if let Ok(conn) = shared_cb.db.lock() {
                    if let Ok(mut settings) = get_settings(&conn) {
                        settings.capture.region = Some(region);
                        let _ = save_settings(&conn, &settings);
                    }
                }
            }
        }),
    );
}

fn apply_pipeline_event(hwnd: HWND, shared: &Shared, event: PipelineEvent) {
    match event {
        PipelineEvent::Status { stage, detail } => {
            let text = if let Some(detail) = detail {
                format!("{} · {}", stage.label(), detail)
            } else {
                stage.label().to_string()
            };
            set_ctrl(hwnd, ID_STATUS, &text);
        }
        PipelineEvent::OcrText { text } => {
            set_ctrl(hwnd, ID_PREVIEW_SRC, &text);
        }
        PipelineEvent::LineStart { source_text, .. } => {
            set_ctrl(hwnd, ID_PREVIEW_SRC, &source_text);
            set_ctrl(hwnd, ID_PREVIEW_DST, "");
            update_overlay(shared, &source_text, "");
        }
        PipelineEvent::LineDelta { delta, .. } => {
            let mut current = ctrl_text(hwnd, ID_PREVIEW_DST);
            current.push_str(&delta);
            set_ctrl(hwnd, ID_PREVIEW_DST, &current);
            let src = ctrl_text(hwnd, ID_PREVIEW_SRC);
            update_overlay(shared, &src, &current);
        }
        PipelineEvent::LineDone {
            source_text,
            translated_text,
            ..
        } => {
            set_ctrl(hwnd, ID_PREVIEW_SRC, &source_text);
            set_ctrl(hwnd, ID_PREVIEW_DST, &translated_text);
            update_overlay(shared, &source_text, &translated_text);
            refresh_dashboard(hwnd, shared);
            let settings = shared
                .db
                .lock()
                .ok()
                .and_then(|conn| get_settings(&conn).ok());
            if let Some(settings) = settings {
                if settings.tts.auto_speak {
                    let _ = Tts::new().speak(&source_text, &settings.tts);
                }
            }
        }
        PipelineEvent::LineError { message, .. } => {
            set_ctrl(
                hwnd,
                ID_STATUS,
                &format!("{} · {}", PipelineStage::Error.label(), message),
            );
            set_ctrl(hwnd, ID_PREVIEW_DST, &message);
        }
    }
}

fn update_overlay(shared: &Shared, source: &str, translated: &str) {
    let hwnd = HWND(*shared.overlay.lock().unwrap() as *mut _);
    if hwnd.0.is_null() {
        return;
    }
    let settings = {
        let Ok(conn) = shared.db.lock() else { return };
        get_settings(&conn).ok()
    };
    if let Some(settings) = settings {
        overlay::update_text(hwnd, source, translated, &settings.overlay);
    }
}

fn refresh_window_list(hwnd: HWND, shared: &Shared) {
    let current = *shared.target_hwnd.lock().unwrap();
    let mut handles = vec![0isize];
    let mut labels = vec!["未绑定窗口（屏幕区域模式）".to_string()];
    for info in capture::list_windows() {
        if is_own_window(shared, info.handle) {
            continue;
        }
        let title = info.title.trim();
        if title == "Program Manager"
            || title == "Windows Input Experience"
            || title == "Settings"
            || title.is_empty()
        {
            continue;
        }
        let short: String = if title.chars().count() > 42 {
            format!("{}…", title.chars().take(42).collect::<String>())
        } else {
            title.to_string()
        };
        handles.push(info.handle);
        labels.push(short);
    }
    let sel = handles.iter().position(|&h| h == current).unwrap_or(0);
    if sel == 0 && current != 0 {
        *shared.target_hwnd.lock().unwrap() = 0;
        *shared.relative_region.lock().unwrap() = None;
    }
    *shared.window_handles.lock().unwrap() = handles;
    let refs: Vec<&str> = labels.iter().map(|s| s.as_str()).collect();
    fill_combo(hwnd, ID_TARGET_WIN, refs);
    set_combo(hwnd, ID_TARGET_WIN, sel as i32);
}
fn is_own_window(shared: &Shared, handle: isize) -> bool {
    if handle == 0 {
        return true;
    }
    let panel = *shared.panel.lock().unwrap();
    let overlay = *shared.overlay.lock().unwrap();
    let history = *shared.history.lock().unwrap();
    handle == panel || handle == overlay || handle == history
}

fn follow_overlay(shared: &Shared) {
    let handle = *shared.target_hwnd.lock().unwrap();
    if is_own_window(shared, handle) {
        return;
    }
    let Some(rect) = capture::window_rect(handle) else {
        return;
    };
    let hwnd = HWND(*shared.overlay.lock().unwrap() as *mut _);
    if hwnd.0.is_null() {
        return;
    }
    let settings = {
        let Ok(conn) = shared.db.lock() else { return };
        get_settings(&conn).ok()
    };
    if let Some(settings) = settings {
        let has_custom_pos = settings.overlay.offset_x != 0.0 || settings.overlay.offset_y != 0.0;
        if settings.capture.follow_window && settings.overlay.locked && !has_custom_pos {
            overlay::follow_rect(
                hwnd,
                rect.x as i32,
                rect.y as i32,
                rect.width as i32,
                rect.height as i32,
                settings.overlay.width as i32,
                180,
            );
        }
    }
}

fn command_matches(id: isize, notify: u32) -> bool {
    match id {
        ID_S_PRESET | ID_S_OCR | ID_R_SESSION | ID_R_FORMAT | ID_TARGET_WIN => notify == CBN_SELCHANGE,
        ID_G_SEARCH | ID_S_KEY | ID_S_URL => notify == EN_CHANGE,
        ID_G_LIST | ID_R_LIST | ID_RECENT => false,
        _ => notify == BN_CLICKED,
    }
}

fn handle_command(hwnd: HWND, shared: &Arc<Shared>, id: isize) {
    match id {
        ID_NAV_DASH => {
            *shared.tab.lock().unwrap() = 0;
            show_tab(hwnd, 0);
        }
        ID_NAV_GLOSS => {
            *shared.tab.lock().unwrap() = 1;
            show_tab(hwnd, 1);
            refresh_glossary(hwnd, shared);
        }
        ID_G_SEARCH => refresh_glossary(hwnd, shared),
        ID_NAV_REC => {
            *shared.tab.lock().unwrap() = 2;
            show_tab(hwnd, 2);
            refresh_records(hwnd, shared);
        }
        ID_NAV_SET => {
            *shared.tab.lock().unwrap() = 3;
            show_tab(hwnd, 3);
            load_settings_into_ui(hwnd, shared);
            unsafe {
                let _ = PostMessageW(hwnd, WM_DIAG, WPARAM(0), LPARAM(0));
            }
        }
        ID_START => start_capture(shared),
        ID_STOP => stop_capture(shared),
        ID_WIN_REFRESH => refresh_window_list(hwnd, shared),
        ID_TARGET_WIN => {
            let sel = combo_sel(hwnd, ID_TARGET_WIN);
            let handle = if sel >= 0 {
                shared
                    .window_handles
                    .lock()
                    .unwrap()
                    .get(sel as usize)
                    .copied()
                    .unwrap_or(0)
            } else {
                0
            };
            *shared.target_hwnd.lock().unwrap() = handle;
            *shared.relative_region.lock().unwrap() = None;
            reset_capture_state(shared);
            if handle == 0 {
                set_ctrl(hwnd, ID_STATUS, "已解除窗口绑定（使用屏幕区域）");
            } else {
                let title = ctrl_text(hwnd, ID_TARGET_WIN);
                set_ctrl(hwnd, ID_STATUS, &format!("已绑定窗口：{title}"));
            }
        }
        ID_REGION => {
            let instance = unsafe { GetModuleHandleW(None).unwrap_or_default() };
            pick_region(shared, windows::Win32::Foundation::HINSTANCE(instance.0));
        }
        ID_FORCE => {
            let text = {
                let ocr = shared
                    .pipeline
                    .last_ocr_text
                    .lock()
                    .ok()
                    .map(|s| s.clone())
                    .unwrap_or_default();
                if ocr.is_empty() {
                    ctrl_text(hwnd, ID_PREVIEW_SRC)
                } else {
                    ocr
                }
            };
            spawn_force(shared, text);
        }
        ID_SPEAK => {
            let text = ctrl_text(hwnd, ID_PREVIEW_SRC);
            let settings = shared
                .db
                .lock()
                .ok()
                .and_then(|conn| get_settings(&conn).ok());
            if let Some(settings) = settings {
                let _ = Tts::new().speak(&text, &settings.tts);
            }
        }
        ID_COPY => copy_clipboard(&ctrl_text(hwnd, ID_PREVIEW_DST)),
        ID_MANUAL_GO => {
            let text = ctrl_text(hwnd, ID_MANUAL);
            spawn_submit(shared, text, TextSourceKind::Manual);
            set_ctrl(hwnd, ID_MANUAL, "");
        }
        ID_LOCK => {
            let locked = {
                let Ok(conn) = shared.db.lock() else { return };
                let Ok(mut settings) = get_settings(&conn) else {
                    return;
                };
                settings.overlay.locked = !settings.overlay.locked;
                let _ = save_settings(&conn, &settings);
                settings.overlay.locked
            };
            let overlay = HWND(*shared.overlay.lock().unwrap() as *mut _);
            overlay::apply_lock(overlay, locked);
            set_ctrl(hwnd, ID_LOCK, if locked { "解锁字幕拖动" } else { "锁定字幕位置" });
            if !locked {
                overlay::set_visible(overlay, true);
            }
        }
        ID_OVERLAY_VIS => {
            let overlay = HWND(*shared.overlay.lock().unwrap() as *mut _);
            unsafe {
                let visible =
                    windows::Win32::UI::WindowsAndMessaging::IsWindowVisible(overlay).as_bool();
                overlay::set_visible(overlay, !visible);
            }
        }
        ID_HISTORY_VIS => {
            let history = HWND(*shared.history.lock().unwrap() as *mut _);
            unsafe {
                let visible =
                    windows::Win32::UI::WindowsAndMessaging::IsWindowVisible(history).as_bool();
                history_win::set_visible(history, !visible);
            }
        }
        ID_G_ADD => {
            let source = ctrl_text(hwnd, ID_G_SRC);
            let target = ctrl_text(hwnd, ID_G_DST);
            let note = ctrl_text(hwnd, ID_G_NOTE);
            if let Ok(conn) = shared.db.lock() {
                let _ = upsert_glossary(
                    &conn,
                    UpsertGlossaryInput {
                        id: None,
                        source,
                        target,
                        note: Some(note),
                        enabled: Some(true),
                    },
                );
            }
            set_ctrl(hwnd, ID_G_SRC, "");
            set_ctrl(hwnd, ID_G_DST, "");
            set_ctrl(hwnd, ID_G_NOTE, "");
            refresh_glossary(hwnd, shared);
        }
        ID_G_DEL => {
            let sel = list_sel(hwnd, ID_G_LIST);
            if sel >= 0 {
                if let Some(id) = shared
                    .glossary_ids
                    .lock()
                    .unwrap()
                    .get(sel as usize)
                    .copied()
                {
                    if let Ok(conn) = shared.db.lock() {
                        let _ = delete_glossary(&conn, id);
                    }
                }
            }
            refresh_glossary(hwnd, shared);
        }
        ID_G_TOGGLE => {
            let sel = list_sel(hwnd, ID_G_LIST);
            if sel >= 0 {
                if let Some(id) = shared
                    .glossary_ids
                    .lock()
                    .unwrap()
                    .get(sel as usize)
                    .copied()
                {
                    if let Ok(conn) = shared.db.lock() {
                        if let Ok(items) = list_glossary(&conn, None) {
                            if let Some(item) = items.iter().find(|i| i.id == id) {
                                let _ = set_glossary_enabled(&conn, id, !item.enabled);
                            }
                        }
                    }
                }
            }
            refresh_glossary(hwnd, shared);
        }
        ID_G_EXPORT => {
            if let Ok(conn) = shared.db.lock() {
                if let Ok(csv) = export_glossary_csv(&conn) {
                    let path = shared.paths.exports_dir.join("glossary.csv");
                    let _ = std::fs::write(&path, csv);
                    logger::info(&format!("术语表已导出 {}", path.display()));
                }
            }
        }
        ID_G_IMPORT => {
            let path = shared.paths.exports_dir.join("glossary.csv");
            if let Ok(content) = std::fs::read_to_string(&path) {
                if let Ok(conn) = shared.db.lock() {
                    let _ = import_glossary_csv(&conn, &content);
                }
                refresh_glossary(hwnd, shared);
            } else {
                logger::warn("请先把 glossary.csv 放到数据目录 exports/ 后再导入");
            }
        }
        ID_R_EXPORT => {
            let format = match combo_sel(hwnd, ID_R_FORMAT) {
                1 => ExportFormat::Csv,
                2 => ExportFormat::Srt,
                _ => ExportFormat::Txt,
            };
            export_current(shared, format);
        }
        ID_R_REFRESH => refresh_records(hwnd, shared),
        ID_R_COPY | ID_R_RE | ID_R_SPEAK => {
            let sel = list_sel(hwnd, ID_R_LIST);
            if sel >= 0 {
                if let Some(hid) = shared
                    .history_ids
                    .lock()
                    .unwrap()
                    .get(sel as usize)
                    .copied()
                {
                    let cmd = if id == ID_R_COPY {
                        HistoryCmd::Copy(hid)
                    } else if id == ID_R_RE {
                        HistoryCmd::Retranslate(hid)
                    } else {
                        HistoryCmd::Speak(hid)
                    };
                    handle_history_cmd(shared, cmd);
                }
            }
        }
        ID_S_TEST => {
            spawn_test_connection(hwnd, shared);
        }
        ID_S_CLEAR => {
            let url = ctrl_text(hwnd, ID_S_URL);
            let model = ctrl_text(hwnd, ID_S_MODEL);
            if let Ok(conn) = shared.db.lock() {
                if let Ok(mut settings) = get_settings(&conn) {
                    apply_engine_edit(&mut settings, &url, &model, "", true, true);
                    let _ = save_settings(&conn, &settings);
                }
            }
            shared.key_dirty.store(false, Ordering::SeqCst);
            set_ctrl(hwnd, ID_S_KEY, "");
            set_ctrl(hwnd, ID_S_DIAG, "已清除当前接口的 API Key");
        }
        ID_S_KEY => {
            if !shared.loading.load(Ordering::SeqCst) {
                shared.key_dirty.store(true, Ordering::SeqCst);
            }
        }
        ID_S_URL => {
            if shared.loading.load(Ordering::SeqCst) {
                return;
            }
            let url = ctrl_text(hwnd, ID_S_URL);
            let settings = shared
                .db
                .lock()
                .ok()
                .and_then(|conn| get_settings(&conn).ok())
                .unwrap_or_default();
            let key = key_for_origin(&settings, &url);
            shared.loading.store(true, Ordering::SeqCst);
            set_ctrl(
                hwnd,
                ID_S_KEY,
                if key.is_empty() { "" } else { MASKED_API_KEY },
            );
            shared.loading.store(false, Ordering::SeqCst);
            shared.key_dirty.store(false, Ordering::SeqCst);
        }
        ID_S_SAVE => save_settings_from_ui(hwnd, shared),
        ID_S_OPEN => {
            let path = shared.paths.data_dir.to_string_lossy().to_string();
            let wide_path = super::wide::wide(&path);
            unsafe {
                let _ = windows::Win32::UI::Shell::ShellExecuteW(
                    HWND::default(),
                    windows::core::w!("open"),
                    windows::core::PCWSTR(wide_path.as_ptr()),
                    None,
                    None,
                    windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL,
                );
            }
        }
        ID_S_SHOWSRC => {
            if let Ok(conn) = shared.db.lock() {
                if let Ok(mut settings) = get_settings(&conn) {
                    settings.overlay.show_source = !settings.overlay.show_source;
                    let _ = save_settings(&conn, &settings);
                }
            }
        }
        ID_S_PRESET => {
            let idx = combo_sel(hwnd, ID_S_PRESET).max(0) as usize;
            if let Some(preset) = PRESETS.get(idx) {
                if preset.id != "custom" {
                    shared.loading.store(true, Ordering::SeqCst);
                    set_ctrl(hwnd, ID_S_URL, preset.base_url);
                    set_ctrl(hwnd, ID_S_MODEL, preset.model);
                    let settings = shared
                        .db
                        .lock()
                        .ok()
                        .and_then(|conn| get_settings(&conn).ok())
                        .unwrap_or_default();
                    let key = key_for_origin(&settings, preset.base_url);
                    set_ctrl(
                        hwnd,
                        ID_S_KEY,
                        if key.is_empty() { "" } else { MASKED_API_KEY },
                    );
                    shared.loading.store(false, Ordering::SeqCst);
                    shared.key_dirty.store(false, Ordering::SeqCst);
                }
            }
        }
        ID_R_SESSION => {
            let sel = combo_sel(hwnd, ID_R_SESSION);
            if sel >= 0 {
                if let Some(id) = shared.session_ids.lock().unwrap().get(sel as usize).copied() {
                    *shared.selected_session.lock().unwrap() = Some(id);
                }
            }
            refresh_records(hwnd, shared);
        }
        _ => {}
    }
}

unsafe extern "system" fn panel_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut UiState;
    match msg {
        WM_ERASEBKGND => {
            if !ptr.is_null() {
                let hdc = windows::Win32::Graphics::Gdi::HDC(wparam.0 as *mut _);
                panel::erase_background(hwnd, hdc, &(&mut *ptr).theme);
                return LRESULT(1);
            }
        }
        WM_PAINT => {
            if !ptr.is_null() {
                panel::paint_background(hwnd, &(&mut *ptr).theme);
                return LRESULT(0);
            }
        }
        WM_CTLCOLORSTATIC | WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX | WM_CTLCOLORBTN => {
            if !ptr.is_null() {
                return panel::ctl_color(
                    &(&mut *ptr).theme,
                    wparam,
                    msg == WM_CTLCOLOREDIT || msg == WM_CTLCOLORLISTBOX,
                );
            }
        }
        WM_GETMINMAXINFO => {
            let info = lparam.0 as *mut MINMAXINFO;
            if !info.is_null() {
                (*info).ptMinTrackSize.x = 960;
                (*info).ptMinTrackSize.y = 640;
            }
            return LRESULT(0);
        }
        WM_SIZE => {
            if !ptr.is_null() {
                let tab = *(&mut *ptr).shared.tab.lock().unwrap();
                layout(hwnd, tab);
            }
        }
        x if x == WM_DIAG => {
            start_diagnostics(hwnd);
            return LRESULT(0);
        }
        x if x == WM_DIAG_DONE => {
            if lparam.0 != 0 {
                let diag = Box::from_raw(lparam.0 as *mut DiagResult);
                if !ptr.is_null() {
                    let settings = (&mut *ptr)
                        .shared
                        .db
                        .lock()
                        .ok()
                        .and_then(|conn| get_settings(&conn).ok())
                        .unwrap_or_default();
                    refresh_diagnostics(hwnd, &(&mut *ptr).shared, &settings, &diag);
                }
            }
            return LRESULT(0);
        }
        WM_COMMAND => {
            if !ptr.is_null() {
                let id = (wparam.0 & 0xFFFF) as usize;
                let notify = ((wparam.0 >> 16) & 0xFFFF) as u32;
                match id {
                    TRAY_SHOW => {
                        let _ = ShowWindow(hwnd, SW_SHOW);
                    }
                    TRAY_CAPTURE => {
                        if (&mut *ptr).shared.capturing.load(Ordering::SeqCst) {
                            stop_capture(&(&mut *ptr).shared);
                        } else {
                            start_capture(&(&mut *ptr).shared);
                        }
                    }
                    TRAY_OVERLAY => handle_command(hwnd, &(&mut *ptr).shared, ID_OVERLAY_VIS),
                    TRAY_QUIT => {
                        stop_capture(&(&mut *ptr).shared);
                        let _ = windows::Win32::UI::WindowsAndMessaging::DestroyWindow(hwnd);
                    }
                    _ => {
                        if !(&mut *ptr).shared.loading.load(Ordering::SeqCst)
                            && command_matches(id as isize, notify)
                        {
                            handle_command(hwnd, &(&mut *ptr).shared, id as isize);
                        }
                    }
                }
            }
            return LRESULT(0);
        }
        WM_HOTKEY => {
            if !ptr.is_null() {
                match wparam.0 as i32 {
                    HK_CAPTURE => {
                        if (&mut *ptr).shared.capturing.load(Ordering::SeqCst) {
                            stop_capture(&(&mut *ptr).shared);
                        } else {
                            start_capture(&(&mut *ptr).shared);
                        }
                    }
                    HK_OVERLAY => handle_command(hwnd, &(&mut *ptr).shared, ID_OVERLAY_VIS),
                    HK_FORCE => handle_command(hwnd, &(&mut *ptr).shared, ID_FORCE),
                    HK_SPEAK => handle_command(hwnd, &(&mut *ptr).shared, ID_SPEAK),
                    HK_HISTORY => handle_command(hwnd, &(&mut *ptr).shared, ID_HISTORY_VIS),
                    _ => {}
                }
            }
        }
        WM_TIMER => {
            if !ptr.is_null() {
                follow_overlay(&(&mut *ptr).shared);
            }
        }
        x if x == WM_WORK_DONE => {
            if lparam.0 != 0 {
                let result = Box::from_raw(lparam.0 as *mut WorkResult);
                if !ptr.is_null() {
                    if result.refresh {
                        refresh_dashboard(hwnd, &(&mut *ptr).shared);
                    } else if !result.message.is_empty() {
                        set_ctrl(hwnd, ID_S_DIAG, &result.message);
                    }
                }
            }
            return LRESULT(0);
        }
        x if x == WM_PIPELINE => {
            if lparam.0 != 0 {
                let event = Box::from_raw(lparam.0 as *mut PipelineEvent);
                if !ptr.is_null() {
                    apply_pipeline_event(hwnd, &(&mut *ptr).shared, *event);
                }
            }
            return LRESULT(0);
        }
        x if x == TRAY_MSG => {
            if let Some(cmd) = tray::handle(hwnd, lparam) {
                match cmd {
                    TRAY_SHOW => {
                        let _ = ShowWindow(hwnd, SW_SHOW);
                    }
                    _ => {}
                }
            }
        }
        WM_CLOSE => {
            if !ptr.is_null() && (&mut *ptr).shared.capturing.load(Ordering::SeqCst) {
                let _ = ShowWindow(hwnd, SW_HIDE);
                return LRESULT(0);
            }
        }
        WM_DESTROY => {
            if !ptr.is_null() {
                tray::remove(hwnd);
                hotkeys::unregister_all(hwnd);
                stop_capture(&(&mut *ptr).shared);
                (&mut *ptr)._tts.stop();
                drop(Box::from_raw(ptr));
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            }
            PostQuitMessage(0);
            return LRESULT(0);
        }
        _ => {}
    }

    windows::Win32::UI::WindowsAndMessaging::DefWindowProcW(hwnd, msg, wparam, lparam)
}
