//! Keyboard shortcut management module
//!
//! This module provides a unified interface for keyboard shortcuts with
//! multiple backend implementations:
//!
//! - `tauri`: Uses Tauri's built-in global-shortcut plugin
//! - `native_keys`: Uses the `native keys` crate (as `hotkeys`) for more control
//! - `portal` (Linux/Wayland only): the XDG Desktop Portal GlobalShortcuts
//!   interface, the only mechanism that works while a native Wayland window
//!   has focus
//!
//! The active implementation is determined by the `keyboard_implementation`
//! setting and can be changed at runtime. On a Wayland session whose portal
//! offers GlobalShortcuts the portal backend overrides the setting for as
//! long as it is up (it is a runtime fact, never persisted).

mod handler;
pub mod native_keys;
#[cfg(target_os = "linux")]
mod portal;
mod tauri_impl;

use log::{error, info, warn};
use serde::Serialize;
use specta::Type;
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_autostart::ManagerExt;

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
use crate::settings::APPLE_INTELLIGENCE_DEFAULT_MODEL_ID;
use crate::settings::{
    self, get_settings, AutoSubmitKey, ClipboardHandling, KeyboardImplementation, LLMPrompt,
    OverlayPosition, PasteMethod, ShortcutBinding, SoundTheme, TypingTool,
    APPLE_INTELLIGENCE_PROVIDER_ID,
};
use crate::tray;

// Note: Commands are accessed via shortcut::native_keys:: in lib.rs

/// Whether the XDG portal backend is handling shortcuts (always false off Linux).
fn portal_active(app: &AppHandle) -> bool {
    #[cfg(target_os = "linux")]
    {
        portal::is_active(app)
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = app;
        false
    }
}

/// Initialize shortcuts using the configured implementation
pub fn init_shortcuts(app: &AppHandle) {
    // On Wayland the X11-based backends never see keys while a native Wayland
    // window has focus, so prefer the portal whenever it is available.
    #[cfg(target_os = "linux")]
    match portal::init_shortcuts(app) {
        Ok(()) => return,
        Err(e) => info!("Portal global shortcuts not used: {}", e),
    }

    let user_settings = settings::load_or_create_app_settings(app);

    // Check which implementation to use
    match user_settings.keyboard_implementation {
        KeyboardImplementation::Tauri => {
            tauri_impl::init_shortcuts(app);
        }
        KeyboardImplementation::Native => {
            if let Err(e) = native_keys::init_shortcuts(app) {
                error!("Failed to initialize native keys shortcuts: {}", e);
                // Fall back to Tauri implementation and persist this fallback
                warn!("Falling back to Tauri global shortcut implementation and saving fallback to settings");

                // Update settings to persist the fallback so we don't retry native keys on next launch
                settings::update_settings(app, |settings| {
                    settings.keyboard_implementation = KeyboardImplementation::Tauri;
                });

                tauri_impl::init_shortcuts(app);
            }
        }
    }
}

/// Register the cancel shortcut (called when recording starts)
pub fn register_cancel_shortcut(app: &AppHandle) {
    if portal_active(app) {
        return; // bound permanently, acted on only while recording
    }
    let settings = get_settings(app);
    match settings.keyboard_implementation {
        KeyboardImplementation::Tauri => tauri_impl::register_cancel_shortcut(app),
        KeyboardImplementation::Native => native_keys::register_cancel_shortcut(app),
    }
}

/// Unregister the cancel shortcut (called when recording stops)
pub fn unregister_cancel_shortcut(app: &AppHandle) {
    if portal_active(app) {
        return;
    }
    let settings = get_settings(app);
    match settings.keyboard_implementation {
        KeyboardImplementation::Tauri => tauri_impl::unregister_cancel_shortcut(app),
        KeyboardImplementation::Native => native_keys::unregister_cancel_shortcut(app),
    }
}

/// Register a shortcut using the appropriate implementation
pub fn register_shortcut(app: &AppHandle, binding: ShortcutBinding) -> Result<(), String> {
    #[cfg(target_os = "linux")]
    if portal_active(app) {
        return portal::register_shortcut(app, binding);
    }
    let settings = get_settings(app);
    match settings.keyboard_implementation {
        KeyboardImplementation::Tauri => tauri_impl::register_shortcut(app, binding),
        KeyboardImplementation::Native => native_keys::register_shortcut(app, binding),
    }
}

/// Unregister a shortcut using the appropriate implementation
pub fn unregister_shortcut(app: &AppHandle, binding: ShortcutBinding) -> Result<(), String> {
    #[cfg(target_os = "linux")]
    if portal_active(app) {
        return portal::unregister_shortcut(app, binding);
    }
    let settings = get_settings(app);
    match settings.keyboard_implementation {
        KeyboardImplementation::Tauri => tauri_impl::unregister_shortcut(app, binding),
        KeyboardImplementation::Native => native_keys::unregister_shortcut(app, binding),
    }
}

/// `raw` without the side of its modifiers: `ctrl_left+m` → `ctrl+m`.
///
/// The native backend records which Ctrl, Option, … was pressed. The Tauri and
/// portal backends cannot tell the sides apart and reject such names, which
/// left a shortcut dead after switching (or falling back) from the native one.
fn without_modifier_sides(raw: &str) -> String {
    raw.split('+')
        .map(|part| {
            let part = part.trim();
            let lower = part.to_ascii_lowercase();
            lower
                .strip_suffix("_left")
                .or_else(|| lower.strip_suffix("_right"))
                .filter(|base| {
                    matches!(
                        *base,
                        "ctrl"
                            | "control"
                            | "shift"
                            | "alt"
                            | "option"
                            | "opt"
                            | "meta"
                            | "command"
                            | "cmd"
                            | "super"
                            | "win"
                            | "windows"
                    )
                })
                .map(|base| if base == "opt" { "option" } else { base })
                .unwrap_or(part)
                .to_string()
        })
        .collect::<Vec<_>>()
        .join("+")
}

/// Whether two shortcut strings name the same key combination for the Tauri
/// backend, which ignores modifier sides.
fn same_shortcut(a: &str, b: &str) -> bool {
    without_modifier_sides(a).eq_ignore_ascii_case(&without_modifier_sides(b))
}

