use gal_translator_native::db::cache::{get_cached, put_cached, CacheMemory, PutCacheInput};
use gal_translator_native::db::glossary::{list_glossary, upsert_glossary, UpsertGlossaryInput};
use gal_translator_native::db::history::{
    append_history, ensure_active_session, get_history_entry, history_count, AppendHistoryInput,
};
use gal_translator_native::db::migrations::apply_migrations;
use gal_translator_native::db::safety::backup_database;
use gal_translator_native::db::settings::{
    apply_engine_edit, default_settings, get_settings, key_for_origin, save_settings,
    MASKED_API_KEY,
};
use gal_translator_native::db::Database;
use gal_translator_native::framehash::{fingerprint_bgra, FrameDecision, StaticFrameGate};
use gal_translator_native::pipeline::{Pipeline, TextSourceKind};
use gal_translator_native::prompt::PROMPT_VERSION;
use gal_translator_native::text::{build_cache_key, TextStabilizer};
use gal_translator_native::translator::{test_engine_connection, translate_once, translate_stream};
use gal_translator_native::prompt::ChatMessage;
use rusqlite::Connection;
use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

fn temp_dir() -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("gt-reg-{nanos}"));
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[derive(Clone, Debug)]
struct Recorded {
    authorization: String,
    #[allow(dead_code)]
    body: String,
}

struct MockServer {
    base_url: String,
    requests: Arc<Mutex<Vec<Recorded>>>,
    stop: Arc<AtomicBool>,
}

impl MockServer {
    fn start(mode: MockMode) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let port = listener.local_addr().unwrap().port();
        let requests = Arc::new(Mutex::new(Vec::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let reqs = requests.clone();
        let stop_flag = stop.clone();
        thread::spawn(move || {
            while !stop_flag.load(Ordering::SeqCst) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        let _ = stream.set_nonblocking(false);
                        let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                        let mut buf = Vec::new();
                        let mut tmp = [0u8; 1024];
                        loop {
                            match stream.read(&mut tmp) {
                                Ok(0) => break,
                                Ok(n) => {
                                    buf.extend_from_slice(&tmp[..n]);
                                    if let Some(header_end) = find_headers(&buf) {
                                        let headers = String::from_utf8_lossy(&buf[..header_end]);
                                        let len = content_length(&headers);
                                        if buf.len() >= header_end + 4 + len {
                                            break;
                                        }
                                    }
                                }
                                Err(_) => break,
                            }
                        }
                        let raw = String::from_utf8_lossy(&buf).to_string();
                        let authorization = raw
                            .lines()
                            .find(|line| line.to_ascii_lowercase().starts_with("authorization:"))
                            .unwrap_or("")
                            .to_string();
                        let body = raw.split("\r\n\r\n").nth(1).unwrap_or("").to_string();
                        reqs.lock().unwrap().push(Recorded {
                            authorization,
                            body: body.clone(),
                        });
                        let response = mode.response(&body);
                        let _ = stream.write_all(response.as_bytes());
                    }
                    Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(10));
                    }
                    Err(_) => break,
                }
            }
        });
        Self {
            base_url: format!("http://127.0.0.1:{port}/v1"),
            requests,
            stop,
        }
    }

    fn recorded(&self) -> Vec<Recorded> {
        self.requests.lock().unwrap().clone()
    }
}

impl Drop for MockServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

#[derive(Clone, Copy)]
enum MockMode {
    Success,
    ErrorPayload,
    IncompleteSse,
    SseErrorEvent,
    HttpFail,
}

