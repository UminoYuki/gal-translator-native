use crate::error::Result;
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct EngineSettings {
    pub base_url: String,
    pub api_key: String,
    /// Keys stored per endpoint origin (`scheme://host:port`) so a provider
    /// switch never reuses another origin's secret.
    #[serde(default)]
    pub api_keys: BTreeMap<String, String>,
    pub model: String,
    pub temperature: f64,
    pub max_tokens: i64,
    pub preset: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct OcrSettings {
    pub engine: String,
    pub language: String,
    pub fps: f64,
    pub stability_threshold: i64,
    pub min_chars: i64,
    pub duplicate_threshold: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PromptSettings {
    pub context_size: i64,
    pub style: String,
    pub custom_instructions: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct TextBounds {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CaptureSettings {
    pub region: Option<TextBounds>,
    pub follow_window: bool,
    pub target_window_title: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct OverlaySettings {
    pub enabled: bool,
    pub visible: bool,
    pub locked: bool,
    pub font_size: f64,
    pub opacity: f64,
    pub show_source: bool,
    pub offset_x: f64,
    pub offset_y: f64,
    pub width: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct HistoryWindowSettings {
    pub enabled: bool,
    pub visible: bool,
    pub opacity: f64,
    pub width: f64,
    pub height: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct TtsSettings {
    pub enabled: bool,
    pub voice: String,
    pub rate: f64,
    pub volume: f64,
    pub auto_speak: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct HotkeySettings {
    pub toggle_capture: String,
    pub toggle_overlay: String,
    pub force_translate: String,
    pub speak: String,
    pub toggle_history: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AppSettings {
    pub engine: EngineSettings,
    pub ocr: OcrSettings,
    pub prompt: PromptSettings,
    pub capture: CaptureSettings,
    pub overlay: OverlaySettings,
    pub history_window: HistoryWindowSettings,
    pub tts: TtsSettings,
    pub hotkeys: HotkeySettings,
    pub game_title: String,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            engine: EngineSettings {
                base_url: "https://api.deepseek.com/v1".into(),
                api_key: String::new(),
                api_keys: BTreeMap::new(),
                model: "deepseek-chat".into(),
                temperature: 0.35,
                max_tokens: 1024,
                preset: "deepseek".into(),
            },
            ocr: OcrSettings {
                engine: "windows".into(),
                language: "ja".into(),
                fps: 2.0,
                stability_threshold: 2,
                min_chars: 2,
                duplicate_threshold: 0.86,
            },
            prompt: PromptSettings {
                context_size: 6,
                style: "口语化、贴合角色语气，保留称呼与敬语差异".into(),
                custom_instructions: String::new(),
            },
            capture: CaptureSettings {
                region: None,
                follow_window: true,
                target_window_title: String::new(),
            },
            overlay: OverlaySettings {
                enabled: true,
                visible: true,
                locked: true,
                font_size: 20.0,
                opacity: 0.9,
                show_source: true,
                offset_x: 0.0,
                offset_y: 0.0,
                width: 720.0,
            },
            history_window: HistoryWindowSettings {
                enabled: true,
                visible: false,
                opacity: 0.92,
                width: 420.0,
                height: 560.0,
            },
            tts: TtsSettings {
                enabled: true,
                voice: String::new(),
                rate: 0.0,
                volume: 90.0,
                auto_speak: false,
            },
            hotkeys: HotkeySettings {
                toggle_capture: "Alt+T".into(),
                toggle_overlay: "Alt+O".into(),
                force_translate: "Alt+F".into(),
                speak: "Alt+S".into(),
                toggle_history: "Alt+H".into(),
            },
            game_title: String::new(),
        }
    }
}

pub fn default_settings() -> AppSettings {
    AppSettings::default()
}

/// Deep-merge JSON objects. Missing fields keep defaults so older DBs still load.
pub fn merge_settings(base: AppSettings, patch: &Value) -> AppSettings {
    let mut value = serde_json::to_value(&base).unwrap_or(Value::Object(Map::new()));
    merge_value(&mut value, patch);
    serde_json::from_value(value).unwrap_or(base)
}

fn merge_value(base: &mut Value, patch: &Value) {
    match (base, patch) {
        (Value::Object(base_map), Value::Object(patch_map)) => {
            for (key, value) in patch_map {
                if let Some(existing) = base_map.get_mut(key) {
                    if existing.is_object() && value.is_object() {
                        merge_value(existing, value);
                        continue;
                    }
                }
                if !value.is_null() {
                    base_map.insert(key.clone(), value.clone());
                } else {
                    base_map.insert(key.clone(), Value::Null);
                }
            }
        }
        (slot, other) => {
            *slot = other.clone();
        }
    }
}

pub fn get_settings(conn: &Connection) -> Result<AppSettings> {
    let row: Option<String> = conn
        .query_row(
            "SELECT value FROM settings WHERE key = ?1",
            params!["app"],
            |r| r.get(0),
        )
        .optional()?;
    let Some(raw) = row else {
        return Ok(default_settings());
    };
    match serde_json::from_str::<Value>(&raw) {
        Ok(patch) => Ok(hydrate_api_keys(merge_settings(default_settings(), &patch))),
        Err(_) => Ok(default_settings()),
    }
}

fn hydrate_api_keys(mut settings: AppSettings) -> AppSettings {
    let origin = endpoint_origin(&settings.engine.base_url);
    if !settings.engine.api_key.is_empty() {
        settings
            .engine
            .api_keys
            .entry(origin.clone())
            .or_insert_with(|| settings.engine.api_key.clone());
    }
    if let Some(key) = settings.engine.api_keys.get(&origin) {
        settings.engine.api_key = key.clone();
    }
    settings
}

pub fn save_settings(conn: &Connection, settings: &AppSettings) -> Result<AppSettings> {
    let json = serde_json::to_string(settings)?;
    conn.execute(
        "INSERT INTO settings (key, value) VALUES ('app', ?1)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![json],
    )?;
    Ok(settings.clone())
}

pub fn patch_settings(conn: &Connection, patch: &Value) -> Result<AppSettings> {
    let next = merge_settings(get_settings(conn)?, patch);
    save_settings(conn, &next)
}

pub fn get_glossary_version(conn: &Connection) -> Result<i64> {
    let row: Option<String> = conn
        .query_row(
            "SELECT value FROM settings WHERE key = ?1",
            params!["glossaryVersion"],
            |r| r.get(0),
        )
        .optional()?;
    Ok(row.and_then(|v| v.parse::<i64>().ok()).unwrap_or(0))
}

pub fn bump_glossary_version(conn: &Connection) -> Result<i64> {
    let next = get_glossary_version(conn)? + 1;
    conn.execute(
        "INSERT INTO settings (key, value) VALUES ('glossaryVersion', ?1)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![next.to_string()],
    )?;
    Ok(next)
}

pub const MASKED_API_KEY: &str = "********";

/// Origin used to isolate API keys: scheme + host + port.
pub fn endpoint_origin(base_url: &str) -> String {
    let trimmed = base_url.trim();
    let (scheme, rest) = if let Some(rest) = trimmed.strip_prefix("https://") {
        ("https", rest)
    } else if let Some(rest) = trimmed.strip_prefix("http://") {
        ("http", rest)
    } else {
        ("https", trimmed)
    };
    let hostport = rest.split('/').next().unwrap_or(rest);
    let (host, port) = if let Some((host, port)) = hostport.rsplit_once(':') {
        if host.contains(']') || !host.contains(':') {
            (host, port)
        } else {
            (hostport, if scheme == "https" { "443" } else { "80" })
        }
    } else {
        (hostport, if scheme == "https" { "443" } else { "80" })
    };
    format!("{scheme}://{}:{port}", host.to_ascii_lowercase())
}

pub fn key_for_origin(settings: &AppSettings, base_url: &str) -> String {
    let origin = endpoint_origin(base_url);
    if let Some(key) = settings.engine.api_keys.get(&origin) {
        return key.clone();
    }
    if endpoint_origin(&settings.engine.base_url) == origin {
        settings.engine.api_key.clone()
    } else {
        String::new()
    }
}

pub fn typed_key_is_placeholder(typed: &str) -> bool {
    let trimmed = typed.trim();
    trimmed.is_empty() || trimmed == MASKED_API_KEY || trimmed.chars().all(|ch| ch == '*')
}

/// Apply a settings-form edit. `key_dirty` distinguishes an untouched mask from
/// an intentional clear. Returns the key that belongs to the edited origin.
pub fn apply_engine_edit(
    settings: &mut AppSettings,
    base_url: &str,
    model: &str,
    typed_key: &str,
    key_dirty: bool,
    clear_key: bool,
) -> String {
    let previous_origin = endpoint_origin(&settings.engine.base_url);
    if !settings.engine.api_key.is_empty() {
        settings
            .engine
            .api_keys
            .entry(previous_origin)
            .or_insert_with(|| settings.engine.api_key.clone());
    }

    let origin = endpoint_origin(base_url);
    let mut key = key_for_origin(settings, base_url);
    if clear_key || (key_dirty && typed_key.trim().is_empty()) {
        key.clear();
    } else if key_dirty && !typed_key_is_placeholder(typed_key) {
        key = typed_key.trim().to_string();
    }

    settings.engine.base_url = base_url.trim().to_string();
    if !model.trim().is_empty() {
        settings.engine.model = model.trim().to_string();
    }
    settings.engine.api_key = key.clone();
    if key.is_empty() {
        settings.engine.api_keys.remove(&origin);
    } else {
        settings.engine.api_keys.insert(origin, key.clone());
    }
    key
}

pub fn mask_api_key(key: &str) -> String {
    if key.is_empty() {
        return String::new();
    }
    let chars: Vec<char> = key.chars().collect();
    if chars.len() <= 8 {
        return "*".repeat(chars.len());
    }
    let prefix: String = chars.iter().take(4).collect();
    let suffix: String = chars
        .iter()
        .rev()
        .take(4)
        .collect::<String>()
        .chars()
        .rev()
        .collect();
    format!("{prefix}****{suffix}")
}

pub struct ProviderPreset {
    pub id: &'static str,
    pub name: &'static str,
    pub base_url: &'static str,
    pub model: &'static str,
}

pub const PRESETS: &[ProviderPreset] = &[
    ProviderPreset {
        id: "deepseek",
        name: "DeepSeek",
        base_url: "https://api.deepseek.com/v1",
        model: "deepseek-chat",
    },
    ProviderPreset {
        id: "qwen",
        name: "通义千问",
        base_url: "https://dashscope.aliyuncs.com/compatible-mode/v1",
        model: "qwen-plus",
    },
    ProviderPreset {
        id: "zhipu",
        name: "智谱 GLM",
        base_url: "https://open.bigmodel.cn/api/paas/v4",
        model: "glm-4-flash",
    },
    ProviderPreset {
        id: "moonshot",
        name: "Moonshot（Kimi）",
        base_url: "https://api.moonshot.cn/v1",
        model: "moonshot-v1-8k",
    },
    ProviderPreset {
        id: "openai",
        name: "OpenAI",
        base_url: "https://api.openai.com/v1",
        model: "gpt-4o-mini",
    },
    ProviderPreset {
        id: "custom",
        name: "自定义（OpenAI 兼容）",
        base_url: "",
        model: "",
    },
];
