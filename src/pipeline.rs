use crate::db::cache::{get_cached, put_cached, CacheMemory, PutCacheInput};
use crate::db::glossary::list_enabled_glossary;
use crate::db::history::{
    append_history, ensure_active_session, get_history_entry, list_history,
    update_history_translation, AppendHistoryInput,
};
use crate::db::settings::{get_glossary_version, get_settings, AppSettings};
use crate::db::Database;
use crate::error::{AppError, Result};
use crate::ocr::OcrResult;
use crate::prompt::{build_messages, ContextLine, PROMPT_VERSION};
use crate::text::{build_cache_key, normalize_for_display, similarity, TextStabilizer};
use crate::translator::translate_stream;
use rusqlite::Connection;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextSourceKind {
    Ocr,
    Manual,
    Hook,
}

impl TextSourceKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ocr => "ocr",
            Self::Manual => "manual",
            Self::Hook => "hook",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PipelineStage {
    Idle,
    Capturing,
    Ocr,
    Translating,
    Done,
    Error,
}

impl PipelineStage {
    pub fn label(self) -> &'static str {
        match self {
            Self::Idle => "待机中",
            Self::Capturing => "正在识别画面",
            Self::Ocr => "文字识别中",
            Self::Translating => "翻译中",
            Self::Done => "已就绪",
            Self::Error => "出错了",
        }
    }
}

#[derive(Debug, Clone)]
pub enum PipelineEvent {
    Status {
        stage: PipelineStage,
        detail: Option<String>,
    },
    OcrText {
        text: String,
    },
    LineStart {
        id: i64,
        source_text: String,
        cached: bool,
    },
    LineDelta {
        id: i64,
        delta: String,
    },
    LineDone {
        id: i64,
        source_text: String,
        translated_text: String,
        latency_ms: i64,
        cached: bool,
    },
    LineError {
        id: i64,
        message: String,
    },
}

#[derive(Debug, Clone, Default)]
pub struct SubmitOutcome {
    pub accepted: bool,
    pub id: Option<i64>,
    pub translated: Option<String>,
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct FrameOutcome {
    pub text: String,
    pub recognized: bool,
    pub accepted: bool,
    pub reason: Option<String>,
    pub translated: Option<String>,
}

pub type EventSink = Arc<dyn Fn(PipelineEvent) + Send + Sync>;

pub struct Pipeline {
    next_line_id: AtomicI64,
    cancel: Arc<AtomicBool>,
    generation: AtomicI64,
    stabilizer: Mutex<TextStabilizer>,
    last_source: Mutex<String>,
    last_settings_key: Mutex<String>,
    failed_source: Mutex<String>,
    failed_at: Mutex<Option<Instant>>,
    retry_cooldown_ms: AtomicI64,
    cache_memory: CacheMemory,
    sink: Mutex<Option<EventSink>>,
    pub stage: Mutex<PipelineStage>,
    pub current_source: Mutex<String>,
    pub current_translated: Mutex<String>,
    pub last_ocr_text: Mutex<String>,
}

impl Pipeline {
    pub fn new() -> Self {
        Self {
            next_line_id: AtomicI64::new(1),
            cancel: Arc::new(AtomicBool::new(false)),
            generation: AtomicI64::new(0),
            stabilizer: Mutex::new(TextStabilizer::new(2)),
            last_source: Mutex::new(String::new()),
            last_settings_key: Mutex::new(String::new()),
            failed_source: Mutex::new(String::new()),
            failed_at: Mutex::new(None),
            retry_cooldown_ms: AtomicI64::new(800),
            cache_memory: CacheMemory::new(),
            sink: Mutex::new(None),
            stage: Mutex::new(PipelineStage::Idle),
            current_source: Mutex::new(String::new()),
            current_translated: Mutex::new(String::new()),
            last_ocr_text: Mutex::new(String::new()),
        }
    }

