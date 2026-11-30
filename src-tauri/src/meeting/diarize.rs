//! Local speaker labelling ("Speaker 1", "Speaker 2", …) for one source of a
//! meeting, when the transcript came from a local model.
//!
//! The source's audio is diarized on its own (`transcribe_rs::diarize`:
//! speaker embeddings + clustering, no transcription), then every transcript
//! segment of that source is attributed to the speaker turns it overlaps.
//! A segment that spans a speaker change is split along the engine's timed
//! pieces (Whisper segments) when it has them; otherwise it gets the speaker
//! who clearly dominates it, or no label at all. A wrong label is worse than
//! none, so every doubtful case stays unlabelled.

use std::path::Path;

use transcribe_rs::diarize::{self, DiarizeOptions, SpeakerEmbedder, Turn};

use crate::audio_toolkit::constants::WHISPER_SAMPLE_RATE;
use crate::managers::transcription::TimedPiece;

use super::buffers::AudioSource;
use super::finalize::{samples_to_ms, SpeakerLabels};
use super::manager::{TimedText, TranscriptSegment, TranscriptSource};

/// Silero frame used for the speech regions (30 ms), as in finalize.
const VAD_FRAME: usize = 480;
/// Gaps shorter than this (300 ms) do not end a speech region.
const REGION_MIN_GAP_FRAMES: usize = 10;
/// Regions shorter than this (240 ms) are clicks, not speech.
const REGION_MIN_FRAMES: usize = 8;
/// A segment without timed pieces gets a speaker only when that speaker has
/// at least this share of the speech it overlaps.
const DOMINANT_SHARE: f32 = 0.7;
/// A piece is attributed to the speaker with the most overlap only when that
/// speaker has at least this share of it; otherwise it follows a neighbour.
const PIECE_SHARE: f32 = 0.5;
/// A speaker whose labelled segments add up to less than this (15 s)...
const MIN_SPEAKER_MS: u64 = 15_000;
/// ...and less than this share of all labelled speech gets no label.
const MIN_SPEAKER_SHARE: f32 = 0.05;
/// Longest a segment without an end time is assumed to last.
const MAX_SEGMENT_MS: u64 = 30_000;

/// Engine pieces of a window that starts at `start_sample` → meeting clock.
pub(super) fn timed_pieces(start_sample: usize, pieces: &[TimedPiece]) -> Vec<TimedText> {
    let base = samples_to_ms(start_sample);
    pieces
        .iter()
        .filter(|p| p.end_secs > p.start_secs && !p.text.trim().is_empty())
        .map(|p| TimedText {
            start_ms: base + (p.start_secs.max(0.0) * 1000.0) as u64,
            end_ms: base + (p.end_secs.max(0.0) * 1000.0) as u64,
            text: p.text.trim().to_string(),
        })
        .collect()
}

/// Speech regions of `audio` (samples), from a chunked Silero scan.
fn speech_regions(
    audio: &mut AudioSource<'_>,
    vad_path: &Path,
) -> Result<Vec<(usize, usize)>, String> {
    use crate::audio_toolkit::vad::VoiceActivityDetector;
    use crate::audio_toolkit::SileroVad;

    let mut vad = SileroVad::new(vad_path, 0.3).map_err(|e| format!("VAD: {e}"))?;
    let mut flags: Vec<bool> = Vec::with_capacity(audio.len() / VAD_FRAME + 1);
    audio
        .for_each_chunk(VAD_FRAME * 2_000, |samples| {
            for frame in samples.chunks(VAD_FRAME) {
                flags.push(frame.len() == VAD_FRAME && vad.is_voice(frame).unwrap_or(false));
            }
        })
        .map_err(|e| format!("reading audio: {e}"))?;
    Ok(diarize::speech_regions(
        &flags,
        VAD_FRAME,
        REGION_MIN_GAP_FRAMES,
        REGION_MIN_FRAMES,
    ))
}

