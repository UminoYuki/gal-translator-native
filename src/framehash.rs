/// Full-frame BGRA fingerprint hashed in 8-byte chunks.
/// Hashing the full capture buffer (~0.1ms for a typical textbox) ensures even
/// thin white text changes on a pure-black visual novel background never collide.
pub fn fingerprint_bgra(width: u32, height: u32, bgra: &[u8]) -> u64 {
    let pixels = (width as usize).saturating_mul(height as usize);
    if pixels == 0 || bgra.len() < 4 || width == 0 || height == 0 {
        return 0;
    }
    let len = bgra.len().min(pixels.saturating_mul(4));
    let slice = &bgra[..len];
    let mut hash = 14695981039346656037u64;
    let mut chunks = slice.chunks_exact(8);
    for chunk in &mut chunks {
        let word = u64::from_le_bytes([
            chunk[0], chunk[1], chunk[2], chunk[3], chunk[4], chunk[5], chunk[6], chunk[7],
        ]);
        hash ^= word;
        hash = hash.wrapping_mul(1099511628211);
    }
    for &b in chunks.remainder() {
        hash ^= b as u64;
        hash = hash.wrapping_mul(1099511628211);
    }
    hash ^= width as u64;
    hash ^= (height as u64) << 16;
    hash
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FrameDecision {
    RunOcr,
    Reuse(String),
    Skip,
}

/// Until a sentence is stabilized and handled, identical frames must still
/// advance the stabilizer by reusing the last OCR text.
#[derive(Debug, Default)]
pub struct StaticFrameGate {
    last_hash: Option<u64>,
    last_ocr: String,
    settled: bool,
}

impl StaticFrameGate {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn reset(&mut self) {
        *self = Self::default();
    }

    pub fn decide(&mut self, hash: u64) -> FrameDecision {
        if self.last_hash != Some(hash) {
            self.last_hash = Some(hash);
            self.settled = false;
            return FrameDecision::RunOcr;
        }
        if !self.settled && !self.last_ocr.is_empty() {
            FrameDecision::Reuse(self.last_ocr.clone())
        } else {
            FrameDecision::Skip
        }
    }

    pub fn remember_ocr(&mut self, text: &str) {
        self.last_ocr = text.to_string();
    }

    pub fn mark_settled(&mut self) {
        self.settled = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(width: u32, height: u32, fill: u8) -> Vec<u8> {
        vec![fill; (width * height * 4) as usize]
    }

    #[test]
    fn hash_covers_interior_pixels_not_just_column_zero() {
        let width = 1280u32;
        let height = 256u32;
        let mut a = frame(width, height, 10);
        let b_hash = fingerprint_bgra(width, height, &a);
        for y in 20..220 {
            for x in 40..1200 {
                let off = ((y * width + x) * 4) as usize;
                a[off] = 200;
                a[off + 1] = 30;
                a[off + 2] = 90;
            }
        }
        let a_hash = fingerprint_bgra(width, height, &a);
        assert_ne!(a_hash, b_hash);
    }

    #[test]
    fn hash_detects_thin_text_change_on_black_background() {
        let width = 800u32;
        let height = 200u32;
        let black = frame(width, height, 0);
        let mut with_text = black.clone();
        // Thin 2px stroke strictly between old 8x8 sample points
        for y in 95..97 {
            for x in 200..400 {
                let off = ((y * width + x) * 4) as usize;
                with_text[off] = 255;
                with_text[off + 1] = 255;
                with_text[off + 2] = 255;
                with_text[off + 3] = 255;
            }
        }
        assert_ne!(
            fingerprint_bgra(width, height, &black),
            fingerprint_bgra(width, height, &with_text)
        );
    }

    #[test]
    fn identical_frames_reuse_ocr_until_settled() {
        let mut gate = StaticFrameGate::new();
        assert_eq!(gate.decide(11), FrameDecision::RunOcr);
        gate.remember_ocr("こんにちは");
        assert_eq!(
            gate.decide(11),
            FrameDecision::Reuse("こんにちは".into())
        );
        gate.mark_settled();
        assert_eq!(gate.decide(11), FrameDecision::Skip);
        assert_eq!(gate.decide(12), FrameDecision::RunOcr);
    }
}