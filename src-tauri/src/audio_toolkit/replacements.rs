//! The user's own "when I say this, write that" rules.

use regex::{NoExpand, Regex};
use serde::{Deserialize, Serialize};
use specta::Type;

/// Said `from`, written `to`.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type)]
pub struct WordReplacement {
    pub from: String,
    pub to: String,
}

/// Matches `phrase` as whole words in any case. A suffix after an apostrophe
/// is outside the word, so it stays.
fn pattern(phrase: &str) -> Option<Regex> {
    let words: Vec<String> = phrase
        .split_whitespace()
        .map(|word| {
            word.chars()
                .map(|c| match c {
                    // The regex crate does not know the Turkish i's.
                    'i' | 'İ' | 'ı' | 'I' => "[iİıI]".to_string(),
                    c => regex::escape(&c.to_string()),
                })
                .collect()
        })
        .collect();
    let first = phrase.trim().chars().next()?;
    let last = phrase.trim().chars().last()?;
    let edge = |c: char| if c.is_alphanumeric() { r"\b" } else { "" };
    Regex::new(&format!(
        "(?i){}{}{}",
        edge(first),
        words.join(r"\s+"),
        edge(last)
    ))
    .ok()
}

/// Apply the rules in order.
pub fn apply_replacements(text: &str, rules: &[WordReplacement]) -> String {
    let mut text = text.to_string();
    for rule in rules {
        if let Some(pattern) = pattern(&rule.from) {
            text = pattern
                .replace_all(&text, NoExpand(rule.to.trim_end()))
                .into_owned();
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fix(text: &str, from: &str, to: &str) -> String {
        apply_replacements(
            text,
            &[WordReplacement {
                from: from.into(),
                to: to.into(),
            }],
        )
    }

    #[test]
    fn whole_words_in_any_case() {
        assert_eq!(
            fix("Bakan servisi çöktü.", "bakan servisi", "backend servisi"),
            "backend servisi çöktü."
        );
        assert_eq!(fix("İMZAM budur", "imzam", "Ümit"), "Ümit budur");
        assert_eq!(
            fix("Bakanlık açıkladı", "bakan", "backend"),
            "Bakanlık açıkladı"
        );
    }

    #[test]
    fn suffixes_after_an_apostrophe_stay() {
        assert_eq!(fix("Bakan'ı aç", "bakan", "backend"), "backend'ı aç");
    }

    #[test]
    fn the_replacement_is_literal() {
        assert_eq!(fix("fiyat ne", "fiyat", "$100"), "$100 ne");
        assert_eq!(fix("C++ yaz", "c++", "cpp"), "cpp yaz");
        assert_eq!(fix("aynen", "", "x"), "aynen");
    }
}
