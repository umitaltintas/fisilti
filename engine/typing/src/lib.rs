//! Reads what was typed on the phone keyboard.
//!
//! Turkish and English are known at the same time, so there is no language to
//! switch. Words are looked up by the plain letters they are typed with
//! ("calisiyorum" finds "çalışıyorum"), each key hit counts for the keys
//! around it too, and a stem followed by Turkish endings is a word even when
//! no list has it ("branchlerdeki").
//!
//! Costs are -ln p throughout: lower is likelier, and they add up.

mod data;
mod text;
mod user;

pub use data::{fold, lower, plain, Data};
use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashMap};
pub use text::Corrected;
pub use user::User;

/// How a word's letters may differ from the keys that were hit.
#[derive(Clone, Debug)]
pub struct Tuning {
    /// How far fingers land from a key's middle, in key widths, before
    /// anything is known about this user's (see [`Touch`]).
    pub spread: f32,
    /// A hit that belongs to no letter.
    pub extra: f32,
    /// ... when it is the letter before once more.
    pub extra_double: f32,
    /// ... when it is nowhere near the letter before.
    pub extra_far: f32,
    /// A letter that was not hit, and the second of a double letter.
    pub missed: f32,
    pub missed_double: f32,
    /// Two letters the wrong way round.
    pub swapped: f32,
    /// A space that was not hit: "birsey".
    pub joined: f32,
    /// How much likelier a word has to end than to go on for a hit between the
    /// space bar and the letters to be a space.
    pub space: f32,
    /// How much a letter may add to the cost to be believed at the edge of
    /// another key.
    pub goes_on: f32,
    /// How many ways to read the hits are kept.
    pub beam: usize,
    /// How much more the hits count against the words as the fingers get wilder.
    pub aim: f32,
    /// Marks on the typed letters that make a word this much less likely than
    /// an unknown one are not put there.
    pub far_fetched: f32,
    /// How much better another word before has to fit the one after it.
    pub again: f32,
    /// A stem with an ending, over a word of the list.
    pub tail: f32,
    /// ... when the stem is English or the user's own.
    pub foreign_tail: f32,
    /// Stems rarer than this would explain anything.
    pub rarest_stem: f32,
    pub rarest_foreign: f32,
    /// A Turkish letter that has its own key was typed without its mark, and
    /// a letter that was typed with a mark the word does not have.
    pub unmarked: f32,
    pub wrong_mark: f32,
    /// A word nobody knows: to begin with, for every letter, and for every
    /// letter after the eighth.
    pub unknown: (f32, f32, f32),
    /// How much likelier than the typed letters other letters have to be:
    /// when nobody knows the typed word, and when it is one.
    pub margin: f32,
    pub margin_known: f32,
}

impl Default for Tuning {
    fn default() -> Self {
        Self {
            spread: 0.27,
            extra: 6.0,
            extra_double: 6.0,
            extra_far: 6.0,
            missed: 7.0,
            missed_double: 3.0,
            swapped: 4.5,
            joined: 4.0,
            space: 3.0,
            goes_on: 4.0,
            beam: 80,
            aim: 1.0,
            again: 2.5,
            far_fetched: 4.0,
            tail: 1.5,
            foreign_tail: 4.5,
            rarest_stem: 17.0,
            rarest_foreign: 17.0,
            unmarked: 0.7,
            wrong_mark: 5.0,
            unknown: (10.0, 1.3, 2.0),
            margin: 0.0,
            margin_known: 4.5,
        }
    }
}

/// How this user hits the keys, learned from the words that were written: how
/// far from the middle, and whether always to one side.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Touch {
    pub spread: f32,
    pub drift: (f32, f32),
}

impl Touch {
    /// Tidy and wild fingers, beyond which the numbers mean something else.
    const RANGE: (f32, f32) = (0.2, 0.75);

    /// A tap meant for the key whose middle is (`x`, `y`) away.
    fn learn(&mut self, x: f32, y: f32) {
        if x.abs() > 2.5 || y.abs() > 1.7 {
            return;
        }
        self.drift.0 += 0.015 * (x - self.drift.0);
        self.drift.1 += 0.015 * (y - self.drift.1);
        let square = ((x - self.drift.0).powi(2) + (y - self.drift.1).powi(2)) / 2.0;
        let old = self.spread * self.spread;
        self.spread = (old + 0.04 * (square - old))
            .sqrt()
            .clamp(Self::RANGE.0, Self::RANGE.1);
    }
}

