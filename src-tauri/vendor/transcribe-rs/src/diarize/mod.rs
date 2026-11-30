//! Speaker diarization ("who spoke when") for one audio stream.
//!
//! Pipeline: speech regions (from the caller's VAD) → overlapping windows →
//! speaker embedding per window → average-linkage clustering of the long
//! windows → small clusters absorbed → every window re-assigned to its nearest
//! speaker → per-10 ms voting → speaker turns.
//!
//! It answers "who", not "what": overlapping speech is attributed to whoever
//! dominates the window, and audio is never separated.

pub mod cluster;
pub mod embedder;
#[cfg(test)]
mod eval;
pub mod fbank;

pub use embedder::SpeakerEmbedder;

use crate::TranscribeError;

const SR: usize = fbank::SAMPLE_RATE;
/// Turn resolution: 10 ms.
const HOP10: usize = SR / 100;

#[derive(Clone, Debug)]
pub struct DiarizeOptions {
    /// Embedding window length (s).
    pub window_secs: f32,
    /// Hop between windows (s).
    pub hop_secs: f32,
    /// Speech regions shorter than this get no window (s).
    pub min_window_secs: f32,
    /// Only windows at least this long take part in clustering; shorter ones
    /// are assigned to the nearest speaker afterwards (s).
    pub min_cluster_window_secs: f32,
    /// Average cosine similarity below which two clusters stay apart.
    pub min_similarity: f32,
    /// Clusters whose centroids are at least this similar are one speaker.
    pub merge_similarity: f32,
    /// A speaker needs at least this much speech (s)...
    pub min_speaker_secs: f32,
    /// ...and this fraction of all speech, or it is merged into the nearest one.
    pub min_speaker_fraction: f32,
    pub max_speakers: usize,
    /// Most windows clustered with the O(n²) algorithm; beyond it, an evenly
    /// spaced subset is clustered and the rest assigned to the centroids.
    pub max_cluster_windows: usize,
    /// Turns shorter than this are folded into a neighbour (s).
    pub min_turn_secs: f32,
    /// Windows per model call.
    pub batch: usize,
}

impl Default for DiarizeOptions {
    fn default() -> Self {
        Self {
            window_secs: 1.5,
            hop_secs: 0.75,
            min_window_secs: 0.5,
            min_cluster_window_secs: 1.0,
            min_similarity: 0.4,
            merge_similarity: 0.6,
            min_speaker_secs: 8.0,
            min_speaker_fraction: 0.02,
            max_speakers: 8,
            max_cluster_windows: 3000,
            min_turn_secs: 0.3,
            batch: 32,
        }
    }
}

/// A stretch of speech attributed to one speaker, in samples.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Turn {
    pub start: usize,
    pub end: usize,
    /// 0.., numbered in order of first appearance.
    pub speaker: usize,
}

/// One embedding window, in samples.
#[derive(Clone, Copy, Debug)]
pub struct Window {
    pub start: usize,
    pub end: usize,
}

impl Window {
    fn len(&self) -> usize {
        self.end - self.start
    }
}

/// Embedding windows over the speech regions.
pub fn windows(speech: &[(usize, usize)], opts: &DiarizeOptions) -> Vec<Window> {
    let w = (opts.window_secs * SR as f32) as usize;
    let hop = ((opts.hop_secs * SR as f32) as usize).max(1);
    let min = (opts.min_window_secs * SR as f32) as usize;
    let mut out = Vec::new();
    for &(a, b) in speech {
        let len = b.saturating_sub(a);
        if len < min {
            continue;
        }
        if len <= w {
            out.push(Window { start: a, end: b });
            continue;
        }
        let mut s = a;
        while s + w < b {
            out.push(Window {
                start: s,
                end: s + w,
            });
            s += hop;
        }
        out.push(Window {
            start: b - w,
            end: b,
        });
    }
    out
}

