//! Evaluation harness (ignored test): diarization error rate against an
//! RTTM reference.
//!
//! ```text
//! DIARIZE_MODEL=…/wespeaker_en_voxceleb_resnet34_LM.onnx \
//! DIARIZE_WAVS=a.wav,b.wav \
//! cargo test --release --features onnx --lib diarize::eval -- --ignored --nocapture
//! ```
//!
//! Each `x.wav` (16 kHz mono) needs `x.rttm` and `x.vad.u8` (one byte per
//! 30 ms Silero frame, 1 = voice) next to it. Option overrides:
//! `DIARIZE_SIM` (comma list to sweep), `DIARIZE_WIN`, `DIARIZE_HOP`,
//! `DIARIZE_MINUTES` (evaluate only the first N minutes).

#![allow(clippy::needless_range_loop)]

use std::collections::BTreeMap;
use std::path::Path;
use std::time::Instant;

use super::*;

const FRAME: usize = 480;

pub struct Score {
    pub der: f64,
    pub miss: f64,
    pub fa: f64,
    pub conf: f64,
    pub n_ref: usize,
    pub n_hyp: usize,
    /// Confusion within single-speaker reference utterances, by utterance
    /// length: < 1 s, 1–3 s, > 3 s (wrong frames / frames, utterance count).
    pub conf_by_len: [(f64, usize); 3],
    /// Utterance-level labelling as the app does it (dominant speaker with
    /// ≥ 70 % of the labelled frames, else no label), for utterances ≥ 1 s:
    /// (correct, wrong, unlabelled) fractions.
    pub utt: (f64, f64, f64),
}

fn load_rttm(path: &Path) -> Vec<(f64, f64, String)> {
    std::fs::read_to_string(path)
        .expect("rttm")
        .lines()
        .filter_map(|l| {
            let f: Vec<&str> = l.split_whitespace().collect();
            let s: f64 = f.get(3)?.parse().ok()?;
            let d: f64 = f.get(4)?.parse().ok()?;
            Some((s, s + d, f.get(7)?.to_string()))
        })
        .collect()
}

fn best_mapping(overlap: &[Vec<u64>]) -> Vec<Option<usize>> {
    // overlap[r][h]; exhaustive over hypothesis permutations (≤ 8 speakers).
    let nr = overlap.len();
    let nh = overlap.first().map_or(0, Vec::len);
    let mut best = (0u64, vec![None; nr]);
    fn rec(
        r: usize,
        used: &mut Vec<bool>,
        cur: &mut Vec<Option<usize>>,
        score: u64,
        ov: &[Vec<u64>],
        best: &mut (u64, Vec<Option<usize>>),
    ) {
        if r == ov.len() {
            if score >= best.0 {
                *best = (score, cur.clone());
            }
            return;
        }
        cur[r] = None;
        rec(r + 1, used, cur, score, ov, best);
        for h in 0..used.len() {
            if !used[h] {
                used[h] = true;
                cur[r] = Some(h);
                rec(r + 1, used, cur, score + ov[r][h], ov, best);
                used[h] = false;
            }
        }
        cur[r] = None;
    }
    rec(
        0,
        &mut vec![false; nh],
        &mut vec![None; nr],
        0,
        overlap,
        &mut best,
    );
    best.1
}

