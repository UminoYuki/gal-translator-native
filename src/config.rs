use crate::error::{AppError, Result};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

pub const APP_DIR_NAME: &str = "GalTranslator";
pub const DB_FILE_NAME: &str = "gal-translator.db";
pub const DEFAULT_HOOK_HOST: &str = "127.0.0.1";
pub const DEFAULT_HOOK_PORT: u16 = 8790;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppConfig {
    #[serde(default)]
    pub data_dir: String,
    #[serde(default = "default_hook_host")]
    pub hook_host: String,
    #[serde(default = "default_hook_port")]
    pub hook_port: u16,
}

fn default_hook_host() -> String {
    DEFAULT_HOOK_HOST.to_string()
}

fn default_hook_port() -> u16 {
    DEFAULT_HOOK_PORT
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            data_dir: String::new(),
            hook_host: default_hook_host(),
            hook_port: default_hook_port(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct ResolvedPaths {
    pub config_dir: PathBuf,
    pub config_file: PathBuf,
    pub data_dir: PathBuf,
    pub db_path: PathBuf,
    pub backups_dir: PathBuf,
    pub exports_dir: PathBuf,
    pub logs_dir: PathBuf,
    pub log_file: PathBuf,
    pub tmp_dir: PathBuf,
    pub frames_dir: PathBuf,
    pub fallback_reason: Option<String>,
}

pub fn roaming_app_data() -> PathBuf {
    if let Ok(dir) = std::env::var("APPDATA") {
        if !dir.trim().is_empty() {
            return PathBuf::from(dir);
        }
    }
    if let Ok(home) = std::env::var("USERPROFILE") {
        return PathBuf::from(home).join("AppData").join("Roaming");
    }
    if let Ok(home) = std::env::var("HOME") {
        return PathBuf::from(home).join(".local").join("share");
    }
    PathBuf::from(".")
}

pub fn default_config_dir() -> PathBuf {
    roaming_app_data().join(APP_DIR_NAME)
}

pub fn default_data_dir() -> PathBuf {
    default_config_dir().join("data")
}

pub fn load_config(config_dir: &Path) -> AppConfig {
    let config_file = config_dir.join("config.json");
    if let Ok(text) = fs::read_to_string(&config_file) {
        if let Ok(cfg) = serde_json::from_str::<AppConfig>(&text) {
            return cfg;
        }
    }
    // Compatibility with the Electron app pin file.
    let pin = config_dir.join("data-dir.json");
    if let Ok(text) = fs::read_to_string(&pin) {
        if let Ok(value) = serde_json::from_str::<serde_json::Value>(&text) {
            if let Some(dir) = value.get("dataDir").and_then(|v| v.as_str()) {
                if !dir.trim().is_empty() {
                    return AppConfig {
                        data_dir: dir.trim().to_string(),
                        ..AppConfig::default()
                    };
                }
            }
        }
    }
    AppConfig::default()
}

pub fn save_config(config_dir: &Path, config: &AppConfig) -> Result<()> {
    fs::create_dir_all(config_dir)?;
    let text = serde_json::to_string_pretty(config)?;
    fs::write(config_dir.join("config.json"), format!("{text}\n"))?;
    Ok(())
}

fn can_write(dir: &Path) -> bool {
    if fs::create_dir_all(dir).is_err() {
        return false;
    }
    let probe = dir.join(format!(".gt-write-{}.tmp", std::process::id()));
    match fs::write(&probe, b"ok") {
        Ok(()) => {
            let _ = fs::remove_file(&probe);
            true
        }
        Err(_) => false,
    }
}

fn migrate_legacy(target: &Path, legacy: &Path) {
    let _ = fs::create_dir_all(target);
    for name in [
        DB_FILE_NAME,
        "gal-translator.db-wal",
        "gal-translator.db-shm",
    ] {
        let src = legacy.join(name);
        if src.exists() {
            let _ = fs::copy(&src, target.join(name));
        }
    }
    for name in ["backups", "exports"] {
        let src = legacy.join(name);
        if src.exists() {
            let _ = copy_dir(&src, &target.join(name));
        }
    }
}

fn copy_dir(src: &Path, dst: &Path) -> std::io::Result<()> {
    fs::create_dir_all(dst)?;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let to = dst.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_dir(&entry.path(), &to)?;
        } else {
            fs::copy(entry.path(), to)?;
        }
    }
    Ok(())
}