/// Swap a binding's registered shortcut from `old` to `new` without a window
/// where neither works: the new one is registered first and the old one is
/// released only after that succeeded. On error the old shortcut is left (or
/// put back) in place.
fn replace_shortcut(
    app: &AppHandle,
    implementation: KeyboardImplementation,
    old: &ShortcutBinding,
    new: &ShortcutBinding,
) -> Result<(), String> {
    // The portal backend keys its desired set by binding id, so registering
    // the new binding already replaces the old one.
    #[cfg(target_os = "linux")]
    if portal_active(app) {
        return portal::register_shortcut(app, new.clone());
    }
    match implementation {
        // native keys tracks one hotkey per binding id and its register already
        // replaces atomically (new first, then the old one is released).
        KeyboardImplementation::Native => native_keys::register_shortcut(app, new.clone()),
        KeyboardImplementation::Tauri => {
            let had_old = !old.current_binding.trim().is_empty();
            if had_old && same_shortcut(&old.current_binding, &new.current_binding) {
                // Same keys: the plugin would reject the new one as a
                // duplicate of the old, so cycle it in place.
                let _ = tauri_impl::unregister_shortcut(app, old.clone());
                return tauri_impl::register_shortcut(app, new.clone()).inspect_err(|_| {
                    let _ = tauri_impl::register_shortcut(app, old.clone());
                });
            }
            tauri_impl::register_shortcut(app, new.clone())?;
            if had_old {
                // May legitimately fail when the binding was suspended for
                // editing; it is no longer registered either way.
                if let Err(e) = tauri_impl::unregister_shortcut(app, old.clone()) {
                    warn!("Previous shortcut was not registered: {}", e);
                }
            }
            Ok(())
        }
    }
}

// ============================================================================
// Binding Management Commands
// ============================================================================

#[derive(Serialize, Type)]
pub struct BindingResponse {
    success: bool,
    binding: Option<ShortcutBinding>,
    error: Option<String>,
}

#[tauri::command]
#[specta::specta]
pub fn change_binding(
    app: AppHandle,
    id: String,
    binding: String,
) -> Result<BindingResponse, String> {
    // Reject empty bindings — every shortcut should have a value
    if binding.trim().is_empty() {
        return Err("Binding cannot be empty".to_string());
    }

    let settings = settings::get_settings(&app);

    // Get the binding to modify, or create it from defaults if it doesn't exist
    let binding_to_modify = match settings.bindings.get(&id) {
        Some(binding) => binding.clone(),
        None => {
            // Try to get the default binding for this id
            let default_settings = settings::get_default_settings();
            match default_settings.bindings.get(&id) {
                Some(default_binding) => {
                    warn!(
                        "Binding '{}' not found in settings, creating from defaults",
                        id
                    );
                    default_binding.clone()
                }
                None => {
                    let error_msg = format!("Binding with id '{}' not found in defaults", id);
                    warn!("change_binding error: {}", error_msg);
                    return Ok(BindingResponse {
                        success: false,
                        binding: None,
                        error: Some(error_msg),
                    });
                }
            }
        }
    };

    // If this is the cancel binding, just update the settings and return
    // It's managed dynamically, so we don't register/unregister here
    if id == "cancel" {
        if let Some(mut b) = settings.bindings.get(&id).cloned() {
            b.current_binding = binding;
            let saved = b.clone();
            settings::update_settings(&app, |s| {
                s.bindings.insert(id.clone(), saved);
            });
            return Ok(BindingResponse {
                success: true,
                binding: Some(b),
                error: None,
            });
        }
    }

    // Validate BEFORE touching any registration, so a rejected key leaves the
    // working shortcut in place.
    #[cfg(target_os = "linux")]
    let validation = if portal_active(&app) {
        portal::validate_shortcut(&binding)
    } else {
        validate_shortcut_for_implementation(&binding, settings.keyboard_implementation)
    };
    #[cfg(not(target_os = "linux"))]
    let validation =
        validate_shortcut_for_implementation(&binding, settings.keyboard_implementation);
    if let Err(e) = validation {
        warn!("change_binding validation error: {}", e);
        return Err(e);
    }

    // Create an updated binding
    let mut updated_binding = binding_to_modify.clone();
    updated_binding.current_binding = binding;

    // Register the new shortcut, then release the old one. On failure the old
    // one is still (or again) registered.
    if let Err(e) = replace_shortcut(
        &app,
        settings.keyboard_implementation,
        &binding_to_modify,
        &updated_binding,
    ) {
        let error_msg = format!("Failed to register shortcut: {}", e);
        error!("change_binding error: {}", error_msg);
        return Ok(BindingResponse {
            success: false,
            binding: None,
            error: Some(error_msg),
        });
    }

    // Update the binding in the settings
    let saved = updated_binding.clone();
    settings::update_settings(&app, |s| {
        s.bindings.insert(id, saved);
    });

    // Return the updated binding
    Ok(BindingResponse {
        success: true,
        binding: Some(updated_binding),
        error: None,
    })
}

#[tauri::command]
#[specta::specta]
pub fn reset_binding(app: AppHandle, id: String) -> Result<BindingResponse, String> {
    let binding = settings::get_stored_binding(&app, &id);
    change_binding(app, id, binding.default_binding)
}

/// Temporarily unregister a binding while the user is editing it in the UI.
/// This avoids firing the action while keys are being recorded.
#[tauri::command]
#[specta::specta]
pub fn suspend_binding(app: AppHandle, id: String) -> Result<(), String> {
    if let Some(b) = settings::get_bindings(&app).get(&id).cloned() {
        if let Err(e) = unregister_shortcut(&app, b) {
            error!("suspend_binding error for id '{}': {}", id, e);
            return Err(e);
        }
    }
    Ok(())
}

/// Re-register the binding after the user has finished editing.
#[tauri::command]
#[specta::specta]
pub fn resume_binding(app: AppHandle, id: String) -> Result<(), String> {
    if let Some(b) = settings::get_bindings(&app).get(&id).cloned() {
        if let Err(e) = register_shortcut(&app, b) {
            error!("resume_binding error for id '{}': {}", id, e);
            return Err(e);
        }
    }
    Ok(())
}

// ============================================================================
// Keyboard Implementation Switching
// ============================================================================

