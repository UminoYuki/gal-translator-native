use crate::error::{AppError, Result};
use crate::timefmt::backup_stamp;
use rusqlite::backup::{Backup, StepResult};
use rusqlite::Connection;
use std::fs;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

const MAX_SNAPSHOTS: usize = 5;

/// Online-backup the database into `backups/` before migration. Includes WAL frames.
pub fn snapshot_before_migration(db_path: &Path) -> Result<()> {
    if !db_path.exists() {
        return Ok(());
    }
    let Some(dir) = db_path.parent() else {
        return Ok(());
    };
    let backup_dir = dir.join("backups");
    fs::create_dir_all(&backup_dir)?;
    let target = backup_dir.join(format!("gal-translator-{}.db", backup_stamp()));
    backup_database(db_path, &target)?;
    verify_backup(&target)?;
    prune_snapshots(&backup_dir);
    Ok(())
}

pub fn backup_database(source: &Path, target: &Path) -> Result<()> {
    let src = Connection::open(source)?;
    src.busy_timeout(Duration::from_millis(250))?;
    let mut dst = Connection::open(target)?;
    {
        let backup = Backup::new(&src, &mut dst)?;
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            match backup
                .step(64)
                .map_err(|err| AppError::new(format!("数据库备份失败：{err}")))?
            {
                StepResult::Done => break,
                StepResult::More => {}
                StepResult::Busy | StepResult::Locked => {
                    if Instant::now() >= deadline {
                        return Err(AppError::new(
                            "数据库备份失败：文件被锁定或正忙，原文件未改动",
                        ));
                    }
                    thread::sleep(Duration::from_millis(20));
                }
                _ => {
                    return Err(AppError::new("数据库备份失败：未知备份状态"));
                }
            }
        }
    }
    Ok(())
}

pub fn verify_backup(path: &Path) -> Result<()> {
    let conn = Connection::open(path)?;
    let status: String = conn.query_row("PRAGMA integrity_check", [], |row| row.get(0))?;
    if status != "ok" {
        return Err(AppError::new(format!(
            "备份完整性检查失败：{status}（{}）",
            path.display()
        )));
    }
    Ok(())
}

pub fn database_is_corrupt(path: &Path) -> bool {
    if !path.exists() {
        return false;
    }
    let Ok(conn) = Connection::open(path) else {
        return false;
    };
    match conn.query_row("PRAGMA integrity_check", [], |row| row.get::<_, String>(0)) {
        Ok(status) => status != "ok",
        Err(err) => {
            let text = err.to_string().to_ascii_lowercase();
            text.contains("not a database") || text.contains("malformed") || text.contains("corrupt")
        }
    }
}

fn prune_snapshots(backup_dir: &Path) {
    let Ok(entries) = fs::read_dir(backup_dir) else {
        return;
    };
    let mut files: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .map(|n| n.starts_with("gal-translator-") && n.ends_with(".db"))
                .unwrap_or(false)
        })
        .collect();
    files.sort();
    let extra = files.len().saturating_sub(MAX_SNAPSHOTS);
    for stale in files.into_iter().take(extra) {
        let _ = fs::remove_file(stale);
    }
}

/// Move an unreadable database into `backups/broken-<stamp>/` so a fresh file can be created.
pub fn quarantine_broken(db_path: &Path) {
    let Some(dir) = db_path.parent() else {
        return;
    };
    let target = dir
        .join("backups")
        .join(format!("broken-{}", backup_stamp()));
    if fs::create_dir_all(&target).is_err() {
        return;
    }
    for suffix in ["", "-wal", "-shm", ".lock"] {
        let source = PathBuf::from(format!("{}{suffix}", db_path.display()));
        if !source.exists() {
            continue;
        }
        if let Some(name) = source.file_name() {
            let _ = fs::rename(&source, target.join(name));
        }
    }
}
