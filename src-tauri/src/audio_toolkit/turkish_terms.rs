//! Custom-word correction for Turkish dictation with foreign terms.
//!
//! Models write an English term the way it sounds ("deatlock", "dizayn
//! sistem") and Turkish glues suffixes to it ("GitHub'a", "branşa"). So the
//! suffix is split off first, the stem is compared by sound, and the suffix is
//! put back after the user's spelling: "githaba" → "GitHub'a".
//!
//! Ordinary Turkish words also sound like some term ("roketle" / "socket"),
//! hence the list of words that are never replaced.

use std::collections::HashSet;

use once_cell::sync::Lazy;
use strsim::levenshtein;

static COMMON_WORDS: Lazy<HashSet<&'static str>> = Lazy::new(|| {
    include_str!("data/tr_words.txt")
        .lines()
        .filter(|line| !line.starts_with('#'))
        .collect()
});

/// Case endings and a few combinations of them, longest first.
const SUFFIXES: &[&str] = &[
    "lardan", "lerden", "larda", "lerde", "ların", "lerin", "ları", "leri", "lara", "lere", "sını",
    "sini", "sunu", "sünü", "nın", "nin", "nun", "nün", "dan", "den", "tan", "ten", "yla", "yle",
    "lar", "ler", "ın", "in", "un", "ün", "yı", "yi", "yu", "yü", "nı", "ni", "nu", "nü", "ya",
    "ye", "na", "ne", "da", "de", "ta", "te", "la", "le", "sı", "si", "su", "sü", "ı", "i", "u",
    "ü", "a", "e",
];

/// Spellings that sound alike, applied in order before comparing.
const SOUNDS: &[(&str, &str)] = &[
    ("ght", "t"),
    ("ph", "f"),
    ("sch", "s"),
    ("tch", "c"),
    ("tion", "sin"),
    ("sh", "s"),
    ("ch", "ç"),
    ("ck", "k"),
    ("qu", "kü"),
    ("th", "t"),
    ("oo", "u"),
    ("ee", "i"),
    ("ea", "i"),
    ("z", "s"),
    ("w", "v"),
    ("x", "ks"),
    ("q", "k"),
    ("ce", "se"),
    ("ci", "si"),
    ("cy", "si"),
    ("c", "k"),
    ("y", "i"),
    ("j", "c"),
    ("ı", "i"),
    ("ü", "u"),
    ("ö", "o"),
    ("ş", "s"),
    ("ç", "c"),
    ("ğ", "g"),
    ("â", "a"),
    ("î", "i"),
    ("û", "u"),
];

/// Terms whose sound key is shorter than this must match exactly: at three or
/// four letters ("log", "pod") almost any Turkish word is one edit away.
const MIN_FUZZY_KEY: usize = 5;

/// Added to the difference when the first sounds differ.
const OTHER_START_PENALTY: f64 = 0.05;

/// Longest run of recognised words that can stand for one term.
const MAX_WINDOW: usize = 3;

/// Lowercase the Turkish way (`I` → `ı`, `İ` → `i`).
pub(super) fn lower(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            'I' => 'ı',
            'İ' => 'i',
            c => c,
        })
        .flat_map(char::to_lowercase)
        .collect()
}

/// How a word sounds, roughly: lowercase ASCII without doubled letters.
pub(super) fn sound_key(s: &str) -> String {
    let mut key = lower(s);
    for (from, to) in SOUNDS {
        if key.contains(from) {
            key = key.replace(from, to);
        }
    }
    let mut out = String::with_capacity(key.len());
    for c in key.chars().filter(char::is_ascii_alphanumeric) {
        if !out.ends_with(c) {
            out.push(c);
        }
    }
    // Turkish has no voiced stop at the end of a word: "pod" is heard "pot".
    if let Some((voiced, unvoiced)) = [('d', 't'), ('b', 'p'), ('g', 'k')]
        .into_iter()
        .find(|(voiced, _)| out.ends_with(*voiced))
    {
        out.truncate(out.len() - voiced.len_utf8());
        out.push(unvoiced);
    }
    out
}

/// Whether `text` has letters only Turkish (and its close relatives) uses.
pub fn looks_turkish(text: &str) -> bool {
    text.contains(['ı', 'ş', 'ğ', 'İ', 'Ş', 'Ğ'])
}

struct Term<'a> {
    text: &'a str,
    key: String,
    words: usize,
}

/// One way to read a word: a stem plus the suffix text to put back.
struct Reading<'a> {
    stem: &'a str,
    /// Without the apostrophe.
    suffix: &'a str,
    /// The suffix was guessed, not marked with an apostrophe.
    guessed: bool,
}