/// Result of changing keyboard implementation
#[derive(Serialize, Type)]
pub struct ImplementationChangeResult {
    pub success: bool,
    /// List of binding IDs that were reset to defaults due to incompatibility
    pub reset_bindings: Vec<String>,
}

/// Change the keyboard implementation with runtime switching.
/// This will unregister all shortcuts from the old implementation,
/// validate shortcuts for the new implementation (resetting invalid ones to defaults),
/// and register them with the new implementation.
#[tauri::command]
#[specta::specta]
pub fn change_keyboard_implementation_setting(
    app: AppHandle,
    implementation: String,
) -> Result<ImplementationChangeResult, String> {
    if portal_active(&app) {
        return Err(
            "Shortcuts are managed by the system's GlobalShortcuts portal; \
             the keyboard implementation cannot be changed"
                .to_string(),
        );
    }

    let current_settings = settings::get_settings(&app);
    let current_impl = current_settings.keyboard_implementation;
    let new_impl = parse_keyboard_implementation(&implementation);

    // If same implementation, nothing to do
    if current_impl == new_impl {
        return Ok(ImplementationChangeResult {
            success: true,
            reset_bindings: vec![],
        });
    }

    info!(
        "Switching keyboard implementation from {:?} to {:?}",
        current_impl, new_impl
    );

    // Unregister all shortcuts from the current implementation
    unregister_all_shortcuts(&app, current_impl);

    // Update the setting
    settings::update_settings(&app, |settings| {
        settings.keyboard_implementation = new_impl;
    });

    // Initialize new implementation if needed (native keys need state)
    if new_impl == KeyboardImplementation::Native {
        if initialize_native_keys_with_rollback(&app)? {
            // Shortcuts already registered during init
            return Ok(ImplementationChangeResult {
                success: true,
                reset_bindings: vec![],
            });
        }
    }

    // Register all shortcuts with new implementation, resetting invalid ones
    let reset_bindings = register_all_shortcuts_for_implementation(&app, new_impl);

    // Emit event to notify frontend of the change
    let _ = app.emit(
        "settings-changed",
        serde_json::json!({
            "setting": "keyboard_implementation",
            "value": implementation,
            "reset_bindings": reset_bindings
        }),
    );

    info!("Keyboard implementation switched to {:?}", new_impl);

    Ok(ImplementationChangeResult {
        success: true,
        reset_bindings,
    })
}

/// Get the current keyboard implementation
#[tauri::command]
#[specta::specta]
pub fn get_keyboard_implementation(app: AppHandle) -> String {
    if portal_active(&app) {
        return "portal".to_string();
    }
    let settings = settings::get_settings(&app);
    match settings.keyboard_implementation {
        KeyboardImplementation::Tauri => "tauri".to_string(),
        KeyboardImplementation::Native => "native".to_string(),
    }
}

// ============================================================================
// XDG Portal (Wayland) status
// ============================================================================

/// State of the XDG GlobalShortcuts portal backend, for the shortcut settings UI.
#[derive(Serialize, Type, Clone, Default, Debug)]
pub struct PortalShortcutStatus {
    /// The portal backend is handling global shortcuts.
    pub active: bool,
    /// Binding id → trigger the desktop actually bound, as a human readable
    /// description (e.g. `"Ctrl+Space"`). Missing or empty while unassigned.
    pub triggers: std::collections::HashMap<String, String>,
    /// Last binding failure (e.g. the user dismissed the system dialog).
    pub error: Option<String>,
}

/// Whether global shortcuts are managed by the desktop portal, plus the
/// trigger it bound for each shortcut.
#[tauri::command]
#[specta::specta]
pub fn get_portal_shortcut_status(app: AppHandle) -> PortalShortcutStatus {
    #[cfg(target_os = "linux")]
    {
        portal::status(&app)
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = app;
        PortalShortcutStatus::default()
    }
}

/// Open the desktop's own shortcut settings for this app (portal backend only).
#[tauri::command]
#[specta::specta]
pub fn configure_portal_shortcuts(app: AppHandle) -> Result<(), String> {
    #[cfg(target_os = "linux")]
    {
        portal::configure(&app)
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = app;
        Err("Portal shortcuts are only available on Linux".to_string())
    }
}

// ============================================================================
// Validation Helpers
// ============================================================================

/// Validate a shortcut for a specific implementation
fn validate_shortcut_for_implementation(
    raw: &str,
    implementation: KeyboardImplementation,
) -> Result<(), String> {
    match implementation {
        KeyboardImplementation::Tauri => tauri_impl::validate_shortcut(raw),
        KeyboardImplementation::Native => native_keys::validate_shortcut(raw),
    }
}

/// Parse a keyboard implementation string into the enum
fn parse_keyboard_implementation(s: &str) -> KeyboardImplementation {
    match s {
        "tauri" => KeyboardImplementation::Tauri,
        "native" | "handy_keys" => KeyboardImplementation::Native,
        other => {
            warn!(
                "Invalid keyboard implementation '{}', defaulting to tauri",
                other
            );
            KeyboardImplementation::Tauri
        }
    }
}

/// Unregister all shortcuts for the current implementation
fn unregister_all_shortcuts(app: &AppHandle, implementation: KeyboardImplementation) {
    let bindings = settings::get_bindings(app);

    for (id, binding) in bindings {
        // Skip cancel shortcut as it's dynamically registered
        if id == "cancel" {
            continue;
        }
        // Skip opt-in bindings with no shortcut assigned (never registered).
        if binding.current_binding.trim().is_empty() {
            continue;
        }

        let result = match implementation {
            KeyboardImplementation::Tauri => tauri_impl::unregister_shortcut(app, binding),
            KeyboardImplementation::Native => native_keys::unregister_shortcut(app, binding),
        };

        if let Err(e) = result {
            warn!(
                "Failed to unregister shortcut '{}' during switch: {}",
                id, e
            );
        }
    }
}

