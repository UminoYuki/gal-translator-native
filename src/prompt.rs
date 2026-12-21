use crate::db::glossary::GlossaryEntry;
use crate::db::settings::AppSettings;

pub const PROMPT_VERSION: &str = "v1";

#[derive(Debug, Clone)]
pub struct ContextLine {
    pub source_text: String,
    pub translated_text: String,
}

#[derive(Debug, Clone)]
pub struct ChatMessage {
    pub role: String,
    pub content: String,
}

pub fn build_system_prompt(settings: &AppSettings, glossary: &[GlossaryEntry]) -> String {
    let mut lines = vec![
        "你是资深 galgame 本地化译者，把日文台词翻译成中文。".to_string(),
        "要求：".to_string(),
        "1. 只输出译文本身，不要解释、不要加引号、不要保留日文原文；".to_string(),
        "2. 保持角色语气与人称，敬语/粗口/撒娇等语气差异要在中文里体现；".to_string(),
        "3. 保留原文的换行结构，长句按中文习惯拆分但不要合并段落；".to_string(),
        "4. 遇到拟声词、双关或文化梗，用中文里最贴近的表达，必要时保留日文原词并在后加括号注释；"
            .to_string(),
    ];

    if !settings.prompt.style.trim().is_empty() {
        lines.push(format!("5. 译文风格：{}", settings.prompt.style.trim()));
    }
    if !settings.prompt.custom_instructions.trim().is_empty() {
        lines.push(format!(
            "6. 补充要求：{}",
            settings.prompt.custom_instructions.trim()
        ));
    }
    if !glossary.is_empty() {
        lines.push(String::new());
        lines.push("必须严格遵守以下术语对照表（原文 → 译文），不要音译或另起译名：".to_string());
        for entry in glossary.iter().take(200) {
            if entry.note.is_empty() {
                lines.push(format!("- {} → {}", entry.source, entry.target));
            } else {
                lines.push(format!(
                    "- {} → {}（{}）",
                    entry.source, entry.target, entry.note
                ));
            }
        }
    }
    lines.join("\n")
}

pub fn build_user_prompt(source_text: &str, context: &[ContextLine]) -> String {
    let mut blocks = Vec::new();
    if !context.is_empty() {
        blocks.push("【前文对话，用于理解语境与人称，不要翻译这些内容】".to_string());
        for line in context {
            blocks.push(format!("原文：{}", line.source_text));
            let translated = line.translated_text.trim();
            if !translated.is_empty() {
                blocks.push(format!("译文：{translated}"));
            }
        }
        blocks.push(String::new());
    }
    blocks.push("【请翻译下面这段日文】".to_string());
    blocks.push(source_text.to_string());
    blocks.join("\n")
}

pub fn build_messages(
    source_text: &str,
    context: &[ContextLine],
    settings: &AppSettings,
    glossary: &[GlossaryEntry],
) -> Vec<ChatMessage> {
    vec![
        ChatMessage {
            role: "system".into(),
            content: build_system_prompt(settings, glossary),
        },
        ChatMessage {
            role: "user".into(),
            content: build_user_prompt(source_text, context),
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::settings::default_settings;

    #[test]
    fn system_prompt_contains_rules_and_style() {
        let settings = default_settings();
        let prompt = build_system_prompt(&settings, &[]);
        assert!(prompt.contains("只输出译文本身"));
        assert!(prompt.contains("译文风格：口语化"));
        assert!(!prompt.contains("术语对照表"));
    }

    #[test]
    fn glossary_is_injected() {
        let settings = default_settings();
        let glossary = vec![GlossaryEntry {
            id: 1,
            source: "藤丸立香".into(),
            target: "藤丸立香".into(),
            note: "主角".into(),
            enabled: true,
            created_at: 0,
        }];
        let prompt = build_system_prompt(&settings, &glossary);
        assert!(prompt.contains("必须严格遵守以下术语对照表"));
        assert!(prompt.contains("- 藤丸立香 → 藤丸立香（主角）"));
    }

    #[test]
    fn user_prompt_includes_context() {
        let context = vec![ContextLine {
            source_text: "おはよう".into(),
            translated_text: "早上好".into(),
        }];
        let prompt = build_user_prompt("こんにちは", &context);
        assert!(prompt.contains("【前文对话"));
        assert!(prompt.contains("原文：おはよう"));
        assert!(prompt.contains("译文：早上好"));
        assert!(prompt.contains("【请翻译下面这段日文】"));
        assert!(prompt.ends_with("こんにちは"));
    }
}
