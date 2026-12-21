use crate::db::settings::bump_glossary_version;
use crate::error::{AppError, Result};
use crate::timefmt::now_ms;
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct GlossaryEntry {
    pub id: i64,
    pub source: String,
    pub target: String,
    pub note: String,
    pub enabled: bool,
    pub created_at: i64,
}

fn map_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<GlossaryEntry> {
    Ok(GlossaryEntry {
        id: row.get(0)?,
        source: row.get(1)?,
        target: row.get(2)?,
        note: row.get(3)?,
        enabled: row.get::<_, i64>(4)? == 1,
        created_at: row.get(5)?,
    })
}

const SELECT: &str = "SELECT id, source, target, note, enabled, created_at FROM glossary";

pub fn list_glossary(conn: &Connection, keyword: Option<&str>) -> Result<Vec<GlossaryEntry>> {
    let kw = keyword.map(str::trim).filter(|s| !s.is_empty());
    if let Some(kw) = kw {
        let like = format!("%{kw}%");
        let mut stmt = conn.prepare(&format!(
            "{SELECT} WHERE source LIKE ?1 OR target LIKE ?1 OR note LIKE ?1 ORDER BY created_at DESC"
        ))?;
        let rows = stmt.query_map(params![like], map_row)?;
        Ok(rows.filter_map(|r| r.ok()).collect())
    } else {
        let mut stmt = conn.prepare(&format!("{SELECT} ORDER BY created_at DESC"))?;
        let rows = stmt.query_map([], map_row)?;
        Ok(rows.filter_map(|r| r.ok()).collect())
    }
}

/// Enabled terms, longest source first so longer phrases match first.
pub fn list_enabled_glossary(conn: &Connection) -> Result<Vec<GlossaryEntry>> {
    let mut stmt = conn.prepare(&format!("{SELECT} WHERE enabled = 1"))?;
    let mut items: Vec<GlossaryEntry> = stmt
        .query_map([], map_row)?
        .filter_map(|r| r.ok())
        .collect();
    items.sort_by(|a, b| {
        b.source
            .chars()
            .count()
            .cmp(&a.source.chars().count())
            .then_with(|| a.source.cmp(&b.source))
    });
    Ok(items)
}

pub struct UpsertGlossaryInput {
    pub id: Option<i64>,
    pub source: String,
    pub target: String,
    pub note: Option<String>,
    pub enabled: Option<bool>,
}

pub fn upsert_glossary(conn: &Connection, input: UpsertGlossaryInput) -> Result<GlossaryEntry> {
    let source = input.source.trim().to_string();
    let target = input.target.trim().to_string();
    if source.is_empty() {
        return Err(AppError::new("术语原文不能为空"));
    }
    if target.is_empty() {
        return Err(AppError::new("术语译文不能为空"));
    }
    let note = input.note.unwrap_or_default();
    let enabled = if input.enabled == Some(false) { 0 } else { 1 };

    if let Some(id) = input.id {
        conn.execute(
            "UPDATE glossary SET source = ?1, target = ?2, note = ?3, enabled = ?4 WHERE id = ?5",
            params![source, target, note, enabled, id],
        )?;
    } else {
        conn.execute(
            "INSERT INTO glossary (source, target, note, enabled, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(source) DO UPDATE SET
               target = excluded.target,
               note = excluded.note,
               enabled = excluded.enabled",
            params![source, target, note, enabled, now_ms()],
        )?;
    }
    bump_glossary_version(conn)?;
    conn.query_row(
        &format!("{SELECT} WHERE source = ?1"),
        params![source],
        map_row,
    )
    .map_err(Into::into)
}

pub fn delete_glossary(conn: &Connection, id: i64) -> Result<bool> {
    let changed = conn.execute("DELETE FROM glossary WHERE id = ?1", params![id])?;
    if changed > 0 {
        bump_glossary_version(conn)?;
    }
    Ok(changed > 0)
}

pub fn set_glossary_enabled(conn: &Connection, id: i64, enabled: bool) -> Result<bool> {
    let changed = conn.execute(
        "UPDATE glossary SET enabled = ?1 WHERE id = ?2",
        params![if enabled { 1 } else { 0 }, id],
    )?;
    if changed > 0 {
        bump_glossary_version(conn)?;
    }
    Ok(changed > 0)
}

