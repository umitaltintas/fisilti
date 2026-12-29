//! Correcting text that is already written, on a keyboard with real keys:
//! missing Turkish letters, slips of the fingers, endings, the user's terms.

use crate::{fold, lower, plain, Keyboard, Tap, Touch, Tuning, TURKISH};

/// The endings that follow an apostrophe in ordinary text, by plain letters.
const CASES: &str = " a e i u ya ye yi yu na ne ni nu in un nin nun da de ta te \
                     dan den tan ten nda nde ndan nden la le yla yle ";

/// Where the letters are on a keyboard with real keys, in key widths.
const ROWS: [(f32, &str); 3] = [(0.0, "qwertyuiop"), (0.25, "asdfghjkl"), (0.75, "zxcvbnm")];

/// How far back the words before are looked at.
const CONTEXT: usize = 160;

/// Marks around a word that are not part of it.
const OPENING: &[char] = &['(', '[', '{', '"', '“', '”', '„', '«', '\'', '‘', '*', '>'];
const CLOSING: &[char] = &[
    ')', ']', '}', '"', '“', '”', '»', '\'', '’', '*', '.', ',', ';', ':', '!', '?', '…',
];

#[derive(Clone, Debug, PartialEq)]
pub struct Corrected {
    pub text: String,
    /// How many words are different now.
    pub changed: usize,
}

/// The word before, while the next one may still change it.
struct Last {
    /// Where it stands in the new text.
    at: usize,
    was: String,
    now: String,
    starts: bool,
}

impl Tuning {
    /// For real keys: a finger is on one key or on another, not between them,
    /// and most slips are letters left out, doubled or the wrong way round.
    pub fn real_keys() -> Self {
        Self {
            spread: 0.1,
            extra: 7.0,
            extra_double: 3.0,
            extra_far: 8.0,
            missed: 6.0,
            missed_double: 3.0,
            swapped: 3.0,
            joined: 5.0,
            unmarked: 4.0,
            ..Self::default()
        }
    }
}

impl Keyboard {
    /// The text with its words corrected. Everything that is no plain word
    /// stays as it is: code, paths, addresses, numbers, spaces.
    pub fn correct_text(&mut self, text: &str) -> Corrected {
        let marks = text.chars().filter(|c| "çğıöşüÇĞİÖŞÜ".contains(*c)).count();
        let letters = text.chars().filter(|c| c.is_alphabetic()).count();
        // Who writes "ş" means the "s" elsewhere; one in seven letters of
        // Turkish has a mark.
        self.marked_keys = marks > 0 && marks * 40 >= letters;

        self.prior = self.language(text);
        let mut out = String::with_capacity(text.len() + text.len() / 16);
        let mut changed = 0;
        let mut last: Option<Last> = None;
        let mut code = Code::default();
        let mut rest = text;
        while !rest.is_empty() {
            let space = rest.len() - rest.trim_start().len();
            if space > 0 {
                let (blank, after) = rest.split_at(space);
                if blank.contains('\n') {
                    last = None;
                    code.line();
                }
                out.push_str(blank);
                rest = after;
                continue;
            }
            let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
            let (chunk, after) = rest.split_at(end);
            rest = after;
            let is_code = code.covers(chunk);
            let Some((opening, word, closing)) = split(chunk).filter(|_| !is_code) else {
                out.push_str(chunk);
                last = None;
                continue;
            };
            if !opening.is_empty() {
                last = None;
            }
            out.push_str(opening);
            self.set_context(tail(&out, CONTEXT));
            let starts = begins_sentence(&out);
            let now = self.correct_word(word, starts);
            if let Some(last) = last.take() {
                let better = self.second_thought(&now);
                let better = better.filter(|better| self.is_sure(&last.was, better, last.starts));
                if let Some(better) = better {
                    out.replace_range(last.at..last.at + last.now.len(), &better);
                    changed += (better != last.was) as usize;
                    changed -= (last.now != last.was) as usize;
                }
            }
            self.finish(&now);
            changed += (now != word) as usize;
            if closing.is_empty() {
                last = Some(Last {
                    at: out.len(),
                    was: word.to_owned(),
                    now: now.clone(),
                    starts,
                });
            }
            out.push_str(&now);
            out.push_str(closing);
        }
        self.clear();
        self.prior = TURKISH;
        Corrected { text: out, changed }
    }

