//! What the keyboard has learned from the user. It never leaves the phone.

use crate::data::{fold, lower, Trie};
use std::collections::HashMap;

/// An unknown word is suggested once it was written this often.
const TRUSTED: u32 = 2;
const MOST_WORDS: usize = 5000;
const MOST_PAIRS: usize = 10_000;

pub struct User {
    /// Lower case word -> spelling and how often it was written.
    counts: HashMap<String, (String, u32)>,
    /// Words the lists do not have, by lower case.
    own: HashMap<String, String>,
    pairs: HashMap<(String, String), u32>,
    total: u32,
    /// The user's dictionary, as in dictation.
    terms: Vec<String>,

    trie: Trie,
    /// The words of the trie: spelling, cost, last of its node.
    words: Vec<(String, f32, bool)>,
    changed: bool,
}

impl Default for User {
    fn default() -> Self {
        Self {
            counts: HashMap::new(),
            own: HashMap::new(),
            pairs: HashMap::new(),
            total: 0,
            terms: Vec::new(),
            trie: Trie::build(&[]).0,
            words: Vec::new(),
            changed: false,
        }
    }
}

impl User {
    pub fn set_terms(&mut self, terms: Vec<String>) {
        self.terms = terms;
        self.index();
    }

    pub(crate) fn learn(&mut self, previous: &str, word: &str, known: bool, chosen: bool) {
        let key = lower(word);
        let count = self
            .counts
            .entry(key.clone())
            .or_insert_with(|| (word.to_owned(), 0));
        count.1 += if chosen { TRUSTED } else { 1 };
        // Capitals at the start of a sentence are not part of the word.
        if word.chars().next().is_some_and(char::is_lowercase) || count.1 == 0 {
            count.0 = word.to_owned();
        }
        self.total += 1;
        let trusted = count.1 >= TRUSTED;
        let spelling = count.0.clone();
        if !previous.is_empty() {
            *self
                .pairs
                .entry((previous.to_owned(), key.clone()))
                .or_default() += 1;
        }
        if !known && trusted && self.own.get(&key) != Some(&spelling) {
            self.own.insert(key, spelling);
            self.index();
        }
        self.forget_rare();
        self.changed = true;
    }

    /// Keeps the store small: old words that were written once go first.
    fn forget_rare(&mut self) {
        if self.counts.len() > MOST_WORDS {
            self.counts.retain(|_, (_, n)| {
                *n /= 2;
                *n > 0
            });
            self.total /= 2;
            self.own.retain(|key, _| self.counts.contains_key(key));
            self.index();
        }
        if self.pairs.len() > MOST_PAIRS {
            self.pairs.retain(|_, n| {
                *n /= 2;
                *n > 0
            });
        }
    }

    pub fn forget(&mut self, word: &str) {
        let key = lower(word);
        self.counts.remove(&key);
        self.own.remove(&key);
        self.pairs.retain(|(a, b), _| *a != key && *b != key);
        self.index();
        self.changed = true;
    }

    fn index(&mut self) {
        let mut words: HashMap<String, f32> = HashMap::new();
        for spelling in self.own.values() {
            words.insert(spelling.clone(), 9.0);
        }
        for term in &self.terms {
            for word in term.split_whitespace() {
                if word.chars().count() > 1 {
                    // As likely as a common word, so that "github" is GitHub.
                    words.insert(word.to_owned(), 8.5);
                }
            }
        }
        let mut keyed: Vec<(Vec<u8>, String, f32)> = words
            .into_iter()
            .map(|(word, cost)| (fold(&word), word, cost))
            .filter(|(key, _, _)| !key.is_empty())
            .collect();
        keyed.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
        let plain: Vec<_> = keyed
            .iter()
            .map(|(key, _, cost)| (key.clone(), (cost * 10.0) as u8))
            .collect();
        let (trie, order) = Trie::build(&plain);
        self.trie = trie;
        self.words = order
            .iter()
            .enumerate()
            .map(|(i, &at)| {
                let last = order
                    .get(i + 1)
                    .is_none_or(|&next| keyed[next].0 != keyed[at].0);
                (keyed[at].1.clone(), keyed[at].2, last)
            })
            .collect();
    }

    pub(crate) fn trie(&self) -> &Trie {
        &self.trie
    }

    pub(crate) fn word(&self, entry: u32) -> &str {
        &self.words[entry as usize].0
    }

    pub(crate) fn cost(&self, entry: u32) -> f32 {
        self.words[entry as usize].1
    }

    pub(crate) fn is_last(&self, entry: u32) -> bool {
        self.words[entry as usize].2
    }

    pub(crate) fn has(&self, word: &str) -> bool {
        let key = lower(word);
        self.own.contains_key(&key)
            || self
                .terms
                .iter()
                .any(|t| t.split_whitespace().any(|w| lower(w) == key))
    }

    /// The cost of a word of the lists with the user's own habits mixed in.
    pub(crate) fn blend(&self, previous: &str, word: &str, cost: f32) -> f32 {
        if self.total == 0 {
            return cost;
        }
        let key = lower(word);
        let Some((_, count)) = self.counts.get(&key) else {
            return cost;
        };
        let weight = 0.25 * self.total as f32 / (self.total as f32 + 300.0);
        let mut p = (1.0 - weight) * (-cost).exp() + weight * *count as f32 / self.total as f32;
        if !previous.is_empty() {
            if let Some(n) = self.pairs.get(&(previous.to_owned(), key)) {
                let before = self.counts.get(previous).map_or(1, |(_, n)| *n).max(*n);
                p += 0.3 * *n as f32 / (before as f32 + 2.0);
            }
        }
        -p.min(1.0).ln()
    }

    /// Words the user wrote after this one.
    pub(crate) fn after(&self, previous: &str) -> Vec<(String, f32)> {
        if previous.is_empty() {
            return Vec::new();
        }
        let before = self.counts.get(previous).map_or(1, |(_, n)| *n) as f32;
        self.pairs
            .iter()
            .filter(|((a, _), n)| a == previous && **n > 1)
            .map(|((_, b), n)| {
                let spelling = self.counts.get(b).map_or(b, |(s, _)| s);
                (spelling.clone(), *n as f32 / (before + 2.0))
            })
            .collect()
    }

    /// Something to save?
    pub fn take_changed(&mut self) -> bool {
        std::mem::take(&mut self.changed)
    }

    /// One line per word and per pair.
    pub fn save(&self) -> String {
        let mut out = String::new();
        for (key, (spelling, n)) in &self.counts {
            let own = self.own.contains_key(key) as u8;
            out += &format!("w\t{spelling}\t{n}\t{own}\n");
        }
        for ((a, b), n) in &self.pairs {
            out += &format!("p\t{a}\t{b}\t{n}\n");
        }
        out
    }

    pub fn load(&mut self, text: &str) {
        for line in text.lines() {
            let parts: Vec<&str> = line.split('\t').collect();
            match parts[..] {
                ["w", spelling, n, own] => {
                    let Ok(n) = n.parse() else { continue };
                    let key = lower(spelling);
                    if own == "1" {
                        self.own.insert(key.clone(), spelling.to_owned());
                    }
                    self.total += n;
                    self.counts.insert(key, (spelling.to_owned(), n));
                }
                ["p", a, b, n] => {
                    if let Ok(n) = n.parse() {
                        self.pairs.insert((a.to_owned(), b.to_owned()), n);
                    }
                }
                _ => {}
            }
        }
        self.index();
    }
}