/// One key that was hit.
#[derive(Clone, Copy, Debug)]
pub struct Tap {
    /// What the key writes, with the case the user asked for.
    pub letter: char,
    /// Where the finger was; `None` when the letter was chosen by itself, from
    /// a long press or out of the text.
    pub at: Option<(f32, f32)>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Reading {
    pub text: String,
    /// Lower is better.
    pub cost: f32,
    /// More letters than were typed.
    pub completes: bool,
    /// The letters that were typed, apart from Turkish marks and capitals.
    pub same: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Reply {
    /// The keys as they were hit.
    pub typed: String,
    /// What to write instead when the word ends here.
    pub correction: Option<String>,
    /// The best readings, without the typed one.
    pub others: Vec<String>,
}

/// Costs of a tap for the 26 letters.
type Hits = [f32; 26];

/// How likely the text is Turkish before any word is seen.
const TURKISH: f32 = 0.85;
const NONE: u32 = u32::MAX;
/// Hits further away than this are not that letter.
const FAR: f32 = 9.0;

#[derive(Clone, Copy, PartialEq)]
enum In {
    Words,
    User,
    /// In the endings, after a word of the list or one of the user's.
    TailOfWord,
    TailOfUser,
}

#[derive(Clone, Copy)]
struct State {
    place: In,
    node: u32,
    stem: u32,
    /// The word before a space that was not hit.
    first: u32,
    kind: u8,
    /// The hits; in an ending also the stem.
    cost: f32,
}

/// The word being typed.
#[derive(Default)]
struct Word {
    taps: Vec<Tap>,
    hits: Vec<Option<Hits>>,
    /// `beams[i]`: the ways to read the first `i` hits.
    beams: Vec<Vec<State>>,
}

pub struct Keyboard {
    data: Data,
    pub user: User,
    pub tuning: Tuning,
    touch: Touch,
    /// Letter, middle of its key, in key widths and heights.
    keys: Vec<(char, f32, f32)>,
    /// Whether the Turkish letters have keys of their own.
    marked_keys: bool,
    word: Word,
    /// The word before, and how likely the text is Turkish.
    previous: Option<u32>,
    previous_text: String,
    turkish: f32,
    /// The same before any word is seen.
    prior: f32,
    /// The word before as it was typed on this keyboard.
    earlier: Option<Earlier>,
}

/// A word that is written, and what else it may have been.
struct Earlier {
    written: String,
    /// What the written word costs, and the other readings.
    cost: f32,
    others: Vec<(String, f32)>,
}

impl Keyboard {
    pub fn new(data: Data) -> Self {
        let start = data.sentence_start();
        let mut keyboard = Self {
            data,
            user: User::default(),
            touch: Touch {
                spread: Tuning::default().spread,
                drift: (0.0, 0.0),
            },
            tuning: Tuning::default(),
            keys: Vec::new(),
            marked_keys: false,
            word: Word::default(),
            previous: Some(start),
            previous_text: String::new(),
            turkish: TURKISH,
            prior: TURKISH,
            earlier: None,
        };
        let rows = ["qwertyuiop", "asdfghjkl", "zxcvbnm"];
        let keys = rows.iter().enumerate().flat_map(|(y, row)| {
            row.chars()
                .enumerate()
                .map(move |(x, c)| (c, x as f32 + [0.0, 0.5, 1.5][y], y as f32))
        });
        keyboard.set_keys(keys.collect());
        keyboard
    }

    /// The letters on screen and the middles of their keys, in key widths and
    /// row heights.
    pub fn set_keys(&mut self, keys: Vec<(char, f32, f32)>) {
        self.marked_keys = keys.iter().any(|k| k.0 == 'ş');
        self.keys = keys;
    }

    // ------------------------------------------------------------ typing

    pub fn clear(&mut self) {
        self.word = Word::default();
    }

    pub fn tap(&mut self, tap: Tap) {
        if self.word.beams.is_empty() {
            self.word.beams.push(self.closed(vec![
                State {
                    place: In::Words,
                    node: 0,
                    stem: NONE,
                    first: NONE,
                    kind: 0,
                    cost: 0.0,
                },
                State {
                    place: In::User,
                    node: 0,
                    stem: NONE,
                    first: NONE,
                    kind: 0,
                    cost: 0.0,
                },
            ]));
        }
        let hits = self.hits(&tap);
        let beam = self.step(hits.as_ref());
        self.word.taps.push(tap);
        self.word.hits.push(hits);
        self.word.beams.push(beam);
    }

    /// Take the last tap back.
    pub fn untap(&mut self) {
        self.word.taps.pop();
        self.word.hits.pop();
        if self.word.beams.len() > 1 {
            self.word.beams.pop();
        }
    }

    /// `None` for an apostrophe, which only marks where an ending begins.
    fn hits(&self, tap: &Tap) -> Option<Hits> {
        // The key that lit up is what the user saw.
        self.hits_at(tap, 1.5)
    }

    /// `own_limit`: the most the tapped letter itself may cost, if not 0.
    fn hits_at(&self, tap: &Tap, own_limit: f32) -> Option<Hits> {
        let mut hits = [FAR + 1.0; 26];
        match (tap.at, plain(tap.letter)) {
            (_, None) => return None,
            (None, Some(letter)) => hits[letter as usize] = 0.0,
            (Some((x, y)), Some(letter)) => {
                // Wider than the finger really is: neither the words nor the
                // hits are as independent as the sum of their costs says.
                let spread = 0.24 + 0.7 * self.touch.spread;
                let (x, y) = (x - self.touch.drift.0, y - self.touch.drift.1);
                for &(c, kx, ky) in &self.keys {
                    let Some(key) = plain(c) else { continue };
                    let far = (x - kx).powi(2) + (y - ky).powi(2);
                    let cost = far / (2.0 * spread * spread);
                    let hit = &mut hits[key as usize];
                    *hit = hit.min(cost);
                }
                if own_limit > 0.0 {
                    let own = &mut hits[letter as usize];
                    *own = own.min(own_limit);
                }
            }
        }
        Some(hits)
    }

    fn step(&self, hits: Option<&Hits>) -> Vec<State> {
        let now = self.word.beams.last().unwrap();
        let Some(hits) = hits else {
            return now.clone();
        };
        let t = &self.tuning;
        let aim = self.aim();
        // The finger stayed on a key, slipped to the next one, or neither.
        let last = self.word.taps.last().and_then(|last| plain(last.letter));
        let extra = match last.map(|last| hits[last as usize]) {
            Some(near) if near == 0.0 => t.extra_double,
            Some(near) if near < FAR => t.extra,
            _ => t.extra_far,
        };
        let mut next = Vec::with_capacity(now.len() * 6);
        for state in now {
            let trie = self.trie(state.place);
            for (node, letter) in trie.children(state.node) {
                let cost = hits[letter as usize];
                if cost < FAR {
                    next.push(State {
                        node,
                        cost: state.cost + aim * cost,
                        ..*state
                    });
                }
            }
            next.push(State {
                cost: state.cost + aim * extra,
                ..*state
            });
        }
        // The last two hits the wrong way round.
        let n = self.word.taps.len();
        if n > 0 {
            if let Some(first) = &self.word.hits[n - 1] {
                for state in &self.word.beams[n - 1] {
                    let trie = self.trie(state.place);
                    for (middle, a) in trie.children(state.node) {
                        if hits[a as usize] > 2.0 {
                            continue;
                        }
                        for (node, b) in trie.children(middle) {
                            if a != b && first[b as usize] <= 2.0 {
                                let cost = hits[a as usize] + first[b as usize] + t.swapped;
                                next.push(State {
                                    node,
                                    cost: state.cost + aim * cost,
                                    ..*state
                                });
                            }
                        }
                    }
                }
            }
        }
        // A letter that was not hit.
        let next = self.pruned(next);
        let mut all = Vec::with_capacity(next.len() * 4);
        for state in &next {
            let trie = self.trie(state.place);
            let here = trie.letter(state.node);
            for (node, letter) in trie.children(state.node) {
                let cost = if letter == here && state.node != 0 {
                    t.missed_double
                } else {
                    t.missed
                };
                all.push(State {
                    node,
                    cost: state.cost + aim * cost,
                    ..*state
                });
            }
        }
        all.extend(next);
        self.closed(self.pruned(all))
    }

    /// What a word of the list costs in this state.
    fn cost_in(&self, state: &State, entry: u32) -> f32 {
        match state.first {
            NONE => self.word_cost(entry),
            first => self.word_cost_after(entry, Some(first), &self.previous_text),
        }
    }

    /// Adds the way into the endings to every state at the end of a stem.
    fn closed(&self, mut beam: Vec<State>) -> Vec<State> {
        for i in 0..beam.len() {
            let state = beam[i];
            let stem = matches!(state.place, In::Words | In::User) && state.node != 0;
            if !stem || !self.trie(state.place).ends(state.node) {
                continue;
            }
            // Two words with nothing between them.
            if state.place == In::Words && state.first == NONE {
                self.each_entry(state.place, state.node, |entry| {
                    let cost = self.word_cost(entry);
                    if cost < 13.0 && self.data.word(entry).chars().count() > 1 {
                        beam.push(State {
                            node: 0,
                            first: entry,
                            cost: state.cost + cost + self.tuning.joined,
                            ..state
                        });
                    }
                });
            }
            self.each_entry(state.place, state.node, |entry| {
                let (stem, turkish, cost) = match state.place {
                    In::Words => {
                        let word = self.data.word(entry);
                        let [tr, en] = self.data.costs(entry);
                        if word.chars().count() < 2 || word.contains('\'') {
                            return;
                        }
                        // Turkish text is where an English word takes Turkish
                        // endings, so there it is no less likely.
                        let turkish = tr <= en;
                        let cost = if turkish {
                            self.cost_in(&state, entry)
                        } else {
                            self.cost_in(&state, entry).min(en + 1.5)
                        };
                        (word, turkish, cost)
                    }
                    _ => (self.user.word(entry), false, self.user.cost(entry)),
                };
                let limit = match (turkish, stem.chars().count()) {
                    (true, 4..) => self.tuning.rarest_stem,
                    (true, _) => 14.5,
                    (false, _) => self.tuning.rarest_foreign,
                };
                if cost > limit {
                    return;
                }
                let own = if turkish {
                    harmony(stem)
                } else {
                    foreign_harmony(stem)
                };
                let extra = if turkish {
                    self.tuning.tail
                } else {
                    self.tuning.foreign_tail
                };
                // A foreign word is not said the way it is written, so its
                // endings may follow any vowel.
                for group in 0..4 {
                    let kind = group * 3 + own % 3;
                    if turkish && kind != own {
                        continue;
                    }
                    beam.push(State {
                        place: if state.place == In::Words {
                            In::TailOfWord
                        } else {
                            In::TailOfUser
                        },
                        node: 0,
                        stem: entry,
                        first: state.first,
                        kind,
                        cost: state.cost + cost + extra + if kind == own { 0.0 } else { 2.0 },
                    });
                }
            });
        }
        beam
    }

    fn pruned(&self, states: Vec<State>) -> Vec<State> {
        let mut seen: HashMap<(u8, u32, u32, u32), usize> = HashMap::with_capacity(states.len());
        let mut kept: Vec<(f32, State)> = Vec::with_capacity(states.len());
        for state in states {
            let hope = state.cost + self.trie(state.place).low(state.node);
            let key = (
                (state.place as u8) << 4 | state.kind,
                state.node,
                state.stem,
                state.first,
            );
            match seen.entry(key) {
                std::collections::hash_map::Entry::Occupied(at) => {
                    let old = &mut kept[*at.get()];
                    if hope < old.0 {
                        *old = (hope, state);
                    }
                }
                std::collections::hash_map::Entry::Vacant(at) => {
                    at.insert(kept.len());
                    kept.push((hope, state));
                }
            }
        }
        if kept.len() > self.tuning.beam {
            kept.select_nth_unstable_by(self.tuning.beam, |a, b| a.0.total_cmp(&b.0));
            kept.truncate(self.tuning.beam);
        }
        kept.into_iter().map(|(_, state)| state).collect()
    }

    fn trie(&self, place: In) -> &data::Trie {
        match place {
            In::Words => &self.data.words,
            In::User => self.user.trie(),
            In::TailOfWord | In::TailOfUser => &self.data.tails,
        }
    }

    fn each_entry(&self, place: In, node: u32, mut act: impl FnMut(u32)) {
        let mut entry = self.trie(place).first_entry(node);
        loop {
            act(entry);
            let last = match place {
                In::Words => self.data.is_last(entry),
                In::User => self.user.is_last(entry),
                _ => self.data.tail(entry).last,
            };
            if last {
                return;
            }
            entry += 1;
        }
    }

    // ----------------------------------------------------------- reading

    /// What a word of the list costs here: how common it is in Turkish and in
    /// English, whether it follows the word before, and which of the two the
    /// text is in.
    fn word_cost(&self, entry: u32) -> f32 {
        self.word_cost_after(entry, self.previous, &self.previous_text)
    }

    fn word_cost_after(&self, entry: u32, previous: Option<u32>, before: &str) -> f32 {
        let costs = self.data.costs(entry);
        let share = [self.turkish, 1.0 - self.turkish];
        let mut p = 0.0;
        for language in 0..2 {
            let mut here = if costs[language] < 25.4 {
                (-costs[language]).exp()
            } else {
                0.0
            };
            if let Some(previous) = previous {
                let pair = self.data.pair_cost(language, previous, entry);
                here = 0.45 * here + pair.map_or(0.0, |c| 0.55 * (-c).exp());
            }
            p += share[language] * here;
        }
        let word = self.data.word(entry);
        let cost = -p.max(1e-12).ln() + question_cost(word, before);
        self.user.blend(before, word, cost)
    }

    /// All readings of the keys hit so far, best first.
    pub fn readings(&self) -> Vec<Reading> {
        let mut found: HashMap<String, Reading> = HashMap::new();
        let Some(beam) = self
            .word
            .beams
            .last()
            .filter(|_| !self.word.taps.is_empty())
        else {
            return Vec::new();
        };
        let typed = fold(&self.typed());
        let mut add = |text: String, cost: f32, completes: bool| {
            let reading = found.entry(text).or_insert_with_key(|text| Reading {
                text: text.clone(),
                cost: f32::MAX,
                completes,
                same: fold(text) == typed && !text.contains(' '),
            });
            if cost < reading.cost {
                (reading.cost, reading.completes) = (cost, completes);
            }
        };
        for state in beam {
            if self.trie(state.place).ends(state.node) {
                self.each_entry(state.place, state.node, |entry| {
                    if let Some((text, cost)) = self.ending_here(state, entry, true) {
                        add(text, state.cost + cost, false);
                    }
                });
            }
        }
        // Longer words that begin this way.
        let mut heap = BinaryHeap::new();
        for (i, state) in beam.iter().enumerate() {
            let hope = state.cost + self.trie(state.place).low(state.node);
            heap.push(Way(hope, *state, i, 0));
        }
        let mut complete = 0;
        let longest = if self.word.taps.len() < 2 { 60 } else { 400 };
        for _ in 0..longest {
            let Some(Way(_, state, from, depth)) = heap.pop() else {
                break;
            };
            let trie = self.trie(state.place);
            if depth > 0 && trie.ends(state.node) {
                self.each_entry(state.place, state.node, |entry| {
                    if let Some((text, cost)) = self.ending_here(&state, entry, false) {
                        add(text, state.cost + cost + 0.5, true);
                    }
                });
                complete += 1;
                if complete > 24 {
                    break;
                }
            }
            for (node, _) in trie.children(state.node) {
                let child = State { node, ..state };
                heap.push(Way(state.cost + trie.low(node), child, from, depth + 1));
            }
        }
        let mut readings: Vec<_> = found.into_values().collect();
        readings.sort_by(|a, b| a.cost.total_cmp(&b.cost).then_with(|| a.text.cmp(&b.text)));
        readings
    }

    /// The word an entry makes of a state, and what it adds to the cost.
    fn ending_here(&self, state: &State, entry: u32, whole: bool) -> Option<(String, f32)> {
        let (text, cost) = match state.place {
            In::Words => (self.data.word(entry).to_owned(), self.cost_in(state, entry)),
            In::User => (self.user.word(entry).to_owned(), self.user.cost(entry)),
            In::TailOfWord | In::TailOfUser => {
                let tail = self.data.tail(entry);
                if tail.kind != state.kind {
                    return None;
                }
                let stem = if state.place == In::TailOfWord {
                    self.data.word(state.stem)
                } else {
                    self.user.word(state.stem)
                };
                let name = stem.chars().next().is_some_and(char::is_uppercase)
                    || state.place == In::TailOfUser && stem.chars().any(char::is_uppercase);
                let split = name || self.apostrophe() == Some(fold(stem).len());
                let mark = if split { "'" } else { "" };
                let text = format!("{stem}{mark}{}", tail.text);
                (text, tail.cost)
            }
        };
        let rude = match state.place {
            In::Words => self.data.is_blunt(entry),
            In::TailOfWord => self.data.is_blunt(state.stem),
            _ => false,
        };
        if rude && (!whole || state.cost > 1.0 * self.word.taps.len() as f32) {
            return None;
        }
        let text = match state.first {
            NONE => text,
            first => format!("{} {text}", self.data.word(first)),
        };
        let marks = if whole { self.mark_cost(&text) } else { 0.0 };
        // The apostrophe belongs where it was typed.
        let split = match self.apostrophe() {
            Some(at) if text.split_once('\'').map(|(stem, _)| fold(stem).len()) != Some(at) => 7.0,
            _ => 0.0,
        };
        Some((text, cost + marks + split))
    }

    /// How many letters stand before the apostrophe that was typed.
    fn apostrophe(&self) -> Option<usize> {
        self.word.hits.iter().position(Option::is_none)
    }

    /// The Turkish marks of a word against those that were typed.
    fn mark_cost(&self, text: &str) -> f32 {
        let typed = self.word.taps.iter().map(|t| t.letter);
        let typed: Vec<char> = typed.filter(|c| plain(*c).is_some()).collect();
        let word: Vec<char> = text.chars().filter(|c| plain(*c).is_some()).collect();
        let mut cost = 0.0;
        if typed.len() == word.len() {
            for (&t, &w) in typed.iter().zip(&word) {
                let (t, w) = (lower_char(t, w), lower_char(w, w));
                if t != w && plain(t) == plain(w) {
                    cost += if t.is_ascii() {
                        if self.marked_keys {
                            self.tuning.unmarked
                        } else {
                            0.0
                        }
                    } else {
                        self.tuning.wrong_mark
                    };
                }
            }
        }
        cost
    }

    pub fn typed(&self) -> String {
        self.word.taps.iter().map(|t| t.letter).collect()
    }

    /// What to show for the word being typed.
    pub fn reply(&self) -> Reply {
        let typed = self.typed();
        let letters = self.word.taps.len() as f32;
        let readings = self.readings();
        let mut reply = Reply {
            typed: typed.clone(),
            ..Reply::default()
        };
        reply.correction = self
            .correction(&typed, &readings)
            .map(|r| self.shaped(&r.text))
            .filter(|text| *text != typed);
        // One letter says too little about another letter.
        if letters < 2.0 && !readings.first().is_some_and(|r| r.same) {
            reply.correction = None;
        }
        let shaped = |text: &str| self.shaped(text);
        for reading in &readings {
            let text = shaped(&reading.text);
            if text != typed && !reply.others.contains(&text) {
                reply.others.push(text);
                if reply.others.len() == 6 {
                    break;
                }
            }
        }
        // The correction first.
        if let Some(correction) = &reply.correction {
            if let Some(at) = reply.others.iter().position(|o| o == correction) {
                reply.others[..=at].rotate_right(1);
            }
        }
        reply
    }

    /// The reading to take when the word ends here; it may be the typed one.
    fn correction<'a>(&self, typed: &str, readings: &'a [Reading]) -> Option<&'a Reading> {
        let t = &self.tuning;
        let whole = || readings.iter().filter(|r| !r.completes);
        let letters_only =
            |text: &str| -> String { text.chars().map(|c| lower_char(c, 'ı')).collect() };
        let capitals = typed.chars().skip(1).filter(|c| c.is_uppercase()).count();
        let all_capitals = !typed.chars().any(char::is_lowercase);
        // "iOS", "GitHub": nobody hits shift by accident in there.
        let on_purpose = match (capitals, all_capitals) {
            (0, _) => 0.0,
            (_, true) => 5.0,
            (_, false) => 20.0,
        };
        // The wilder the fingers, the less the typed letters say.
        let wild = self.touch.spread - t.spread;
        let margin = t.margin - 11.0 * wild.max(0.0);
        let margin_known = self.margin_known();
        let typed = letters_only(typed);
        let other = whole().find(|r| !r.same);
        let Some(best) = whole().find(|r| r.same) else {
            // Nobody knows the typed word. How likely is that, and that the
            // finger was where it was?
            let letters = self.word.taps.iter().zip(&self.word.hits);
            let aim: f32 = letters
                .filter_map(|(tap, hits)| Some((*hits)?[plain(tap.letter)? as usize]))
                .sum();
            let unknown = self.unknown_cost() + self.aim() * aim;
            return other.filter(|r| r.cost + margin + on_purpose < unknown);
        };
        // The same letters: with the marks that were typed, or without any on
        // the small keyboard, where that says nothing.
        let as_typed = whole().find(|r| r.same && letters_only(&r.text) == typed);
        let marks = if self.marked_keys { t.margin } else { 0.0 };
        let known = match as_typed {
            Some(as_typed) if as_typed.cost <= best.cost + marks => as_typed,
            _ => best,
        };
        let made_up = known.text.contains('\'') && self.apostrophe().is_none();
        let far_fetched = if made_up { 0.0 } else { t.far_fetched };
        match other {
            Some(other) if other.cost + margin_known + on_purpose < known.cost => Some(other),
            _ if on_purpose > 10.0 => None,
            // "finete" is sooner a word nobody knows than "Fin'ete".
            _ if known.cost > self.unknown_cost() + far_fetched => None,
            _ => Some(known),
        }
    }