    pub fn set_sink(&self, sink: EventSink) {
        if let Ok(mut slot) = self.sink.lock() {
            *slot = Some(sink);
        }
    }

    pub fn set_retry_cooldown_ms(&self, ms: i64) {
        self.retry_cooldown_ms.store(ms.max(0), Ordering::SeqCst);
    }

    fn emit(&self, event: PipelineEvent) {
        if let PipelineEvent::Status { stage, .. } = &event {
            if let Ok(mut s) = self.stage.lock() {
                *s = *stage;
            }
        }
        if let Ok(slot) = self.sink.lock() {
            if let Some(sink) = slot.as_ref() {
                sink(event);
            }
        }
    }

    fn refresh_stabilizer(&self, settings: &AppSettings) {
        let stamp = format!(
            "{}:{}:{}:{}",
            settings.ocr.stability_threshold,
            settings.ocr.min_chars,
            settings.ocr.duplicate_threshold,
            settings.prompt.context_size
        );
        if let Ok(mut last) = self.last_settings_key.lock() {
            if *last == stamp {
                return;
            }
            *last = stamp;
        }
        if let Ok(mut gate) = self.stabilizer.lock() {
            *gate = TextStabilizer::new(settings.ocr.stability_threshold);
        }
    }

    pub fn reset(&self) {
        if let Ok(mut gate) = self.stabilizer.lock() {
            gate.reset();
        }
        if let Ok(mut last) = self.last_source.lock() {
            last.clear();
        }
        if let Ok(mut failed) = self.failed_source.lock() {
            failed.clear();
        }
        if let Ok(mut at) = self.failed_at.lock() {
            *at = None;
        }
        self.cancel.store(true, Ordering::SeqCst);
        self.generation.fetch_add(1, Ordering::SeqCst);
        self.emit(PipelineEvent::Status {
            stage: PipelineStage::Idle,
            detail: None,
        });
    }

    pub fn handle_ocr_result(&self, db: &Database, result: OcrResult) -> FrameOutcome {
        let settings = match db.lock().and_then(|conn| get_settings(&conn)) {
            Ok(s) => s,
            Err(err) => {
                return FrameOutcome {
                    reason: Some(err.message),
                    ..Default::default()
                }
            }
        };
        self.refresh_stabilizer(&settings);
        self.emit(PipelineEvent::Status {
            stage: PipelineStage::Ocr,
            detail: None,
        });
        let text = normalize_for_display(&result.text);
        if let Ok(mut slot) = self.last_ocr_text.lock() {
            *slot = text.clone();
        }
        self.emit(PipelineEvent::OcrText { text: text.clone() });
        if text.is_empty() {
            self.emit(PipelineEvent::Status {
                stage: PipelineStage::Capturing,
                detail: None,
            });
            return FrameOutcome {
                text,
                recognized: true,
                accepted: false,
                reason: Some("未识别到文字".into()),
                translated: None,
            };
        }
        let outcome = self.submit_raw_text(db, &text, TextSourceKind::Ocr, true);
        FrameOutcome {
            text,
            recognized: true,
            accepted: outcome.accepted,
            reason: outcome.reason,
            translated: outcome.translated,
        }
    }