/// Embed every window. `read(start, end)` returns those samples (16 kHz
/// mono). `progress(done, total)` returning false cancels (→ `Ok(None)`).
pub fn embed_windows(
    windows: &[Window],
    read: &mut dyn FnMut(usize, usize) -> Result<Vec<f32>, TranscribeError>,
    embedder: &mut SpeakerEmbedder,
    batch: usize,
    progress: &mut dyn FnMut(usize, usize) -> bool,
) -> Result<Option<Vec<Vec<f32>>>, TranscribeError> {
    let mut out: Vec<Option<Vec<f32>>> = vec![None; windows.len()];
    let full = windows.iter().map(Window::len).max().unwrap_or(0);
    // Full-length windows go through in batches; the (rarer) shorter ones,
    // whose lengths all differ, one at a time.
    let (long, short): (Vec<usize>, Vec<usize>) =
        (0..windows.len()).partition(|&i| windows[i].len() == full);
    let mut done = 0;
    for group in long.chunks(batch.max(1)) {
        let clips = group
            .iter()
            .map(|&i| read(windows[i].start, windows[i].end))
            .collect::<Result<Vec<_>, _>>()?;
        let refs: Vec<&[f32]> = clips.iter().map(Vec::as_slice).collect();
        for (&i, e) in group.iter().zip(embedder.embed_batch(&refs)?) {
            out[i] = Some(e);
        }
        done += group.len();
        if !progress(done, windows.len()) {
            return Ok(None);
        }
    }
    for &i in &short {
        let clip = read(windows[i].start, windows[i].end)?;
        out[i] = embedder.embed_batch(&[&clip])?.pop();
        done += 1;
        if done % 64 == 0 && !progress(done, windows.len()) {
            return Ok(None);
        }
    }
    Ok(Some(
        out.into_iter().map(Option::unwrap_or_default).collect(),
    ))
}

/// Speaker label per window (pure).
pub fn label_windows(windows: &[Window], emb: &[Vec<f32>], opts: &DiarizeOptions) -> Vec<usize> {
    let n = windows.len();
    if n == 0 {
        return Vec::new();
    }
    let min_long = (opts.min_cluster_window_secs * SR as f32) as usize;
    let mut long: Vec<usize> = (0..n)
        .filter(|&i| windows[i].len() >= min_long && !emb[i].is_empty())
        .collect();
    if long.is_empty() {
        long = (0..n).filter(|&i| !emb[i].is_empty()).collect();
    }
    if long.is_empty() {
        return vec![0; n];
    }
    // Evenly spaced subset when there are too many windows for O(n²).
    let sample: Vec<usize> = if long.len() > opts.max_cluster_windows {
        let step = long.len() as f64 / opts.max_cluster_windows as f64;
        (0..opts.max_cluster_windows)
            .map(|k| long[(k as f64 * step) as usize])
            .collect()
    } else {
        long.clone()
    };
    let vecs: Vec<Vec<f32>> = sample.iter().map(|&i| emb[i].clone()).collect();
    let mut sample_labels = cluster::ahc_average(&vecs, opts.min_similarity);
    let k = sample_labels.iter().max().map_or(0, |m| m + 1);
    let mut cents = cluster::centroids(&vecs, &sample_labels, k);

    // Window-level average linkage splits a speaker whose windows vary
    // (laughing, shouting, a different mic distance); their centroids, which
    // average that variation away, still agree. Merge clusters whose
    // centroids are this similar, most similar pair first.
    {
        let dim = vecs[0].len();
        let mut sums = vec![vec![0f32; dim]; k];
        for (v, &l) in vecs.iter().zip(&sample_labels) {
            for (s, x) in sums[l].iter_mut().zip(v) {
                *s += x;
            }
        }
        let mut sim = vec![f32::NEG_INFINITY; k * k];
        for a in 0..k {
            for b in a + 1..k {
                let s = cluster::dot(&cents[a], &cents[b]);
                sim[a * k + b] = s;
                sim[b * k + a] = s;
            }
        }
        let mut alive = vec![true; k];
        loop {
            let mut best = (0, 0, f32::NEG_INFINITY);
            for a in (0..k).filter(|&a| alive[a]) {
                for b in (a + 1..k).filter(|&b| alive[b]) {
                    if sim[a * k + b] > best.2 {
                        best = (a, b, sim[a * k + b]);
                    }
                }
            }
            if best.2 < opts.merge_similarity {
                break;
            }
            let (keep, gone) = (best.0, best.1);
            for l in sample_labels.iter_mut() {
                if *l == gone {
                    *l = keep;
                }
            }
            let g = std::mem::take(&mut sums[gone]);
            for (s, x) in sums[keep].iter_mut().zip(&g) {
                *s += x;
            }
            alive[gone] = false;
            cents[gone] = Vec::new();
            let mut c = sums[keep].clone();
            embedder::normalize(&mut c);
            cents[keep] = c;
            for o in (0..k).filter(|&o| alive[o] && o != keep) {
                let s = cluster::dot(&cents[keep], &cents[o]);
                sim[keep * k + o] = s;
                sim[o * k + keep] = s;
            }
        }
    }

    // Speech per cluster, estimated from the assignment of every long window
    // (each window stands for one hop of speech).
    let total_speech: f32 = windows
        .iter()
        .map(|w| w.len() as f32 / SR as f32)
        .sum::<f32>()
        * (opts.hop_secs / opts.window_secs).min(1.0);
    let min_secs = opts
        .min_speaker_secs
        .max(opts.min_speaker_fraction * total_speech);
    loop {
        let mut secs = vec![0f32; k];
        for &i in &long {
            if let Some((c, _)) = cluster::nearest(&emb[i], &cents) {
                secs[c] += opts.hop_secs.min(windows[i].len() as f32 / SR as f32);
            }
        }
        let live: Vec<usize> = (0..k).filter(|&c| !cents[c].is_empty()).collect();
        if live.len() <= 1 {
            break;
        }
        // Drop the smallest cluster when it is too small or there are too many.
        let smallest = *live
            .iter()
            .min_by(|&&a, &&b| secs[a].total_cmp(&secs[b]))
            .expect("non-empty");
        if secs[smallest] >= min_secs && live.len() <= opts.max_speakers {
            break;
        }
        cents[smallest] = Vec::new();
    }

    // Two rounds of re-assignment + centroid update (k-means refinement).
    let mut labels = vec![0usize; n];
    for _ in 0..2 {
        for i in 0..n {
            if let Some((c, _)) = cluster::nearest(&emb[i], &cents) {
                labels[i] = c;
            }
        }
        let long_vecs: Vec<Vec<f32>> = long.iter().map(|&i| emb[i].clone()).collect();
        let long_labels: Vec<usize> = long.iter().map(|&i| labels[i]).collect();
        let updated = cluster::centroids(&long_vecs, &long_labels, k);
        for (c, u) in cents.iter_mut().zip(updated) {
            if !c.is_empty() && !u.is_empty() {
                *c = u;
            }
        }
    }
    for i in 0..n {
        labels[i] = match cluster::nearest(&emb[i], &cents) {
            Some((c, _)) if !emb[i].is_empty() => c,
            _ => UNASSIGNED,
        };
    }
    renumber_assigned(&mut labels);
    labels
}