    /// What it takes to write another word than one that was typed.
    fn margin_known(&self) -> f32 {
        let wild = self.touch.spread - self.tuning.spread;
        (self.tuning.margin_known - 8.0 * wild.max(0.0)).max(0.0)
    }

    /// Whether a hit between the last row of letters and the space bar below it
    /// (row 3) is a space: does the word sooner end here or go on?
    pub fn means_space(&self, x: f32, y: f32) -> bool {
        if self.word.taps.is_empty() {
            return y > 2.7;
        }
        let spread = 0.24 + 0.7 * self.touch.spread;
        let space = self.aim() * ((3.0 - y).max(0.0) / spread).powi(2) / 2.0;
        let whole = self.readings().into_iter().find(|r| !r.completes);
        let unknown = self.unknown_cost();
        let ends = whole.map_or(unknown, |r| r.cost.min(unknown)) + space;
        ends + self.tuning.space < self.hope_after(x, y)
    }

    /// Whether a hit at the edge of a key beside the letters (shift,
    /// backspace) was a letter: the word goes on well with it.
    pub fn means_letter(&self, x: f32, y: f32) -> bool {
        let Some(beam) = self.word.beams.last().filter(|b| !b.is_empty()) else {
            return false;
        };
        self.hope_after(x, y) < self.hope(beam) + self.tuning.goes_on
    }

