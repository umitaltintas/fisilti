//! Finds words the AI edit keeps correcting, as candidates for the
//! dictionary: once a term is there, it is right without the AI.

use std::collections::{BTreeMap, HashMap, HashSet};

use serde::Serialize;
use specta::Type;
use strsim::normalized_levenshtein;

use super::turkish_terms::{
    is_common, looks_turkish, lower, sound_key, split_apostrophe, trim_punctuation,
};

/// Corrected in this many dictations before it is worth suggesting.
const MIN_DICTATIONS: usize = 2;
const MAX_SUGGESTIONS: usize = 12;
/// Longest term, in words.
const MAX_WORDS: usize = 3;
/// Below this the AI chose another word rather than fixing a misheard one.
const MIN_SIMILARITY: f64 = 0.35;

#[derive(Debug, Clone, PartialEq, Serialize, Type)]
pub struct TermSuggestion {
    pub term: String,
    /// What the model heard instead, most recently.
    pub heard: String,
    /// Dictations it was corrected in.
    pub count: u32,
}

/// The word stretches that differ: (heard, written).
fn differences<'a>(heard: &[&'a str], written: &[&'a str]) -> Vec<(Vec<&'a str>, Vec<&'a str>)> {
    let (n, m) = (heard.len(), written.len());
    let same = |i: usize, j: usize| lower(heard[i]) == lower(written[j]);
    let mut common = vec![vec![0u16; m + 1]; n + 1];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            common[i][j] = if same(i, j) {
                common[i + 1][j + 1] + 1
            } else {
                common[i + 1][j].max(common[i][j + 1])
            };
        }
    }
    let mut out = Vec::new();
    let (mut from, mut to) = (Vec::new(), Vec::new());
    let (mut i, mut j) = (0, 0);
    while i < n || j < m {
        if i < n && j < m && same(i, j) {
            if !from.is_empty() && !to.is_empty() {
                out.push((std::mem::take(&mut from), std::mem::take(&mut to)));
            }
            from.clear();
            to.clear();
            i += 1;
            j += 1;
        } else if j >= m || (i < n && common[i + 1][j] >= common[i][j + 1]) {
            from.push(heard[i]);
            i += 1;
        } else {
            to.push(written[j]);
            j += 1;
        }
    }
    if !from.is_empty() && !to.is_empty() {
        out.push((from, to));
    }
    out
}

/// The term in a corrected stretch, without the suffix of its last word.
fn term_in(heard: &[&str], written: &[&str]) -> Option<String> {
    if written.len() > MAX_WORDS || heard.len() > MAX_WORDS + 1 {
        return None;
    }
    let nothing_listed = HashSet::new();
    if written.iter().all(|w| is_common(w, &nothing_listed)) {
        return None;
    }
    let (last, first) = written.split_last()?;
    let stem = split_apostrophe(last).map_or(*last, |(stem, _)| stem);
    let mut words = first.to_vec();
    words.push(stem);
    let term = words.join(" ");
    if term.chars().filter(|c| c.is_alphabetic()).count() < 3 {
        return None;
    }
    let similarity =
        normalized_levenshtein(&sound_key(&heard.concat()), &sound_key(&written.concat()));
    (similarity >= MIN_SIMILARITY).then_some(term)
}

/// `edits` are (heard, written) texts, newest first. Terms in `skip` are left
/// out: the user has them already or did not want them.
pub fn suggest_terms<'a>(
    edits: impl Iterator<Item = (&'a str, &'a str)>,
    skip: &[String],
) -> Vec<TermSuggestion> {
    let skip: HashSet<String> = skip.iter().map(|w| lower(w)).collect();
    struct Seen {
        heard: String,
        spellings: HashMap<String, usize>,
        count: usize,
    }
    let mut seen: BTreeMap<String, Seen> = BTreeMap::new();
    for (heard, written) in edits {
        if !looks_turkish(heard) && !looks_turkish(written) {
            continue;
        }
        let words = |text: &'a str| -> Vec<&'a str> {
            text.split_whitespace()
                .map(|w| trim_punctuation(w).1)
                .filter(|w| !w.is_empty())
                .collect()
        };
        let (heard, written) = (words(heard), words(written));
        let mut here = HashSet::new();
        for (from, to) in differences(&heard, &written) {
            let Some(term) = term_in(&from, &to) else {
                continue;
            };
            let key = lower(&term);
            if skip.contains(&key) || !here.insert(key.clone()) {
                continue;
            }
            let entry = seen.entry(key).or_insert_with(|| Seen {
                heard: from.join(" "),
                spellings: HashMap::new(),
                count: 0,
            });
            entry.count += 1;
            *entry.spellings.entry(term).or_default() += 1;
        }
    }
    let mut out: Vec<TermSuggestion> = seen
        .into_values()
        .filter(|s| s.count >= MIN_DICTATIONS)
        .filter_map(|s| {
            let term = s
                .spellings
                .into_iter()
                .max_by(|a, b| a.1.cmp(&b.1).then_with(|| b.0.cmp(&a.0)))?
                .0;
            Some(TermSuggestion {
                term,
                heard: s.heard,
                count: s.count as u32,
            })
        })
        .collect();
    out.sort_by_key(|s| std::cmp::Reverse(s.count));
    out.truncate(MAX_SUGGESTIONS);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn terms(edits: &[(&str, &str)], skip: &[&str]) -> Vec<(String, u32)> {
        let skip: Vec<String> = skip.iter().map(|s| s.to_string()).collect();
        suggest_terms(edits.iter().copied(), &skip)
            .into_iter()
            .map(|s| (s.term, s.count))
            .collect()
    }

    const EDITS: &[(&str, &str)] = &[
        (
            "kubernet klasterına bağlanamıyorum",
            "Kubernetes cluster'ına bağlanamıyorum.",
        ),
        (
            "grafanada paneli açtım, bişey çıkmadı",
            "Grafana'da paneli açtım, bir şey çıkmadı.",
        ),
        (
            "grafanayı yeniden başlatır mısın",
            "Grafana'yı yeniden başlatır mısın?",
        ),
    ];

    #[test]
    fn repeated_corrections_become_a_suggestion_without_the_suffix() {
        assert_eq!(terms(EDITS, &[]), [("Grafana".to_string(), 2)]);
    }

    #[test]
    fn listed_and_dismissed_terms_are_left_out() {
        assert!(terms(EDITS, &["grafana"]).is_empty());
    }

    #[test]
    fn ordinary_words_and_rewording_are_not_terms() {
        let edit = ("bişey diycem şimdi", "Bir şey diyeceğim şimdi.");
        assert!(terms(&[edit, edit, edit], &[]).is_empty());
        let reworded = ("çalışmıyor işte ya", "çalışmıyor maalesef");
        assert!(terms(&[reworded, reworded], &[]).is_empty());
    }
}
