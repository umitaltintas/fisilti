//! `com.umitaltintas.fisilti.OtherEngine` in Kotlin: models that are downloaded.
//! They write the final text; the words while speaking always come from
//! TinyASR.

use std::path::Path;
use std::sync::Mutex;

use jni::objects::{JClass, JFloatArray, JString};
use jni::sys::{jint, jstring};
use jni::JNIEnv;

use crate::{lock, samples, terms, text, throw};

#[cfg(target_arch = "aarch64")]
struct Model(transcribe_rs::onnx::zipformer::ZipformerModel);

#[cfg(target_arch = "aarch64")]
impl Model {
    fn load(folder: &Path) -> Result<Self, String> {
        use transcribe_rs::onnx::{zipformer::ZipformerModel, Quantization};
        ZipformerModel::load(folder, &Quantization::Int8)
            .map(Self)
            .map_err(|error| error.to_string())
    }

    fn transcribe(&mut self, samples: &[f32]) -> Result<String, String> {
        use transcribe_rs::SpeechModel;
        self.0
            .transcribe(samples, &Default::default())
            .map(|result| result.text)
            .map_err(|error| error.to_string())
    }
}

/// The emulator, for which there is no ONNX Runtime.
#[cfg(not(target_arch = "aarch64"))]
struct Model;

#[cfg(not(target_arch = "aarch64"))]
impl Model {
    fn load(_: &Path) -> Result<Self, String> {
        Err("not on this processor".to_string())
    }

    fn transcribe(&mut self, _: &[f32]) -> Result<String, String> {
        Err("not on this processor".to_string())
    }
}

static MODEL: Mutex<Option<Model>> = Mutex::new(None);

#[no_mangle]
pub extern "system" fn Java_com_umitaltintas_fisilti_OtherEngine_load(
    mut env: JNIEnv,
    _: JClass,
    folder: JString,
) {
    let folder: String = env
        .get_string(&folder)
        .map(String::from)
        .unwrap_or_default();
    if lock(&MODEL).is_some() {
        return;
    }
    match Model::load(Path::new(&folder)) {
        Ok(model) => *lock(&MODEL) = Some(model),
        Err(error) => throw(&mut env, &error),
    }
}

#[no_mangle]
pub extern "system" fn Java_com_umitaltintas_fisilti_OtherEngine_unload(_: JNIEnv, _: JClass) {
    *lock(&MODEL) = None;
}

#[no_mangle]
pub extern "system" fn Java_com_umitaltintas_fisilti_OtherEngine_transcribe(
    mut env: JNIEnv,
    _: JClass,
    array: JFloatArray,
    length: jint,
    words: JString,
) -> jstring {
    let words = terms(&mut env, &words);
    let samples = samples(&mut env, &array, length).unwrap_or_default();
    let result = match lock(&MODEL).as_mut() {
        Some(model) => model.transcribe(&samples),
        None => Err("the model is not loaded".to_string()),
    };
    match result {
        Ok(result) => text(&mut env, &fisilti_engine::correct_terms(&result, &words)),
        Err(message) => {
            throw(&mut env, &message);
            std::ptr::null_mut()
        }
    }
}

/// The terms as they are spelled, in a text that came from elsewhere.
#[no_mangle]
pub extern "system" fn Java_com_umitaltintas_fisilti_OtherEngine_correct(
    mut env: JNIEnv,
    _: JClass,
    written: JString,
    words: JString,
) -> jstring {
    let words = terms(&mut env, &words);
    let written: String = env
        .get_string(&written)
        .map(String::from)
        .unwrap_or_default();
    text(&mut env, &fisilti_engine::correct_terms(&written, &words))
}