    /// The best any word can still cost after a letter hit at this place.
    fn hope_after(&self, x: f32, y: f32) -> f32 {
        let letter = Tap {
            letter: 'b',
            at: Some((x, y)),
        };
        self.hope(&self.step(self.hits_at(&letter, 0.0).as_ref()))
    }

    fn hope(&self, beam: &[State]) -> f32 {
        beam.iter()
            .map(|s| s.cost + self.trie(s.place).low(s.node))
            .fold(f32::MAX, f32::min)
    }

    /// What a unit of missing the keys counts against the words.
    fn aim(&self) -> f32 {
        let wild = self.touch.spread - self.tuning.spread;
        1.0 + self.tuning.aim * wild.max(0.0)
    }

    fn unknown_cost(&self) -> f32 {
        let (word, letter, long) = self.tuning.unknown;
        let letters = self.word.taps.len() as f32;
        word + letter * letters + (long - letter) * (letters - 8.0).max(0.0)
    }

    /// The word with the capitals the user asked for.
    fn shaped(&self, text: &str) -> String {
        let letters = self.word.taps.iter().map(|t| t.letter);
        let upper: Vec<bool> = letters
            .filter(|c| plain(*c).is_some())
            .map(char::is_uppercase)
            .collect();
        let turkish = self.is_turkish(text);
        if upper.len() > 1 && upper.iter().all(|u| *u) {
            text.chars().map(|c| upper_char(c, turkish)).collect()
        } else if upper.first() == Some(&true) {
            capital(text, turkish)
        } else {
            text.to_owned()
        }
    }

