use crate::error::Result;
use crate::timefmt::{format_session_stamp, now_ms};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct HistoryEntry {
    pub id: i64,
    pub session_id: i64,
    pub seq: i64,
    pub source_text: String,
    pub translated_text: String,
    pub engine: String,
    pub model: String,
    pub cached: bool,
    pub latency_ms: i64,
    pub created_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Session {
    pub id: i64,
    pub name: String,
    pub game_title: String,
    pub created_at: i64,
    pub ended_at: Option<i64>,
}

fn map_history(row: &rusqlite::Row<'_>) -> rusqlite::Result<HistoryEntry> {
    Ok(HistoryEntry {
        id: row.get(0)?,
        session_id: row.get(1)?,
        seq: row.get(2)?,
        source_text: row.get(3)?,
        translated_text: row.get(4)?,
        engine: row.get(5)?,
        model: row.get(6)?,
        cached: row.get::<_, i64>(7)? == 1,
        latency_ms: row.get(8)?,
        created_at: row.get(9)?,
    })
}

fn map_session(row: &rusqlite::Row<'_>) -> rusqlite::Result<Session> {
    Ok(Session {
        id: row.get(0)?,
        name: row.get(1)?,
        game_title: row.get(2)?,
        created_at: row.get(3)?,
        ended_at: row.get(4)?,
    })
}

const HISTORY_SELECT: &str = "SELECT id, session_id, seq, source_text, translated_text, engine, model, cached, latency_ms, created_at FROM history";
const SESSION_SELECT: &str = "SELECT id, name, game_title, created_at, ended_at FROM sessions";

pub fn ensure_active_session(conn: &Connection, game_title: &str) -> Result<Session> {
    if let Some(existing) = conn
        .query_row(
            &format!("{SESSION_SELECT} WHERE ended_at IS NULL ORDER BY id DESC LIMIT 1"),
            [],
            map_session,
        )
        .optional()?
    {
        return Ok(existing);
    }
    let name = if game_title.is_empty() {
        format_session_stamp(now_ms())
    } else {
        format!("{game_title} · {}", format_session_stamp(now_ms()))
    };
    conn.execute(
        "INSERT INTO sessions (name, game_title, created_at, ended_at) VALUES (?1, ?2, ?3, NULL)",
        params![name, game_title, now_ms()],
    )?;
    let id = conn.last_insert_rowid();
    conn.query_row(
        &format!("{SESSION_SELECT} WHERE id = ?1"),
        params![id],
        map_session,
    )
    .map_err(Into::into)
}

pub fn get_session(conn: &Connection, id: i64) -> Result<Option<Session>> {
    Ok(conn
        .query_row(
            &format!("{SESSION_SELECT} WHERE id = ?1"),
            params![id],
            map_session,
        )
        .optional()?)
}

pub fn list_sessions(conn: &Connection) -> Result<Vec<Session>> {
    let mut stmt = conn.prepare(&format!("{SESSION_SELECT} ORDER BY id DESC"))?;
    let rows = stmt.query_map([], map_session)?;
    Ok(rows.filter_map(|r| r.ok()).collect())
}

pub fn create_session(conn: &Connection, name: &str, game_title: &str) -> Result<Session> {
    conn.execute(
        "UPDATE sessions SET ended_at = ?1 WHERE ended_at IS NULL",
        params![now_ms()],
    )?;
    let name = if name.trim().is_empty() {
        "新会话"
    } else {
        name.trim()
    };
    conn.execute(
        "INSERT INTO sessions (name, game_title, created_at, ended_at) VALUES (?1, ?2, ?3, NULL)",
        params![name, game_title, now_ms()],
    )?;
    let id = conn.last_insert_rowid();
    conn.query_row(
        &format!("{SESSION_SELECT} WHERE id = ?1"),
        params![id],
        map_session,
    )
    .map_err(Into::into)
}

pub fn rename_session(conn: &Connection, id: i64, name: &str) -> Result<bool> {
    let next = name.trim();
    if next.is_empty() {
        return Ok(false);
    }
    Ok(conn.execute(
        "UPDATE sessions SET name = ?1 WHERE id = ?2",
        params![next, id],
    )? > 0)
}

pub fn delete_session(conn: &Connection, id: i64) -> Result<bool> {
    Ok(conn.execute("DELETE FROM sessions WHERE id = ?1", params![id])? > 0)
}

pub struct AppendHistoryInput {
    pub session_id: i64,
    pub source_text: String,
    pub translated_text: Option<String>,
    pub engine: Option<String>,
    pub model: Option<String>,
    pub cached: bool,
    pub latency_ms: i64,
}

pub fn append_history(conn: &Connection, input: AppendHistoryInput) -> Result<HistoryEntry> {
    let seq: i64 = conn.query_row(
        "SELECT COALESCE(MAX(seq), 0) + 1 FROM history WHERE session_id = ?1",
        params![input.session_id],
        |r| r.get(0),
    )?;
    conn.execute(
        "INSERT INTO history (session_id, seq, source_text, translated_text, engine, model, cached, latency_ms, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        params![
            input.session_id,
            seq,
            input.source_text,
            input.translated_text.unwrap_or_default(),
            input.engine.unwrap_or_default(),
            input.model.unwrap_or_default(),
            if input.cached { 1 } else { 0 },
            input.latency_ms,
            now_ms()
        ],
    )?;
    let id = conn.last_insert_rowid();
    conn.query_row(
        &format!("{HISTORY_SELECT} WHERE id = ?1"),
        params![id],
        map_history,
    )
    .map_err(Into::into)
}