    /// OCR path uses stabilizer + duplicate filter. Manual / hook skip the stabilizer
    /// (matching `submitText` in the original pipeline).
    pub fn submit_raw_text(
        &self,
        db: &Database,
        raw: &str,
        source: TextSourceKind,
        apply_gate: bool,
    ) -> SubmitOutcome {
        let settings = match db.lock().and_then(|conn| get_settings(&conn)) {
            Ok(s) => s,
            Err(err) => {
                return SubmitOutcome {
                    reason: Some(err.message),
                    ..Default::default()
                }
            }
        };
        self.refresh_stabilizer(&settings);
        let text = normalize_for_display(raw);
        if text.chars().count() < settings.ocr.min_chars as usize {
            return SubmitOutcome {
                accepted: false,
                reason: Some(format!("文本过短（少于 {} 字）", settings.ocr.min_chars)),
                ..Default::default()
            };
        }

        if apply_gate {
            let stable = self
                .stabilizer
                .lock()
                .map(|mut gate| gate.push(&text))
                .unwrap_or(false);
            if !stable {
                self.emit(PipelineEvent::Status {
                    stage: PipelineStage::Capturing,
                    detail: Some("等待文本稳定".into()),
                });
                return SubmitOutcome {
                    accepted: false,
                    reason: Some("等待文本稳定".into()),
                    ..Default::default()
                };
            }
            let duplicate = self
                .last_source
                .lock()
                .ok()
                .map(|last| {
                    !last.is_empty() && similarity(&text, &last) >= settings.ocr.duplicate_threshold
                })
                .unwrap_or(false);
            if duplicate {
                return SubmitOutcome {
                    accepted: false,
                    reason: Some("与上一句重复".into()),
                    ..Default::default()
                };
            }
            if self.in_retry_cooldown(&text) {
                return SubmitOutcome {
                    accepted: false,
                    reason: Some("翻译失败，请稍后重试".into()),
                    ..Default::default()
                };
            }
        }

        match self.translate_and_record(db, &text, source, false, None) {
            Ok(result) => {
                if apply_gate {
                    if let Ok(mut last) = self.last_source.lock() {
                        *last = text.clone();
                    }
                    self.clear_failure();
                }
                SubmitOutcome {
                    accepted: true,
                    id: Some(result.0),
                    translated: Some(result.1),
                    reason: None,
                }
            }
            Err(err) => {
                if apply_gate {
                    self.remember_failure(&text);
                    if let Ok(mut gate) = self.stabilizer.lock() {
                        gate.reset();
                    }
                }
                SubmitOutcome {
                    accepted: false,
                    reason: Some(err.message),
                    ..Default::default()
                }
            }
        }
    }

    pub fn submit_text(&self, db: &Database, text: &str, source: TextSourceKind) -> SubmitOutcome {
        let trimmed = normalize_for_display(text);
        if trimmed.is_empty() {
            return SubmitOutcome {
                accepted: false,
                reason: Some("文本为空".into()),
                ..Default::default()
            };
        }
        match self.translate_and_record(db, &trimmed, source, false, None) {
            Ok(result) => SubmitOutcome {
                accepted: true,
                id: Some(result.0),
                translated: Some(result.1),
                reason: None,
            },
            Err(err) => SubmitOutcome {
                accepted: false,
                reason: Some(err.message),
                ..Default::default()
            },
        }
    }

    pub fn force_translate(&self, db: &Database, text: &str) -> Result<(i64, String)> {
        let trimmed = normalize_for_display(text);
        if trimmed.is_empty() {
            return Err(AppError::new("文本为空"));
        }
        self.translate_and_record(db, &trimmed, TextSourceKind::Manual, true, None)
    }

    pub fn retranslate_entry(&self, db: &Database, history_id: i64) -> Result<(i64, String)> {
        let source_text = {
            let conn = db.lock()?;
            get_history_entry(&conn, history_id)?
                .ok_or_else(|| AppError::new("记录不存在"))?
                .source_text
        };
        self.translate_and_record(
            db,
            &source_text,
            TextSourceKind::Manual,
            true,
            Some(history_id),
        )
    }

    fn recent_context(conn: &Connection, session_id: i64, size: i64) -> Result<Vec<ContextLine>> {
        if size <= 0 {
            return Ok(Vec::new());
        }
        let items = list_history(conn, session_id, size.min(20), None)?;
        Ok(items
            .into_iter()
            .filter(|item| !item.translated_text.is_empty())
            .rev()
            .take(size as usize)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .map(|item| ContextLine {
                source_text: item.source_text,
                translated_text: item.translated_text,
            })
            .collect())
    }