/// Register all shortcuts for a specific implementation, validating and resetting invalid ones
fn register_all_shortcuts_for_implementation(
    app: &AppHandle,
    implementation: KeyboardImplementation,
) -> Vec<String> {
    let mut reset_bindings = Vec::new();
    let default_bindings = settings::get_default_settings().bindings;
    let mut current_settings = settings::get_settings(app);

    for (id, default_binding) in &default_bindings {
        // Skip cancel shortcut as it's dynamically registered
        if id == "cancel" {
            continue;
        }

        // Skip post-processing shortcut when the feature is disabled
        if id == "transcribe_with_post_process" && !current_settings.post_process_enabled {
            continue;
        }

        let mut binding = current_settings
            .bindings
            .get(id)
            .cloned()
            .unwrap_or_else(|| default_binding.clone());

        // Skip opt-in bindings with no shortcut assigned (e.g. toggle_meeting).
        if binding.current_binding.trim().is_empty() {
            continue;
        }

        // Validate the shortcut for the target implementation
        if let Err(e) =
            validate_shortcut_for_implementation(&binding.current_binding, implementation)
        {
            info!(
                "Shortcut '{}' ({}) is invalid for {:?}: {}. Resetting to default.",
                id, binding.current_binding, implementation, e
            );

            // Reset to default
            binding.current_binding = default_binding.current_binding.clone();
            current_settings
                .bindings
                .insert(id.clone(), binding.clone());
            reset_bindings.push(id.clone());
        }

        // Register with the appropriate implementation
        let result = match implementation {
            KeyboardImplementation::Tauri => tauri_impl::register_shortcut(app, binding),
            KeyboardImplementation::Native => native_keys::register_shortcut(app, binding),
        };

        if let Err(e) = result {
            error!(
                "Failed to register shortcut '{}' for {:?}: {}",
                id, implementation, e
            );
        }
    }

    // Save settings if any bindings were reset
    if !reset_bindings.is_empty() {
        settings::update_settings(app, |s| {
            for id in &reset_bindings {
                if let Some(binding) = current_settings.bindings.get(id) {
                    s.bindings.insert(id.clone(), binding.clone());
                }
            }
        });
    }

    reset_bindings
}

/// Initialize native keys if not already initialized, with rollback on failure
fn initialize_native_keys_with_rollback(app: &AppHandle) -> Result<bool, String> {
    if app.try_state::<native_keys::NativeKeysState>().is_some() {
        return Ok(false); // Already initialized, caller should continue
    }

    if let Err(e) = native_keys::init_shortcuts(app) {
        error!("Failed to initialize native keys: {}", e);
        // Rollback to Tauri
        settings::update_settings(app, |settings| {
            settings.keyboard_implementation = KeyboardImplementation::Tauri;
        });
        tauri_impl::init_shortcuts(app);
        return Err(format!(
            "Failed to initialize native keys: {}. Reverted to Tauri.",
            e
        ));
    }

    // init_shortcuts already registered shortcuts
    Ok(true)
}

// ============================================================================
// General Settings Commands
// ============================================================================

#[tauri::command]
#[specta::specta]
pub fn change_ptt_setting(app: AppHandle, enabled: bool) -> Result<(), String> {
    settings::update_settings(&app, |settings| {
        settings.push_to_talk = enabled;
    });
    Ok(())
}

#[tauri::command]
#[specta::specta]
pub fn change_audio_feedback_setting(app: AppHandle, enabled: bool) -> Result<(), String> {
    settings::update_settings(&app, |settings| {
        settings.audio_feedback = enabled;
    });
    Ok(())
}

#[tauri::command]
#[specta::specta]
pub fn change_audio_feedback_volume_setting(app: AppHandle, volume: f32) -> Result<(), String> {
    settings::update_settings(&app, |settings| {
        settings.audio_feedback_volume = volume;
    });
    Ok(())
}

#[tauri::command]
#[specta::specta]
pub fn change_sound_theme_setting(app: AppHandle, theme: String) -> Result<(), String> {
    settings::update_settings(&app, |settings| {
        let parsed = match theme.as_str() {
            "marimba" => SoundTheme::Marimba,
            "pop" => SoundTheme::Pop,
            "custom" => SoundTheme::Custom,
            other => {
                warn!("Invalid sound theme '{}', defaulting to marimba", other);
                SoundTheme::Marimba
            }
        };
        settings.sound_theme = parsed;
    });
    Ok(())
}

#[tauri::command]
#[specta::specta]
pub fn change_translate_to_english_setting(app: AppHandle, enabled: bool) -> Result<(), String> {
    settings::update_settings(&app, |settings| {
        settings.translate_to_english = enabled;
    });
    Ok(())
}

#[tauri::command]
#[specta::specta]
pub fn change_selected_language_setting(app: AppHandle, language: String) -> Result<(), String> {
    settings::update_settings(&app, |settings| {
        settings.selected_language = language;
    });
    Ok(())
}

#[tauri::command]
#[specta::specta]
pub fn change_openrouter_custom_model_setting(app: AppHandle, model: String) -> Result<(), String> {
    settings::update_settings(&app, |settings| {
        settings.openrouter_custom_model = model.trim().to_string();
    });
    Ok(())
}

#[tauri::command]
#[specta::specta]
pub fn change_overlay_position_setting(app: AppHandle, position: String) -> Result<(), String> {
    settings::update_settings(&app, |settings| {
        let parsed = match position.as_str() {
            "none" => OverlayPosition::None,
            "top" => OverlayPosition::Top,
            "bottom" => OverlayPosition::Bottom,
            other => {
                warn!("Invalid overlay position '{}', defaulting to bottom", other);
                OverlayPosition::Bottom
            }
        };
        settings.overlay_position = parsed;
    });

    // Update overlay position without recreating window
    crate::utils::update_overlay_position(&app);

    Ok(())
}

#[tauri::command]
#[specta::specta]
pub fn change_debug_mode_setting(app: AppHandle, enabled: bool) -> Result<(), String> {
    settings::update_settings(&app, |settings| {
        settings.debug_mode = enabled;
    });

    // Emit event to notify frontend of debug mode change
    let _ = app.emit(
        "settings-changed",
        serde_json::json!({
            "setting": "debug_mode",
            "value": enabled
        }),
    );

    Ok(())
}

#[tauri::command]
#[specta::specta]
pub fn change_start_hidden_setting(app: AppHandle, enabled: bool) -> Result<(), String> {
    settings::update_settings(&app, |settings| {
        settings.start_hidden = enabled;
    });

    // Notify frontend
    let _ = app.emit(
        "settings-changed",
        serde_json::json!({
            "setting": "start_hidden",
            "value": enabled
        }),
    );

    Ok(())
}