/// `word` without surrounding punctuation, and that punctuation.
pub(super) fn trim_punctuation(word: &str) -> (&str, &str, &str) {
    let core = word.trim_matches(|c: char| !c.is_alphanumeric());
    if core.is_empty() {
        return (word, "", "");
    }
    let start = word.find(core).unwrap_or(0);
    (&word[..start], core, &word[start + core.len()..])
}

/// Byte length of `suffix` at the end of `word`, compared in lowercase.
fn suffix_len(word: &str, suffix: &str) -> Option<usize> {
    let count = suffix.chars().count();
    let (start, _) = word.char_indices().rev().nth(count.checked_sub(1)?)?;
    (lower(&word[start..]) == suffix).then_some(word.len() - start)
}

pub(super) fn split_apostrophe(word: &str) -> Option<(&str, &str)> {
    let at = word.rfind(['\'', '’'])?;
    let mark = word[at..].chars().next()?.len_utf8();
    let (stem, suffix) = (&word[..at], &word[at + mark..]);
    (!stem.is_empty() && !suffix.is_empty() && suffix.chars().all(char::is_alphabetic))
        .then_some((stem, suffix))
}

fn readings(core: &str) -> Vec<Reading<'_>> {
    if let Some((stem, suffix)) = split_apostrophe(core) {
        return vec![Reading {
            stem,
            suffix,
            guessed: false,
        }];
    }
    let mut out = vec![Reading {
        stem: core,
        suffix: "",
        guessed: false,
    }];
    for suffix in SUFFIXES {
        if let Some(len) = suffix_len(core, suffix) {
            let stem = &core[..core.len() - len];
            if stem.chars().count() >= 3 {
                out.push(Reading {
                    stem,
                    suffix: &core[stem.len()..],
                    guessed: true,
                });
            }
        }
    }
    out
}

/// Whether this is an ordinary Turkish word, bare or with a suffix. Words the
/// user listed themselves never count.
pub(super) fn is_common(core: &str, listed: &HashSet<String>) -> bool {
    let known = |w: &str| {
        let w = lower(w);
        !listed.contains(&w) && COMMON_WORDS.contains(w.as_str())
    };
    if split_apostrophe(core).is_some() {
        // An apostrophe marks a name or a foreign word.
        return false;
    }
    known(core)
        || readings(core)
            .iter()
            .any(|r| r.guessed && r.stem.chars().count() >= 4 && known(r.stem))
}

struct Match<'a> {
    score: f64,
    window: usize,
    text: &'a str,
    suffix: String,
}

/// Replace misheard custom words in Turkish text, keeping their suffixes.
///
/// `threshold` is the accepted difference between two sound keys, from 0
/// (identical) to 1.
pub fn correct_turkish_terms(text: &str, custom_words: &[String], threshold: f64) -> String {
    let terms: Vec<Term> = custom_words
        .iter()
        .map(|w| w.trim())
        .filter(|w| !w.is_empty())
        .map(|text| Term {
            text,
            key: sound_key(text),
            words: text.split_whitespace().count(),
        })
        .filter(|t| !t.key.is_empty())
        .collect();
    if terms.is_empty() {
        return text.to_string();
    }
    let listed: HashSet<String> = terms
        .iter()
        .flat_map(|t| t.text.split_whitespace().map(lower))
        .collect();

    let words: Vec<&str> = text.split_whitespace().collect();
    let common: Vec<bool> = words
        .iter()
        .map(|w| is_common(trim_punctuation(w).1, &listed))
        .collect();
    let mut out: Vec<String> = Vec::with_capacity(words.len());
    let mut i = 0;
    while i < words.len() {
        let Some(found) = best_match(&words, &common, i, &terms, threshold) else {
            out.push(words[i].to_string());
            i += 1;
            continue;
        };
        let (prefix, first, _) = trim_punctuation(words[i]);
        let (_, _, trailing) = trim_punctuation(words[i + found.window - 1]);
        let sentence_start = out
            .last()
            .is_none_or(|w| w.ends_with(['.', '!', '?', '…', ':']));
        let mut term = found.text.to_string();
        if sentence_start
            && first.starts_with(char::is_uppercase)
            && !term.contains(char::is_uppercase)
        {
            term = capitalize(&term);
        }
        out.push(if found.suffix.is_empty() {
            format!("{prefix}{term}{trailing}")
        } else {
            format!("{prefix}{term}'{}{trailing}", found.suffix)
        });
        i += found.window;
    }
    out.join(" ")
}

