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
    let noise = number("NOISE", 0.27);
    let show = std::env::var("SHOW").is_ok();
    let t = &mut keyboard.tuning;
    t.margin = number("MARGIN", t.margin);
    t.margin_known = number("KNOWN", t.margin_known);
    t.unknown.0 = number("UNKNOWN", t.unknown.0);
    t.unknown.1 = number("LETTER", t.unknown.1);
    t.spread = (number("SPREAD", t.spread.0), number("SPREAD", t.spread.1));
    t.extra = number("EXTRA", t.extra);
    t.missed = number("MISSED", t.missed);
    t.swapped = number("SWAPPED", t.swapped);
    t.tail = number("TAIL", t.tail);
    t.rarest_foreign = number("ODD", t.rarest_foreign);
    t.rarest_stem = number("RAREST", t.rarest_stem);
    t.foreign_tail = number("FOREIGN", t.foreign_tail);

    let text = std::fs::read_to_string(&args[2]).expect("sentences");
    let limit = number("LIMIT", 1500.0) as usize;
    for (name, plain_letters, sloppy) in [
        ("without Turkish letters", true, false),
        ("... and a sloppy finger ", true, true),
        ("with Turkish letters   ", false, false),
    ] {
        let mut random = Random(88172645463325252);
        let (mut words, mut wrong_keys, mut right, mut seen, mut broken) = (0, 0, 0, 0, 0);
        let (mut keys, mut slowest, mut busy) = (0u32, 0f32, 0f32);
        let mut letters = 0;
        for line in text.lines().take(limit) {
            let mut before = String::new();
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
                            let at = (x + noise * random.normal(), y + noise * random.normal());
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
                words += 1;
                letters += core.chars().count();
                seen += reached.unwrap_or(core.chars().count());
                wrong_keys += (typed != core) as u32;
                let ok = written == core;
                right += ok as u32;
                if typed == core && !ok {
                    broken += 1;
                }
                if show && !ok {
                    let offered = reply.others.iter().position(|o| o == core);
                    println!("{core}\t{typed}\t{written}\t{offered:?}");
                }
                before += word;
                before.push(' ');
            }
        }
        if std::env::var("BRIEF").is_ok() {
            eprint!(
                "{:.2}/{:.2} ",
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