/// Diarize `audio`. `progress(fraction)` returning false cancels
/// (`Ok(None)`).
pub(super) fn diarize_audio(
    audio: &mut AudioSource<'_>,
    vad_path: &Path,
    model_path: &Path,
    progress: &mut dyn FnMut(f32) -> bool,
) -> Result<Option<Vec<Turn>>, String> {
    let started = std::time::Instant::now();
    let speech = speech_regions(audio, vad_path)?;
    if !progress(0.1) {
        return Ok(None);
    }
    let threads = std::thread::available_parallelism()
        .map(|n| (n.get() / 2).clamp(1, 8))
        .unwrap_or(4);
    let mut embedder =
        SpeakerEmbedder::new(model_path, threads).map_err(|e| format!("speaker model: {e}"))?;
    let len = audio.len();
    let opts = DiarizeOptions::default();
    let turns = diarize::diarize(
        len,
        &speech,
        &mut |a, b| audio.read(a, b).map_err(transcribe_rs::TranscribeError::Io),
        &mut embedder,
        &opts,
        &mut |done, total| progress(0.1 + 0.9 * done as f32 / total.max(1) as f32),
    )
    .map_err(|e| format!("diarization: {e}"))?;
    if let Some(turns) = &turns {
        let speakers = turns.iter().map(|t| t.speaker + 1).max().unwrap_or(0);
        log::info!(
            "meeting diarize: {} speaker(s), {} turn(s) over {:.0} min in {:.1}s",
            speakers,
            turns.len(),
            len as f32 / WHISPER_SAMPLE_RATE as f32 / 60.0,
            started.elapsed().as_secs_f32()
        );
    }
    Ok(turns)
}

impl super::manager::MeetingManager {
    /// Label the `source` segments of `segments` by speaker from `audio` (that
    /// source's audio, on the segments' clock), when "Identify speakers" is on
    /// and the on-device speaker model is installed. Never fails: any problem
    /// leaves the segments as they were (logged). `progress(fraction)`
    /// returning false cancels, also leaving them as they were.
    ///
    /// The flag says whether speakers were actually told apart (here or
    /// already by Gemini), so "no label" can be read as "one speaker".
    pub(super) fn label_speakers(
        &self,
        segments: Vec<TranscriptSegment>,
        source: TranscriptSource,
        audio: &mut AudioSource<'_>,
        progress: &mut dyn FnMut(f32) -> bool,
    ) -> (Vec<TranscriptSegment>, bool) {
        let settings = crate::settings::get_settings(&self.app_handle);
        if !settings.meeting_identify_speakers {
            return (segments, false);
        }
        let of_source = segments.iter().filter(|s| s.source == source);
        // A path that already told speakers apart (Gemini) wins.
        if of_source.clone().any(|s| s.speaker.is_some()) {
            return (segments, true);
        }
        if of_source.count() == 0 {
            return (segments, false);
        }
        let Some(model) = super::speaker_model::installed_path(&self.app_handle) else {
            log::info!("meeting diarize: speaker model not installed; fetching it for next time");
            super::speaker_model::ensure_in_background(&self.app_handle);
            return (segments, false);
        };
        let vad = {
            use tauri::Manager;
            match self.app_handle.path().resolve(
                "resources/models/silero_vad_v4.onnx",
                tauri::path::BaseDirectory::Resource,
            ) {
                Ok(p) => p,
                Err(e) => {
                    log::warn!("meeting diarize: VAD path unresolved ({e})");
                    return (segments, false);
                }
            }
        };
        match diarize_audio(audio, &vad, &model, progress) {
            Ok(Some(turns)) => (apply_turns(segments, source, &turns), true),
            Ok(None) => (segments, false),
            Err(e) => {
                log::warn!("meeting diarize: skipped ({e})");
                (segments, false)
            }
        }
    }
}

/// Label of the user's own (mic) segments; the UI shows it localized.
pub(super) const YOU_LABEL: &str = "You";
/// Label of the remote side when it is one person.
pub(super) const OTHER_LABEL: &str = "Other";

