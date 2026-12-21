use crate::error::Result;
use crate::timefmt::now_ms;
use rusqlite::{params, Connection, OptionalExtension};
use std::collections::HashMap;
use std::sync::Mutex;

const MEMORY_LIMIT: usize = 500;

#[derive(Default)]
pub struct CacheMemory {
    inner: Mutex<HashMap<String, String>>,
}

impl CacheMemory {
    pub fn new() -> Self {
        Self::default()
    }

    fn get(&self, key: &str) -> Option<String> {
        self.inner.lock().ok()?.get(key).cloned()
    }

    fn put(&self, key: String, value: String) {
        if let Ok(mut map) = self.inner.lock() {
            map.insert(key, value);
            while map.len() > MEMORY_LIMIT {
                if let Some(oldest) = map.keys().next().cloned() {
                    map.remove(&oldest);
                } else {
                    break;
                }
            }
        }
    }

    fn remove(&self, key: &str) {
        if let Ok(mut map) = self.inner.lock() {
            map.remove(key);
        }
    }

    pub fn clear(&self) {
        if let Ok(mut map) = self.inner.lock() {
            map.clear();
        }
    }
}

pub fn get_cached(conn: &Connection, memory: &CacheMemory, key: &str) -> Result<Option<String>> {
    if let Some(hit) = memory.get(key) {
        touch(conn, key);
        return Ok(Some(hit));
    }
    let row: Option<String> = conn
        .query_row(
            "SELECT translated_text FROM cache_translations WHERE cache_key = ?1",
            params![key],
            |r| r.get(0),
        )
        .optional()?;
    if let Some(text) = row {
        memory.put(key.to_string(), text.clone());
        touch(conn, key);
        return Ok(Some(text));
    }
    Ok(None)
}

pub struct PutCacheInput {
    pub key: String,
    pub source_text: String,
    pub translated_text: String,
    pub engine: String,
    pub model: String,
    pub prompt_version: String,
    pub glossary_version: i64,
}

pub fn put_cached(conn: &Connection, memory: &CacheMemory, input: PutCacheInput) -> Result<()> {
    memory.put(input.key.clone(), input.translated_text.clone());
    conn.execute(
        "INSERT INTO cache_translations
           (cache_key, source_text, translated_text, engine, model, prompt_version, glossary_version, hit_count, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 0, ?8)
         ON CONFLICT(cache_key) DO UPDATE SET
           translated_text = excluded.translated_text,
           engine = excluded.engine,
           model = excluded.model,
           prompt_version = excluded.prompt_version,
           glossary_version = excluded.glossary_version",
        params![
            input.key,
            input.source_text,
            input.translated_text,
            input.engine,
            input.model,
            input.prompt_version,
            input.glossary_version,
            now_ms()
        ],
    )?;
    Ok(())
}

pub fn drop_cached(
    conn: &Connection,
    memory: &CacheMemory,
    source_text: &str,
    prompt_version: &str,
    glossary_version: i64,
) -> Result<i64> {
    // Cache keys are SHA-256 digests, so match the stored source + prompt/glossary versions.
    let mut stmt = conn.prepare(
        "SELECT cache_key FROM cache_translations
         WHERE source_text = ?1 AND prompt_version = ?2 AND glossary_version = ?3",
    )?;
    let keys: Vec<String> = stmt
        .query_map(
            params![source_text, prompt_version, glossary_version],
            |r| r.get(0),
        )?
        .filter_map(|r| r.ok())
        .collect();
    let mut removed = 0;
    for key in keys {
        memory.remove(&key);
        removed += conn.execute(
            "DELETE FROM cache_translations WHERE cache_key = ?1",
            params![key],
        )? as i64;
    }
    Ok(removed)
}

pub fn clear_cache(conn: &Connection, memory: &CacheMemory) -> Result<i64> {
    memory.clear();
    Ok(conn.execute("DELETE FROM cache_translations", [])? as i64)
}

pub fn cache_stats(conn: &Connection) -> Result<(i64, i64)> {
    conn.query_row(
        "SELECT COUNT(*), COALESCE(SUM(hit_count), 0) FROM cache_translations",
        [],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )
    .map_err(Into::into)
}

fn touch(conn: &Connection, key: &str) {
    let _ = conn.execute(
        "UPDATE cache_translations SET hit_count = hit_count + 1 WHERE cache_key = ?1",
        params![key],
    );
}
