//! Grouping of timed words into sentence-like segments, for engines that
//! report word times but no segments of their own.

use crate::TranscriptionSegment;

/// A recognized word (with its punctuation) and its times in seconds.
#[derive(Debug, Clone, PartialEq)]
pub struct TimedWord {
    pub start: f32,
    pub end: f32,
    pub text: String,
}

/// A pause at least this long starts a new segment even without punctuation.
const PAUSE_SECS: f32 = 1.0;
/// A segment is cut before it grows past this length.
const MAX_SEGMENT_SECS: f32 = 20.0;

/// Join words into segments that end at sentence punctuation, at a pause, or
/// at `MAX_SEGMENT_SECS`.
pub fn segments_from_words(words: &[TimedWord]) -> Vec<TranscriptionSegment> {
    let mut out: Vec<TranscriptionSegment> = Vec::new();
    let mut open = false;
    for w in words {
        if open {
            let seg = out.last_mut().expect("an open segment exists");
            if w.start - seg.end < PAUSE_SECS && w.end - seg.start <= MAX_SEGMENT_SECS {
                seg.end = w.end;
                seg.text.push(' ');
                seg.text.push_str(&w.text);
                open = !w.text.ends_with(['.', '?', '!', '…']);
                continue;
            }
        }
        out.push(TranscriptionSegment {
            start: w.start,
            end: w.end,
            text: w.text.clone(),
        });
        open = !w.text.ends_with(['.', '?', '!', '…']);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn word(start: f32, end: f32, text: &str) -> TimedWord {
        TimedWord {
            start,
            end,
            text: text.into(),
        }
    }

    #[test]
    fn segments_end_at_punctuation_pauses_and_the_length_cap() {
        let words = [
            word(0.0, 0.4, "Merhaba"),
            word(0.5, 0.9, "dünya."),
            word(1.0, 1.4, "Bugün"),
            word(3.0, 3.4, "hava"),
            word(3.5, 24.0, "güzel"),
        ];
        let segs = segments_from_words(&words);
        let texts: Vec<_> = segs.iter().map(|s| s.text.as_str()).collect();
        assert_eq!(texts, ["Merhaba dünya.", "Bugün", "hava", "güzel"]);
        assert_eq!((segs[0].start, segs[0].end), (0.0, 0.9));
        assert!(segments_from_words(&[]).is_empty());
    }
}