    /// How likely the text is Turkish, from all its words.
    fn language(&self, text: &str) -> f32 {
        let (mut turkish, mut english) = (0.0, 0.0);
        for word in text.split(|c: char| !c.is_alphabetic()).take(400) {
            if word.is_empty() {
                continue;
            }
            let [tr, en] = self.costs_by_letters(word);
            turkish += (tr + 1.0 < en) as u8 as f32;
            english += (en + 1.0 < tr) as u8 as f32;
        }
        let share = (turkish + 1.7) / (turkish + english + 2.0);
        // English words are at home in a Turkish text.
        if share > 0.4 {
            TURKISH
        } else {
            share.max(0.05)
        }
    }

    /// `starts`: the word begins a sentence, so its capital says nothing.
    fn correct_word(&mut self, word: &str, starts: bool) -> String {
        self.clear();
        for c in word.chars() {
            let letter = if c == '’' { '\'' } else { c };
            let key = plain(letter).map(|l| (b'a' + l) as char);
            let at = key.and_then(|key| self.keys.iter().find(|k| k.0 == key));
            self.tap(Tap {
                letter,
                at: at.map(|k| (k.1, k.2)),
            });
        }
        if word.chars().any(|c| "çğıöşüİ".contains(c)) && self.data.find(&lower(word)).is_some()
        {
            // Written with its marks and in the list: as right as it gets.
            return word.to_owned();
        }
        match self.reply().correction {
            Some(new) if !self.is_sure(word, &new, starts) => word.to_owned(),
            Some(new) if word.contains('’') => new.replace('\'', "’"),
            Some(new) => new,
            None => word.to_owned(),
        }
    }

    fn is_sure(&self, word: &str, new: &str, starts: bool) -> bool {
        let is_name =
            |new: &str| self.data.find(new).is_some() && self.data.find(&lower(new)).is_none();
        let short = fold(word).len() <= 4 && fold(word) != fold(new);
        if short && self.costs_by_letters(word) != [25.5; 2] {
            // "aws" and "prod" are words; too short to be sure of a slip.
            return false;
        }
        is_sure(word, new, starts, is_name)
    }

    /// Use the numbers for real keys, and forget how the screen was hit.
    pub fn use_real_keys(&mut self, tuning: Tuning) {
        let keys = ROWS.iter().enumerate().flat_map(|(y, (from, row))| {
            let places = row.chars().enumerate();
            places.map(move |(x, c)| (c, from + x as f32, y as f32))
        });
        self.set_keys(keys.collect());
        self.touch = Touch {
            spread: tuning.spread,
            drift: (0.0, 0.0),
        };
        self.tuning = tuning;
    }
}

/// Whether a correction is worth touching a text for. A wrong one costs more
/// here than while typing: nobody is looking at each word.
fn is_sure(word: &str, new: &str, starts: bool, is_name: impl Fn(&str) -> bool) -> bool {
    let (old_letters, new_letters) = (fold(word), fold(new));
    let same = old_letters == new_letters;
    let has = |text: &str, letters: &str| text.chars().any(|c| letters.contains(c));
    if old_letters.len() < 2 || has(word, "âîûÂÎÛ") && !has(new, "âîûÂÎÛ") {
        return false;
    }
    if same && word.chars().any(char::is_lowercase) && word.chars().skip(1).any(char::is_uppercase)
    {
        // "WhatsApp" was written with care.
        return false;
    }
    let split = |text: &str| text.replace('’', "'").find('\'').is_some();
    if split(word) && !(same && split(new)) {
        // Whoever puts an apostrophe knows the word before it.
        return false;
    }
    let stem = |text: &str| lower(text.split(['\'', '’']).next().unwrap_or(""));
    if split(word) && word.starts_with(char::is_lowercase) && new.starts_with(char::is_lowercase) {
        // ... which is a name: "mac'e" is not "maç'e", but "token'i" is
        // "token'ı".
        return stem(word) == stem(new);
    }
    if !split(word) && split(new) {
        // "ankaraya" is "Ankara'ya", but "kabildi" is not "Kabil'di".
        let ending = new.split('\'').nth(1).unwrap_or("");
        let ending: String = fold(ending).iter().map(|l| (b'a' + l) as char).collect();
        if !same || !CASES.contains(&format!(" {ending} ")) {
            return false;
        }
    }
    if same {
        return true;
    }
    if old_letters.strip_suffix(&[b's' - b'a']) == Some(&new_letters) {
        // The plural of a rare English word.
        return false;
    }
    if old_letters.len() <= 3 && old_letters.len() != new_letters.len() {
        // "kde" is not "de".
        return false;
    }
    // A name nobody knows, in the middle of a sentence.
    starts || !word.starts_with(char::is_uppercase) || is_name(new)
}