pub fn resolve_paths() -> Result<ResolvedPaths> {
    resolve_paths_from(&default_config_dir(), std::env::var("GT_DATA_DIR").ok())
}

pub fn resolve_paths_from(
    config_dir: &Path,
    env_data_dir: Option<String>,
) -> Result<ResolvedPaths> {
    let mut config = load_config(config_dir);
    let default_dir = config_dir.join("data");

    let mut data_dir = if let Some(env) = env_data_dir.filter(|s| !s.trim().is_empty()) {
        PathBuf::from(env)
    } else if !config.data_dir.trim().is_empty() {
        PathBuf::from(config.data_dir.trim())
    } else {
        default_dir.clone()
    };

    if !data_dir.join(DB_FILE_NAME).exists() {
        let cwd_legacy = std::env::current_dir()
            .ok()
            .map(|p| p.join(".data"))
            .filter(|p| p.join(DB_FILE_NAME).exists());
        if let Some(legacy) = cwd_legacy {
            if legacy != data_dir {
                migrate_legacy(&data_dir, &legacy);
            }
        }
    }

    let mut fallback_reason = None;
    if !can_write(&data_dir) {
        let fallback = config_dir.join("data-fallback");
        fs::create_dir_all(&fallback)?;
        fallback_reason = Some(format!(
            "数据目录不可写（{}），已改用 {}",
            data_dir.display(),
            fallback.display()
        ));
        data_dir = fallback;
    }

    if config.data_dir.trim().is_empty() {
        config.data_dir = data_dir.to_string_lossy().to_string();
        let _ = save_config(config_dir, &config);
    }

    let logs_dir = data_dir.join("logs");
    let tmp_dir = data_dir.join("tmp");
    let frames_dir = data_dir.join("frames");
    let exports_dir = data_dir.join("exports");
    let backups_dir = data_dir.join("backups");
    for dir in [&logs_dir, &tmp_dir, &frames_dir, &exports_dir, &backups_dir] {
        fs::create_dir_all(dir)?;
    }

    Ok(ResolvedPaths {
        config_dir: config_dir.to_path_buf(),
        config_file: config_dir.join("config.json"),
        db_path: data_dir.join(DB_FILE_NAME),
        data_dir,
        backups_dir,
        exports_dir,
        log_file: logs_dir.join("gal-translator.log"),
        logs_dir,
        tmp_dir,
        frames_dir,
        fallback_reason,
    })
}

pub fn set_data_dir(config_dir: &Path, data_dir: &Path) -> Result<ResolvedPaths> {
    if !can_write(data_dir) {
        return Err(AppError::new(format!(
            "无法写入数据目录：{}",
            data_dir.display()
        )));
    }
    let mut config = load_config(config_dir);
    config.data_dir = data_dir.to_string_lossy().to_string();
    save_config(config_dir, &config)?;
    resolve_paths_from(config_dir, None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_dir() -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("gt-config-{nanos}"));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn default_data_dir_under_config() {
        let root = temp_dir();
        let paths = resolve_paths_from(&root, None).unwrap();
        assert_eq!(paths.data_dir, root.join("data"));
        assert!(paths.db_path.ends_with(DB_FILE_NAME));
        assert!(paths.backups_dir.exists());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn config_json_overrides_data_dir() {
        let root = temp_dir();
        let custom = root.join("custom-data");
        fs::create_dir_all(&custom).unwrap();
        save_config(
            &root,
            &AppConfig {
                data_dir: custom.to_string_lossy().to_string(),
                ..AppConfig::default()
            },
        )
        .unwrap();
        let paths = resolve_paths_from(&root, None).unwrap();
        assert_eq!(paths.data_dir, custom);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn reads_legacy_data_dir_pin() {
        let root = temp_dir();
        let custom = root.join("pinned");
        fs::create_dir_all(&custom).unwrap();
        fs::write(
            root.join("data-dir.json"),
            format!("{{\"dataDir\":\"{}\"}}", custom.display()).replace('\\', "\\\\"),
        )
        .unwrap();
        let cfg = load_config(&root);
        assert_eq!(cfg.data_dir, custom.to_string_lossy());
        let _ = fs::remove_dir_all(&root);
    }
}
