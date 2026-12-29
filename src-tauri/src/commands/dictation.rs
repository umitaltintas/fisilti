//! What the buttons on the recording overlay do.

use std::sync::Arc;

use tauri::{AppHandle, State};

use crate::managers::history::HistoryManager;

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

/// Insert an earlier dictation into the app the user was in before this one.
#[tauri::command]
#[specta::specta]
pub async fn insert_dictation_again(
    app: AppHandle,
    history: State<'_, Arc<HistoryManager>>,
    id: i64,
) -> Result<(), String> {
    let entry = history
        .get_entry_by_id(id)
        .await
        .map_err(|e| e.to_string())?
        .ok_or("This dictation no longer exists")?;
    let text = entry
        .post_processed_text
        .filter(|text| !text.trim().is_empty())
        .unwrap_or(entry.transcription_text);
    tauri::async_runtime::spawn_blocking(move || crate::actions::insert_again(&app, text))
        .await
        .map_err(|e| e.to_string())
}