/// For a meeting held on headphones, where the mic hears only the user: mic
/// segments become "You", and when the other side turned out to be one
/// person (no "others" segment carries a speaker label) its segments become
/// "Other". Call only when speakers were identified, so "no label" really
/// means one remote voice.
pub(super) fn label_you_and_other(mut segments: Vec<TranscriptSegment>) -> Vec<TranscriptSegment> {
    let single_remote = !segments
        .iter()
        .any(|s| s.source == TranscriptSource::System && s.speaker.is_some());
    for s in segments.iter_mut().filter(|s| s.speaker.is_none()) {
        match s.source {
            TranscriptSource::Mic => s.speaker = Some(YOU_LABEL.to_string()),
            TranscriptSource::System if single_remote => s.speaker = Some(OTHER_LABEL.to_string()),
            TranscriptSource::System => {}
        }
    }
    segments
}

fn ms_to_samples(ms: u64) -> usize {
    (ms as usize).saturating_mul(WHISPER_SAMPLE_RATE as usize) / 1000
}

/// Overlap of `[a, b)` (samples) with each speaker's turns:
/// `(speaker with the most, its share, total overlap)`.
fn dominant(turns: &[Turn], a: usize, b: usize) -> Option<(usize, f32, usize)> {
    let mut per: Vec<usize> = Vec::new();
    // Turns are sorted by start; find the first that may overlap.
    let first = turns.partition_point(|t| t.end <= a);
    for t in &turns[first..] {
        if t.start >= b {
            break;
        }
        let ov = t.end.min(b).saturating_sub(t.start.max(a));
        if per.len() <= t.speaker {
            per.resize(t.speaker + 1, 0);
        }
        per[t.speaker] += ov;
    }
    let total: usize = per.iter().sum();
    if total == 0 {
        return None;
    }
    let (best, &ov) = per.iter().enumerate().max_by_key(|(_, v)| **v)?;
    Some((best, ov as f32 / total as f32, total))
}