    /// Whether "i" becomes "İ" in this word.
    fn is_turkish(&self, word: &str) -> bool {
        match self.data.find(word) {
            Some(entry) => {
                let [tr, en] = self.data.costs(entry);
                tr <= en || (tr < 25.0 && self.turkish > 0.5)
            }
            None => self.turkish > 0.4,
        }
    }

    // ----------------------------------------------------------- context

    /// The text before the cursor: its last word is the one before the word
    /// being typed.
    pub fn set_context(&mut self, before: &str) {
        let sentence = before
            .rfind(['.', '!', '?', '\n', '…'])
            .map_or(before, |at| {
                &before[at + before[at..].chars().next().map_or(1, char::len_utf8)..]
            });
        // Which language: the last words, the nearest counting most.
        let words: Vec<&str> = before
            .split(|c: char| !c.is_alphabetic() && c != '\'')
            .filter(|w| !w.is_empty())
            .collect();
        let mut turkish = self.prior;
        for word in &words[words.len().saturating_sub(6)..] {
            let [tr, en] = self.costs_of(word);
            // The odd word of the other language does not change the text's.
            turkish = 0.8 * turkish + 0.1;
            let (a, b) = (turkish * (-tr).exp(), (1.0 - turkish) * (-en).exp());
            if a + b > 1e-12 {
                turkish = a / (a + b);
            }
            turkish = turkish.clamp(0.03, 0.97);
        }
        self.turkish = turkish;
        let last = sentence.trim_end();
        let clause = last.ends_with([',', ';', ':', ')', '"']);
        let word = last
            .rsplit(|c: char| !c.is_alphabetic() && c != '\'')
            .next()
            .unwrap_or("");
        self.previous_text = lower(word);
        self.previous = if last.is_empty() {
            Some(self.data.sentence_start())
        } else if clause || word.is_empty() {
            None
        } else {
            self.entry_of(word)
        };
    }