impl MockMode {
    fn response(self, body: &str) -> String {
        let stream = body.contains("\"stream\":true") || body.contains("\"stream\": true");
        match self {
            Self::Success if stream => http(
                200,
                "text/event-stream",
                "data: {\"choices\":[{\"delta\":{\"content\":\"你好\"},\"finish_reason\":\"stop\"}]}\n\ndata: [DONE]\n\n",
            ),
            Self::Success => http(
                200,
                "application/json",
                "{\"model\":\"mock\",\"choices\":[{\"message\":{\"content\":\"ok\"}}]}",
            ),
            Self::ErrorPayload => http(
                200,
                "application/json",
                "{\"error\":{\"message\":\"invalid api key\"}}",
            ),
            Self::IncompleteSse => http(
                200,
                "text/event-stream",
                "data: {\"choices\":[{\"delta\":{\"content\":\"半句\"}}]}\n\n",
            ),
            Self::SseErrorEvent => http(
                200,
                "text/event-stream",
                "data: {\"choices\":[{\"delta\":{\"content\":\"半句\"}}]}\n\nevent: error\ndata: {\"error\":{\"message\":\"upstream failed\"}}\n\n",
            ),
            Self::HttpFail => http(500, "application/json", "{\"error\":\"boom\"}"),
        }
    }
}