/// Whether the next word is the first of a sentence.
fn begins_sentence(before: &str) -> bool {
    let end = before.trim_end_matches(|c: char| c == ' ' || OPENING.contains(&c));
    end.is_empty() || end.ends_with(['.', '!', '?', '…', ':', '\n'])
}

/// The end of a text, from the beginning of a character.
fn tail(text: &str, length: usize) -> &str {
    let mut from = text.len().saturating_sub(length);
    while !text.is_char_boundary(from) {
        from += 1;
    }
    &text[from..]
}

/// Marks before, the word, marks after; `None` for what is not a word.
fn split(chunk: &str) -> Option<(&str, &str, &str)> {
    let start = chunk.len() - chunk.trim_start_matches(OPENING).len();
    let end = chunk[start..].trim_end_matches(CLOSING).len() + start;
    let word = &chunk[start..end];
    let is_word = !word.is_empty()
        && word.starts_with(char::is_alphabetic)
        && word
            .chars()
            .all(|c| plain(c).is_some() || c == '\'' || c == '’')
        // Nobody writes longer words than this.
        && word.chars().count() <= 40;
    is_word.then(|| (&chunk[..start], word, &chunk[end..]))
}

/// Which parts of a text are code between backticks.
#[derive(Default)]
struct Code {
    block: bool,
    inline: bool,
}

impl Code {
    fn line(&mut self) {
        self.inline = false;
    }

    fn covers(&mut self, chunk: &str) -> bool {
        let before = self.block || self.inline;
        let fences = chunk.matches("```").count();
        if fences % 2 == 1 {
            self.block = !self.block;
        }
        let ticks = chunk.matches('`').count() - 3 * fences;
        if !self.block && ticks % 2 == 1 {
            self.inline = !self.inline;
        }
        before || self.block || self.inline || ticks > 0 || fences > 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Data;

    fn corrected(text: &str) -> Corrected {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/data/typing.bin");
        let mut keyboard = Keyboard::new(Data::load(&std::fs::read(path).unwrap()).unwrap());
        keyboard.use_real_keys(Tuning::real_keys());
        keyboard.correct_text(text)
    }

    #[test]
    fn letters_and_slips_are_put_right() {
        let new = corrected("yazilimci olduugum icin  arada\ningilizce kelimeler kullaniyroum.");
        assert_eq!(
            new.text,
            "yazılımcı olduğum için  arada\nİngilizce kelimeler kullanıyorum."
        );
        assert_eq!(new.changed, 5);
        assert_eq!(
            corrected("The quick brown fox jumpd over teh lazy dog.").text,
            "The quick brown fox jumped over the lazy dog."
        );
    }

    #[test]
    fn right_text_stays_as_it_is() {
        for text in [
            "",
            " \n",
            "Bugün hava çok güzel, dışarı çıkalım mı?",
            "Is it in the basin? If so, it is fine.",
            "WhatsApp'a yazdım, Kadare'nin kitabını okudum.",
            "mac'e ve kde'ye kur",
        ] {
            let new = corrected(text);
            assert_eq!((new.text.as_str(), new.changed), (text, 0));
        }
    }

    #[test]
    fn code_and_addresses_are_left_alone() {
        let text = "`cok guzel` src/icin/dosya.rs --icin https://ornek.com/yazi v2 bir_sey\n\
                    ```\nlet sayi = icin;\n```\n$HOME icin@ornek.com";
        assert_eq!(corrected(text).text, text);
        assert_eq!(
            corrected("```\nicin\n```\nicin").text,
            "```\nicin\n```\niçin"
        );
    }

    #[test]
    fn endings_after_an_apostrophe() {
        assert_eq!(corrected("server'i yenile").text, "server'ı yenile");
        assert_eq!(corrected("istanbul'a gidelim").text, "İstanbul'a gidelim");
        assert_eq!(corrected("istanbul’a gidelim").text, "İstanbul’a gidelim");
    }
}
