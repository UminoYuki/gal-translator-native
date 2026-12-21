use gal_translator_native::config::{resolve_paths_from, save_config, AppConfig};
use gal_translator_native::db::cache::{get_cached, put_cached, CacheMemory, PutCacheInput};
use gal_translator_native::db::glossary::{
    list_enabled_glossary, upsert_glossary, UpsertGlossaryInput,
};
use gal_translator_native::db::history::{
    append_history, ensure_active_session, list_history, AppendHistoryInput,
};
use gal_translator_native::db::migrations::{apply_migrations, schema_version};
use gal_translator_native::db::settings::{default_settings, get_settings, save_settings};
use gal_translator_native::db::Database;
use gal_translator_native::exporter::{build_export, ExportFormat};
use gal_translator_native::hook::{parse_http_request, parse_source_text};
use gal_translator_native::ocr::normalize::post_process;
use gal_translator_native::ocr::RawOcrLine;
use gal_translator_native::prompt::{build_messages, PROMPT_VERSION};
use gal_translator_native::text::{build_cache_key, TextStabilizer};
use rusqlite::Connection;
use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

fn temp_dir() -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("gt-compat-{nanos}"));
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn migrations_create_original_schema() {
    let dir = temp_dir();
    let db = Database::open_path(&dir.join("gal-translator.db")).unwrap();
    let conn = db.lock().unwrap();
    let version: i64 = conn
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .unwrap();
    assert_eq!(version as usize, schema_version());

    for table in [
        "settings",
        "glossary",
        "cache_translations",
        "sessions",
        "history",
    ] {
        let count: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name=?1",
                [table],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(count, 1, "missing table {table}");
    }

    let cols: Vec<String> = conn
        .prepare("PRAGMA table_info(history)")
        .unwrap()
        .query_map([], |r| r.get::<_, String>(1))
        .unwrap()
        .filter_map(|r| r.ok())
        .collect();
    for col in [
        "id",
        "session_id",
        "seq",
        "source_text",
        "translated_text",
        "engine",
        "model",
        "cached",
        "latency_ms",
        "created_at",
    ] {
        assert!(cols.iter().any(|c| c == col), "missing history.{col}");
    }
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn opens_existing_electron_database() {
    let dir = temp_dir();
    let path = dir.join("gal-translator.db");
    {
        let conn = Connection::open(&path).unwrap();
        apply_migrations(&conn).unwrap();
        let settings = default_settings();
        save_settings(&conn, &settings).unwrap();
        conn.execute(
            "INSERT INTO glossary (source, target, note, enabled, created_at) VALUES ('先輩', '前辈', '', 1, 1)",
            [],
        )
        .unwrap();
    }

    let db = Database::open_path(&path).unwrap();
    let conn = db.lock().unwrap();
    let loaded = get_settings(&conn).unwrap();
    assert_eq!(loaded.engine.model, "deepseek-chat");
    assert_eq!(loaded.hotkeys.toggle_capture, "Alt+T");
    let glossary = list_enabled_glossary(&conn).unwrap();
    assert_eq!(glossary[0].source, "先輩");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn pre_migration_backup_is_created() {
    let dir = temp_dir();
    let path = dir.join("gal-translator.db");
    {
        let conn = Connection::open(&path).unwrap();
        apply_migrations(&conn).unwrap();
    }
    let _db = Database::open_path(&path).unwrap();
    let backups: Vec<_> = fs::read_dir(dir.join("backups"))
        .unwrap()
        .flatten()
        .collect();
    assert!(!backups.is_empty());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn settings_roundtrip_and_mask() {
    let dir = temp_dir();
    let db = Database::open_path(&dir.join("gal-translator.db")).unwrap();
    let conn = db.lock().unwrap();
    let mut settings = default_settings();
    settings.engine.api_key = "sk-abcdefghijklmnop".into();
    save_settings(&conn, &settings).unwrap();
    let loaded = get_settings(&conn).unwrap();
    assert_eq!(loaded.engine.api_key, "sk-abcdefghijklmnop");
    assert_eq!(
        gal_translator_native::db::settings::mask_api_key(&loaded.engine.api_key),
        "sk-a****mnop"
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn glossary_injection_and_cache() {
    let dir = temp_dir();
    let db = Database::open_path(&dir.join("gal-translator.db")).unwrap();
    let conn = db.lock().unwrap();
    upsert_glossary(
        &conn,
        UpsertGlossaryInput {
            id: None,
            source: "藤丸立香".into(),
            target: "藤丸立香".into(),
            note: Some("主角".into()),
            enabled: Some(true),
        },
    )
    .unwrap();
    let glossary = list_enabled_glossary(&conn).unwrap();
    let settings = get_settings(&conn).unwrap();
    let messages = build_messages("こんにちは、藤丸立香", &[], &settings, &glossary);
    assert!(messages[0].content.contains("藤丸立香 → 藤丸立香（主角）"));

    let memory = CacheMemory::new();
    let key = build_cache_key("こんにちは", &settings.engine.model, PROMPT_VERSION, 1);
    put_cached(
        &conn,
        &memory,
        PutCacheInput {
            key: key.clone(),
            source_text: "こんにちは".into(),
            translated_text: "你好".into(),
            engine: "openai-compatible".into(),
            model: settings.engine.model.clone(),
            prompt_version: PROMPT_VERSION.into(),
            glossary_version: 1,
        },
    )
    .unwrap();
    assert_eq!(
        get_cached(&conn, &memory, &key).unwrap().as_deref(),
        Some("你好")
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn history_export_formats() {
    let dir = temp_dir();
    let db = Database::open_path(&dir.join("gal-translator.db")).unwrap();
    let conn = db.lock().unwrap();
    let session = ensure_active_session(&conn, "测试").unwrap();
    append_history(
        &conn,
        AppendHistoryInput {
            session_id: session.id,
            source_text: "おはよう".into(),
            translated_text: Some("早上好".into()),
            engine: Some("llm".into()),
            model: Some("deepseek-chat".into()),
            cached: false,
            latency_ms: 20,
        },
    )
    .unwrap();
    let items = list_history(&conn, session.id, 10, None).unwrap();
    assert_eq!(items.len(), 1);

    let txt = build_export(&conn, session.id, ExportFormat::Txt, Some(&session)).unwrap();
    assert!(txt.content.contains("おはよう"));
    assert!(txt.content.contains("早上好"));
    let csv = build_export(&conn, session.id, ExportFormat::Csv, Some(&session)).unwrap();
    assert!(csv.content.contains("序号,原文,译文,时间,缓存"));
    let srt = build_export(&conn, session.id, ExportFormat::Srt, Some(&session)).unwrap();
    assert!(srt.content.contains(" --> "));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn ocr_normalize_and_stability() {
    let result = post_process(
        "",
        &[RawOcrLine {
            text: "│こんにちは。".into(),
            x: 0.0,
            y: 0.0,
            width: 10.0,
            height: 10.0,
        }],
        "windows",
        8,
        2,
    );
    assert_eq!(result.text, "こんにちは。");

    let mut gate = TextStabilizer::new(2);
    assert!(!gate.push("こんにちは。"));
    assert!(gate.push("「こんにちは」"));
}

#[test]
fn hook_parser_accepts_textractor_payload() {
    let raw = "POST /api/source/text HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\n\r\n{\"text\":\"フック\"}";
    let req = parse_http_request(raw).unwrap();
    assert_eq!(req.path, "/api/source/text");
    let body = parse_source_text(&req.body).unwrap();
    assert_eq!(body.text, "フック");
}

#[test]
fn config_and_settings_defaults() {
    let dir = temp_dir();
    save_config(
        &dir,
        &AppConfig {
            data_dir: dir.join("data").to_string_lossy().to_string(),
            hook_host: "127.0.0.1".into(),
            hook_port: 8790,
        },
    )
    .unwrap();
    let paths = resolve_paths_from(&dir, None).unwrap();
    assert!(paths.db_path.ends_with("gal-translator.db"));
    let settings = default_settings();
    assert_eq!(settings.ocr.stability_threshold, 2);
    assert_eq!(settings.ocr.min_chars, 2);
    assert_eq!(settings.hotkeys.force_translate, "Alt+F");
    let _ = fs::remove_dir_all(&dir);
}
