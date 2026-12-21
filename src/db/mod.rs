pub mod cache;
pub mod glossary;
pub mod history;
pub mod migrations;
pub mod safety;
pub mod settings;

use crate::config::ResolvedPaths;
use crate::error::{AppError, Result};
use rusqlite::Connection;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

pub struct Database {
    conn: Mutex<Connection>,
    path: PathBuf,
}

impl Database {
    pub fn open(paths: &ResolvedPaths) -> Result<Self> {
        Self::open_path(&paths.db_path)
    }

    pub fn open_path(path: &Path) -> Result<Self> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        safety::snapshot_before_migration(path)?;
        let conn = initialize(path)?;
        Ok(Self {
            conn: Mutex::new(conn),
            path: path.to_path_buf(),
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn lock(&self) -> Result<MutexGuard<'_, Connection>> {
        self.conn
            .lock()
            .map_err(|_| AppError::new("数据库锁已损坏"))
    }
}

fn open_and_migrate(path: &Path) -> Result<Connection> {
    let conn = Connection::open(path)?;
    conn.pragma_update(None, "foreign_keys", "ON")?;
    conn.pragma_update(None, "busy_timeout", 5000)?;
    let _ = conn.pragma_update(None, "journal_mode", "WAL");
    migrations::apply_migrations(&conn)?;
    Ok(conn)
}

fn initialize(path: &Path) -> Result<Connection> {
    match open_and_migrate(path) {
        Ok(conn) => Ok(conn),
        Err(err) => {
            // Native SQLite does not use the WASM `.lock` directory, but leftover
            // lock dirs from the Electron/WASM build can still confuse users who
            // copy the data folder over. Remove them and retry once.
            let lock_dir = PathBuf::from(format!("{}.lock", path.display()));
            if lock_dir.exists() {
                let _ = std::fs::remove_dir_all(&lock_dir);
                if let Ok(conn) = open_and_migrate(path) {
                    return Ok(conn);
                }
            }
            if safety::database_is_corrupt(path) {
                safety::quarantine_broken(path);
                return open_and_migrate(path).map_err(|retry| {
                    AppError::new(format!("数据库已损坏并隔离：{}；重建仍失败：{}", err, retry))
                });
            }
            Err(AppError::new(format!(
                "数据库迁移失败，原文件已保留，未创建空库：{}",
                err.message
            )))
        }
    }
}