pub fn score(reference: &[(f64, f64, String)], hyp: &[Turn], total_secs: f64) -> Score {
    let n = (total_secs * 100.0) as usize + 1;
    let spk: Vec<String> = {
        let mut s: Vec<String> = reference.iter().map(|r| r.2.clone()).collect();
        s.sort();
        s.dedup();
        s
    };
    let nh = hyp.iter().map(|t| t.speaker + 1).max().unwrap_or(0);
    let mut r = vec![0u16; n]; // bitmask of reference speakers per 10 ms
    for (a, b, s) in reference {
        let k = spk.iter().position(|x| x == s).unwrap();
        for f in (a * 100.0) as usize..((b * 100.0) as usize).min(n) {
            r[f] |= 1 << k;
        }
    }
    let mut h = vec![u16::MAX; n];
    for t in hyp {
        for f in t.start / 160..(t.end / 160).min(n) {
            h[f] = t.speaker as u16;
        }
    }
    let mut mask = vec![true; n];
    for (a, b, _) in reference {
        for t in [a, b] {
            let c = (t * 100.0) as i64;
            for f in (c - 25).max(0)..(c + 25).min(n as i64) {
                mask[f as usize] = false;
            }
        }
    }
    let mut overlap = vec![vec![0u64; nh.max(1)]; spk.len()];
    let (mut nref, mut miss, mut fa) = (0u64, 0u64, 0u64);
    for f in 0..n {
        if !mask[f] || r[f].count_ones() > 1 {
            continue;
        }
        let has_r = r[f] != 0;
        let has_h = h[f] != u16::MAX;
        if has_r {
            nref += 1;
        }
        match (has_r, has_h) {
            (true, false) => miss += 1,
            (false, true) => fa += 1,
            (true, true) => overlap[r[f].trailing_zeros() as usize][h[f] as usize] += 1,
            _ => {}
        }
    }
    let map = best_mapping(&overlap);
    let both: u64 = overlap.iter().flatten().sum();
    let correct: u64 = map
        .iter()
        .enumerate()
        .filter_map(|(ri, m)| m.map(|hi| overlap[ri][hi]))
        .sum();
    let conf = both - correct;

    // Confusion per reference utterance length.
    let mut by_len = [(0u64, 0u64, 0usize); 3];
    for (a, b, s) in reference {
        let k = spk.iter().position(|x| x == s).unwrap();
        let len = b - a;
        let bucket = if len < 1.0 {
            0
        } else if len < 3.0 {
            1
        } else {
            2
        };
        let (mut wrong, mut tot) = (0u64, 0u64);
        for f in (a * 100.0) as usize..((b * 100.0) as usize).min(n) {
            if r[f].count_ones() != 1 || h[f] == u16::MAX {
                continue;
            }
            tot += 1;
            if map[k] != Some(h[f] as usize) {
                wrong += 1;
            }
        }
        if tot > 0 {
            by_len[bucket].0 += wrong;
            by_len[bucket].1 += tot;
            by_len[bucket].2 += 1;
        }
    }
    // Utterance labelling.
    let (mut ok, mut bad, mut none) = (0usize, 0usize, 0usize);
    for (a, b, sp) in reference {
        if b - a < 1.0 {
            continue;
        }
        let k = spk.iter().position(|x| x == sp).unwrap();
        let mut per = vec![0usize; nh.max(1)];
        let (mut frames, mut overlapped) = (0usize, 0usize);
        for f in (a * 100.0) as usize..((b * 100.0) as usize).min(n) {
            frames += 1;
            if r[f].count_ones() > 1 {
                overlapped += 1;
            }
            if h[f] != u16::MAX {
                per[h[f] as usize] += 1;
            }
        }
        // Utterances talked over by someone else are not what a transcript
        // segment of a remote meeting looks like; they are left out.
        if overlapped * 5 > frames {
            continue;
        }
        let tot: usize = per.iter().sum();
        let (best, &bv) = per.iter().enumerate().max_by_key(|(_, v)| **v).unwrap();
        if tot == 0 || (bv as f64) < 0.7 * tot as f64 {
            none += 1;
        } else if map[k] == Some(best) {
            ok += 1;
        } else {
            bad += 1;
        }
    }
    let nu = (ok + bad + none).max(1) as f64;

    let nr = nref.max(1) as f64;
    Score {
        utt: (ok as f64 / nu, bad as f64 / nu, none as f64 / nu),
        der: (miss + fa + conf) as f64 / nr,
        miss: miss as f64 / nr,
        fa: fa as f64 / nr,
        conf: conf as f64 / nr,
        n_ref: spk.len(),
        n_hyp: nh,
        conf_by_len: by_len.map(|(w, t, c)| (w as f64 / t.max(1) as f64, c)),
    }
}