    fn translate_and_record(
        &self,
        db: &Database,
        source_text: &str,
        _source: TextSourceKind,
        force: bool,
        history_id: Option<i64>,
    ) -> Result<(i64, String)> {
        let prepared = {
            let conn = db.lock()?;
            let settings = get_settings(&conn)?;
            let glossary_version = get_glossary_version(&conn)?;
            let cache_key = build_cache_key(
                source_text,
                &settings.engine.model,
                PROMPT_VERSION,
                glossary_version,
            );
            let session = ensure_active_session(&conn, &settings.game_title)?;
            if let Some(hid) = history_id {
                if get_history_entry(&conn, hid)?.is_none() {
                    return Err(AppError::new("记录不存在"));
                }
            }
            let cached = if force {
                None
            } else {
                get_cached(&conn, &self.cache_memory, &cache_key)?
            };
            let context = Self::recent_context(&conn, session.id, settings.prompt.context_size)?;
            let glossary = list_enabled_glossary(&conn)?;
            PreparedTranslate {
                settings,
                glossary_version,
                cache_key,
                session_id: session.id,
                cached,
                context,
                glossary,
            }
        };

        let line_id = self.next_line_id.fetch_add(1, Ordering::SeqCst);

        if let Some(cached) = prepared.cached {
            let conn = db.lock()?;
            if let Some(hid) = history_id {
                update_history_translation(
                    &conn,
                    hid,
                    &cached,
                    0,
                    Some(&prepared.settings.engine.model),
                )?;
            } else {
                append_history(
                    &conn,
                    AppendHistoryInput {
                        session_id: prepared.session_id,
                        source_text: source_text.to_string(),
                        translated_text: Some(cached.clone()),
                        engine: Some("cache".into()),
                        model: Some(prepared.settings.engine.model.clone()),
                        cached: true,
                        latency_ms: 0,
                    },
                )?;
            }
            drop(conn);
            self.remember_success(source_text, &cached);
            self.emit(PipelineEvent::LineStart {
                id: line_id,
                source_text: source_text.to_string(),
                cached: true,
            });
            self.emit(PipelineEvent::LineDone {
                id: line_id,
                source_text: source_text.to_string(),
                translated_text: cached.clone(),
                latency_ms: 0,
                cached: true,
            });
            self.emit(PipelineEvent::Status {
                stage: PipelineStage::Done,
                detail: None,
            });
            return Ok((line_id, cached));
        }

        let entry_id = if let Some(hid) = history_id {
            hid
        } else {
            let conn = db.lock()?;
            append_history(
                &conn,
                AppendHistoryInput {
                    session_id: prepared.session_id,
                    source_text: source_text.to_string(),
                    translated_text: None,
                    engine: Some(prepared.settings.engine.model.clone()),
                    model: None,
                    cached: false,
                    latency_ms: 0,
                },
            )?
            .id
        };

        self.cancel.store(true, Ordering::SeqCst);
        let generation = self.generation.fetch_add(1, Ordering::SeqCst) + 1;
        self.cancel.store(false, Ordering::SeqCst);

        if let Ok(mut s) = self.current_source.lock() {
            *s = source_text.to_string();
        }
        if history_id.is_none() {
            if let Ok(mut s) = self.current_translated.lock() {
                s.clear();
            }
        }
        self.emit(PipelineEvent::Status {
            stage: PipelineStage::Translating,
            detail: None,
        });
        self.emit(PipelineEvent::LineStart {
            id: line_id,
            source_text: source_text.to_string(),
            cached: false,
        });

        let messages = build_messages(
            source_text,
            &prepared.context,
            &prepared.settings,
            &prepared.glossary,
        );
        let cancel = self.cancel.clone();
        let sink = self.sink.lock().ok().and_then(|s| s.clone());
        let result = translate_stream(&messages, &prepared.settings.engine, &cancel, |delta| {
            if let Some(sink) = sink.as_ref() {
                sink(PipelineEvent::LineDelta {
                    id: line_id,
                    delta: delta.to_string(),
                });
            }
        });

        if self.generation.load(Ordering::SeqCst) != generation {
            return Ok((line_id, String::new()));
        }

        match result {
            Ok(translated) => {
                if translated.text.trim().is_empty() {
                    return Err(AppError::new("翻译接口返回了空内容"));
                }
                let conn = db.lock()?;
                conn.execute_batch("BEGIN")?;
                let write = (|| {
                    put_cached(
                        &conn,
                        &self.cache_memory,
                        PutCacheInput {
                            key: prepared.cache_key.clone(),
                            source_text: source_text.to_string(),
                            translated_text: translated.text.clone(),
                            engine: "openai-compatible".into(),
                            model: translated.model.clone(),
                            prompt_version: PROMPT_VERSION.into(),
                            glossary_version: prepared.glossary_version,
                        },
                    )?;
                    update_history_translation(
                        &conn,
                        entry_id,
                        &translated.text,
                        translated.latency_ms,
                        Some(&translated.model),
                    )?;
                    Ok::<(), AppError>(())
                })();
                match write {
                    Ok(()) => conn.execute_batch("COMMIT")?,
                    Err(err) => {
                        let _ = conn.execute_batch("ROLLBACK");
                        return Err(err);
                    }
                }
                drop(conn);
                self.remember_success(source_text, &translated.text);
                self.emit(PipelineEvent::LineDone {
                    id: line_id,
                    source_text: source_text.to_string(),
                    translated_text: translated.text.clone(),
                    latency_ms: translated.latency_ms,
                    cached: false,
                });
                self.emit(PipelineEvent::Status {
                    stage: PipelineStage::Done,
                    detail: None,
                });
                Ok((line_id, translated.text))
            }
            Err(err) => {
                if err.message == "已取消" {
                    self.emit(PipelineEvent::Status {
                        stage: PipelineStage::Idle,
                        detail: None,
                    });
                    return Ok((line_id, String::new()));
                }
                self.emit(PipelineEvent::LineError {
                    id: line_id,
                    message: err.message.clone(),
                });
                self.emit(PipelineEvent::Status {
                    stage: PipelineStage::Error,
                    detail: Some(err.message.clone()),
                });
                Err(err)
            }
        }
    }

