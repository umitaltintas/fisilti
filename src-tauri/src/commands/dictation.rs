//! What the buttons on the recording overlay do.

use tauri::AppHandle;

/// Fit the overlay window to its content, because the transparent parts of a
/// window still swallow clicks.
#[tauri::command]
#[specta::specta]
pub fn resize_recording_overlay(app: AppHandle, width: f64, height: f64) {
    crate::overlay::resize_recording_overlay(&app, width, height);
}

/// Stop waiting for the AI edit and insert the text as it was heard.
#[tauri::command]
#[specta::specta]
pub fn skip_ai_edit() {
    crate::actions::skip_ai_edit();
}

/// Take back the text that was just inserted.
#[tauri::command]
#[specta::specta]
pub async fn undo_last_dictation(app: AppHandle) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || crate::actions::undo_last_dictation(&app))
        .await
        .map_err(|e| e.to_string())?
}

/// Insert the last dictation again, after it could not be inserted.
#[tauri::command]
#[specta::specta]
pub async fn retry_last_insert(app: AppHandle) {
    let _ =
        tauri::async_runtime::spawn_blocking(move || crate::actions::retry_last_insert(&app)).await;
}