/// Label of a window with no embedding (too short for one fbank frame).
pub const UNASSIGNED: usize = usize::MAX;

fn renumber_assigned(labels: &mut [usize]) {
    let mut ids: Vec<usize> = Vec::new();
    for l in labels.iter_mut().filter(|l| **l != UNASSIGNED) {
        *l = match ids.iter().position(|&x| x == *l) {
            Some(p) => p,
            None => {
                ids.push(*l);
                ids.len() - 1
            }
        };
    }
}

/// Labelled windows → speaker turns over the speech regions (pure).
pub fn turns(
    total_len: usize,
    speech: &[(usize, usize)],
    windows: &[Window],
    labels: &[usize],
    opts: &DiarizeOptions,
) -> Vec<Turn> {
    let frames = total_len / HOP10 + 1;
    let k = labels
        .iter()
        .filter(|&&l| l != UNASSIGNED)
        .max()
        .map_or(0, |m| m + 1);
    if k == 0 {
        return Vec::new();
    }
    // Vote per 10 ms frame, weighted towards each window's centre so a frame
    // follows the window it is most central to.
    let mut votes = vec![0f32; frames * k];
    for (w, &l) in windows.iter().zip(labels) {
        if l == UNASSIGNED {
            continue;
        }
        let (a, b) = (w.start / HOP10, (w.end / HOP10).min(frames));
        let mid = (a + b) as f32 / 2.0;
        let half = ((b - a) as f32 / 2.0).max(1.0);
        for f in a..b {
            let weight = 1.0 - 0.5 * ((f as f32 + 0.5 - mid).abs() / half);
            votes[f * k + l] += weight;
        }
    }
    let mut label = vec![usize::MAX; frames];
    for &(a, b) in speech {
        for f in a / HOP10..(b / HOP10).min(frames) {
            let row = &votes[f * k..(f + 1) * k];
            let (best, v) = row
                .iter()
                .enumerate()
                .max_by(|x, y| x.1.total_cmp(y.1))
                .expect("k > 0");
            if *v > 0.0 {
                label[f] = best;
            }
        }
    }

    let mut out: Vec<Turn> = Vec::new();
    let mut f = 0;
    while f < frames {
        let l = label[f];
        if l == usize::MAX {
            f += 1;
            continue;
        }
        let s = f;
        while f < frames && label[f] == l {
            f += 1;
        }
        out.push(Turn {
            start: s * HOP10,
            end: (f * HOP10).min(total_len),
            speaker: l,
        });
    }

    // Fold turns that are too short into an adjacent turn they touch.
    let min = (opts.min_turn_secs * SR as f32) as usize;
    // Each fold coalesces at least one pair of turns, so this terminates.
    while let Some(i) = (0..out.len())
        .filter(|&i| out[i].end - out[i].start < min)
        .filter(|&i| {
            (i > 0 && out[i - 1].end == out[i].start)
                || (i + 1 < out.len() && out[i + 1].start == out[i].end)
        })
        .min_by_key(|&i| out[i].end - out[i].start)
    {
        let left = (i > 0 && out[i - 1].end == out[i].start).then(|| i - 1);
        let right = (i + 1 < out.len() && out[i + 1].start == out[i].end).then(|| i + 1);
        let target = match (left, right) {
            (Some(l), Some(r)) => {
                if out[l].end - out[l].start >= out[r].end - out[r].start {
                    l
                } else {
                    r
                }
            }
            (Some(l), None) => l,
            (None, Some(r)) => r,
            (None, None) => unreachable!(),
        };
        out[i].speaker = out[target].speaker;
        // Coalesce equal neighbours.
        let mut merged: Vec<Turn> = Vec::with_capacity(out.len());
        for t in out.drain(..) {
            match merged.last_mut() {
                Some(m) if m.speaker == t.speaker && m.end == t.start => m.end = t.end,
                _ => merged.push(t),
            }
        }
        out = merged;
    }

    let mut ids: Vec<usize> = out.iter().map(|t| t.speaker).collect();
    cluster::renumber(&mut ids);
    for (t, id) in out.iter_mut().zip(ids) {
        t.speaker = id;
    }
    out
}

