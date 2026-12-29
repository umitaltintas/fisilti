//! Corrects written text as the desktop app does.
//!
//!     correct typing.bin [terms.txt] < text
//!
//! With `SCORE=1` each line is what was typed and what was meant, a tab
//! between them, and the words wrong before and after are counted.

use std::io::BufRead;
use std::time::Instant;

use fisilti_typing::{Data, Keyboard, Tuning};

/// Words to add, leave out or change to get from one to the other.
fn distance(a: &[&str], b: &[&str]) -> usize {
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.iter().enumerate() {
        let mut corner = row[0];
        row[0] = i + 1;
        for (j, y) in b.iter().enumerate() {
            let cost = (corner + (x != y) as usize).min(row[j].min(row[j + 1]) + 1);
            corner = row[j + 1];
            row[j + 1] = cost;
        }
    }
    row[b.len()]
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let bytes = std::fs::read(&args[1]).expect("typing.bin");
    let mut keyboard = Keyboard::new(Data::load(&bytes).expect("typing.bin has another format"));
    if let Some(path) = args.get(2) {
        let terms = std::fs::read_to_string(path).expect("terms");
        keyboard
            .user
            .set_terms(terms.lines().map(str::to_owned).collect());
    }
    let number = |name: &str, value: &mut f32| {
        if let Some(new) = std::env::var(name).ok().and_then(|v| v.parse().ok()) {
            *value = new;
        }
    };
    let mut t = Tuning::real_keys();
    number("SPREAD", &mut t.spread);
    number("EXTRA", &mut t.extra);
    number("EXTRA2", &mut t.extra_double);
    number("EXTRAF", &mut t.extra_far);
    number("MISSED", &mut t.missed);
    number("DOUBLE", &mut t.missed_double);
    number("SWAPPED", &mut t.swapped);
    number("JOINED", &mut t.joined);
    number("KNOWN", &mut t.margin_known);
    number("MARGIN", &mut t.margin);
    number("UNKNOWN", &mut t.unknown.0);
    number("LETTER", &mut t.unknown.1);
    number("LONG", &mut t.unknown.2);
    number("UNMARKED", &mut t.unmarked);
    number("AGAIN", &mut t.again);
    number("FETCHED", &mut t.far_fetched);
    keyboard.use_real_keys(t);

    let score = std::env::var("SCORE").is_ok();
    let loose = std::env::var("LOOSE").is_ok();
    let show = std::env::var("SHOW").is_ok();
    let (mut words, mut before, mut after, mut broken, mut fixed) = (0, 0, 0, 0, 0);
    let started = Instant::now();
    for line in std::io::stdin().lock().lines() {
        let line = line.expect("text");
        let (typed, meant) = line.split_once('\t').unwrap_or((&line, ""));
        let corrected = keyboard.correct_text(typed);
        if !score {
            println!("{}", corrected.text);
            continue;
        }
        // With `LOOSE=1` capitals and apostrophes do not count.
        let plain = |text: &str| match loose {
            true => fisilti_typing::lower(&text.replace('\'', "")),
            false => text.to_owned(),
        };
        let texts = (plain(typed), plain(meant), plain(&corrected.text));
        let split = |text| -> Vec<&str> { str::split_whitespace(text).collect() };
        let (typed, meant, new) = (split(&texts.0), split(&texts.1), split(&texts.2));
        words += meant.len();
        before += distance(&typed, &meant);
        after += distance(&new, &meant);
        if typed.len() == meant.len() && new.len() == meant.len() {
            for ((was, is), right) in typed.iter().zip(&new).zip(&meant) {
                broken += (was == right && is != right) as usize;
                fixed += (was != right && is == right) as usize;
                if show && is != right {
                    println!("{was}\t{is}\t{right}");
                }
            }
        }
    }
    if score {
        let share = |n: usize| 100.0 * n as f32 / words as f32;
        println!(
            "{words} words, wrong {:.2} % -> {:.2} %, fixed {fixed}, broken {broken}, {:.2} ms a word",
            share(before),
            share(after),
            started.elapsed().as_secs_f32() * 1e3 / words as f32
        );
    }
}
