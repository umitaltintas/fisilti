//! A small C ABI over TinyASR for the site's live demo. One worker, one
//! model, one session at a time, so the state is a plain static.
//!
//! JS puts bytes or samples into memory from `alloc`, and reads results as
//! JSON at `out_ptr` / `out_len`.

#[allow(dead_code)]
#[path = "../../../src-tauri/src/audio_toolkit/turkish_terms.rs"]
mod turkish_terms;

use std::cell::RefCell;
use std::fmt::Write;

use tinyasr::{Event, Files, Models, Options, Session, Transcription, Word, DEFAULT_CONTEXT_SCORE};

/// As in the app (`managers/tinyasr.rs`).
const BEAM: usize = 4;
/// The app's default `word_correction_threshold` times its factor for Turkish
/// (`TURKISH_THRESHOLD_FACTOR`).
const CORRECTION_THRESHOLD: f64 = 0.18 * 1.4;

#[link(wasm_import_module = "env")]
extern "C" {
    /// `performance.now()` in seconds.
    fn now() -> f64;
}

struct Live {
    session: Session<'static>,
    settled: String,
    pending: String,
}

thread_local! {
    static MODELS: RefCell<Option<&'static Models>> = const { RefCell::new(None) };
    static LIVE: RefCell<Option<Live>> = const { RefCell::new(None) };
    static OUT: RefCell<String> = const { RefCell::new(String::new()) };
}

#[no_mangle]
pub extern "C" fn alloc(len: usize) -> *mut u8 {
    // 16-byte aligned: also used for f32 samples.
    let words = vec![0u128; len.div_ceil(16)].into_boxed_slice();
    Box::into_raw(words).cast()
}

/// # Safety
/// `ptr` came from `alloc(len)` and is not used again.
#[no_mangle]
pub unsafe extern "C" fn dealloc(ptr: *mut u8, len: usize) {
    let words = std::ptr::slice_from_raw_parts_mut(ptr.cast::<u128>(), len.div_ceil(16));
    drop(Box::from_raw(words));
}

#[no_mangle]
pub extern "C" fn out_ptr() -> *const u8 {
    OUT.with_borrow(|out| out.as_ptr())
}

#[no_mangle]
pub extern "C" fn out_len() -> usize {
    OUT.with_borrow(String::len)
}

fn fail(message: &str) -> i32 {
    OUT.set(message.to_string());
    0
}

/// Load the uncompressed recognizer and voice activity model. 1 on success;
/// otherwise the output is the error message.
///
/// # Safety
/// Both ranges are initialised memory from `alloc`.
#[no_mangle]
pub unsafe extern "C" fn load(
    asr: *const u8,
    asr_len: usize,
    vad: *const u8,
    vad_len: usize,
) -> i32 {
    let files = Files {
        asr: std::slice::from_raw_parts(asr, asr_len),
        vad: std::slice::from_raw_parts(vad, vad_len),
    };
    match Models::load(files) {
        Ok(models) => {
            // Lives as long as the worker.
            MODELS.set(Some(Box::leak(Box::new(models))));
            1
        }
        Err(message) => fail(message),
    }
}

unsafe fn phrases<'a>(ptr: *const u8, len: usize) -> Vec<&'a str> {
    if len == 0 {
        return Vec::new();
    }
    std::str::from_utf8(std::slice::from_raw_parts(ptr, len))
        .unwrap_or_default()
        .lines()
        .filter(|line| !line.trim().is_empty())
        .collect()
}

/// Start listening. `terms`: one per line, favoured by the decoder.
///
/// # Safety
/// `terms` is initialised memory from `alloc`, or `len` is 0.
#[no_mangle]
pub unsafe extern "C" fn live_start(terms: *const u8, len: usize) -> i32 {
    let Some(models) = MODELS.with_borrow(|m| *m) else {
        return fail("the model is not loaded");
    };
    let options = Options {
        clock: Some(Box::new(|| unsafe { now() })),
        ..Options::default()
    };
    match Session::new(models, "tr", options) {
        Ok(mut session) => {
            session.set_context_phrases(&phrases(terms, len), DEFAULT_CONTEXT_SCORE);
            LIVE.set(Some(Live {
                session,
                settled: String::new(),
                pending: String::new(),
            }));
            1
        }
        Err(message) => fail(&message),
    }
}

/// Feed 16 kHz samples. 1 when the text changed: `{"settled","pending"}`.
///
/// # Safety
/// `samples` points at `len` initialised floats from `alloc`.
#[no_mangle]
pub unsafe extern "C" fn live_push(samples: *const f32, len: usize) -> i32 {
    let samples = std::slice::from_raw_parts(samples, len);
    LIVE.with_borrow_mut(|live| {
        let Some(live) = live else { return 0 };
        let mut changed = 0;
        for event in live.session.push(samples) {
            match event {
                Event::Commit(words) => {
                    append(&mut live.settled, &words);
                    live.pending.clear();
                }
                Event::Replace(words) => {
                    live.settled.clear();
                    append(&mut live.settled, &words);
                    live.pending.clear();
                }
                Event::Partial { open, tail } => {
                    live.pending.clear();
                    append(&mut live.pending, &open);
                    append(&mut live.pending, &tail);
                }
                Event::Eou { .. } => continue,
            }
            changed = 1;
        }
        if changed == 1 {
            let mut out = String::from("{\"settled\":");
            push_json(&mut out, &live.settled);
            out.push_str(",\"pending\":");
            push_json(&mut out, &live.pending);
            out.push('}');
            OUT.set(out);
        }
        changed
    })
}

#[no_mangle]
pub extern "C" fn live_stop() {
    LIVE.set(None);
}

/// Transcribe a whole recording, as the app does after the key is let go. The
/// output is the text.
///
/// # Safety
/// As for [`live_push`] and [`live_start`].
#[no_mangle]
pub unsafe extern "C" fn transcribe(
    samples: *const f32,
    samples_len: usize,
    terms: *const u8,
    terms_len: usize,
) -> i32 {
    let Some(models) = MODELS.with_borrow(|m| *m) else {
        return fail("the model is not loaded");
    };
    let mut pass = match Transcription::new(models, "tr", BEAM) {
        Ok(pass) => pass,
        Err(message) => return fail(&message),
    };
    let terms = phrases(terms, terms_len);
    pass.set_context_phrases(&terms, DEFAULT_CONTEXT_SCORE);
    pass.push(std::slice::from_raw_parts(samples, samples_len));
    pass.finish();
    let words: Vec<Word> = pass.flatten().collect();
    let mut text = String::new();
    append(&mut text, &words);
    let terms: Vec<String> = terms.into_iter().map(str::to_string).collect();
    OUT.set(turkish_terms::correct_turkish_terms(
        &text,
        &terms,
        CORRECTION_THRESHOLD,
    ));
    1
}

fn append(text: &mut String, words: &[Word]) {
    for word in words {
        if !text.is_empty() {
            text.push(' ');
        }
        text.push_str(&word.text);
    }
}

fn push_json(out: &mut String, text: &str) {
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
}