/// Full pipeline. `Ok(None)` when `progress` cancelled.
pub fn diarize(
    total_len: usize,
    speech: &[(usize, usize)],
    read: &mut dyn FnMut(usize, usize) -> Result<Vec<f32>, TranscribeError>,
    embedder: &mut SpeakerEmbedder,
    opts: &DiarizeOptions,
    progress: &mut dyn FnMut(usize, usize) -> bool,
) -> Result<Option<Vec<Turn>>, TranscribeError> {
    let wins = windows(speech, opts);
    let Some(emb) = embed_windows(&wins, read, embedder, opts.batch, progress)? else {
        return Ok(None);
    };
    let labels = label_windows(&wins, &emb, opts);
    Ok(Some(turns(total_len, speech, &wins, &labels, opts)))
}

/// Speech regions from per-frame voice flags (`frame` samples per flag):
/// gaps shorter than `min_gap` frames are bridged, regions shorter than
/// `min_len` frames dropped.
pub fn speech_regions(
    flags: &[bool],
    frame: usize,
    min_gap: usize,
    min_len: usize,
) -> Vec<(usize, usize)> {
    let mut regions: Vec<(usize, usize)> = Vec::new();
    let mut i = 0;
    while i < flags.len() {
        if !flags[i] {
            i += 1;
            continue;
        }
        let s = i;
        while i < flags.len() && flags[i] {
            i += 1;
        }
        match regions.last_mut() {
            Some(last) if s - last.1 < min_gap => last.1 = i,
            _ => regions.push((s, i)),
        }
    }
    regions
        .into_iter()
        .filter(|(a, b)| b - a >= min_len)
        .map(|(a, b)| (a * frame, b * frame))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_cover_regions_and_skip_blips() {
        let o = DiarizeOptions::default();
        let w = windows(
            &[(0, 4_000), (16_000, 16_000 + 20_000), (50_000, 90_000)],
            &o,
        );
        // 4 000 samples < 0.5 s: skipped. 20 000 ≤ 1.5 s: one window.
        assert_eq!((w[0].start, w[0].end), (16_000, 36_000));
        assert_eq!(w.last().unwrap().end, 90_000);
        assert!(w[1..].iter().all(|x| x.len() == 24_000));
    }

    #[test]
    fn regions_bridge_short_gaps() {
        let f = [
            true, true, false, true, false, false, false, true, true, true,
        ];
        assert_eq!(speech_regions(&f, 10, 2, 2), vec![(0, 40), (70, 100)]);
    }

    #[test]
    fn turns_follow_window_labels_and_fold_blips() {
        let o = DiarizeOptions::default();
        let sec = SR;
        let speech = [(0, 6 * sec)];
        let wins: Vec<Window> = (0..8)
            .map(|i| Window {
                start: i * sec * 3 / 4,
                end: i * sec * 3 / 4 + sec * 3 / 2,
            })
            .collect();
        let labels = [0, 0, 0, 1, 1, 1, 1, 1];
        let t = turns(6 * sec, &speech, &wins, &labels, &o);
        assert_eq!(t.len(), 2, "{t:?}");
        assert_eq!(t[0].speaker, 0);
        assert_eq!(t[1].speaker, 1);
        assert_eq!(t[0].end, t[1].start);
        let change = t[0].end as f32 / sec as f32;
        assert!((2.5..3.5).contains(&change), "change at {change}");
    }
}