#[tauri::command]
#[specta::specta]
pub fn change_autostart_setting(app: AppHandle, enabled: bool) -> Result<(), String> {
    settings::update_settings(&app, |settings| {
        settings.autostart_enabled = enabled;
    });

    // Apply the autostart setting immediately
    let autostart_manager = app.autolaunch();
    if enabled {
        let _ = autostart_manager.enable();
    } else {
        let _ = autostart_manager.disable();
    }

    // Notify frontend
    let _ = app.emit(
        "settings-changed",
        serde_json::json!({
            "setting": "autostart_enabled",
            "value": enabled
        }),
    );

    Ok(())
}

#[tauri::command]
#[specta::specta]
pub fn change_update_checks_setting(app: AppHandle, enabled: bool) -> Result<(), String> {
    settings::update_settings(&app, |settings| {
        settings.update_checks_enabled = enabled;
    });

    let _ = app.emit(
        "settings-changed",
        serde_json::json!({
            "setting": "update_checks_enabled",
            "value": enabled
        }),
    );

    Ok(())
}

#[tauri::command]
#[specta::specta]
pub fn update_custom_words(app: AppHandle, words: Vec<String>) -> Result<(), String> {
    settings::update_settings(&app, |settings| {
        settings.custom_words = words;
    });
    Ok(())
}

/// Do not suggest `term` for the dictionary again.
#[tauri::command]
#[specta::specta]
pub fn dismiss_term_suggestion(app: AppHandle, term: String) -> Result<(), String> {
    settings::update_settings(&app, |settings| settings.dismissed_terms.push(term));
    Ok(())
}

#[tauri::command]
#[specta::specta]
pub fn update_word_replacements(
    app: AppHandle,
    replacements: Vec<crate::audio_toolkit::WordReplacement>,
) -> Result<(), String> {
    settings::update_settings(&app, |settings| {
        settings.word_replacements = replacements;
    });
    Ok(())
}

#[tauri::command]
#[specta::specta]
pub fn change_word_correction_threshold_setting(
    app: AppHandle,
    threshold: f64,
) -> Result<(), String> {
    settings::update_settings(&app, |settings| {
        settings.word_correction_threshold = threshold;
    });
    Ok(())
}

#[tauri::command]
#[specta::specta]
pub fn change_extra_recording_buffer_setting(app: AppHandle, ms: u64) -> Result<(), String> {
    settings::update_settings(&app, |settings| {
        settings.extra_recording_buffer_ms = ms;
    });
    Ok(())
}

#[tauri::command]
#[specta::specta]
pub fn change_meeting_auto_summarize_setting(app: AppHandle, enabled: bool) -> Result<(), String> {
    settings::update_settings(&app, |settings| {
        settings.meeting_auto_summarize = enabled;
    });
    Ok(())
}

/// What runs meeting summaries, titles and "Ask this meeting".
#[tauri::command]
#[specta::specta]
pub fn change_meeting_ai_engine_setting(
    app: AppHandle,
    engine: crate::settings::MeetingAiEngine,
) -> Result<(), String> {
    settings::update_settings(&app, |settings| {
        settings.meeting_ai_engine = engine;
    });
    Ok(())
}

/// The model a CLI meeting AI engine runs (`""` = the CLI's own default).
#[tauri::command]
#[specta::specta]
pub fn change_meeting_ai_model_setting(
    app: AppHandle,
    engine: crate::settings::MeetingAiEngine,
    model: String,
) -> Result<(), String> {
    if engine == crate::settings::MeetingAiEngine::Llm {
        return Err("The AI provider's model is chosen in Settings → AI.".to_string());
    }
    let model = model.trim().to_string();
    settings::update_settings(&app, |settings| {
        if model.is_empty() {
            settings.meeting_ai_models.remove(engine.id());
        } else {
            settings
                .meeting_ai_models
                .insert(engine.id().to_string(), model);
        }
    });
    Ok(())
}

/// Meeting mode: pick the Gemini Live mode — `"off"`, `"translate"` or
/// `"transcribe"`. Rejects anything else rather than persisting a value the
/// backend would silently read as "off".
#[tauri::command]
#[specta::specta]
pub fn change_meeting_live_mode_setting(app: AppHandle, mode: String) -> Result<(), String> {
    let mode = mode.trim().to_lowercase();
    if !matches!(mode.as_str(), "off" | "translate" | "transcribe") {
        return Err(format!("Unknown live mode: {}", mode));
    }
    settings::update_settings(&app, |settings| {
        settings.meeting_live_mode = mode;
    });
    Ok(())
}

/// Meeting mode: run the on-stop finalize pass through Gemini batch
/// transcription (speaker attribution) instead of local Whisper windows.

/// Meeting mode: tell speakers apart. Turning it on fetches the on-device
/// speaker model in the background when it is missing.
#[tauri::command]
#[specta::specta]
pub fn change_meeting_identify_speakers_setting(
    app: AppHandle,
    enabled: bool,
) -> Result<(), String> {
    settings::update_settings(&app, |settings| {
        settings.meeting_identify_speakers = enabled;
    });
    if enabled {
        crate::meeting::speaker_model::ensure_in_background(&app);
    }
    Ok(())
}

/// Meeting mode: cleaned-up ("smart") vs. verbatim Gemini transcription.
#[tauri::command]
#[specta::specta]
pub fn change_meeting_gemini_smart_setting(app: AppHandle, enabled: bool) -> Result<(), String> {
    settings::update_settings(&app, |settings| {
        settings.meeting_gemini_smart = enabled;
    });
    Ok(())
}

/// Meeting mode: show or hide the live subtitle strip.
#[tauri::command]
#[specta::specta]
pub fn change_meeting_subtitles_setting(app: AppHandle, enabled: bool) -> Result<(), String> {
    settings::update_settings(&app, |settings| {
        settings.meeting_subtitles = enabled;
    });
    let handle = app.clone();
    app.run_on_main_thread(move || crate::subtitle_overlay::create_if_enabled(&handle))
        .map_err(|e| e.to_string())
}