/// Attribute the segments of `source` to the speaker `turns` (samples on the
/// same clock as the segments). Other sources and segments that already carry
/// a speaker pass through untouched. With fewer than two speakers nothing is
/// labelled: "Speaker 1" alone says nothing "Others" does not.
pub(super) fn apply_turns(
    segments: Vec<TranscriptSegment>,
    source: TranscriptSource,
    turns: &[Turn],
) -> Vec<TranscriptSegment> {
    let speakers = turns.iter().map(|t| t.speaker + 1).max().unwrap_or(0);
    if speakers < 2 {
        return segments;
    }
    let mut turns = turns.to_vec();
    turns.sort_by_key(|t| t.start);

    // End of each segment: its own, else the next segment of the same source
    // (capped), else a cap.
    let n = segments.len();
    let mut ends: Vec<u64> = vec![0; n];
    let mut next_start: Option<u64> = None;
    for i in (0..n).rev() {
        let s = &segments[i];
        if s.source != source {
            continue;
        }
        let cap = s.timestamp_ms + MAX_SEGMENT_MS;
        ends[i] = s
            .end_ms
            .filter(|&e| e > s.timestamp_ms)
            .unwrap_or_else(|| next_start.unwrap_or(cap).clamp(s.timestamp_ms + 1, cap));
        next_start = Some(s.timestamp_ms);
    }

    // Raw speaker index per output segment; labels are given afterwards in
    // order of first appearance.
    let mut out: Vec<(TranscriptSegment, Option<usize>)> = Vec::with_capacity(n);
    for (i, seg) in segments.into_iter().enumerate() {
        if seg.source != source || seg.speaker.is_some() {
            out.push((seg, None));
            continue;
        }
        let (a, b) = (ms_to_samples(seg.timestamp_ms), ms_to_samples(ends[i]));

        if seg.pieces.len() >= 2 {
            let mut who: Vec<Option<usize>> = seg
                .pieces
                .iter()
                .map(|p| {
                    dominant(&turns, ms_to_samples(p.start_ms), ms_to_samples(p.end_ms))
                        .filter(|(_, share, _)| *share >= PIECE_SHARE)
                        .map(|(s, _, _)| s)
                })
                .collect();
            // Unattributed pieces follow the previous piece, else the next.
            for k in 1..who.len() {
                if who[k].is_none() {
                    who[k] = who[k - 1];
                }
            }
            for k in (0..who.len().saturating_sub(1)).rev() {
                if who[k].is_none() {
                    who[k] = who[k + 1];
                }
            }
            let distinct = {
                let mut d: Vec<usize> = who.iter().flatten().copied().collect();
                d.dedup();
                d
            };
            if distinct.len() > 1 {
                // Split into runs of one speaker, in piece order.
                let mut k = 0;
                while k < who.len() {
                    let w = who[k];
                    let first = k;
                    while k < who.len() && who[k] == w {
                        k += 1;
                    }
                    let run = &seg.pieces[first..k];
                    let text = run
                        .iter()
                        .map(|p| p.text.as_str())
                        .collect::<Vec<_>>()
                        .join(" ");
                    out.push((
                        TranscriptSegment {
                            text,
                            // The first run keeps the segment's own start so
                            // ordering against other segments is unchanged.
                            timestamp_ms: if first == 0 {
                                seg.timestamp_ms
                            } else {
                                run[0].start_ms.max(seg.timestamp_ms)
                            },
                            source: seg.source,
                            translation: None,
                            speaker: None,
                            end_ms: Some(run[run.len() - 1].end_ms),
                            pieces: run.to_vec(),
                        },
                        w,
                    ));
                }
                continue;
            }
            if let Some(&only) = distinct.first() {
                out.push((seg, Some(only)));
                continue;
            }
        }

        let speaker = dominant(&turns, a, b)
            .filter(|(_, share, _)| *share >= DOMINANT_SHARE)
            .map(|(s, _, _)| s);
        out.push((seg, speaker));
    }

    // A speaker found on only a sliver of the transcript is more likely a
    // cluster of noise or crosstalk than a participant: no label at all
    // beats a "Speaker 5" on two stray lines.
    let mut ms_per: Vec<u64> = Vec::new();
    for (seg, who) in &out {
        if let Some(w) = *who {
            if ms_per.len() <= w {
                ms_per.resize(w + 1, 0);
            }
            ms_per[w] += seg
                .end_ms
                .unwrap_or(seg.timestamp_ms + 2_000)
                .saturating_sub(seg.timestamp_ms);
        }
    }
    let total_ms: u64 = ms_per.iter().sum();
    let minor = |w: usize| {
        let ms = ms_per.get(w).copied().unwrap_or(0);
        ms < MIN_SPEAKER_MS && (ms as f32) < MIN_SPEAKER_SHARE * total_ms as f32
    };
    for (_, who) in out.iter_mut() {
        if who.is_some_and(minor) {
            *who = None;
        }
    }
    if ms_per
        .iter()
        .enumerate()
        .filter(|(w, ms)| **ms > 0 && !minor(*w))
        .count()
        < 2
    {
        // One participant left: no labels, as for a single speaker.
        for (_, who) in out.iter_mut() {
            *who = None;
        }
    }

    let mut labels = SpeakerLabels::default();
    out.into_iter()
        .map(|(mut seg, who)| {
            if let Some(w) = who {
                seg.speaker = Some(labels.label(&w.to_string()));
            }
            seg
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: usize = WHISPER_SAMPLE_RATE as usize;

    fn turn(a: f32, b: f32, speaker: usize) -> Turn {
        Turn {
            start: (a * S as f32) as usize,
            end: (b * S as f32) as usize,
            speaker,
        }
    }

    fn seg(ts: u64, end: u64, text: &str, source: TranscriptSource) -> TranscriptSegment {
        TranscriptSegment {
            text: text.into(),
            timestamp_ms: ts,
            source,
            translation: None,
            speaker: None,
            end_ms: Some(end),
            pieces: Vec::new(),
        }
    }

    fn piece(a: u64, b: u64, text: &str) -> TimedText {
        TimedText {
            start_ms: a,
            end_ms: b,
            text: text.into(),
        }
    }

    #[test]
    fn segments_get_the_speaker_whose_turn_they_fall_in() {
        let turns = [turn(0.0, 5.0, 0), turn(5.0, 10.0, 1), turn(10.0, 14.0, 0)];
        let segs = vec![
            seg(0, 4_800, "merhaba", TranscriptSource::System),
            seg(1_000, 2_000, "ben", TranscriptSource::Mic),
            seg(5_100, 9_900, "selam", TranscriptSource::System),
            seg(10_200, 13_000, "devam", TranscriptSource::System),
        ];
        let out = apply_turns(segs, TranscriptSource::System, &turns);
        let labels: Vec<Option<&str>> = out.iter().map(|s| s.speaker.as_deref()).collect();
        assert_eq!(
            labels,
            vec![
                Some("Speaker 1"),
                None,
                Some("Speaker 2"),
                Some("Speaker 1")
            ]
        );
    }

    #[test]
    fn a_segment_spanning_a_change_is_split_along_its_pieces() {
        let turns = [turn(0.0, 6.0, 0), turn(6.0, 12.0, 1)];
        let mut s = seg(0, 12_000, "a b c", TranscriptSource::System);
        s.pieces = vec![
            piece(0, 3_000, "Bunu yarın"),
            piece(3_000, 5_900, "bitiririz."),
            piece(6_100, 11_800, "Tamam, ben de bakarım."),
        ];
        let out = apply_turns(vec![s], TranscriptSource::System, &turns);
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].text, "Bunu yarın bitiririz.");
        assert_eq!(out[0].speaker.as_deref(), Some("Speaker 1"));
        assert_eq!(out[0].timestamp_ms, 0);
        assert_eq!(out[1].text, "Tamam, ben de bakarım.");
        assert_eq!(out[1].speaker.as_deref(), Some("Speaker 2"));
        assert_eq!(out[1].timestamp_ms, 6_100);
    }

    #[test]
    fn a_mixed_segment_without_pieces_stays_unlabelled() {
        let turns = [turn(0.0, 5.0, 0), turn(5.0, 10.0, 1)];
        let out = apply_turns(
            vec![seg(0, 10_000, "karışık", TranscriptSource::System)],
            TranscriptSource::System,
            &turns,
        );
        assert_eq!(out[0].speaker, None);
        assert_eq!(out[0].text, "karışık");
    }

    #[test]
    fn a_speaker_on_a_sliver_of_the_meeting_gets_no_label() {
        // Two real speakers of a minute each, and a stray 1 s "speaker".
        let turns = [
            turn(0.0, 60.0, 0),
            turn(60.0, 61.0, 2),
            turn(61.0, 121.0, 1),
        ];
        let segs = vec![
            seg(0, 59_000, "bir", TranscriptSource::System),
            seg(60_000, 61_000, "iki", TranscriptSource::System),
            seg(61_500, 120_000, "üç", TranscriptSource::System),
        ];
        let out = apply_turns(segs, TranscriptSource::System, &turns);
        let labels: Vec<Option<&str>> = out.iter().map(|s| s.speaker.as_deref()).collect();
        assert_eq!(labels, vec![Some("Speaker 1"), None, Some("Speaker 2")]);
    }

    #[test]
    fn on_headphones_the_user_is_you_and_a_single_remote_is_other() {
        let segs = vec![
            seg(0, 1_000, "selam", TranscriptSource::Mic),
            seg(1_000, 2_000, "merhaba", TranscriptSource::System),
        ];
        let out = label_you_and_other(segs);
        assert_eq!(out[0].speaker.as_deref(), Some("You"));
        assert_eq!(out[1].speaker.as_deref(), Some("Other"));
    }

    #[test]
    fn several_remote_speakers_keep_their_numbers_and_doubtful_lines_stay_bare() {
        let mut a = seg(1_000, 2_000, "bir", TranscriptSource::System);
        a.speaker = Some("Speaker 1".into());
        let b = seg(2_000, 3_000, "belirsiz", TranscriptSource::System);
        let out = label_you_and_other(vec![seg(0, 1_000, "ben", TranscriptSource::Mic), a, b]);
        assert_eq!(out[0].speaker.as_deref(), Some("You"));
        assert_eq!(out[1].speaker.as_deref(), Some("Speaker 1"));
        assert_eq!(out[2].speaker, None);
    }

    #[test]
    fn one_speaker_means_no_labels() {
        let turns = [turn(0.0, 10.0, 0)];
        let out = apply_turns(
            vec![seg(0, 5_000, "tek", TranscriptSource::System)],
            TranscriptSource::System,
            &turns,
        );
        assert_eq!(out[0].speaker, None);
    }

    #[test]
    fn existing_labels_are_kept() {
        let turns = [turn(0.0, 5.0, 0), turn(5.0, 10.0, 1)];
        let mut s = seg(0, 4_000, "x", TranscriptSource::System);
        s.speaker = Some("Speaker 3".into());
        let out = apply_turns(vec![s], TranscriptSource::System, &turns);
        assert_eq!(out[0].speaker.as_deref(), Some("Speaker 3"));
    }

    /// Real-meeting check on a saved meeting: its (mixed) audio and its
    /// segments JSON, as stored in the meetings table. Reports how "you"
    /// (mic) and "others" segments spread over the speaker labels — "you"
    /// should land on one label that others rarely get — and prints a sample.
    ///
    /// ```text
    /// FISILTI_DIARIZE_MODEL=…/wespeaker_en_voxceleb_resnet34_LM.onnx \
    /// FISILTI_DIARIZE_AUDIO=…/meetings/20.mp3 FISILTI_DIARIZE_SEGMENTS=20.json \
    /// cargo test --release --lib meeting::diarize::tests::real_meeting -- --ignored --nocapture
    /// ```
    #[test]
    #[ignore = "needs a speaker model and a saved meeting"]
    fn real_meeting() {
        use std::collections::BTreeMap;
        let model = std::env::var("FISILTI_DIARIZE_MODEL").expect("FISILTI_DIARIZE_MODEL");
        let audio = std::env::var("FISILTI_DIARIZE_AUDIO").expect("FISILTI_DIARIZE_AUDIO");
        let json = std::env::var("FISILTI_DIARIZE_SEGMENTS").expect("FISILTI_DIARIZE_SEGMENTS");
        let vad = Path::new(env!("CARGO_MANIFEST_DIR")).join("resources/models/silero_vad_v4.onnx");
        let decoded = super::super::import::decode_file(
            Path::new(&audio),
            &std::sync::atomic::AtomicBool::new(false),
            |_| {},
        )
        .expect("decode");
        let segments: Vec<TranscriptSegment> =
            serde_json::from_str(&std::fs::read_to_string(&json).unwrap()).unwrap();
        let mut source = AudioSource::Memory(&decoded.samples);
        let turns = diarize_audio(&mut source, &vad, Path::new(&model), &mut |_| true)
            .unwrap()
            .unwrap();
        // Treat every segment as one stream, as an import is.
        let flat: Vec<TranscriptSegment> = segments
            .iter()
            .cloned()
            .map(|mut s| {
                s.speaker = None;
                s
            })
            .collect();
        let mut all = flat.clone();
        for s in all.iter_mut() {
            s.source = TranscriptSource::System;
        }
        let labelled = apply_turns(all, TranscriptSource::System, &turns);
        // apply_turns may split segments; map back by timestamp order.
        let mut table: BTreeMap<(String, String), usize> = BTreeMap::new();
        let mut j = 0;
        for l in &labelled {
            while j + 1 < flat.len() && flat[j + 1].timestamp_ms <= l.timestamp_ms {
                j += 1;
            }
            let src = format!("{:?}", flat[j].source);
            let lab = l.speaker.clone().unwrap_or_else(|| "-".into());
            *table.entry((src, lab)).or_default() += 1;
        }
        for ((src, lab), n) in &table {
            println!("{src:<7} {lab:<11} {n}");
        }
        let mut j = 0;
        for l in labelled.iter().take(400) {
            while j + 1 < flat.len() && flat[j + 1].timestamp_ms <= l.timestamp_ms {
                j += 1;
            }
            let text: String = l.text.chars().take(90).collect();
            println!(
                "{:>6.1}s {:<6} {:<10} {}",
                l.timestamp_ms as f32 / 1000.0,
                format!("{:?}", flat[j].source),
                l.speaker.as_deref().unwrap_or("-"),
                text
            );
        }
    }

    /// End to end without Tauri: Whisper (meeting windows, timed pieces) →
    /// diarization → `apply_turns`, scored against an RTTM reference.
    ///
    /// ```text
    /// FISILTI_DIARIZE_MODEL=…/wespeaker_en_voxceleb_resnet34_LM.onnx \
    /// FISILTI_WHISPER_MODEL=…/ggml-large-v3-turbo.bin \
    /// FISILTI_DIARIZE_WAV=meeting.wav (+ meeting.rttm) FISILTI_DIARIZE_MINUTES=6 \
    /// cargo test --lib meeting::diarize::tests::real_pipeline -- --ignored --nocapture
    /// ```
    #[test]
    #[ignore = "needs Whisper, a speaker model and labelled audio"]
    fn real_pipeline() {
        use crate::audio_toolkit::vad::VoiceActivityDetector;
        use transcribe_rs::whisper_cpp::{WhisperEngine, WhisperInferenceParams};

        let model = std::env::var("FISILTI_DIARIZE_MODEL").expect("FISILTI_DIARIZE_MODEL");
        let whisper = std::env::var("FISILTI_WHISPER_MODEL").expect("FISILTI_WHISPER_MODEL");
        let wav = std::env::var("FISILTI_DIARIZE_WAV").expect("FISILTI_DIARIZE_WAV");
        let minutes: f32 = std::env::var("FISILTI_DIARIZE_MINUTES")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(5.0);
        let vad = Path::new(env!("CARGO_MANIFEST_DIR")).join("resources/models/silero_vad_v4.onnx");

        let mut samples: Vec<f32> = hound::WavReader::open(&wav)
            .unwrap()
            .samples::<i16>()
            .map(|s| s.unwrap() as f32 / 32768.0)
            .collect();
        samples.truncate((minutes * 60.0) as usize * S);
        let reference: Vec<(f32, f32, String)> =
            std::fs::read_to_string(Path::new(&wav).with_extension("rttm"))
                .unwrap()
                .lines()
                .filter_map(|l| {
                    let f: Vec<&str> = l.split_whitespace().collect();
                    let a: f32 = f[3].parse().ok()?;
                    let d: f32 = f[4].parse().ok()?;
                    Some((a, a + d, f[7].to_string()))
                })
                .collect();

        // The finalize pass's windows and Whisper settings.
        let mut silero = crate::audio_toolkit::SileroVad::new(&vad, 0.3).unwrap();
        let flags: Vec<bool> = samples
            .chunks(VAD_FRAME)
            .map(|f| f.len() == VAD_FRAME && silero.is_voice(f).unwrap_or(false))
            .collect();
        let windows = super::super::finalize::windows_from_voice(samples.len(), &flags);
        let mut engine = WhisperEngine::load(Path::new(&whisper)).unwrap();
        let params = WhisperInferenceParams {
            language: Some("tr".into()),
            no_speech_thold: 0.5,
            no_context: Some(true),
            temperature: Some(0.0),
            temperature_inc: Some(0.2),
            entropy_thold: Some(2.4),
            logprob_thold: Some(-1.0),
            ..Default::default()
        };
        let t0 = std::time::Instant::now();
        let mut segments = Vec::new();
        for &(a, b) in &windows {
            let r = engine.transcribe_with(&samples[a..b], &params).unwrap();
            if r.text.trim().is_empty() {
                continue;
            }
            let pieces: Vec<TimedPiece> = r
                .segments
                .unwrap_or_default()
                .into_iter()
                .map(|s| TimedPiece {
                    start_secs: s.start,
                    end_secs: s.end,
                    text: s.text,
                })
                .collect();
            segments.push(TranscriptSegment {
                text: r.text.trim().to_string(),
                timestamp_ms: samples_to_ms(a),
                source: TranscriptSource::System,
                translation: None,
                speaker: None,
                end_ms: Some(samples_to_ms(b)),
                pieces: timed_pieces(a, &pieces),
            });
        }
        let t_whisper = t0.elapsed();
        let t1 = std::time::Instant::now();
        let turns = diarize_audio(
            &mut AudioSource::Memory(&samples),
            &vad,
            Path::new(&model),
            &mut |_| true,
        )
        .unwrap()
        .unwrap();
        let t_diarize = t1.elapsed();
        let labelled = apply_turns(segments.clone(), TranscriptSource::System, &turns);

        // Truth per output segment: the reference speaker with most overlap.
        let truth = |a: f32, b: f32| -> Option<String> {
            let mut per: std::collections::BTreeMap<&str, f32> = Default::default();
            for (ra, rb, s) in &reference {
                let ov = rb.min(b) - ra.max(a);
                if ov > 0.0 {
                    *per.entry(s.as_str()).or_default() += ov;
                }
            }
            per.into_iter()
                .max_by(|x, y| x.1.total_cmp(&y.1))
                .map(|(s, _)| s.to_string())
        };
        // Map each label to the reference speaker it most often stands for.
        let mut votes: std::collections::BTreeMap<(String, String), usize> = Default::default();
        type Row = (f32, f32, Option<String>, Option<String>, String);
        let rows: Vec<Row> = labelled
            .iter()
            .map(|s| {
                let a = s.timestamp_ms as f32 / 1000.0;
                let b = s.end_ms.map_or(a + 3.0, |e| e as f32 / 1000.0);
                (a, b, s.speaker.clone(), truth(a, b), s.text.clone())
            })
            .collect();
        for (_, _, l, t, text) in &rows {
            if let (Some(l), Some(t)) = (l, t) {
                *votes.entry((l.clone(), t.clone())).or_default() += text.chars().count();
            }
        }
        let mut map: std::collections::BTreeMap<String, (String, usize)> = Default::default();
        for ((l, t), n) in votes {
            let e = map.entry(l).or_insert((t.clone(), 0));
            if n > e.1 {
                *e = (t, n);
            }
        }
        let (mut ok, mut bad, mut none) = (0usize, 0usize, 0usize);
        for (a, b, l, t, text) in &rows {
            let chars = text.chars().count();
            let verdict = match (l, t) {
                (None, _) => {
                    none += chars;
                    "  "
                }
                (Some(l), Some(t)) if map.get(l).map(|m| &m.0) == Some(t) => {
                    ok += chars;
                    "ok"
                }
                _ => {
                    bad += chars;
                    "XX"
                }
            };
            let shown: String = text.chars().take(80).collect();
            println!(
                "{verdict} {a:>6.1}-{b:<6.1} {:<10} {:<9} {shown}",
                l.as_deref().unwrap_or("-"),
                t.as_deref().unwrap_or("-")
            );
        }
        let tot = (ok + bad + none).max(1) as f32;
        println!(
            "segments in {} out {} | text correct {:.3} wrong {:.3} unlabelled {:.3} | labels {} | whisper {:.0}s diarize {:.1}s for {:.1} min",
            segments.len(),
            labelled.len(),
            ok as f32 / tot,
            bad as f32 / tot,
            none as f32 / tot,
            map.len(),
            t_whisper.as_secs_f32(),
            t_diarize.as_secs_f32(),
            samples.len() as f32 / S as f32 / 60.0
        );
    }

    #[test]
    fn pieces_are_moved_onto_the_meeting_clock() {
        let p = timed_pieces(
            2 * S,
            &[TimedPiece {
                start_secs: 0.5,
                end_secs: 1.5,
                text: " selam ".into(),
            }],
        );
        assert_eq!(p, vec![piece(2_500, 3_500, "selam")]);
    }
}