pub fn update_history_translation(
    conn: &Connection,
    id: i64,
    translated_text: &str,
    latency_ms: i64,
    model: Option<&str>,
) -> Result<()> {
    conn.execute(
        "UPDATE history SET translated_text = ?1, latency_ms = ?2, model = COALESCE(?3, model) WHERE id = ?4",
        params![translated_text, latency_ms, model, id],
    )?;
    Ok(())
}

pub fn list_history(
    conn: &Connection,
    session_id: i64,
    limit: i64,
    before_id: Option<i64>,
) -> Result<Vec<HistoryEntry>> {
    let mut items: Vec<HistoryEntry> = if let Some(before) = before_id {
        let mut stmt = conn.prepare(&format!(
            "{HISTORY_SELECT} WHERE session_id = ?1 AND id < ?2 ORDER BY id DESC LIMIT ?3"
        ))?;
        let rows = stmt.query_map(params![session_id, before, limit], map_history)?;
        rows.filter_map(|r| r.ok()).collect()
    } else {
        let mut stmt = conn.prepare(&format!(
            "{HISTORY_SELECT} WHERE session_id = ?1 ORDER BY id DESC LIMIT ?2"
        ))?;
        let rows = stmt.query_map(params![session_id, limit], map_history)?;
        rows.filter_map(|r| r.ok()).collect()
    };
    items.reverse();
    Ok(items)
}

pub fn get_history_entry(conn: &Connection, id: i64) -> Result<Option<HistoryEntry>> {
    Ok(conn
        .query_row(
            &format!("{HISTORY_SELECT} WHERE id = ?1"),
            params![id],
            map_history,
        )
        .optional()?)
}

pub fn clear_history(conn: &Connection, session_id: i64) -> Result<i64> {
    Ok(conn.execute(
        "DELETE FROM history WHERE session_id = ?1",
        params![session_id],
    )? as i64)
}

pub fn history_count(conn: &Connection) -> Result<i64> {
    Ok(conn.query_row("SELECT COUNT(*) FROM history", [], |r| r.get(0))?)
}

pub fn latest_history(conn: &Connection, session_id: i64) -> Result<Option<HistoryEntry>> {
    let mut items = list_history(conn, session_id, 1, None)?;
    Ok(items.pop())
}
