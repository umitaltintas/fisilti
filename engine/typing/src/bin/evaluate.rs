//! How well a text is read when it is typed the way people type.
//!
//!     evaluate typing.bin sentences.txt [terms.txt]
//!
//! Types each sentence three times: without Turkish letters, the same with a
//! sloppy finger, and with the right letters. `NOISE=0.3` sets the finger's
//! spread in key widths, `SHOW=1` lists what went wrong.

use fisilti_typing::{plain, Data, Keyboard, Tap};
use std::time::Instant;

struct Random(u64);

impl Random {
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 40) as f32 / (1u64 << 24) as f32
    }

    fn normal(&mut self) -> f32 {
        (-2.0 * self.next().max(1e-9).ln()).sqrt() * (std::f32::consts::TAU * self.next()).cos()
    }
}

fn middle(letter: char) -> (f32, f32) {
    for (y, row) in ["qwertyuiop", "asdfghjkl", "zxcvbnm"].iter().enumerate() {
        if let Some(x) = row.find(letter) {
            return (x as f32 + [0.0, 0.5, 1.5][y], y as f32);
        }
    }
    unreachable!()
}

fn nearest(x: f32, y: f32) -> char {
    let far = |c: &char| {
        let (kx, ky) = middle(*c);
        (x - kx).powi(2) + (y - ky).powi(2)
    };
    ('a'..='z')
        .min_by(|a, b| far(a).total_cmp(&far(b)))
        .unwrap()
}

fn t_joined(keyboard: &mut Keyboard, number: &dyn Fn(&str, f32) -> f32) {
    let t = &mut keyboard.tuning;
    t.joined = number("JOINED", t.joined);
    t.space = number("SPACE", t.space);
}

