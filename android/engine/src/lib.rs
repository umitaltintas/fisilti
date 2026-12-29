//! `com.umitaltintas.fisilti.Engine` in Kotlin. One engine and at most one
//! live session per process; `Typing` is in typing.rs. Dictated text is never logged.

mod other;
mod typing;

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::os::fd::{FromRawFd, OwnedFd};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Instant;

use fisilti_engine::{Engine, Live};
use jni::objects::{JClass, JFloatArray, JString};
use jni::sys::{jboolean, jint, jlong, jstring};
use jni::JNIEnv;

static ENGINE: Mutex<Option<Engine>> = Mutex::new(None);
static LIVE: Mutex<Option<Running>> = Mutex::new(None);

struct Running {
    live: Live,
    /// Seconds spent and seconds heard, to see whether this phone keeps up.
    busy: f64,
}

// SAFETY: a session holds a clock closure and scratch buffers, nothing tied to
// a thread; the mutex lets one thread at a time use it.
unsafe impl Send for Running {}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn throw(env: &mut JNIEnv, message: &str) {
    let _ = env.throw_new("java/lang/IllegalStateException", message);
}

/// Cores in the faster clusters. All of them when the phone has one kind.
fn fast_cores() -> Vec<usize> {
    let speeds: Vec<(usize, u64)> = (0..64)
        .map_while(|core| {
            let path = format!("/sys/devices/system/cpu/cpu{core}/cpufreq/cpuinfo_max_freq");
            let speed = std::fs::read_to_string(path).ok()?.trim().parse().ok()?;
            Some((core, speed))
        })
        .collect();
    let slowest = speeds.iter().map(|(_, speed)| *speed).min().unwrap_or(0);
    let fast: Vec<usize> = speeds
        .iter()
        .filter(|(_, speed)| *speed > slowest)
        .map(|(core, _)| *core)
        .collect();
    if fast.is_empty() {
        speeds.iter().map(|(core, _)| *core).collect()
    } else {
        fast
    }
}

/// Keep the calling thread, and the engine's threads started from it, on
/// `cores`. The system may refuse; the scheduler then decides.
fn pin(cores: &[usize]) {
    if cores.is_empty() {
        return;
    }
    // SAFETY: plain libc calls on a zeroed set.
    unsafe {
        let mut set: libc::cpu_set_t = std::mem::zeroed();
        for core in cores {
            libc::CPU_SET(*core, &mut set);
        }
        libc::sched_setaffinity(0, std::mem::size_of_val(&set), &set);
    }
}

/// Unpack a gzipped file that lies inside the APK.
fn unpack(fd: jint, start: jlong, length: jlong) -> std::io::Result<Vec<u8>> {
    // SAFETY: Kotlin detached the descriptor for us.
    let mut file = File::from(unsafe { OwnedFd::from_raw_fd(fd) });
    file.seek(SeekFrom::Start(start as u64))?;
    let mut bytes = Vec::with_capacity(length as usize * 5 / 4);
    flate2::read::GzDecoder::new(std::io::BufReader::new(file.take(length as u64)))
        .read_to_end(&mut bytes)?;
    Ok(bytes)
}

#[no_mangle]
pub extern "system" fn Java_com_umitaltintas_fisilti_Engine_load(
    mut env: JNIEnv,
    _: JClass,
    asr_fd: jint,
    asr_start: jlong,
    asr_length: jlong,
    vad_fd: jint,
    vad_start: jlong,
    vad_length: jlong,
) {
    let asr = unpack(asr_fd, asr_start, asr_length);
    let vad = unpack(vad_fd, vad_start, vad_length);
    if lock(&ENGINE).is_some() {
        return;
    }
    let cores = fast_cores();
    pin(&cores);
    let loaded = match (asr, vad) {
        (Ok(asr), Ok(vad)) => Engine::load(&asr, &vad, cores.len().clamp(1, 4)),
        (Err(error), _) | (_, Err(error)) => Err(error.to_string()),
    };
    match loaded {
        Ok(engine) => *lock(&ENGINE) = Some(engine),
        Err(message) => throw(&mut env, &message),
    }
}

#[no_mangle]
pub extern "system" fn Java_com_umitaltintas_fisilti_Engine_unload(_: JNIEnv, _: JClass) {
    *lock(&LIVE) = None;
    *lock(&ENGINE) = None;
}

fn terms(env: &mut JNIEnv, joined: &JString) -> Vec<String> {
    let Ok(joined) = env.get_string(joined) else {
        return Vec::new();
    };
    String::from(joined)
        .lines()
        .filter(|line| !line.trim().is_empty())
        .map(str::to_string)
        .collect()
}

fn samples(env: &mut JNIEnv, array: &JFloatArray, length: jint) -> Option<Vec<f32>> {
    let mut samples = vec![0f32; length.max(0) as usize];
    env.get_float_array_region(array, 0, &mut samples).ok()?;
    Some(samples)
}

fn text(env: &mut JNIEnv, text: &str) -> jstring {
    env.new_string(text)
        .map_or(std::ptr::null_mut(), |s| s.into_raw())
}

#[no_mangle]
pub extern "system" fn Java_com_umitaltintas_fisilti_Engine_listen(
    mut env: JNIEnv,
    _: JClass,
    words: JString,
    low_cpu: jboolean,
) {
    let words = terms(&mut env, &words);
    let Some(engine) = lock(&ENGINE).clone() else {
        return throw(&mut env, "the model is not loaded");
    };
    let started = Instant::now();
    match engine.listen(
        &words,
        move || started.elapsed().as_secs_f64(),
        low_cpu != 0,
    ) {
        Ok(live) => *lock(&LIVE) = Some(Running { live, busy: 0.0 }),
        Err(message) => throw(&mut env, &message),
    }
}

/// The text so far when it changed, settled and pending words separated by a
/// line break; otherwise null.
#[no_mangle]
pub extern "system" fn Java_com_umitaltintas_fisilti_Engine_push(
    mut env: JNIEnv,
    _: JClass,
    array: JFloatArray,
    length: jint,
) -> jstring {
    let Some(samples) = samples(&mut env, &array, length) else {
        return std::ptr::null_mut();
    };
    let mut running = lock(&LIVE);
    let Some(running) = running.as_mut() else {
        return std::ptr::null_mut();
    };
    let started = Instant::now();
    let changed = running.live.push(&samples);
    running.busy += started.elapsed().as_secs_f64();
    if !changed {
        return std::ptr::null_mut();
    }
    text(
        &mut env,
        &format!("{}\n{}", running.live.settled, running.live.pending),
    )
}

/// End the live session. Returns the milliseconds it kept the processor busy.
#[no_mangle]
pub extern "system" fn Java_com_umitaltintas_fisilti_Engine_hush(_: JNIEnv, _: JClass) -> jint {
    lock(&LIVE)
        .take()
        .map_or(0, |running| (running.busy * 1000.0) as jint)
}

#[no_mangle]
pub extern "system" fn Java_com_umitaltintas_fisilti_Engine_transcribe(
    mut env: JNIEnv,
    _: JClass,
    array: JFloatArray,
    length: jint,
    words: JString,
) -> jstring {
    let words = terms(&mut env, &words);
    let samples = samples(&mut env, &array, length);
    let engine = lock(&ENGINE).clone();
    let result = match (engine, samples) {
        (Some(engine), Some(samples)) => engine.transcribe(&samples, &words),
        _ => Err("the model is not loaded".to_string()),
    };
    match result {
        Ok(result) => text(&mut env, &result),
        Err(message) => {
            throw(&mut env, &message);
            std::ptr::null_mut()
        }
    }
}