/// Meeting mode: the language meetings are transcribed in, or "auto" to
/// detect it per segment. Empty means "auto".
#[tauri::command]
#[specta::specta]
pub fn change_meeting_language_setting(app: AppHandle, language: String) -> Result<(), String> {
    let language = match language.trim() {
        "" => "auto".to_string(),
        code => code.to_string(),
    };
    settings::update_settings(&app, |settings| {
        settings.meeting_language = language;
    });
    Ok(())
}

/// Meeting mode: set the BCP-47 language live translation translates INTO.
#[tauri::command]
#[specta::specta]
pub fn change_meeting_live_translate_target_setting(
    app: AppHandle,
    language: String,
) -> Result<(), String> {
    let language = language.trim().to_string();
    if language.is_empty() {
        return Err("Target language cannot be empty.".to_string());
    }
    settings::update_settings(&app, |settings| {
        settings.meeting_live_translate_target = language;
    });
    Ok(())
}

/// Meeting mode: choose which model transcribes meetings. An empty string
/// means "follow the dictation model", which is the default.
///
/// Rejects unknown ids so a typo cannot leave meetings pointing at a model that
/// does not exist — the live pass would then fail on every segment with nothing
/// on screen explaining why.
#[tauri::command]
#[specta::specta]
pub fn change_meeting_selected_model_setting(
    app: AppHandle,
    model_id: String,
) -> Result<(), String> {
    use tauri::Manager;

    let model_id = model_id.trim().to_string();
    if !model_id.is_empty() {
        let known = app
            .try_state::<std::sync::Arc<crate::managers::model::ModelManager>>()
            .and_then(|mm| mm.get_model_info(&model_id))
            .is_some();
        if !known {
            return Err(format!("Unknown model: {model_id}"));
        }
    }

    settings::update_settings(&app, |settings| {
        settings.meeting_selected_model = model_id;
    });
    Ok(())
}

/// Store the Gemini API key used by every Gemini meeting path. An empty
/// string clears it.
#[tauri::command]
#[specta::specta]
pub fn change_gemini_api_key_setting(app: AppHandle, api_key: String) -> Result<(), String> {
    settings::update_settings(&app, |settings| {
        settings.gemini_api_key = api_key.trim().to_string();
    });
    Ok(())
}

#[tauri::command]
#[specta::specta]
pub fn change_meeting_auto_detect_setting(app: AppHandle, enabled: bool) -> Result<(), String> {
    settings::update_settings(&app, |settings| {
        settings.meeting_auto_detect = enabled;
    });
    Ok(())
}

#[tauri::command]
#[specta::specta]
pub fn change_meeting_calendar_names_setting(app: AppHandle, enabled: bool) -> Result<(), String> {
    settings::update_settings(&app, |settings| {
        settings.meeting_calendar_names = enabled;
    });
    Ok(())
}

/// Set (or clear, with an empty string) the folder completed meetings are
/// copied to as Markdown. Existing meetings are not back-filled.
#[tauri::command]
#[specta::specta]
pub fn change_meeting_export_dir_setting(app: AppHandle, dir: String) -> Result<(), String> {
    let dir = dir.trim().to_string();
    if !dir.is_empty() && !std::path::Path::new(&dir).is_dir() {
        return Err(format!("Folder not found: {}", dir));
    }
    settings::update_settings(&app, |settings| {
        settings.meeting_export_dir = dir;
    });
    Ok(())
}

#[tauri::command]
#[specta::specta]
pub fn change_meeting_auto_end_setting(app: AppHandle, enabled: bool) -> Result<(), String> {
    settings::update_settings(&app, |settings| {
        settings.meeting_auto_end = enabled;
    });
    Ok(())
}

#[tauri::command]
#[specta::specta]
pub fn change_meeting_silence_timeout_setting(app: AppHandle, secs: u32) -> Result<(), String> {
    settings::update_settings(&app, |settings| {
        // Clamp to a sane range: below ~30s normal conversation pauses would
        // trigger the prompt constantly.
        settings.meeting_silence_timeout_secs = secs.clamp(30, 3600);
    });
    Ok(())
}

#[tauri::command]
#[specta::specta]
pub fn change_meeting_auto_end_grace_setting(app: AppHandle, secs: u32) -> Result<(), String> {
    settings::update_settings(&app, |settings| {
        settings.meeting_auto_end_grace_secs = secs.clamp(10, 600);
    });
    Ok(())
}

#[tauri::command]
#[specta::specta]
pub fn change_paste_method_setting(app: AppHandle, method: String) -> Result<(), String> {
    settings::update_settings(&app, |settings| {
        let parsed = match method.as_str() {
            "ctrl_v" => PasteMethod::CtrlV,
            "direct" => PasteMethod::Direct,
            "none" => PasteMethod::None,
            "shift_insert" => PasteMethod::ShiftInsert,
            "ctrl_shift_v" => PasteMethod::CtrlShiftV,
            "external_script" => PasteMethod::ExternalScript,
            other => {
                warn!("Invalid paste method '{}', defaulting to ctrl_v", other);
                PasteMethod::CtrlV
            }
        };
        settings.paste_method = parsed;
    });
    Ok(())
}

/// Delay (ms) between writing the clipboard and sending the paste keystroke.
/// Clamped to 0–2000 ms so a typo cannot stall every paste for minutes.
#[tauri::command]
#[specta::specta]
pub fn change_paste_delay_ms_setting(app: AppHandle, delay_ms: u64) -> Result<(), String> {
    settings::update_settings(&app, |settings| {
        settings.paste_delay_ms = delay_ms.min(2000);
    });
    Ok(())
}

#[tauri::command]
#[specta::specta]
pub fn get_available_typing_tools() -> Vec<String> {
    #[cfg(target_os = "linux")]
    {
        crate::clipboard::get_available_typing_tools()
    }
    #[cfg(not(target_os = "linux"))]
    {
        vec!["auto".to_string()]
    }
}

#[tauri::command]
#[specta::specta]
pub fn change_typing_tool_setting(app: AppHandle, tool: String) -> Result<(), String> {
    settings::update_settings(&app, |settings| {
        let parsed = match tool.as_str() {
            "auto" => TypingTool::Auto,
            "wtype" => TypingTool::Wtype,
            "kwtype" => TypingTool::Kwtype,
            "dotool" => TypingTool::Dotool,
            "ydotool" => TypingTool::Ydotool,
            "xdotool" => TypingTool::Xdotool,
            other => {
                warn!("Invalid typing tool '{}', defaulting to auto", other);
                TypingTool::Auto
            }
        };
        settings.typing_tool = parsed;
    });
    Ok(())
}

