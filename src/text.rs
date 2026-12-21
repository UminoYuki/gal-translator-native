use sha2::{Digest, Sha256};

/// OCR Japanese often carries full-width spaces and stray punctuation.
/// Normalization is only used for comparison and cache keys; display keeps the original.
pub fn normalize_for_compare(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        if ch.is_whitespace() || ch == '\u{3000}' {
            continue;
        }
        if matches!(
            ch,
            '｜' | '|'
                | '・'
                | '･'
                | '·'
                | '「'
                | '」'
                | '『'
                | '』'
                | '（'
                | '）'
                | '('
                | ')'
                | '【'
                | '】'
                | '['
                | ']'
                | '。'
                | '、'
                | '，'
                | '．'
                | ','
                | '.'
                | '!'
                | '！'
                | '?'
                | '？'
                | '~'
                | '〜'
                | 'ー'
                | '—'
                | '-'
        ) {
            continue;
        }
        out.push(ch);
    }
    out.trim().to_string()
}

/// Display normalization: keep punctuation, only clean whitespace and obvious noise.
pub fn normalize_for_display(text: &str) -> String {
    text.replace('\r', "")
        .split('\n')
        .map(|line| line.replace('\u{3000}', " ").trim().to_string())
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
        .trim()
        .to_string()
}

pub fn fix_ocr_artifacts(text: &str) -> String {
    text.replace('｜', "").replace('\u{3000}', " ")
}

/// Cache key: source + model + prompt version + glossary version. Context is intentionally excluded.
pub fn build_cache_key(
    source_text: &str,
    model: &str,
    prompt_version: &str,
    glossary_version: i64,
) -> String {
    let payload = format!(
        "{}|{}|{}|{}",
        model,
        prompt_version,
        glossary_version,
        normalize_for_compare(source_text)
    );
    let digest = Sha256::digest(payload.as_bytes());
    hex_encode(&digest)[..40].to_string()
}

fn hex_encode(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

/// Dice coefficient over character bigrams.
pub fn similarity(a: &str, b: &str) -> f64 {
    let left: Vec<char> = normalize_for_compare(a).chars().collect();
    let right: Vec<char> = normalize_for_compare(b).chars().collect();
    if left.is_empty() || right.is_empty() {
        return 0.0;
    }
    if left == right {
        return 1.0;
    }

    let mut grams: std::collections::HashMap<(char, char), i32> = std::collections::HashMap::new();
    for pair in left.windows(2) {
        *grams.entry((pair[0], pair[1])).or_insert(0) += 1;
    }
    let mut hits = 0;
    for pair in right.windows(2) {
        if let Some(count) = grams.get_mut(&(pair[0], pair[1])) {
            if *count > 0 {
                *count -= 1;
                hits += 1;
            }
        }
    }
    let denominator = (left.len().saturating_sub(1) + right.len().saturating_sub(1)) as f64;
    if denominator <= 0.0 {
        return 0.0;
    }
    (2.0 * hits as f64) / denominator
}

/// Stability gate: typewriter animation and OCR jitter need N identical frames.
#[derive(Debug, Clone)]
pub struct TextStabilizer {
    last: String,
    count: i64,
    threshold: i64,
}

impl TextStabilizer {
    pub fn new(threshold: i64) -> Self {
        Self {
            last: String::new(),
            count: 0,
            threshold: threshold.max(1),
        }
    }

    /// Returns true when this text is a stable new sentence.
    pub fn push(&mut self, text: &str) -> bool {
        let normalized = normalize_for_compare(text);
        if normalized.is_empty() {
            self.count = 0;
            return false;
        }
        if normalized == self.last {
            self.count += 1;
            return self.count == self.threshold;
        }
        self.last = normalized;
        self.count = 1;
        self.threshold == 1
    }

    pub fn reset(&mut self) {
        self.last.clear();
        self.count = 0;
    }
}

impl Default for TextStabilizer {
    fn default() -> Self {
        Self::new(2)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compare_strips_width_and_punct() {
        assert_eq!(normalize_for_compare("「こんにちは。」"), "こんにちは");
        assert_eq!(normalize_for_compare("あ　い う"), "あいう");
    }

    #[test]
    fn display_keeps_punctuation() {
        assert_eq!(
            normalize_for_display("  こんにちは。 \n\n 次 "),
            "こんにちは。\n次"
        );
    }

    #[test]
    fn cache_key_is_stable_and_short() {
        let a = build_cache_key("こんにちは。", "deepseek-chat", "v1", 0);
        let b = build_cache_key("「こんにちは」", "deepseek-chat", "v1", 0);
        assert_eq!(a, b);
        assert_eq!(a.len(), 40);
        let c = build_cache_key("こんにちは。", "deepseek-chat", "v1", 1);
        assert_ne!(a, c);
    }

    #[test]
    fn similarity_identical_after_normalize() {
        assert_eq!(similarity("こんにちは。", "「こんにちは」"), 1.0);
        assert!(similarity("おはよう", "こんばんは") < 0.5);
    }

    #[test]
    fn stabilizer_requires_n_identical() {
        let mut gate = TextStabilizer::new(2);
        assert!(!gate.push("こんにちは"));
        assert!(gate.push("こんにちは"));
        assert!(!gate.push("こんにちは"));
        assert!(!gate.push("さようなら"));
        assert!(gate.push("さようなら"));
    }

    #[test]
    fn stabilizer_threshold_one_fires_immediately() {
        let mut gate = TextStabilizer::new(1);
        assert!(gate.push("テスト"));
        assert!(!gate.push("テスト"));
    }
}