/// Spaces: hits between the space bar and the letters, and spaces left out.
fn spaces(keyboard: &mut Keyboard, text: &str, limit: usize, noise: f32) {
    let mut random = Random(88172645463325252);
    let (mut letters, mut row_wrong, mut engine_wrong) = (0, 0, 0);
    let (mut spaces, mut space_row, mut space_engine) = (0, 0, 0);
    let (mut pairs, mut found) = (0, 0);
    for line in text.lines().take(limit) {
        let words: Vec<&str> = line
            .split_whitespace()
            .filter(|w| w.chars().all(|c| plain(c).is_some()))
            .collect();
        let mut before = String::new();
        for (i, word) in words.iter().enumerate() {
            keyboard.set_context(&before);
            keyboard.clear();
            for c in word.chars() {
                let (x, y) = middle((b'a' + plain(c).unwrap()) as char);
                let at = (x + noise * random.normal(), y + noise * random.normal());
                if (2.05..3.0).contains(&at.1) && (2.0..7.0).contains(&at.0) {
                    letters += 1;
                    row_wrong += (at.1 > 2.5) as u32;
                    engine_wrong += keyboard.means_space(at.0, at.1) as u32;
                }
                let key = nearest(at.0, at.1);
                keyboard.tap(Tap {
                    letter: key,
                    at: Some(at),
                });
            }
            let at = (4.5 + random.normal(), 3.0 + noise * random.normal());
            spaces += 1;
            let zone = (2.05..3.0).contains(&at.1);
            space_row += (at.1 < 2.5) as u32;
            space_engine += if zone {
                !keyboard.means_space(at.0, at.1)
            } else {
                at.1 < 2.5
            } as u32;
            if let Some(next) = words.get(i + 1).filter(|_| word.chars().count() > 1) {
                keyboard.clear();
                for c in word.chars().chain(next.chars()) {
                    let key = (b'a' + plain(c).unwrap()) as char;
                    keyboard.tap(Tap {
                        letter: key,
                        at: Some(middle(key)),
                    });
                }
                pairs += 1;
                let reply = keyboard.reply();
                found +=
                    (reply.correction.unwrap_or(reply.typed) == format!("{word} {next}")) as u32;
            }
            before += word;
            before.push(' ');
        }
    }
    let share = |a: u32, b: u32| 100.0 * a as f32 / b.max(1) as f32;
    eprintln!(
        "near the space bar: {letters} letters taken for spaces {:.1} % by the row, {:.1} % by the engine; \
         {spaces} spaces taken for letters {:.1} % / {:.1} %; spaces left out: {:.0} % found",
        share(row_wrong, letters), share(engine_wrong, letters),
        share(space_row, spaces), share(space_engine, spaces), share(found, pairs)
    );
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let bytes = std::fs::read(&args[1]).expect("typing.bin");
    let started = Instant::now();
    let mut keyboard = Keyboard::new(Data::load(&bytes).expect("typing.bin has another format"));
    eprintln!("loaded in {:.1} ms", started.elapsed().as_secs_f32() * 1e3);
    if let Some(path) = args.get(3) {
        let terms = std::fs::read_to_string(path).expect("terms");
        keyboard
            .user
            .set_terms(terms.lines().map(str::to_owned).collect());
    }
    let number = |name: &str, default: f32| {
        std::env::var(name)
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(default)
    };
    t_joined(&mut keyboard, &number);
    let noise = number("NOISE", 0.27);
    // Always this much to one side, as thumbs do.
    let lean = number("LEAN", 0.0);
    let adapt = std::env::var("FIXED").is_err();
    let again = std::env::var("AGAIN").is_ok();
    let show = std::env::var("SHOW").is_ok();
    let t = &mut keyboard.tuning;
    t.margin = number("MARGIN", t.margin);
    t.margin_known = number("KNOWN", t.margin_known);
    t.unknown.0 = number("UNKNOWN", t.unknown.0);
    t.beam = number("BEAM", t.beam as f32) as usize;
    t.far_fetched = number("FETCHED", t.far_fetched);
    t.again = number("AGAIN", t.again);
    t.aim = number("AIM", t.aim);
    t.unknown.2 = number("LONG", t.unknown.2);
    t.unknown.1 = number("LETTER", t.unknown.1);
    t.extra = number("EXTRA", t.extra);
    t.missed = number("MISSED", t.missed);
    t.swapped = number("SWAPPED", t.swapped);
    t.tail = number("TAIL", t.tail);
    t.rarest_foreign = number("ODD", t.rarest_foreign);
    t.rarest_stem = number("RAREST", t.rarest_stem);
    t.foreign_tail = number("FOREIGN", t.foreign_tail);

    let text = std::fs::read_to_string(&args[2]).expect("sentences");
    let limit = number("LIMIT", 1500.0) as usize;
    if std::env::var("SPACES").is_ok() {
        return spaces(&mut keyboard, &text, limit, noise);
    }
    for (name, plain_letters, sloppy) in [
        ("without Turkish letters", true, false),
        ("... and a sloppy finger ", true, true),
        ("with Turkish letters   ", false, false),
    ] {
        keyboard.forget_touch();
        let mut random = Random(88172645463325252);
        let (mut words, mut wrong_keys, mut right, mut seen, mut broken) = (0, 0, 0, 0, 0);
        let (mut keys, mut slowest, mut busy) = (0u32, 0f32, 0f32);
        let mut letters = 0;
        let (mut better, mut worse) = (0, 0);
        for line in text.lines().take(limit) {
            let mut before = String::new();
            let mut last: Option<(String, String)> = None;
            for word in line.split_whitespace() {
                let core = word.trim_matches(|c: char| !c.is_alphabetic());
                if core.chars().any(|c| plain(c).is_none() && c != '\'') || core.is_empty() {
                    before += word;
                    before.push(' ');
                    continue;
                }
                keyboard.set_context(&before);
                keyboard.clear();
                let mut reached = None;
                let mut reply = Default::default();
                let mut typed = String::new();
                for (i, c) in core.chars().enumerate() {
                    let tap = match plain(c) {
                        None => Tap {
                            letter: c,
                            at: None,
                        },
                        Some(letter) if !sloppy => {
                            let key = (b'a' + letter) as char;
                            let shown = match (plain_letters, c.is_uppercase()) {
                                (false, _) => c,
                                (true, true) => key.to_ascii_uppercase(),
                                (true, false) => key,
                            };
                            Tap {
                                letter: shown,
                                at: plain_letters.then(|| middle(key)),
                            }
                        }
                        Some(letter) => {
                            let (x, y) = middle((b'a' + letter) as char);
                            let at = (
                                x + lean + noise * random.normal(),
                                y + lean + noise * random.normal(),
                            );
                            let key = nearest(at.0, at.1);
                            let shown = if c.is_uppercase() {
                                key.to_ascii_uppercase()
                            } else {
                                key
                            };
                            Tap {
                                letter: shown,
                                at: Some(at),
                            }
                        }
                    };
                    typed.push(tap.letter);
                    let started = Instant::now();
                    keyboard.tap(tap);
                    reply = keyboard.reply();
                    let took = started.elapsed().as_secs_f32() * 1e3;
                    busy += took;
                    slowest = slowest.max(took);
                    keys += 1;
                    if reached.is_none() && reply.others.iter().take(3).any(|o| o == core) {
                        reached = Some(i + 1);
                    }
                }
                let written = reply.correction.clone().unwrap_or(typed.clone());
                if let Some((meant, was)) = last.take().filter(|_| again) {
                    if let Some(now) = keyboard.second_thought(&written) {
                        let (was, now_ok): (bool, bool) = (was == meant, now == meant);
                        right = right + now_ok as u32 - was as u32;
                        better += (now_ok && !was) as u32;
                        worse += (was && !now_ok) as u32;
                        if show {
                            println!("AGAIN {meant}: {now} before {written} ({now_ok})");
                        }
                    }
                }
                keyboard.finish(&written);
                last = word
                    .ends_with(core)
                    .then(|| (core.to_owned(), written.clone()));
                words += 1;
                letters += core.chars().count();
                seen += reached.unwrap_or(core.chars().count());
                wrong_keys += (typed != core) as u32;
                let ok = written == core;
                right += ok as u32;
                if adapt {
                    keyboard.watch(&written);
                }
                if typed == core && !ok {
                    broken += 1;
                }
                if show && !ok {
                    let offered = reply.others.iter().position(|o| o == core);
                    println!("{core}\t{typed}\t{written}\t{offered:?}");
                }
                // What stands there, right or wrong, is what comes before.
                before += &word.replacen(core, &written, 1);
                before.push(' ');
            }
        }
        if std::env::var("BRIEF").is_ok() {
            eprint!(
                "{:.2}/{:.2}/+{better}-{worse} ",
                100.0 * right as f32 / words as f32,
                100.0 * broken as f32 / words as f32
            );
            continue;
        }
        eprintln!(
            "{name}: {:.2} % right ({:.1} % needed help), {:.2} % right words changed, \
             in the first three after {:.0} % of the letters; {:.2} ms a key, slowest {:.1}",
            100.0 * right as f32 / words as f32,
            100.0 * wrong_keys as f32 / words as f32,
            100.0 * broken as f32 / words as f32,
            100.0 * seen as f32 / letters as f32,
            busy / keys as f32,
            slowest
        );
    }
}