#[tauri::command]
#[specta::specta]
pub fn change_external_script_path_setting(
    app: AppHandle,
    path: Option<String>,
) -> Result<(), String> {
    settings::update_settings(&app, |settings| {
        settings.external_script_path = path;
    });
    Ok(())
}

#[tauri::command]
#[specta::specta]
pub fn change_clipboard_handling_setting(app: AppHandle, handling: String) -> Result<(), String> {
    settings::update_settings(&app, |settings| {
        let parsed = match handling.as_str() {
            "dont_modify" => ClipboardHandling::DontModify,
            "copy_to_clipboard" => ClipboardHandling::CopyToClipboard,
            other => {
                warn!(
                    "Invalid clipboard handling '{}', defaulting to dont_modify",
                    other
                );
                ClipboardHandling::DontModify
            }
        };
        settings.clipboard_handling = parsed;
    });
    Ok(())
}

#[tauri::command]
#[specta::specta]
pub fn change_auto_submit_setting(app: AppHandle, enabled: bool) -> Result<(), String> {
    settings::update_settings(&app, |settings| {
        settings.auto_submit = enabled;
    });
    Ok(())
}

#[tauri::command]
#[specta::specta]
pub fn change_auto_submit_key_setting(app: AppHandle, key: String) -> Result<(), String> {
    settings::update_settings(&app, |settings| {
        let parsed = match key.as_str() {
            "enter" => AutoSubmitKey::Enter,
            "ctrl_enter" => AutoSubmitKey::CtrlEnter,
            "cmd_enter" => AutoSubmitKey::CmdEnter,
            other => {
                warn!("Invalid auto submit key '{}', defaulting to enter", other);
                AutoSubmitKey::Enter
            }
        };
        settings.auto_submit_key = parsed;
    });
    Ok(())
}

#[tauri::command]
#[specta::specta]
pub fn change_post_process_enabled_setting(app: AppHandle, enabled: bool) -> Result<(), String> {
    let binding = settings::update_settings(&app, |settings| {
        settings.post_process_enabled = enabled;
        settings
            .bindings
            .get("transcribe_with_post_process")
            .cloned()
    });

    // Register or unregister the post-processing shortcut
    if let Some(binding) = binding {
        if enabled {
            let _ = register_shortcut(&app, binding);
        } else {
            let _ = unregister_shortcut(&app, binding);
        }
    }

    Ok(())
}

#[tauri::command]
#[specta::specta]
pub fn change_experimental_enabled_setting(app: AppHandle, enabled: bool) -> Result<(), String> {
    settings::update_settings(&app, |settings| {
        settings.experimental_enabled = enabled;
    });
    Ok(())
}

#[tauri::command]
#[specta::specta]
pub fn change_post_process_base_url_setting(
    app: AppHandle,
    provider_id: String,
    base_url: String,
) -> Result<(), String> {
    settings::try_update_settings(&app, |settings| {
        let provider = settings
            .post_process_provider_mut(&provider_id)
            .ok_or_else(|| format!("Provider '{}' not found", provider_id))?;

        if provider.id != "custom" {
            return Err(format!(
                "Provider '{}' does not allow editing the base URL",
                provider.label
            ));
        }

        provider.base_url = base_url;
        Ok(())
    })
}

/// Generic helper to validate provider exists
fn validate_provider_exists(
    settings: &settings::AppSettings,
    provider_id: &str,
) -> Result<(), String> {
    if !settings
        .post_process_providers
        .iter()
        .any(|provider| provider.id == provider_id)
    {
        return Err(format!("Provider '{}' not found", provider_id));
    }
    Ok(())
}

#[tauri::command]
#[specta::specta]
pub fn change_post_process_api_key_setting(
    app: AppHandle,
    provider_id: String,
    api_key: String,
) -> Result<(), String> {
    settings::try_update_settings(&app, |settings| {
        validate_provider_exists(settings, &provider_id)?;
        // Google's credential lives in `gemini_api_key` — transcription needs it
        // there too. Writing it into the map instead would create a second copy
        // that nothing reads back.
        if provider_id == settings::GOOGLE_PROVIDER_ID {
            settings.gemini_api_key = api_key.trim().to_string();
        } else {
            settings.post_process_api_keys.insert(provider_id, api_key);
        }
        Ok(())
    })
}

#[tauri::command]
#[specta::specta]
pub fn change_post_process_model_setting(
    app: AppHandle,
    provider_id: String,
    model: String,
) -> Result<(), String> {
    settings::try_update_settings(&app, |settings| {
        validate_provider_exists(settings, &provider_id)?;
        settings.post_process_models.insert(provider_id, model);
        Ok(())
    })
}

#[tauri::command]
#[specta::specta]
pub fn set_post_process_provider(app: AppHandle, provider_id: String) -> Result<(), String> {
    settings::try_update_settings(&app, |settings| {
        validate_provider_exists(settings, &provider_id)?;
        settings.post_process_provider_id = provider_id;
        Ok(())
    })
}

#[tauri::command]
#[specta::specta]
pub fn add_post_process_prompt(
    app: AppHandle,
    name: String,
    prompt: String,
) -> Result<LLMPrompt, String> {
    let new_prompt = settings::update_settings(&app, |settings| {
        // Generate unique ID using timestamp and random component
        let id = format!("prompt_{}", chrono::Utc::now().timestamp_millis());

        let new_prompt = LLMPrompt {
            id: id.clone(),
            name,
            prompt,
        };

        settings.post_process_prompts.push(new_prompt.clone());
        new_prompt
    });

    Ok(new_prompt)
}

#[tauri::command]
#[specta::specta]
pub fn update_post_process_prompt(
    app: AppHandle,
    id: String,
    name: String,
    prompt: String,
) -> Result<(), String> {
    settings::try_update_settings(&app, |settings| {
        let existing_prompt = settings
            .post_process_prompts
            .iter_mut()
            .find(|p| p.id == id)
            .ok_or_else(|| format!("Prompt with id '{}' not found", id))?;
        existing_prompt.name = name;
        existing_prompt.prompt = prompt;
        Ok(())
    })
}