    /// The entry of a word however it is capitalised.
    fn entry_of(&self, word: &str) -> Option<u32> {
        let find = |w: &str| self.data.find(w);
        find(word)
            .or_else(|| find(&lower(word)))
            .or_else(|| find(&word.to_lowercase()))
            .or_else(|| find(&capital(&lower(word), true)))
            // "Ankara'da" goes on like "Ankara".
            .or_else(|| word.split_once('\'').and_then(|(stem, _)| find(stem)))
    }

    fn costs_of(&self, word: &str) -> [f32; 2] {
        self.entry_of(word)
            .map_or([13.0, 16.0], |entry| self.data.costs(entry))
    }

    /// How common a word with these letters is at most, marks aside.
    fn costs_by_letters(&self, word: &str) -> [f32; 2] {
        let mut node = 0;
        for letter in fold(word) {
            match self.data.words.children(node).find(|(_, l)| *l == letter) {
                Some((next, _)) => node = next,
                None => return [25.5; 2],
            }
        }
        let mut best = [25.5f32; 2];
        if self.data.words.ends(node) {
            self.each_entry(In::Words, node, |entry| {
                let costs = self.data.costs(entry);
                best = [best[0].min(costs[0]), best[1].min(costs[1])];
            });
        }
        best
    }

    /// The words likeliest to come next.
    pub fn next_words(&self, count: usize) -> Vec<String> {
        let mut found: HashMap<String, f32> = HashMap::new();
        for (word, p) in self.user.after(&self.previous_text) {
            *found.entry(word).or_default() += p;
        }
        if let Some(previous) = self.previous {
            for language in 0..2 {
                let share = [self.turkish, 1.0 - self.turkish][language];
                for pair in self.data.after(language, previous) {
                    if self.data.is_blunt(pair >> 8) {
                        continue;
                    }
                    let p = share * (-((pair & 255) as f32) * 0.1).exp();
                    *found
                        .entry(self.data.word(pair >> 8).to_owned())
                        .or_default() += p;
                }
            }
        }
        let mut found: Vec<_> = found.into_iter().collect();
        found.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        found.truncate(count);
        found.into_iter().map(|(word, _)| word).collect()
    }

    /// The user wrote this word after the current context. `chosen`: against
    /// a correction, so it is certainly meant.
    pub fn learn(&mut self, word: &str, chosen: bool) {
        if word.chars().count() < 2 || !word.chars().all(|c| c.is_alphabetic() || c == '\'') {
            return;
        }
        let known = self.entry_of(word).is_some();
        if !chosen {
            self.learn_touch(word);
        }
        let previous = std::mem::take(&mut self.previous_text);
        self.user.learn(&previous, word, known, chosen);
        self.previous_text = previous;
    }

    /// The word ends as `written`; the one after it may tell more about it.
    pub fn finish(&mut self, written: &str) {
        let ways: Vec<_> = self
            .readings()
            .into_iter()
            .filter(|r| !r.completes)
            .collect();
        let ways: Vec<(String, f32, bool)> = ways
            .iter()
            .filter(|r| !r.text.contains(' '))
            .take(8)
            .map(|r| (self.shaped(&r.text), r.cost, r.same))
            .collect();
        // Against the very letters that were typed it takes more, as ever.
        let typed = ways.iter().any(|(text, _, same)| *same && text == written);
        let margin = if typed {
            0.5 * self.margin_known()
        } else {
            0.0
        };
        let ways = ways.into_iter().map(|(text, cost, same)| {
            let extra = if same { 0.0 } else { margin };
            (text, cost + extra)
        });
        let (own, others): (Vec<_>, Vec<_>) = ways.partition(|(text, _)| text == written);
        self.earlier = own.first().map(|(text, cost)| Earlier {
            written: text.clone(),
            cost: *cost,
            others,
        });
    }

    /// What the word before was after all, now that `next` follows it.
    pub fn second_thought(&self, next: &str) -> Option<String> {
        let earlier = self.earlier.as_ref()?;
        let next = self.entry_of(next)?;
        let after = |text: &str| {
            let entry = self.entry_of(text).unwrap_or(NONE);
            self.word_cost_after(next, Some(entry), &lower(text))
        };
        let now = earlier.cost + after(&earlier.written);
        let ways = earlier.others.iter();
        let (text, cost) = ways
            .map(|(text, cost)| (text, cost + after(text)))
            .min_by(|a, b| a.1.total_cmp(&b.1))?;
        (cost + self.tuning.again < now).then(|| text.clone())
    }

    /// For [`evaluate`](../evaluate): learn how the keys are hit, nothing else.
    pub fn watch(&mut self, word: &str) {
        self.learn_touch(word);
    }

    pub fn forget_touch(&mut self) {
        self.touch = Touch {
            spread: self.tuning.spread,
            drift: (0.0, 0.0),
        };
    }

