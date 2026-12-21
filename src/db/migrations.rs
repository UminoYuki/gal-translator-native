use crate::error::Result;
use rusqlite::Connection;

/// Schema migrations. Convention: additive only, never destructive ALTER.
const MIGRATION_V1: &str = r#"
CREATE TABLE IF NOT EXISTS settings (
  key TEXT PRIMARY KEY,
  value TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS glossary (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  source TEXT NOT NULL,
  target TEXT NOT NULL,
  note TEXT NOT NULL DEFAULT '',
  enabled INTEGER NOT NULL DEFAULT 1,
  created_at INTEGER NOT NULL
);
CREATE UNIQUE INDEX IF NOT EXISTS idx_glossary_source ON glossary (source);

CREATE TABLE IF NOT EXISTS cache_translations (
  cache_key TEXT PRIMARY KEY,
  source_text TEXT NOT NULL,
  translated_text TEXT NOT NULL,
  engine TEXT NOT NULL DEFAULT '',
  model TEXT NOT NULL DEFAULT '',
  prompt_version TEXT NOT NULL DEFAULT '',
  glossary_version INTEGER NOT NULL DEFAULT 0,
  hit_count INTEGER NOT NULL DEFAULT 0,
  created_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS sessions (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  name TEXT NOT NULL,
  game_title TEXT NOT NULL DEFAULT '',
  created_at INTEGER NOT NULL,
  ended_at INTEGER
);

CREATE TABLE IF NOT EXISTS history (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  session_id INTEGER NOT NULL REFERENCES sessions (id) ON DELETE CASCADE,
  seq INTEGER NOT NULL,
  source_text TEXT NOT NULL,
  translated_text TEXT NOT NULL DEFAULT '',
  engine TEXT NOT NULL DEFAULT '',
  model TEXT NOT NULL DEFAULT '',
  cached INTEGER NOT NULL DEFAULT 0,
  latency_ms INTEGER NOT NULL DEFAULT 0,
  created_at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_history_session ON history (session_id, seq);
"#;

const MIGRATIONS: &[&str] = &[MIGRATION_V1];

pub fn apply_migrations(conn: &Connection) -> Result<()> {
    let current: i64 = conn.pragma_query_value(None, "user_version", |row| row.get(0))?;
    if current as usize >= MIGRATIONS.len() {
        dedupe_glossary(conn)?;
        return Ok(());
    }

    conn.execute_batch("BEGIN")?;
    let result = (|| {
        dedupe_glossary(conn)?;
        for version in (current as usize)..MIGRATIONS.len() {
            conn.execute_batch(MIGRATIONS[version])?;
            conn.pragma_update(None, "user_version", (version + 1) as i64)?;
        }
        Ok::<(), crate::error::AppError>(())
    })();

    match result {
        Ok(()) => {
            conn.execute_batch("COMMIT")?;
            Ok(())
        }
        Err(err) => {
            let _ = conn.execute_batch("ROLLBACK");
            Err(err)
        }
    }
}

pub fn schema_version() -> usize {
    MIGRATIONS.len()
}

/// Keep one deterministic row per glossary source before the unique index exists.
/// Newest id wins; older non-empty notes are appended so nothing is silently dropped.
fn dedupe_glossary(conn: &Connection) -> Result<()> {
    let exists: i64 = conn.query_row(
        "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name='glossary'",
        [],
        |row| row.get(0),
    )?;
    if exists == 0 {
        return Ok(());
    }

    let mut stmt = conn.prepare(
        "SELECT source FROM glossary GROUP BY source HAVING COUNT(*) > 1",
    )?;
    let sources: Vec<String> = stmt
        .query_map([], |row| row.get(0))?
        .filter_map(|row| row.ok())
        .collect();
    drop(stmt);

    for source in sources {
        let mut rows = conn.prepare(
            "SELECT id, target, note, enabled FROM glossary WHERE source = ?1 ORDER BY id DESC",
        )?;
        let items: Vec<(i64, String, String, i64)> = rows
            .query_map([&source], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
            })?
            .filter_map(|row| row.ok())
            .collect();
        let Some((keep_id, target, mut note, enabled)) = items.first().cloned() else {
            continue;
        };
        for (_, _, older_note, _) in items.iter().skip(1) {
            if !older_note.is_empty() && !note.contains(older_note) {
                if note.is_empty() {
                    note = older_note.clone();
                } else {
                    note = format!("{note} / {older_note}");
                }
            }
        }
        conn.execute(
            "UPDATE glossary SET target = ?1, note = ?2, enabled = ?3 WHERE id = ?4",
            rusqlite::params![target, note, enabled, keep_id],
        )?;
        conn.execute(
            "DELETE FROM glossary WHERE source = ?1 AND id <> ?2",
            rusqlite::params![source, keep_id],
        )?;
    }
    Ok(())
}
