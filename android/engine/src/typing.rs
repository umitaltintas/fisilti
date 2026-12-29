//! `com.umitaltintas.fisilti.Typing` in Kotlin: the letters. Called from the
//! main thread for every key, so everything here takes well under a frame.
//! What was typed is never logged.

use std::sync::Mutex;

use fisilti_typing::{Data, Keyboard, Reply, Tap};
use jni::objects::{JByteArray, JClass, JFloatArray, JString};
use jni::sys::{jboolean, jfloat, jint, jstring};
use jni::JNIEnv;

use crate::{lock, terms, text, throw};

static KEYBOARD: Mutex<Option<Keyboard>> = Mutex::new(None);

fn string(env: &mut JNIEnv, value: &JString) -> String {
    env.get_string(value).map(String::from).unwrap_or_default()
}

fn with<T>(act: impl FnOnce(&mut Keyboard) -> T) -> Option<T> {
    lock(&KEYBOARD).as_mut().map(act)
}

/// The typed word, its correction (or nothing) and other readings, a line each.
fn lines(reply: &Reply) -> String {
    let mut out = format!(
        "{}\n{}",
        reply.typed,
        reply.correction.as_deref().unwrap_or("")
    );
    for other in &reply.others {
        out.push('\n');
        out.push_str(other);
    }
    out
}

#[no_mangle]
pub extern "system" fn Java_com_umitaltintas_fisilti_Typing_load(
    mut env: JNIEnv,
    _: JClass,
    data: JByteArray,
    learned: JString,
) {
    let loaded = env
        .convert_byte_array(data)
        .ok()
        .and_then(|bytes| Data::load(&bytes));
    let Some(data) = loaded else {
        return throw(&mut env, "typing.bin cannot be read");
    };
    let mut keyboard = Keyboard::new(data);
    keyboard.load(&string(&mut env, &learned));
    *lock(&KEYBOARD) = Some(keyboard);
}

#[no_mangle]
pub extern "system" fn Java_com_umitaltintas_fisilti_Typing_setTerms(
    mut env: JNIEnv,
    _: JClass,
    words: JString,
) {
    let words = terms(&mut env, &words);
    with(|keyboard| keyboard.user.set_terms(words));
}

/// The letters on screen with the middles of their keys, in key widths and
/// row heights.
#[no_mangle]
pub extern "system" fn Java_com_umitaltintas_fisilti_Typing_setKeys(
    mut env: JNIEnv,
    _: JClass,
    letters: JString,
    places: JFloatArray,
) {
    let letters: Vec<char> = string(&mut env, &letters).chars().collect();
    let mut at = vec![0f32; letters.len() * 2];
    if env.get_float_array_region(&places, 0, &mut at).is_err() {
        let _ = env.exception_clear();
        return;
    }
    let keys = letters.iter().zip(at.chunks_exact(2));
    let keys = keys.map(|(c, at)| (*c, at[0], at[1])).collect();
    with(|keyboard| keyboard.set_keys(keys));
}

#[no_mangle]
pub extern "system" fn Java_com_umitaltintas_fisilti_Typing_setContext(
    mut env: JNIEnv,
    _: JClass,
    before: JString,
) {
    let before = string(&mut env, &before);
    with(|keyboard| {
        keyboard.set_context(&before);
        keyboard.clear();
    });
}

/// `placed`: the finger was at (x, y); otherwise the letter itself was chosen.
#[no_mangle]
pub extern "system" fn Java_com_umitaltintas_fisilti_Typing_tap(
    mut env: JNIEnv,
    _: JClass,
    letter: jint,
    x: jfloat,
    y: jfloat,
    placed: jboolean,
) -> jstring {
    let letter = char::from_u32(letter as u32).unwrap_or(' ');
    let at = (placed != 0).then_some((x, y));
    let reply = with(|keyboard| {
        keyboard.tap(Tap { letter, at });
        lines(&keyboard.reply())
    });
    reply.map_or(std::ptr::null_mut(), |reply| text(&mut env, &reply))
}

/// Whether a hit between the letters and the space bar is a space.
#[no_mangle]
pub extern "system" fn Java_com_umitaltintas_fisilti_Typing_meansSpace(
    _: JNIEnv,
    _: JClass,
    x: jfloat,
    y: jfloat,
) -> jboolean {
    with(|keyboard| keyboard.means_space(x, y)).unwrap_or(y > 2.5) as jboolean
}

/// Whether a hit at the edge of shift or backspace was a letter.
#[no_mangle]
pub extern "system" fn Java_com_umitaltintas_fisilti_Typing_meansLetter(
    _: JNIEnv,
    _: JClass,
    x: jfloat,
    y: jfloat,
) -> jboolean {
    with(|keyboard| keyboard.means_letter(x, y)).unwrap_or(false) as jboolean
}

/// Take the last tap back.
#[no_mangle]
pub extern "system" fn Java_com_umitaltintas_fisilti_Typing_untap(
    mut env: JNIEnv,
    _: JClass,
) -> jstring {
    let reply = with(|keyboard| {
        keyboard.untap();
        lines(&keyboard.reply())
    });
    reply.map_or(std::ptr::null_mut(), |reply| text(&mut env, &reply))
}

/// The likeliest next words, a line each.
#[no_mangle]
pub extern "system" fn Java_com_umitaltintas_fisilti_Typing_next(
    mut env: JNIEnv,
    _: JClass,
) -> jstring {
    let words = with(|keyboard| keyboard.next_words(3).join("\n")).unwrap_or_default();
    text(&mut env, &words)
}

/// `chosen`: the user insisted on this spelling.
#[no_mangle]
pub extern "system" fn Java_com_umitaltintas_fisilti_Typing_learn(
    mut env: JNIEnv,
    _: JClass,
    word: JString,
    chosen: jboolean,
) {
    let word = string(&mut env, &word);
    with(|keyboard| keyboard.learn(&word, chosen != 0));
}

/// The word before in the light of `next`; null when it stays.
#[no_mangle]
pub extern "system" fn Java_com_umitaltintas_fisilti_Typing_secondThought(
    mut env: JNIEnv,
    _: JClass,
    next: JString,
) -> jstring {
    let next = string(&mut env, &next);
    match with(|keyboard| keyboard.second_thought(&next)).flatten() {
        Some(word) => text(&mut env, &word),
        None => std::ptr::null_mut(),
    }
}

/// The word ends as `written`; empty when it is not up for a second thought.
#[no_mangle]
pub extern "system" fn Java_com_umitaltintas_fisilti_Typing_finish(
    mut env: JNIEnv,
    _: JClass,
    written: JString,
) {
    let written = string(&mut env, &written);
    with(|keyboard| keyboard.finish(&written));
}

/// What was learned, when that changed since the last call.
#[no_mangle]
pub extern "system" fn Java_com_umitaltintas_fisilti_Typing_save(
    mut env: JNIEnv,
    _: JClass,
) -> jstring {
    let saved = with(|keyboard| keyboard.user.take_changed().then(|| keyboard.save()));
    match saved.flatten() {
        Some(saved) => text(&mut env, &saved),
        None => std::ptr::null_mut(),
    }
}