    /// `word` is what the last taps were meant to be.
    fn learn_touch(&mut self, word: &str) {
        let letters = fold(word);
        let taps: Vec<&Tap> = self.word.taps.iter().collect();
        if letters.len() != taps.len() || letters.len() < 3 {
            return;
        }
        for (tap, letter) in taps.iter().zip(letters) {
            let Some((x, y)) = tap.at else { continue };
            // Of the keys that write this letter, the one the finger was at.
            let far = |k: &&(char, f32, f32)| (x - k.1).powi(2) + (y - k.2).powi(2);
            let keys = self.keys.iter().filter(|k| plain(k.0) == Some(letter));
            if let Some(key) = keys.min_by(|a, b| far(a).total_cmp(&far(b))) {
                self.touch.learn(x - key.1, y - key.2);
            }
        }
    }

    /// Everything learned, for [`Keyboard::load`].
    pub fn save(&self) -> String {
        let Touch { spread, drift } = self.touch;
        format!(
            "t\t{spread}\t{}\t{}\n{}",
            drift.0,
            drift.1,
            self.user.save()
        )
    }

    pub fn load(&mut self, saved: &str) {
        self.user.load(saved);
        let touch = saved.lines().find_map(|line| line.strip_prefix("t\t"));
        let numbers: Vec<f32> = touch
            .unwrap_or("")
            .split('\t')
            .filter_map(|n| n.parse().ok())
            .collect();
        if let [spread, x, y] = numbers[..] {
            self.touch = Touch {
                spread: spread.clamp(Touch::RANGE.0, Touch::RANGE.1),
                drift: (x.clamp(-0.5, 0.5), y.clamp(-0.5, 0.5)),
            };
        }
    }

    /// Whether it is in the list, one of the user's or a stem with endings.
    pub fn knows(&self, word: &str) -> bool {
        self.entry_of(word).is_some() || self.user.has(word)
    }
}

/// A way on in the search for longer words: hope, state, origin, depth.
struct Way(f32, State, usize, usize);

