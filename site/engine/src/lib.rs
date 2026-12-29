//! A small C ABI over TinyASR for the site's live demo. One worker, one
//! model, one session at a time, so the state is a plain static.
//!
//! JS puts bytes or samples into memory from `alloc`, and reads results as
//! JSON at `out_ptr` / `out_len`.

use std::cell::RefCell;
use std::fmt::Write;

use fisilti_engine::{Engine, Live};

#[link(wasm_import_module = "env")]
extern "C" {
    /// `performance.now()` in seconds.
    fn now() -> f64;
}

thread_local! {
    static ENGINE: RefCell<Option<Engine>> = const { RefCell::new(None) };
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
    let asr = std::slice::from_raw_parts(asr, asr_len);
    let vad = std::slice::from_raw_parts(vad, vad_len);
    match Engine::load(asr, vad, 1) {
        Ok(engine) => {
            ENGINE.set(Some(engine));
            1
        }
        Err(message) => fail(&message),
    }
}

unsafe fn phrases(ptr: *const u8, len: usize) -> Vec<String> {
    if len == 0 {
        return Vec::new();
    }
    std::str::from_utf8(std::slice::from_raw_parts(ptr, len))
        .unwrap_or_default()
        .lines()
        .filter(|line| !line.trim().is_empty())
        .map(str::to_string)
        .collect()
}

/// Start listening. `terms`: one per line, favoured by the decoder.
///
/// # Safety
/// `terms` is initialised memory from `alloc`, or `len` is 0.
#[no_mangle]
pub unsafe extern "C" fn live_start(terms: *const u8, len: usize) -> i32 {
    let Some(engine) = ENGINE.with_borrow(Option::clone) else {
        return fail("the model is not loaded");
    };
    match engine.listen(&phrases(terms, len), || now(), false) {
        Ok(live) => {
            LIVE.set(Some(live));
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
        let changed = live.push(samples);
        if changed {
            let mut out = String::from("{\"settled\":");
            push_json(&mut out, &live.settled);
            out.push_str(",\"pending\":");
            push_json(&mut out, &live.pending);
            out.push('}');
            OUT.set(out);
        }
        changed.into()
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
    let Some(engine) = ENGINE.with_borrow(Option::clone) else {
        return fail("the model is not loaded");
    };
    let samples = std::slice::from_raw_parts(samples, samples_len);
    match engine.transcribe(samples, &phrases(terms, terms_len)) {
        Ok(text) => {
            OUT.set(text);
            1
        }
        Err(message) => fail(&message),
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