fn capitalize(word: &str) -> String {
    let mut chars = word.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

fn best_match<'a>(
    words: &[&str],
    common: &[bool],
    at: usize,
    terms: &[Term<'a>],
    threshold: f64,
) -> Option<Match<'a>> {
    let mut best: Option<Match<'a>> = None;
    for window in 1..=MAX_WINDOW.min(words.len() - at) {
        let last = at + window - 1;
        // A term does not reach across a comma or the end of a sentence.
        if words[at..last]
            .iter()
            .any(|w| !trim_punctuation(w).2.is_empty())
        {
            break;
        }
        if window == 1 && common[at] {
            continue;
        }
        let any_common = common[at..=last].iter().any(|c| *c);
        let lead: String = words[at..last]
            .iter()
            .map(|w| trim_punctuation(w).1)
            .collect();
        for reading in readings(trim_punctuation(words[last]).1) {
            let key = sound_key(&format!("{lead}{}", reading.stem));
            if key.len() < 3 {
                continue;
            }
            for term in terms {
                if term.words.abs_diff(window) > 1
                    // Several words heard for a shorter term ("web huk").
                    || (window > term.words && (key.len() < 6 || any_common))
                {
                    continue;
                }
                let longest = key.len().max(term.key.len()) as f64;
                let allowed = if term.key.len() >= MIN_FUZZY_KEY {
                    threshold
                } else {
                    0.0
                };
                if key.len().abs_diff(term.key.len()) as f64 / longest > allowed {
                    continue;
                }
                let mut distance = levenshtein(&key, &term.key) as f64 / longest;
                // The start of a word is rarely misheard ("roket" / "socket").
                if key.chars().next() != term.key.chars().next() {
                    distance += OTHER_START_PENALTY;
                }
                if distance > allowed {
                    continue;
                }
                // Prefer longer windows, and an unguessed suffix.
                let score =
                    distance - 0.01 * window as f64 + if reading.guessed { 0.02 } else { 0.0 };
                if best.as_ref().is_none_or(|b| score < b.score) {
                    best = Some(Match {
                        score,
                        window,
                        text: term.text,
                        suffix: reading.suffix.to_string(),
                    });
                }
            }
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fix(text: &str) -> String {
        let words: Vec<String> = [
            "GitHub",
            "Kubernetes",
            "Docker",
            "deadlock",
            "commit",
            "PostgreSQL",
            "backend",
            "Redis",
            "design system",
            "useState",
            "socket",
            "pod",
            "webhook",
        ]
        .map(String::from)
        .to_vec();
        correct_turkish_terms(text, &words, 0.22)
    }

    #[test]
    fn suffixes_survive_the_correction() {
        for (heard, meant) in [
            ("Kodu github'a push ettim.", "Kodu GitHub'a push ettim."),
            ("Kübernetis'te pod çöktü.", "Kubernetes'te pod çöktü."),
            ("Dockerı yeniden başlat.", "Docker'ı yeniden başlat."),
            ("Doker’ı yeniden başlat.", "Docker'ı yeniden başlat."),
            ("Postgresql'e bağlandım.", "PostgreSQL'e bağlandım."),
            ("Şu bekend'in logları", "Şu backend'in logları"),
            ("Redis'i temizle.", "Redis'i temizle."),
        ] {
            assert_eq!(fix(heard), meant);
        }
    }

    #[test]
    fn terms_are_found_by_sound() {
        assert_eq!(
            fix("Burada dedlok riski var."),
            "Burada deadlock riski var."
        );
        assert_eq!(fix("Yeni desing sisteme göre"), "Yeni design system'e göre");
        assert_eq!(fix("Burada use state kullan"), "Burada useState kullan");
        assert_eq!(fix("Bir web huk geldi"), "Bir webhook geldi");
        assert_eq!(fix("Bir pot çöktü."), "Bir pod çöktü.");
    }

    #[test]
    fn a_sentence_keeps_its_capital() {
        assert_eq!(fix("Komiti geri al."), "Commit'i geri al.");
        assert_eq!(fix("Tamam. Komiti geri al."), "Tamam. Commit'i geri al.");
    }

    #[test]
    fn ordinary_words_are_left_alone() {
        for text in [
            "Roketle uzaya gittiler.",
            "Komşum geldi, bakkalda ekmek var.",
            "Resim çizdim, radyo açık.",
            "Bu yolu kodla değil, elle yap.",
            "",
            "  …  ",
        ] {
            assert_eq!(
                fix(text),
                text.split_whitespace().collect::<Vec<_>>().join(" ")
            );
        }
    }

    #[test]
    fn turkish_is_told_apart_from_other_languages() {
        assert!(looks_turkish("Kodu bir çalıştırır mısın?"));
        assert!(!looks_turkish("Können Sie das öffnen? Ça va."));
    }

    #[test]
    fn a_term_does_not_cross_punctuation() {
        assert_eq!(fix("web, huk"), "web, huk");
    }
}
