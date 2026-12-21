use crate::db::history::{list_history, HistoryEntry, Session};
use crate::error::{AppError, Result};
use crate::timefmt::format_datetime;
use rusqlite::Connection;
use std::fs;
use std::path::Path;

pub const MAX_ROWS: i64 = 20_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExportFormat {
    Txt,
    Csv,
    Srt,
}

impl ExportFormat {
    pub fn parse(value: &str) -> Result<Self> {
        match value {
            "txt" => Ok(Self::Txt),
            "csv" => Ok(Self::Csv),
            "srt" => Ok(Self::Srt),
            _ => Err(AppError::new("导出格式仅支持 txt / csv / srt")),
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            Self::Txt => "txt",
            Self::Csv => "csv",
            Self::Srt => "srt",
        }
    }
}

pub struct ExportPayload {
    pub content: String,
    pub filename: String,
}

fn safe_name(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|ch| match ch {
            '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
            _ => ch,
        })
        .take(60)
        .collect();
    if cleaned.is_empty() {
        "session".into()
    } else {
        cleaned
    }
}

fn timestamp(ms: i64) -> String {
    format_datetime(ms)
}

/// SRT timeline is relative to the first cue and never uses Unix epoch values.
fn srt_time(ms: i64) -> String {
    let ms = ms.max(0) as u64;
    let hours = ms / 3_600_000;
    let minutes = (ms % 3_600_000) / 60_000;
    let seconds = (ms % 60_000) / 1000;
    let millis = ms % 1000;
    format!("{hours:02}:{minutes:02}:{seconds:02},{millis:03}")
}

pub fn to_txt(items: &[HistoryEntry]) -> String {
    items
        .iter()
        .map(|item| {
            [
                item.source_text.as_str(),
                if item.translated_text.is_empty() {
                    "（未翻译）"
                } else {
                    item.translated_text.as_str()
                },
                &format!("— {}", timestamp(item.created_at)),
            ]
            .join("\n")
        })
        .collect::<Vec<_>>()
        .join("\n\n")
}

pub fn to_csv(items: &[HistoryEntry]) -> String {
    let escape = |value: &str| {
        format!(
            "\"{}\"",
            value
                .replace('"', "\"\"")
                .replace("\r\n", "\\n")
                .replace('\n', "\\n")
        )
    };
    let mut rows = vec!["序号,原文,译文,时间,缓存".to_string()];
    for item in items {
        rows.push(
            [
                item.seq.to_string(),
                escape(&item.source_text),
                escape(&item.translated_text),
                timestamp(item.created_at),
                if item.cached { "1".into() } else { "0".into() },
            ]
            .join(","),
        );
    }
    format!("\u{feff}{}\r\n", rows.join("\r\n"))
}

pub fn to_srt(items: &[HistoryEntry]) -> String {
    let origin = items.first().map(|item| item.created_at).unwrap_or(0);
    let mut blocks = Vec::new();
    let mut previous_end = 0i64;
    for (index, item) in items.iter().enumerate() {
        let relative = (item.created_at - origin).max(0);
        let start = relative.max(previous_end);
        let next_start = items
            .get(index + 1)
            .map(|next| (next.created_at - origin).max(0));
        let mut end = match next_start {
            Some(next) if next > start => next,
            Some(_) => start + 1,
            None => start + 3500,
        };
        if end <= start {
            end = start + 1;
        }
        previous_end = end;
        blocks.push(
            [
                (index + 1).to_string(),
                format!("{} --> {}", srt_time(start), srt_time(end)),
                item.source_text.clone(),
                item.translated_text.clone(),
            ]
            .join("\n"),
        );
    }
    blocks.join("\n\n")
}

pub fn build_export(
    conn: &Connection,
    session_id: i64,
    format: ExportFormat,
    session: Option<&Session>,
) -> Result<ExportPayload> {
    let items: Vec<HistoryEntry> = list_history(conn, session_id, MAX_ROWS, None)?
        .into_iter()
        .filter(|item| !item.translated_text.is_empty() || !item.source_text.is_empty())
        .collect();
    let name = safe_name(
        session
            .map(|s| s.name.as_str())
            .unwrap_or(&format!("session-{session_id}")),
    );
    let content = match format {
        ExportFormat::Txt => to_txt(&items),
        ExportFormat::Csv => to_csv(&items),
        ExportFormat::Srt => to_srt(&items),
    };
    Ok(ExportPayload {
        content,
        filename: format!("{name}.{}", format.extension()),
    })
}

pub fn save_export(
    conn: &Connection,
    export_dir: &Path,
    session_id: i64,
    format: ExportFormat,
    session: Option<&Session>,
) -> Result<std::path::PathBuf> {
    fs::create_dir_all(export_dir)?;
    let payload = build_export(conn, session_id, format, session)?;
    let target = export_dir.join(&payload.filename);
    fs::write(&target, payload.content.as_bytes())?;
    Ok(target)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Vec<HistoryEntry> {
        vec![
            HistoryEntry {
                id: 1,
                session_id: 1,
                seq: 1,
                source_text: "こんにちは".into(),
                translated_text: "你好".into(),
                engine: "llm".into(),
                model: "m".into(),
                cached: false,
                latency_ms: 12,
                created_at: 1_000,
            },
            HistoryEntry {
                id: 2,
                session_id: 1,
                seq: 2,
                source_text: "さようなら".into(),
                translated_text: "再见".into(),
                engine: "cache".into(),
                model: "m".into(),
                cached: true,
                latency_ms: 0,
                created_at: 2_000,
            },
        ]
    }

    #[test]
    fn txt_contains_source_and_translation() {
        let text = to_txt(&sample());
        assert!(text.contains("こんにちは"));
        assert!(text.contains("你好"));
        assert!(text.contains("さようなら"));
    }

    #[test]
    fn csv_has_bom_and_header() {
        let csv = to_csv(&sample());
        assert!(csv.starts_with('\u{feff}'));
        assert!(csv.contains("序号,原文,译文,时间,缓存"));
        assert!(csv.contains("\"こんにちは\""));
    }

    #[test]
    fn srt_has_index_and_arrow() {
        let srt = to_srt(&sample());
        assert!(srt.starts_with("1\n"));
        assert!(srt.contains(" --> "));
        assert!(srt.contains("你好"));
        assert!(srt.contains("\n\n2\n"));
    }

    #[test]
    fn srt_timestamps_are_relative_and_non_overlapping() {
        let mut items = sample();
        items[0].created_at = 1_700_000_000_000;
        items[1].created_at = 1_700_000_000_800;
        let srt = to_srt(&items);
        assert!(srt.contains("00:00:00,000 --> 00:00:00,800"));
        assert!(srt.contains("00:00:00,800 --> 00:00:04,300"));
        assert!(!srt.contains("472222:"));
        assert!(!srt.contains("1700000000"));
    }
}
