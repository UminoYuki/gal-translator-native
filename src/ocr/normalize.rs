use super::{OcrLine, OcrResult, RawOcrLine};
use crate::db::settings::TextBounds;

/// Conservative OCR cleanup: drop decorative brackets and box-drawing noise.
pub fn clean_line(text: &str) -> String {
    let mut result = text.trim().to_string();
    result.retain(|ch| ch != '\u{FF5F}' && ch != '\u{FF60}' && !is_box_drawing(ch));
    result.trim().to_string()
}

fn is_box_drawing(ch: char) -> bool {
    ('\u{2500}'..='\u{257F}').contains(&ch)
}

fn is_noise(text: &str, min_chars: usize) -> bool {
    if text.chars().count() < min_chars {
        return true;
    }
    let meaningful = text
        .chars()
        .filter(|ch| !ch.is_whitespace() && !is_punct_or_symbol(*ch))
        .count();
    meaningful < min_chars
}

fn is_punct_or_symbol(ch: char) -> bool {
    ch.is_ascii_punctuation()
        || matches!(
            ch,
            '。' | '、'
                | '，'
                | '．'
                | '！'
                | '？'
                | '「'
                | '」'
                | '『'
                | '』'
                | '（'
                | '）'
                | '【'
                | '】'
                | '・'
                | '･'
                | '·'
                | '〜'
                | 'ー'
                | '—'
                | '…'
                | '‥'
                | '※'
                | '★'
                | '☆'
                | '♪'
        )
        || (!ch.is_alphanumeric() && !is_cjk(ch))
}

fn is_cjk(ch: char) -> bool {
    matches!(
        ch,
        '\u{3040}'..='\u{30FF}' | '\u{3400}'..='\u{9FFF}' | '\u{F900}'..='\u{FAFF}' | '\u{FF66}'..='\u{FF9D}'
    )
}

pub fn post_process(
    raw_text: &str,
    raw_lines: &[RawOcrLine],
    engine: &str,
    latency_ms: i64,
    min_chars: usize,
) -> OcrResult {
    let mut lines = Vec::new();
    for line in raw_lines {
        let text = clean_line(&line.text);
        if text.is_empty() || is_noise(&text, min_chars) {
            continue;
        }
        lines.push(OcrLine {
            text,
            bounds: TextBounds {
                x: line.x,
                y: line.y,
                width: line.width,
                height: line.height,
            },
        });
    }

    let mut text = lines
        .iter()
        .map(|line| line.text.as_str())
        .collect::<Vec<_>>()
        .join("\n");
    if text.is_empty() {
        text = raw_text
            .split('\n')
            .map(|line| clean_line(line.trim_end_matches('\r')))
            .filter(|line| !line.is_empty() && !is_noise(line, min_chars))
            .collect::<Vec<_>>()
            .join("\n");
        if !text.is_empty() {
            for (index, line) in text.split('\n').enumerate() {
                lines.push(OcrLine {
                    text: line.to_string(),
                    bounds: TextBounds {
                        x: 0.0,
                        y: (index as f64) * 24.0,
                        width: 0.0,
                        height: 24.0,
                    },
                });
            }
        }
    }

    OcrResult {
        text,
        lines,
        engine: engine.to_string(),
        latency_ms,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_box_drawing_and_fullwidth_braces() {
        assert_eq!(clean_line("│こんにちは｟"), "こんにちは");
        assert_eq!(clean_line("  テスト  "), "テスト");
    }

    #[test]
    fn filters_short_noise_lines() {
        let lines = vec![
            RawOcrLine {
                text: "あ".into(),
                x: 0.0,
                y: 0.0,
                width: 10.0,
                height: 10.0,
            },
            RawOcrLine {
                text: "こんにちは。".into(),
                x: 0.0,
                y: 20.0,
                width: 80.0,
                height: 16.0,
            },
        ];
        let result = post_process("", &lines, "windows", 12, 2);
        assert_eq!(result.text, "こんにちは。");
        assert_eq!(result.lines.len(), 1);
    }

    #[test]
    fn falls_back_to_raw_text_when_lines_missing() {
        let result = post_process("一行目\n二", &[], "tesseract", 5, 2);
        assert_eq!(result.text, "一行目");
    }
}