fn http(status: u16, content_type: &str, body: &str) -> String {
    format!(
        "HTTP/1.1 {status} OK\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
}

fn find_headers(buf: &[u8]) -> Option<usize> {
    buf.windows(4).position(|w| w == b"\r\n\r\n")
}

fn content_length(headers: &str) -> usize {
    headers
        .lines()
        .find(|line| line.to_ascii_lowercase().starts_with("content-length:"))
        .and_then(|line| line.split(':').nth(1))
        .and_then(|v| v.trim().parse().ok())
        .unwrap_or(0)
}

fn engine_for(url: &str, key: &str) -> gal_translator_native::db::settings::EngineSettings {
    let mut engine = default_settings().engine;
    engine.base_url = url.to_string();
    engine.api_key = key.to_string();
    engine.model = "mock".into();
    engine
}

fn ping_messages() -> Vec<ChatMessage> {
    vec![ChatMessage {
        role: "user".into(),
        content: "ping".into(),
    }]
}

#[test]
fn api_key_is_isolated_across_provider_switch_test_and_save() {
    let server_a = MockServer::start(MockMode::Success);
    let server_b = MockServer::start(MockMode::Success);
    let dir = temp_dir();
    let db = Database::open_path(&dir.join("gal-translator.db")).unwrap();
    let conn = db.lock().unwrap();

    let mut settings = default_settings();
    apply_engine_edit(
        &mut settings,
        &server_a.base_url,
        "mock",
        "dummy-key-a",
        true,
        false,
    );
    save_settings(&conn, &settings).unwrap();

    // Untouched mask keeps the origin key.
    let kept = apply_engine_edit(
        &mut settings,
        &server_a.base_url,
        "mock",
        MASKED_API_KEY,
        false,
        false,
    );
    assert_eq!(kept, "dummy-key-a");

    // Switching origin must not reuse the previous provider key.
    let switched = apply_engine_edit(
        &mut settings,
        &server_b.base_url,
        "mock",
        MASKED_API_KEY,
        false,
        false,
    );
    assert!(switched.is_empty());
    assert_eq!(key_for_origin(&settings, &server_a.base_url), "dummy-key-a");
    save_settings(&conn, &settings).unwrap();
    drop(conn);

    let loaded = {
        let conn = db.lock().unwrap();
        get_settings(&conn).unwrap()
    };
    assert!(loaded.engine.api_key.is_empty());
    let cancel = AtomicBool::new(false);
    let switched_stream = translate_stream(&ping_messages(), &loaded.engine, &cancel, |_| {});
    assert!(switched_stream.is_err());
    let test = test_engine_connection(&engine_for(&server_b.base_url, &loaded.engine.api_key));
    let _ = test;
    thread::sleep(Duration::from_millis(80));
    for req in server_b.recorded() {
        assert!(
            !req.authorization.contains("dummy-key-a"),
            "old provider key leaked to new origin: {}",
            req.authorization
        );
    }

    // Same-origin test connection still sends the saved key.
    let same = test_engine_connection(&engine_for(&server_a.base_url, "dummy-key-a"));
    assert!(same.ok, "{}", same.message);
    thread::sleep(Duration::from_millis(50));
    assert!(server_a
        .recorded()
        .iter()
        .any(|req| req.authorization.contains("dummy-key-a")));

    // Explicit clear removes the saved key for the current origin.
    let conn = db.lock().unwrap();
    let mut settings = get_settings(&conn).unwrap();
    apply_engine_edit(
        &mut settings,
        &server_a.base_url,
        "mock",
        "",
        true,
        true,
    );
    save_settings(&conn, &settings).unwrap();
    let cleared = get_settings(&conn).unwrap();
    assert!(key_for_origin(&cleared, &server_a.base_url).is_empty());

    // Intentional empty field also deletes the key.
    apply_engine_edit(
        &mut settings,
        &server_a.base_url,
        "mock",
        "dummy-key-a",
        true,
        false,
    );
    apply_engine_edit(&mut settings, &server_a.base_url, "mock", "", true, false);
    assert!(settings.engine.api_key.is_empty());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn legacy_duplicate_glossary_migrates_without_empty_db() {
    let dir = temp_dir();
    let path = dir.join("gal-translator.db");
    {
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch(
            "CREATE TABLE glossary (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                source TEXT NOT NULL,
                target TEXT NOT NULL,
                note TEXT NOT NULL DEFAULT '',
                enabled INTEGER NOT NULL DEFAULT 1,
                created_at INTEGER NOT NULL
            );
            INSERT INTO glossary (source, target, note, enabled, created_at)
              VALUES ('先輩', '前辈', '旧备注', 1, 1);
            INSERT INTO glossary (source, target, note, enabled, created_at)
              VALUES ('先輩', '前辈', '新备注', 1, 2);",
        )
        .unwrap();
        let status: String = conn
            .query_row("PRAGMA integrity_check", [], |row| row.get(0))
            .unwrap();
        assert_eq!(status, "ok");
    }

    let db = Database::open_path(&path).unwrap();
    let conn = db.lock().unwrap();
    let rows = list_glossary(&conn, None).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].source, "先輩");
    assert!(rows[0].note.contains("新备注"));
    assert!(path.exists());
    let broken = dir.join("backups");
    if broken.exists() {
        let moved = fs::read_dir(&broken)
            .unwrap()
            .flatten()
            .any(|e| e.file_name().to_string_lossy().starts_with("broken-"));
        assert!(!moved, "valid legacy db was quarantined");
    }
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn migration_error_preserves_original_database() {
    let dir = temp_dir();
    let path = dir.join("gal-translator.db");
    {
        let conn = Connection::open(&path).unwrap();
        apply_migrations(&conn).unwrap();
        conn.execute(
            "INSERT INTO glossary (source, target, note, enabled, created_at) VALUES ('残す', '保留', '', 1, 1)",
            [],
        )
        .unwrap();
    }
    let holder = Connection::open(&path).unwrap();
    holder.execute_batch("BEGIN EXCLUSIVE").unwrap();
    let opened = Database::open_path(&path);
    assert!(opened.is_err(), "locked database should fail loudly");
    assert!(path.exists());
    let broken = dir.join("backups");
    if broken.exists() {
        let moved = fs::read_dir(&broken)
            .unwrap()
            .flatten()
            .any(|e| e.file_name().to_string_lossy().starts_with("broken-"));
        assert!(!moved, "locked db was quarantined");
    }
    holder.execute_batch("ROLLBACK").unwrap();
    let conn = Connection::open(&path).unwrap();
    let count: i64 = conn
        .query_row("SELECT COUNT(*) FROM glossary", [], |row| row.get(0))
        .unwrap();
    assert_eq!(count, 1);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn wal_backup_includes_uncheckpointed_commit() {
    let dir = temp_dir();
    let path = dir.join("gal-translator.db");
    let live = Connection::open(&path).unwrap();
    live.pragma_update(None, "journal_mode", "WAL").unwrap();
    live.pragma_update(None, "wal_autocheckpoint", 0).unwrap();
    apply_migrations(&live).unwrap();
    live.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);").unwrap();
    live.execute(
        "INSERT INTO glossary (source, target, note, enabled, created_at) VALUES ('WAL行', '已提交', '', 1, 1)",
        [],
    )
    .unwrap();

    let backup = dir.join("backup.db");
    backup_database(&path, &backup).unwrap();
    let copied = Connection::open(&backup).unwrap();
    let count: i64 = copied
        .query_row(
            "SELECT COUNT(*) FROM glossary WHERE source = 'WAL行'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(count, 1);
    drop(live);
    let _ = fs::remove_dir_all(&dir);
}

fn prepare_pipeline_db(url: &str, key: &str) -> (PathBuf, Database, Pipeline) {
    let dir = temp_dir();
    let db = Database::open_path(&dir.join("gal-translator.db")).unwrap();
    {
        let conn = db.lock().unwrap();
        let mut settings = default_settings();
        settings.engine.base_url = url.to_string();
        settings.engine.api_key = key.to_string();
        settings.engine.model = "mock".into();
        save_settings(&conn, &settings).unwrap();
    }
    let pipeline = Pipeline::new();
    pipeline.set_retry_cooldown_ms(0);
    (dir, db, pipeline)
}

#[test]
fn retranslate_success_updates_existing_row_only() {
    let server = MockServer::start(MockMode::Success);
    let (dir, db, pipeline) = prepare_pipeline_db(&server.base_url, "dummy");
    let history_id = {
        let conn = db.lock().unwrap();
        let session = ensure_active_session(&conn, "test").unwrap();
        append_history(
            &conn,
            AppendHistoryInput {
                session_id: session.id,
                source_text: "こんにちは".into(),
                translated_text: Some("旧译".into()),
                engine: Some("llm".into()),
                model: Some("mock".into()),
                cached: false,
                latency_ms: 1,
            },
        )
        .unwrap()
        .id
    };
    let before = {
        let conn = db.lock().unwrap();
        history_count(&conn).unwrap()
    };
    let (_, text) = pipeline.retranslate_entry(&db, history_id).unwrap();
    assert_eq!(text, "你好");
    let conn = db.lock().unwrap();
    assert_eq!(history_count(&conn).unwrap(), before);
    let entry = get_history_entry(&conn, history_id).unwrap().unwrap();
    assert_eq!(entry.translated_text, "你好");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn retranslate_failure_keeps_translation_cache_and_row_count() {
    let server = MockServer::start(MockMode::HttpFail);
    let (dir, db, pipeline) = prepare_pipeline_db(&server.base_url, "dummy");
    let history_id = {
        let conn = db.lock().unwrap();
        let session = ensure_active_session(&conn, "test").unwrap();
        let entry = append_history(
            &conn,
            AppendHistoryInput {
                session_id: session.id,
                source_text: "こんにちは".into(),
                translated_text: Some("旧译".into()),
                engine: Some("llm".into()),
                model: Some("mock".into()),
                cached: false,
                latency_ms: 1,
            },
        )
        .unwrap();
        let key = build_cache_key("こんにちは", "mock", PROMPT_VERSION, 0);
        put_cached(
            &conn,
            pipeline.cache_memory(),
            PutCacheInput {
                key,
                source_text: "こんにちは".into(),
                translated_text: "旧译".into(),
                engine: "openai-compatible".into(),
                model: "mock".into(),
                prompt_version: PROMPT_VERSION.into(),
                glossary_version: 0,
            },
        )
        .unwrap();
        entry.id
    };
    let before = {
        let conn = db.lock().unwrap();
        history_count(&conn).unwrap()
    };
    let err = pipeline.retranslate_entry(&db, history_id).unwrap_err();
    assert!(!err.message.is_empty());
    {
        let conn = db.lock().unwrap();
        assert_eq!(history_count(&conn).unwrap(), before);
        let entry = get_history_entry(&conn, history_id).unwrap().unwrap();
        assert_eq!(entry.translated_text, "旧译");
        let key = build_cache_key("こんにちは", "mock", PROMPT_VERSION, 0);
        let cached = get_cached(&conn, &CacheMemory::new(), &key).unwrap();
        assert_eq!(cached.as_deref(), Some("旧译"));
    }
    let missing = pipeline.retranslate_entry(&db, 9_999_999);
    assert!(missing.is_err());
    let conn = db.lock().unwrap();
    assert_eq!(history_count(&conn).unwrap(), before);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn failed_translation_is_not_treated_as_duplicate() {
    let (dir, db, pipeline) = prepare_pipeline_db("http://127.0.0.1:9/v1", "");
    let first = pipeline.submit_raw_text(&db, "こんにちは", TextSourceKind::Ocr, true);
    assert_eq!(first.reason.as_deref(), Some("等待文本稳定"));
    let failed = pipeline.submit_raw_text(&db, "こんにちは", TextSourceKind::Ocr, true);
    assert!(!failed.accepted);
    assert_ne!(failed.reason.as_deref(), Some("与上一句重复"));
    let retry_wait = pipeline.submit_raw_text(&db, "こんにちは", TextSourceKind::Ocr, true);
    assert_eq!(retry_wait.reason.as_deref(), Some("等待文本稳定"));
    let retry = pipeline.submit_raw_text(&db, "こんにちは", TextSourceKind::Ocr, true);
    assert!(!retry.accepted);
    assert_ne!(retry.reason.as_deref(), Some("与上一句重复"));
    assert!(retry
        .reason
        .as_deref()
        .unwrap_or("")
        .contains("API Key"));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn translator_rejects_error_payload_and_incomplete_sse() {
    let error_server = MockServer::start(MockMode::ErrorPayload);
    let engine = engine_for(&error_server.base_url, "dummy");
    let once = translate_once(&ping_messages(), &engine);
    assert!(once.is_err());
    let test = test_engine_connection(&engine);
    assert!(!test.ok);
    assert_ne!(test.sample.as_deref(), Some(""));

    let incomplete = MockServer::start(MockMode::IncompleteSse);
    let engine = engine_for(&incomplete.base_url, "dummy");
    let cancel = AtomicBool::new(false);
    let streamed = translate_stream(&ping_messages(), &engine, &cancel, |_| {});
    assert!(streamed.is_err());

    let sse_error = MockServer::start(MockMode::SseErrorEvent);
    let engine = engine_for(&sse_error.base_url, "dummy");
    let streamed = translate_stream(&ping_messages(), &engine, &cancel, |_| {});
    assert!(streamed.is_err());

    let (dir, db, pipeline) = prepare_pipeline_db(&incomplete.base_url, "dummy");
    let outcome = pipeline.submit_text(&db, "こんにちは", TextSourceKind::Manual);
    assert!(!outcome.accepted);
    let conn = db.lock().unwrap();
    let key = build_cache_key("こんにちは", "mock", PROMPT_VERSION, 0);
    assert!(get_cached(&conn, pipeline.cache_memory(), &key)
        .unwrap()
        .is_none());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn frame_hash_and_static_stabilizer_progress() {
    let width = 1280u32;
    let height = 256u32;
    let mut pixels = vec![8u8; (width * height * 4) as usize];
    let before = fingerprint_bgra(width, height, &pixels);
    for y in 16..240 {
        for x in 32..1240 {
            let off = ((y * width + x) * 4) as usize;
            pixels[off] = 180;
        }
    }
    let after = fingerprint_bgra(width, height, &pixels);
    assert_ne!(before, after);

    let mut frames = StaticFrameGate::new();
    let mut stabilizer = TextStabilizer::new(2);
    assert_eq!(frames.decide(42), FrameDecision::RunOcr);
    frames.remember_ocr("こんにちは");
    assert!(!stabilizer.push("こんにちは"));
    match frames.decide(42) {
        FrameDecision::Reuse(text) => assert!(stabilizer.push(&text)),
        other => panic!("expected reuse, got {other:?}"),
    }
    frames.mark_settled();
    assert_eq!(frames.decide(42), FrameDecision::Skip);
    frames.reset();
    assert_eq!(frames.decide(42), FrameDecision::RunOcr);
}

#[test]
fn glossary_upsert_still_works_after_csv_parser_change() {
    let dir = temp_dir();
    let db = Database::open_path(&dir.join("gal-translator.db")).unwrap();
    let conn = db.lock().unwrap();
    upsert_glossary(
        &conn,
        UpsertGlossaryInput {
            id: None,
            source: "テスト".into(),
            target: "测试".into(),
            note: Some("n".into()),
            enabled: Some(true),
        },
    )
    .unwrap();
    assert_eq!(list_glossary(&conn, None).unwrap().len(), 1);
    let _ = fs::remove_dir_all(&dir);
}