    fn remember_success(&self, source: &str, translated: &str) {
        if let Ok(mut s) = self.current_source.lock() {
            *s = source.to_string();
        }
        if let Ok(mut s) = self.current_translated.lock() {
            *s = translated.to_string();
        }
    }

    fn remember_failure(&self, text: &str) {
        if let Ok(mut failed) = self.failed_source.lock() {
            *failed = text.to_string();
        }
        if let Ok(mut at) = self.failed_at.lock() {
            *at = Some(Instant::now());
        }
    }

    fn clear_failure(&self) {
        if let Ok(mut failed) = self.failed_source.lock() {
            failed.clear();
        }
        if let Ok(mut at) = self.failed_at.lock() {
            *at = None;
        }
    }

    fn in_retry_cooldown(&self, text: &str) -> bool {
        let cooldown = self.retry_cooldown_ms.load(Ordering::SeqCst);
        if cooldown <= 0 {
            return false;
        }
        let failed = self
            .failed_source
            .lock()
            .ok()
            .map(|s| s.clone())
            .unwrap_or_default();
        if failed.is_empty() || failed != text {
            return false;
        }
        self.failed_at
            .lock()
            .ok()
            .and_then(|at| *at)
            .map(|at| at.elapsed() < Duration::from_millis(cooldown as u64))
            .unwrap_or(false)
    }

    pub fn cache_memory(&self) -> &CacheMemory {
        &self.cache_memory
    }
}

struct PreparedTranslate {
    settings: AppSettings,
    glossary_version: i64,
    cache_key: String,
    session_id: i64,
    cached: Option<String>,
    context: Vec<ContextLine>,
    glossary: Vec<crate::db::glossary::GlossaryEntry>,
}

impl Default for Pipeline {
    fn default() -> Self {
        Self::new()
    }
}