impl PartialEq for Way {
    fn eq(&self, other: &Self) -> bool {
        self.0 == other.0
    }
}
impl Eq for Way {}
impl PartialOrd for Way {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for Way {
    fn cmp(&self, other: &Self) -> Ordering {
        other.0.total_cmp(&self.0)
    }
}

/// "mi" takes the vowel of the word before: "geldin mi", "aldın mı".
fn question_cost(word: &str, before: &str) -> f32 {
    const AFTER: [&str; 9] = ["", "s", "y", "d", "yd", "ym", "sn", "dr", "yz"];
    let mut letters = word.chars();
    if letters.next() != Some('m') || before.is_empty() {
        return 0.0;
    }
    let group = match letters.next() {
        Some('ı') => 0,
        Some('i') => 1,
        Some('u') => 2,
        Some('ü') => 3,
        _ => return 0.0,
    };
    let rest: String = letters.filter(|c| !"ıiuüaeoö".contains(*c)).collect();
    let particle = AFTER.contains(&rest.as_str())
        || ["ydm", "ydk", "ydnz", "snz", "ymş", "ymşsn", "yd"].contains(&rest.as_str());
    if particle && harmony(before) / 3 != group {
        5.0
    } else {
        0.0
    }
}

/// Which endings follow a stem, as in data/build.py: by its last vowel, and
/// by how it ends.
pub(crate) fn harmony(stem: &str) -> u8 {
    let lower = lower(stem);
    let last = lower.chars().rev().find(|c| "aıeiouöüâîû".contains(*c));
    let group = match last.unwrap_or('e') {
        'a' | 'ı' | 'â' => 0,
        'e' | 'i' | 'î' => 1,
        'o' | 'u' | 'û' => 2,
        _ => 3,
    };
    let ending = match lower.chars().last() {
        Some(c) if "aıeiouöüâîû".contains(c) => 0,
        Some(c) if "fstkçşhp".contains(c) => 1,
        _ => 2,
    };
    group * 3 + ending
}

/// The same for an English word, by how it sounds: "server'ı", "branch'i",
/// "cache'i", "library'yi".
fn foreign_harmony(stem: &str) -> u8 {
    let word = stem.to_lowercase();
    let letters: Vec<char> = word.chars().filter(|c| c.is_ascii_lowercase()).collect();
    let vowel = |c: &char| "aeiou".contains(*c);
    let vowels = letters.iter().filter(|c| vowel(c)).count();
    let at = |back: usize| letters.len().checked_sub(back).map_or(' ', |i| letters[i]);
    if vowels == 0 {
        // Spelled out: "SQL'i".
        return 3 + if at(1) == 'y' { 0 } else { 2 };
    }
    if at(1) == 'y' && !vowel(&at(2)) {
        return 3;
    }
    let silent = at(1) == 'e' && !vowel(&at(2)) && vowels > 1;
    let end = letters.len() - silent as usize;
    let last = letters[..end].iter().rposition(vowel).unwrap_or(0);
    let pair = last > 0 && vowel(&letters[last - 1]);
    let before_r = letters.get(last + 1) == Some(&'r');
    let short = vowels - silent as usize == 1;
    let group = match letters[last] {
        'e' if before_r && !pair && !short => 0,
        'e' | 'i' => 1,
        'a' if silent || pair || short && !before_r => 1,
        'a' => 0,
        'u' if short && !silent && !pair => 0,
        // "dropdown'ı", but "window'u".
        'o' if letters.get(last + 1) == Some(&'w') && last + 2 < end => 0,
        _ => 2,
    };
    let ending = match letters[end - 1] {
        c if vowel(&c) => 0,
        c if "fstkchpx".contains(c) => 1,
        _ => 2,
    };
    group * 3 + ending
}

/// Lower case for comparing; `I` is `ı` or `i`, whichever `like` is.
fn lower_char(c: char, like: char) -> char {
    match c {
        'I' if matches!(like, 'i' | 'I' | 'İ') => 'i',
        'I' => 'ı',
        'İ' => 'i',
        c => c.to_lowercase().next().unwrap_or(c),
    }
}

fn upper_char(c: char, turkish: bool) -> char {
    match c {
        'i' if turkish => 'İ',
        'ı' => 'I',
        c => c.to_uppercase().next().unwrap_or(c),
    }
}

fn capital(word: &str, turkish: bool) -> String {
    let mut letters = word.chars();
    match letters.next() {
        Some(first) => std::iter::once(upper_char(first, turkish))
            .chain(letters)
            .collect(),
        None => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keyboard() -> Keyboard {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/data/typing.bin");
        Keyboard::new(Data::load(&std::fs::read(path).unwrap()).unwrap())
    }

    /// What a word becomes when it is typed with a sure finger.
    fn written(keyboard: &mut Keyboard, before: &str, word: &str) -> String {
        keyboard.set_context(before);
        keyboard.clear();
        for letter in word.chars() {
            let key = plain(letter).map(|l| (b'a' + l) as char);
            let at = keyboard.keys.iter().find(|k| Some(k.0) == key);
            let at = at.map(|k| (k.1, k.2));
            keyboard.tap(Tap { letter, at });
        }
        let reply = keyboard.reply();
        reply.correction.unwrap_or(reply.typed)
    }

    #[test]
    fn turkish_letters_are_found() {
        let k = &mut keyboard();
        assert_eq!(written(k, "", "calisiyorum"), "çalışıyorum");
        assert_eq!(written(k, "", "soylemedin"), "söylemedin");
        assert_eq!(written(k, "", "Istanbul"), "İstanbul");
        assert_eq!(written(k, "yarın geliyor ", "musun"), "musun");
        assert_eq!(written(k, "aldın ", "mi"), "mı");
    }

    #[test]
    fn english_stays_and_takes_turkish_endings() {
        let k = &mut keyboard();
        for word in ["commit", "branch", "deploy", "the", "GitHub", "iOS"] {
            assert_eq!(written(k, "bunu ", word), word);
        }
        assert_eq!(written(k, "", "branchlerdeki"), "branchlerdeki");
        assert_eq!(written(k, "", "commitledigim"), "commitlediğim");
        assert_eq!(written(k, "", "deployladigimizda"), "deployladığımızda");
        let before = "Bugün commitlediğim şeyi ";
        assert_eq!(written(k, before, "deployladim"), "deployladım");
        assert_eq!(written(k, "", "server'i"), "server'ı");
    }

    #[test]
    fn a_space_that_was_not_hit_is_found() {
        let k = &mut keyboard();
        assert_eq!(written(k, "bana ", "birsey"), "bir şey");
        assert_eq!(written(k, "", "tesekkurler"), "teşekkürler");
    }

    #[test]
    fn it_learns_how_the_keys_are_hit() {
        let k = &mut keyboard();
        // Always most of a key too far right.
        for _ in 0..40 {
            k.set_context("");
            k.clear();
            for letter in "merhaba".chars() {
                let key = *k.keys.iter().find(|key| key.0 == letter).unwrap();
                let at = Some((key.1 + 0.45, key.2));
                k.tap(Tap { letter, at });
            }
            k.learn("merhaba", false);
        }
        assert!(k.touch.drift.0 > 0.3, "{:?}", k.touch);
        assert!(k.touch.spread < 0.27, "{:?}", k.touch);
        let other = &mut keyboard();
        other.load(&k.save());
        assert!((other.touch.drift.0 - k.touch.drift.0).abs() < 1e-3);
    }

    #[test]
    fn between_letters_and_space_the_word_decides() {
        let k = &mut keyboard();
        let mut hit = |word: &str| {
            k.set_context("");
            k.clear();
            for letter in word.chars() {
                k.tap(Tap { letter, at: None });
            }
            k.means_space(4.0, 2.55)
        };
        assert!(hit("merhaba"));
        // Nothing ends in "istan", and "istanb" goes on.
        assert!(!hit("istan"));
    }

    #[test]
    fn unknown_words_are_left_alone() {
        let k = &mut keyboard();
        for word in ["asdfgh", "xkcd", "Bakariyev"] {
            assert_eq!(written(k, "", word), word);
        }
    }

    #[test]
    fn the_users_terms_get_their_spelling_and_an_apostrophe() {
        let k = &mut keyboard();
        k.user.set_terms(vec!["Fisilti".into(), "Zellij".into()]);
        assert_eq!(written(k, "", "zellij"), "Zellij");
        assert_eq!(written(k, "", "zellije"), "Zellij'e");
    }

    #[test]
    fn it_learns_and_forgets() {
        let k = &mut keyboard();
        k.set_context("selam ");
        k.learn("cetasol", true);
        assert_eq!(written(k, "", "cetasok"), "cetasol");
        let saved = k.user.save();
        let other = &mut keyboard();
        other.user.load(&saved);
        assert_eq!(written(other, "", "cetasok"), "cetasol");
        other.user.forget("cetasol");
        assert!(!other.knows("cetasol"));
    }

    #[test]
    fn taking_a_tap_back_is_as_if_it_never_was() {
        let k = &mut keyboard();
        k.set_context("");
        for letter in "merhaba".chars() {
            k.tap(Tap { letter, at: None });
        }
        let whole = k.readings();
        k.tap(Tap {
            letter: 'x',
            at: None,
        });
        k.untap();
        assert_eq!(k.readings(), whole);
        for _ in 0..9 {
            k.untap();
        }
        assert!(k.readings().is_empty());
    }

    #[test]
    fn endings_are_made_by_the_rules() {
        let mut keyboard = keyboard();
        for (typed, meant) in [
            ("tasarlayabilecegine", "tasarlayabileceğine"),
            ("bilgisyarda", "bilgisayarda"),
            ("finete", "finete"),
        ] {
            assert_eq!(written(&mut keyboard, "", typed), meant);
        }
    }

    #[test]
    fn the_next_word_tells_about_the_one_before() {
        let mut keyboard = keyboard();
        let half = ("yarım".to_owned(), 12.0);
        keyboard.set_context("");
        keyboard.earlier = Some(Earlier {
            written: "yarın".to_owned(),
            cost: 11.0,
            others: vec![half],
        });
        assert_eq!(keyboard.second_thought("kilo").as_deref(), Some("yarım"));
        assert_eq!(keyboard.second_thought("sabah"), None);
        // A word the user chose is not up for it.
        keyboard.finish("");
        assert_eq!(keyboard.second_thought("kilo"), None);
    }

    #[test]
    fn it_guesses_the_next_word() {
        let k = &mut keyboard();
        k.set_context("teşekkür ");
        assert!(k.next_words(3).iter().any(|w| w.starts_with("eder")));
    }
}