pub fn export_glossary_csv(conn: &Connection) -> Result<String> {
    let rows = list_glossary(conn, None)?;
    let escape = |value: &str| format!("\"{}\"", value.replace('"', "\"\""));
    let mut lines = vec!["原文,译文,备注,启用".to_string()];
    for row in rows {
        lines.push(
            [
                escape(&row.source),
                escape(&row.target),
                escape(&row.note),
                if row.enabled { "1".into() } else { "0".into() },
            ]
            .join(","),
        );
    }
    Ok(format!("\u{feff}{}\r\n", lines.join("\r\n")))
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ImportResult {
    pub inserted: i64,
    pub updated: i64,
    pub skipped: i64,
}

pub fn import_glossary_csv(conn: &Connection, content: &str) -> Result<ImportResult> {
    let text = content.trim_start_matches('\u{feff}');
    if text.trim().is_empty() {
        return Err(AppError::new("CSV 内容为空"));
    }
    let records = parse_csv(text)?;
    let mut result = ImportResult::default();
    conn.execute_batch("BEGIN")?;
    let outcome = (|| {
        for cells in records {
            if cells.iter().all(|cell| cell.trim().is_empty()) {
                continue;
            }
            if cells.len() < 2 {
                result.skipped += 1;
                continue;
            }
            let source = cells[0].trim().to_string();
            let target = cells[1].trim().to_string();
            if source.is_empty() || target.is_empty() {
                result.skipped += 1;
                continue;
            }
            if source == "原文" && target == "译文" {
                continue;
            }
            let note = cells.get(2).cloned().unwrap_or_default();
            let enabled = parse_enabled(cells.get(3).map(String::as_str));
            let existing: Option<i64> = conn
                .query_row(
                    "SELECT id FROM glossary WHERE source = ?1",
                    params![source],
                    |r| r.get(0),
                )
                .optional()?;
            if let Some(id) = existing {
                conn.execute(
                    "UPDATE glossary SET target = ?1, note = ?2, enabled = ?3 WHERE id = ?4",
                    params![target, note, if enabled { 1 } else { 0 }, id],
                )?;
                result.updated += 1;
            } else {
                conn.execute(
                    "INSERT INTO glossary (source, target, note, enabled, created_at) VALUES (?1, ?2, ?3, ?4, ?5)",
                    params![source, target, note, if enabled { 1 } else { 0 }, now_ms()],
                )?;
                result.inserted += 1;
            }
        }
        Ok::<(), crate::error::AppError>(())
    })();
    match outcome {
        Ok(()) => conn.execute_batch("COMMIT")?,
        Err(err) => {
            let _ = conn.execute_batch("ROLLBACK");
            return Err(err);
        }
    }
    if result.inserted + result.updated > 0 {
        bump_glossary_version(conn)?;
    }
    Ok(result)
}

pub fn split_csv_line(line: &str) -> Vec<String> {
    parse_csv(line)
        .ok()
        .and_then(|mut rows| rows.pop())
        .unwrap_or_default()
}

fn parse_enabled(value: Option<&str>) -> bool {
    match value.map(str::trim) {
        None | Some("") => true,
        Some("0") | Some("false") | Some("False") | Some("FALSE") | Some("no") | Some("停用") => {
            false
        }
        Some(_) => true,
    }
}

/// RFC 4180 parser: quoted fields, escaped quotes, commas, and embedded newlines.
pub fn parse_csv(text: &str) -> Result<Vec<Vec<String>>> {
    let mut records = Vec::new();
    let mut cells = Vec::new();
    let mut current = String::new();
    let mut quoted = false;
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let ch = chars[i];
        if quoted {
            if ch == '"' {
                if i + 1 < chars.len() && chars[i + 1] == '"' {
                    current.push('"');
                    i += 1;
                } else {
                    quoted = false;
                }
            } else {
                current.push(ch);
            }
        } else if ch == '"' {
            quoted = true;
        } else if ch == ',' {
            cells.push(std::mem::take(&mut current));
        } else if ch == '\n' || ch == '\r' {
            if ch == '\r' && i + 1 < chars.len() && chars[i + 1] == '\n' {
                i += 1;
            }
            cells.push(std::mem::take(&mut current));
            records.push(std::mem::take(&mut cells));
        } else {
            current.push(ch);
        }
        i += 1;
    }
    if quoted {
        return Err(AppError::new("CSV 引号未闭合"));
    }
    if !current.is_empty() || !cells.is_empty() {
        cells.push(current);
        records.push(cells);
    }
    Ok(records)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Database;

    #[test]
    fn csv_roundtrip_keeps_multiline_note_and_disabled_flag() {
        let dir = std::env::temp_dir().join(format!(
            "gt-glossary-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let db = Database::open_path(&dir.join("gal-translator.db")).unwrap();
        let conn = db.lock().unwrap();
        upsert_glossary(
            &conn,
            UpsertGlossaryInput {
                id: None,
                source: "先輩,さん".into(),
                target: "前辈".into(),
                note: Some("第一行\n带\"引号\"的备注".into()),
                enabled: Some(false),
            },
        )
        .unwrap();
        let csv = export_glossary_csv(&conn).unwrap();
        conn.execute("DELETE FROM glossary", []).unwrap();
        let imported = import_glossary_csv(&conn, &csv).unwrap();
        assert_eq!(imported.inserted, 1);
        let rows = list_glossary(&conn, None).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].source, "先輩,さん");
        assert_eq!(rows[0].note, "第一行\n带\"引号\"的备注");
        assert!(!rows[0].enabled);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