#[tauri::command]
#[specta::specta]
pub fn delete_post_process_prompt(app: AppHandle, id: String) -> Result<(), String> {
    settings::try_update_settings(&app, |settings| {
        // Don't allow deleting the last prompt
        if settings.post_process_prompts.len() <= 1 {
            return Err("Cannot delete the last prompt".to_string());
        }

        // Find and remove the prompt
        let original_len = settings.post_process_prompts.len();
        settings.post_process_prompts.retain(|p| p.id != id);

        if settings.post_process_prompts.len() == original_len {
            return Err(format!("Prompt with id '{}' not found", id));
        }

        // If the deleted prompt was selected, select the first one or None
        if settings.post_process_selected_prompt_id.as_ref() == Some(&id) {
            settings.post_process_selected_prompt_id =
                settings.post_process_prompts.first().map(|p| p.id.clone());
        }
        Ok(())
    })
}

#[tauri::command]
#[specta::specta]
pub async fn fetch_post_process_models(
    app: AppHandle,
    provider_id: String,
) -> Result<Vec<String>, String> {
    let settings = settings::get_settings(&app);

    // Find the provider
    let provider = settings
        .post_process_providers
        .iter()
        .find(|p| p.id == provider_id)
        .ok_or_else(|| format!("Provider '{}' not found", provider_id))?;

    // A CLI lists the models of the account it is signed in to.
    if let Some(cli) = provider.agent_cli() {
        return crate::agent_cli::list_models(cli, true)
            .await
            .map(|models| models.into_iter().map(|m| m.id).collect());
    }

    if provider.id == APPLE_INTELLIGENCE_PROVIDER_ID {
        #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
        {
            return Ok(vec![APPLE_INTELLIGENCE_DEFAULT_MODEL_ID.to_string()]);
        }

        #[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
        {
            return Err("Apple Intelligence is only available on Apple silicon Macs running macOS 15 or later.".to_string());
        }
    }

    let api_key = settings.post_process_key_for(&provider_id);

    // Skip fetching if no API key for providers that typically need one
    if api_key.trim().is_empty() && provider.id != "custom" {
        return Err(format!(
            "API key is required for {}. Please add an API key to list available models.",
            provider.label
        ));
    }

    crate::llm_client::fetch_models(provider, api_key).await
}

#[tauri::command]
#[specta::specta]
pub fn set_post_process_selected_prompt(app: AppHandle, id: String) -> Result<(), String> {
    settings::try_update_settings(&app, |settings| {
        // Verify the prompt exists
        if !settings.post_process_prompts.iter().any(|p| p.id == id) {
            return Err(format!("Prompt with id '{}' not found", id));
        }

        settings.post_process_selected_prompt_id = Some(id);
        Ok(())
    })
}

#[tauri::command]
#[specta::specta]
pub fn change_mute_while_recording_setting(app: AppHandle, enabled: bool) -> Result<(), String> {
    settings::update_settings(&app, |settings| {
        settings.mute_while_recording = enabled;
    });
    Ok(())
}

#[tauri::command]
#[specta::specta]
pub fn change_append_trailing_space_setting(app: AppHandle, enabled: bool) -> Result<(), String> {
    settings::update_settings(&app, |settings| {
        settings.append_trailing_space = enabled;
    });
    Ok(())
}

#[tauri::command]
#[specta::specta]
pub fn change_lazy_stream_close_setting(app: AppHandle, enabled: bool) -> Result<(), String> {
    settings::update_settings(&app, |settings| {
        settings.lazy_stream_close = enabled;
    });
    Ok(())
}

#[tauri::command]
#[specta::specta]
pub fn change_app_language_setting(app: AppHandle, language: String) -> Result<(), String> {
    settings::update_settings(&app, |settings| {
        settings.app_language = language.clone();
    });

    // Refresh the tray menu with the new language
    tray::update_tray_menu(&app, &tray::TrayIconState::Idle, Some(&language));

    Ok(())
}

#[tauri::command]
#[specta::specta]
pub fn change_show_tray_icon_setting(app: AppHandle, enabled: bool) -> Result<(), String> {
    settings::update_settings(&app, |settings| {
        settings.show_tray_icon = enabled;
    });

    // Apply change immediately
    tray::set_tray_visibility(&app, enabled);

    Ok(())
}

/// Save accelerator settings, re-apply globals, and unload the model so it
/// reloads with the new backend on next transcription.
///
/// While a meeting owns the engine the unload is skipped: tearing the engine
/// out from under a live session would fail its next segment. The new backend
/// then takes effect the next time the model is loaded.
fn apply_and_reload_accelerator(app: &AppHandle, change: impl FnOnce(&mut settings::AppSettings)) {
    settings::update_settings(app, change);
    crate::managers::transcription::apply_accelerator_settings(app);

    let tm = app.state::<std::sync::Arc<crate::managers::transcription::TranscriptionManager>>();
    if tm.meeting_is_running() {
        info!("Accelerator changed during a meeting; it applies the next time the model loads");
        return;
    }
    if tm.is_model_loaded() {
        if let Err(e) = tm.unload_model() {
            log::warn!("Failed to unload model after accelerator change: {e}");
        }
    }
}

#[tauri::command]
#[specta::specta]
pub fn change_whisper_accelerator_setting(
    app: AppHandle,
    accelerator: settings::WhisperAcceleratorSetting,
) -> Result<(), String> {
    apply_and_reload_accelerator(&app, |s| s.whisper_accelerator = accelerator);
    Ok(())
}

#[tauri::command]
#[specta::specta]
pub fn change_ort_accelerator_setting(
    app: AppHandle,
    accelerator: settings::OrtAcceleratorSetting,
) -> Result<(), String> {
    apply_and_reload_accelerator(&app, |s| s.ort_accelerator = accelerator);
    Ok(())
}

/// Return which ORT accelerators are compiled into this build.
#[tauri::command]
#[specta::specta]
pub fn get_available_accelerators() -> crate::managers::transcription::AvailableAccelerators {
    crate::managers::transcription::get_available_accelerators()
}