#[test]
#[ignore = "needs a speaker model and labelled audio"]
fn real_eval() {
    let model = std::env::var("DIARIZE_MODEL").expect("DIARIZE_MODEL");
    let wavs = std::env::var("DIARIZE_WAVS").expect("DIARIZE_WAVS");
    let list = |key: &str, default: f32| -> Vec<f32> {
        std::env::var(key)
            .map(|s| s.split(',').map(|x| x.parse().unwrap()).collect())
            .unwrap_or_else(|_| vec![default])
    };
    let sims = list("DIARIZE_SIM", DiarizeOptions::default().min_similarity);
    let merges = list("DIARIZE_MERGE", DiarizeOptions::default().merge_similarity);
    let mut opts = DiarizeOptions::default();
    if let Ok(v) = std::env::var("DIARIZE_WIN") {
        opts.window_secs = v.parse().unwrap();
    }
    if let Ok(v) = std::env::var("DIARIZE_HOP") {
        opts.hop_secs = v.parse().unwrap();
    }
    let minutes: Option<f64> = std::env::var("DIARIZE_MINUTES")
        .ok()
        .map(|v| v.parse().unwrap());
    let mut emb = SpeakerEmbedder::new(Path::new(&model), 8).expect("model");
    let mut totals: BTreeMap<String, (f64, usize, f64, f64)> = BTreeMap::new();

    for wav in wavs.split(',') {
        let path = Path::new(wav);
        let mut reader = hound::WavReader::open(path).expect("wav");
        let mut samples: Vec<f32> = reader
            .samples::<i16>()
            .map(|s| s.unwrap() as f32 / 32768.0)
            .collect();
        let mut flags: Vec<bool> = std::fs::read(path.with_extension("vad.u8"))
            .expect("vad flags")
            .into_iter()
            .map(|b| b != 0)
            .collect();
        if let Some(m) = minutes {
            let n = ((m * 60.0) as usize * SR).min(samples.len());
            samples.truncate(n);
            flags.truncate(n / FRAME);
        }
        let total_secs = samples.len() as f64 / SR as f64;
        let mut reference = load_rttm(&path.with_extension("rttm"));
        reference.retain(|r| r.0 < total_secs);

        let speech = speech_regions(&flags, FRAME, 10, 8);
        let wins = windows(&speech, &opts);
        let t0 = Instant::now();
        let model_tag = Path::new(&model)
            .file_stem()
            .unwrap()
            .to_string_lossy()
            .to_string();
        let cache = path.with_extension(format!(
            "{model_tag}.{}.{}.{}.emb",
            opts.window_secs,
            opts.hop_secs,
            minutes.unwrap_or(0.0)
        ));
        let embs: Vec<Vec<f32>> = match std::fs::read(&cache) {
            Ok(bytes) => {
                let dim = u32::from_le_bytes(bytes[..4].try_into().unwrap()) as usize;
                let floats: Vec<f32> = bytes[4..]
                    .chunks(4)
                    .map(|c| f32::from_le_bytes(c.try_into().unwrap()))
                    .collect();
                floats.chunks(dim.max(1)).map(|c| c.to_vec()).collect()
            }
            Err(_) => {
                let e = embed_windows(
                    &wins,
                    &mut |a, b| Ok(samples[a..b].to_vec()),
                    &mut emb,
                    opts.batch,
                    &mut |_, _| true,
                )
                .unwrap()
                .unwrap();
                let dim = e.iter().map(Vec::len).max().unwrap_or(0);
                let mut bytes = (dim as u32).to_le_bytes().to_vec();
                for v in &e {
                    let v = if v.len() == dim {
                        v.clone()
                    } else {
                        vec![0.0; dim]
                    };
                    for x in v {
                        bytes.extend_from_slice(&x.to_le_bytes());
                    }
                }
                std::fs::write(&cache, bytes).unwrap();
                e
            }
        };
        let t_embed = t0.elapsed();
        let mut combos: Vec<(f32, f32)> = Vec::new();
        for &s in &sims {
            for &m in &merges {
                combos.push((s, m));
            }
        }
        for (sim, merge) in combos {
            let o = DiarizeOptions {
                min_similarity: sim,
                merge_similarity: merge,
                ..opts.clone()
            };
            let t1 = Instant::now();
            let labels = label_windows(&wins, &embs, &o);
            if std::env::var("DIARIZE_DEBUG").is_ok() {
                let k = labels
                    .iter()
                    .filter(|&&l| l != UNASSIGNED)
                    .max()
                    .map_or(0, |m| m + 1);
                let cents = cluster::centroids(&embs, &labels, k);
                for c in 0..k {
                    let sims: Vec<f32> = (0..embs.len())
                        .filter(|&i| labels[i] == c)
                        .map(|i| cluster::dot(&embs[i], &cents[c]))
                        .collect();
                    let mean = sims.iter().sum::<f32>() / sims.len().max(1) as f32;
                    let cross: Vec<f32> = (0..k)
                        .filter(|&d| d != c)
                        .map(|d| (cluster::dot(&cents[c], &cents[d]) * 100.0).round() / 100.0)
                        .collect();
                    println!(
                        "  cluster {c}: n={} cohesion {:.3} centroid sims {:?}",
                        sims.len(),
                        mean,
                        cross
                    );
                }
            }
            let hyp = turns(samples.len(), &speech, &wins, &labels, &o);
            let t_cluster = t1.elapsed();
            let s = score(&reference, &hyp, total_secs);
            if std::env::var("DIARIZE_DEBUG").is_ok() {
                let mut secs = vec![0f32; s.n_hyp];
                for t in &hyp {
                    secs[t.speaker] += (t.end - t.start) as f32 / SR as f32;
                }
                println!(
                    "  speaker seconds: {:?}",
                    secs.iter().map(|x| x.round()).collect::<Vec<_>>()
                );
                // Composition of each hypothesis speaker: share of its frames
                // that are reference silence / overlap / each ref speaker.
                let n = (total_secs * 100.0) as usize + 1;
                let mut spk: Vec<String> = reference.iter().map(|r| r.2.clone()).collect();
                spk.sort();
                spk.dedup();
                let mut r = vec![0u16; n];
                for (a, b, sp) in &reference {
                    let k = spk.iter().position(|x| x == sp).unwrap();
                    for f in (a * 100.0) as usize..((b * 100.0) as usize).min(n) {
                        r[f] |= 1 << k;
                    }
                }
                for h in 0..s.n_hyp {
                    let mut c = vec![0usize; spk.len() + 2];
                    for t in hyp.iter().filter(|t| t.speaker == h) {
                        for f in t.start / 160..(t.end / 160).min(n) {
                            match r[f].count_ones() {
                                0 => c[0] += 1,
                                1 => c[2 + r[f].trailing_zeros() as usize] += 1,
                                _ => c[1] += 1,
                            }
                        }
                    }
                    let tot = c.iter().sum::<usize>().max(1) as f32;
                    println!(
                        "    hyp {h}: sil {:.2} ovl {:.2} refs {:?}",
                        c[0] as f32 / tot,
                        c[1] as f32 / tot,
                        c[2..]
                            .iter()
                            .map(|x| (*x as f32 / tot * 100.0).round() / 100.0)
                            .collect::<Vec<_>>()
                    );
                }
            }
            let name = path.file_name().unwrap().to_string_lossy();
            println!(
                "{name:<20} sim={sim:.2} merge={merge:.2} DER={:.3} miss={:.3} fa={:.3} conf={:.3} spk {}/{} \
                 conf<1s={:.3}({}) 1-3s={:.3}({}) >3s={:.3}({}) utt ok/bad/none {:.3}/{:.3}/{:.3} | {:.0} min audio, {} windows, embed {:.1}s cluster {:.2}s",
                s.der, s.miss, s.fa, s.conf, s.n_hyp, s.n_ref,
                s.conf_by_len[0].0, s.conf_by_len[0].1,
                s.conf_by_len[1].0, s.conf_by_len[1].1,
                s.conf_by_len[2].0, s.conf_by_len[2].1,
                s.utt.0, s.utt.1, s.utt.2,
                total_secs / 60.0, wins.len(), t_embed.as_secs_f32(), t_cluster.as_secs_f32(),
            );
            let e = totals
                .entry(format!("sim={sim:.2} merge={merge:.2}"))
                .or_default();
            e.0 += s.conf;
            e.1 += 1;
            e.2 += s.utt.1;
            e.3 += s.utt.2;
        }
    }
    for (k, (c, n, bad, none)) in totals {
        let n = n as f64;
        println!(
            "mean {k}: conf {:.4} utt wrong {:.4} unlabelled {:.4}",
            c / n,
            bad / n,
            none / n
        );
    }
}

/// Dump fbank + embedding of `DIARIZE_CLIP` (wav) for comparison with a
/// reference implementation.
#[test]
#[ignore = "needs a speaker model"]
fn dump_clip() {
    let model = std::env::var("DIARIZE_MODEL").expect("DIARIZE_MODEL");
    let wav = std::env::var("DIARIZE_CLIP").expect("DIARIZE_CLIP");
    let mut reader = hound::WavReader::open(&wav).expect("wav");
    let samples: Vec<f32> = reader
        .samples::<i16>()
        .map(|s| s.unwrap() as f32 / 32768.0)
        .collect();
    let fb = fbank::Fbank::new();
    let feats = fb.compute(&samples, 32768.0);
    println!("fbank[0][0..6] = {:?}", &feats[..6]);
    println!(
        "fbank[10][40..46] = {:?}",
        &feats[10 * 80 + 40..10 * 80 + 46]
    );
    let mut emb = SpeakerEmbedder::new(Path::new(&model), 8).expect("model");
    let e = emb.embed_batch(&[&samples]).unwrap().pop().unwrap();
    println!("emb[0..6] = {:?}", &e[..6]);
}
