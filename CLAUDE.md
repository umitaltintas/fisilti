# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## Development Commands

**Prerequisites:** [Rust](https://rustup.rs/) (latest stable), [Bun](https://bun.sh/)

```bash
# Install dependencies
bun install

# Run in development mode
bun run tauri dev
# If cmake error on macOS:
CMAKE_POLICY_VERSION_MINIMUM=3.5 bun run tauri dev

# Build for production (ad-hoc signed; CI uses this)
bun run tauri build

# Build for LOCAL install (signs with the Developer ID identity in
# src-tauri/tauri.macsign.conf.json so macOS TCC permissions survive
# rebuilds — always prefer this when the build will be installed to
# /Applications)
bun run build:mac

# Same, plus Apple notarization (API key from ~/.fisilti-signing/notary.env)
bun run build:mac:release

# Linting and formatting (run before committing)
bun run lint              # ESLint for frontend
bun run lint:fix          # ESLint with auto-fix
bun run format            # Prettier + cargo fmt
bun run format:check      # Check formatting without changes
```

**Build speed:** dependencies are built without debug info
(`[profile.dev.package."*"]`) and release uses thin LTO. The slowest piece of a
clean Linux/Windows build is whisper.cpp's Vulkan shaders (needs `glslc`);
anything that changes its build-script inputs (profile flags, env) rebuilds it.

**Models:** The Silero VAD model (`src-tauri/resources/models/silero_vad_v4.onnx`) is
committed, so there is no model to download before `bun run tauri dev`.

## Architecture Overview

Fisilti is a cross-platform desktop speech-to-text app built with Tauri 2.x (Rust backend + React/TypeScript frontend).

### Backend Structure (src-tauri/src/)

- `lib.rs` - Main entry point, Tauri setup, manager initialization
- `managers/` - Core business logic:
  - `audio.rs` - Audio recording and device management
  - `model.rs` - Model downloading and management
  - `transcription.rs` - Speech-to-text processing pipeline
  - `history.rs` - Transcription history storage
- `audio_toolkit/` - Low-level audio processing:
  - `audio/` - Device enumeration, recording, resampling
  - `vad/` - Voice Activity Detection (Silero VAD)
- `commands/` - Tauri command handlers for frontend communication
- `shortcut.rs` - Global keyboard shortcut handling
- `settings.rs` - Application settings management

### Frontend Structure (src/)

- `App.tsx` - Main component with onboarding flow
- `components/settings/` - Settings UI (35+ files)
- `components/model-selector/` - Model management interface
- `components/onboarding/` - First-run experience
- `hooks/useSettings.ts`, `useModels.ts` - State management hooks
- `stores/settingsStore.ts` - Zustand store for settings
- `bindings.ts` - Auto-generated Tauri type bindings (via tauri-specta)
- `overlay/` - Recording overlay window code

### Key Patterns

**Manager Pattern:** Core functionality organized into managers (Audio, Model, Transcription) initialized at startup and managed via Tauri state.

**Command-Event Architecture:** Frontend → Backend via Tauri commands; Backend → Frontend via events.

**Pipeline Processing:** Audio → VAD → Whisper/Parakeet → Text output → Clipboard/Paste

**State Flow:** Zustand → Tauri Command → Rust State → Persistence (tauri-plugin-store)

**Settings writes:** go through `settings::update_settings(&app, |s| ..)` (or
`try_update_settings`), a re-entrant process-wide lock around read-modify-write.
Never `get_settings` + `write_settings`; two commands racing would drop one
change. Reading is lenient: one unparseable field resets only that field and
the raw blob is backed up to `settings_store.json.bak.<timestamp>`. Enum
variants with digits need explicit `#[serde(rename)]` (serde says `min2`,
specta would say `min_2`).

**Errors reach the user.** Dictation failures emit `dictation-error`
(`{ stage: transcription | paste | model_load | no_speech | recording,
message }`, `utils::emit_dictation_error`); the frontend toasts them. On the
frontend, specta commands return `{ status: "error" }` instead of throwing —
always check `result.status`; `settingsStore` rolls back only the failed key.

**Bindings:** `src/bindings.ts` is generated. Regenerate without launching the
app: `cd src-tauri && cargo test --lib export_typescript_bindings -- --ignored`.

## Internationalization (i18n)

All user-facing strings must use i18next translations. ESLint enforces this (no hardcoded strings in JSX).

**Adding new text:**

1. Add key to `src/i18n/locales/en/translation.json`
2. Use in component: `const { t } = useTranslation(); t('key.path')`

**File structure:**

```
src/i18n/
├── index.ts           # i18n setup
├── languages.ts       # Language metadata
└── locales/
    ├── en/translation.json  # English (source)
    ├── es/translation.json  # Spanish
    ├── fr/translation.json  # French
    └── vi/translation.json  # Vietnamese
```

## Code Style

**Rust:**

- Run `cargo fmt` and `cargo clippy` before committing
- Handle errors explicitly (avoid unwrap in production)
- Use descriptive names, add doc comments for public APIs

**TypeScript/React:**

- Strict TypeScript, avoid `any` types
- Functional components with hooks
- Tailwind CSS for styling
- Path aliases: `@/` → `./src/`

## Commit Guidelines

Use conventional commits:

- `feat:` new features
- `fix:` bug fixes
- `docs:` documentation
- `refactor:` code refactoring
- `chore:` maintenance

## CLI Parameters

Fisilti supports command-line parameters on all platforms for integration with scripts, window managers, and autostart configurations.

**Implementation files:**

- `src-tauri/src/cli.rs` - CLI argument definitions (clap derive)
- `src-tauri/src/main.rs` - Argument parsing before Tauri launch
- `src-tauri/src/lib.rs` - Applying CLI overrides (setup closure + single-instance callback)
- `src-tauri/src/signal_handle.rs` - `send_transcription_input()` reusable function

**Available flags:**

| Flag                     | Description                                                                        |
| ------------------------ | ---------------------------------------------------------------------------------- |
| `--toggle-transcription` | Toggle recording on/off on a running instance (via `tauri_plugin_single_instance`) |
| `--toggle-post-process`  | Toggle recording with post-processing on/off on a running instance                 |
| `--toggle-meeting`       | Start/stop a meeting session on a running instance                                 |
| `--fix-selection`        | Correct the text selected in the focused app, on a running instance                |
| `--cancel`               | Cancel the current operation on a running instance                                 |
| `--start-hidden`         | Launch without showing the main window (tray icon still visible)                   |
| `--no-tray`              | Launch without the system tray icon (closing window quits the app)                 |
| `--debug`                | Enable debug mode with verbose (Trace) logging                                     |

**Key design decisions:**

- CLI flags are runtime-only overrides — they do NOT modify persisted settings
- Remote control flags (`--toggle-transcription`, `--toggle-post-process`, `--toggle-meeting`, `--fix-selection`, `--cancel`) work by launching a second instance that sends its args to the running instance via `tauri_plugin_single_instance`, then exits
- `send_transcription_input()` in `signal_handle.rs` is shared between signal handlers and CLI to avoid code duplication
- `CliArgs` is stored in Tauri managed state (`.manage()`) so it's accessible in `on_window_event` and other handlers

## Meeting Auto-Detection (macOS, Linux, Windows)

Opt-in feature: detect when a meeting app starts using the microphone, prompt
to start a transcription session, and offer to end (then auto-end) the session
on prolonged silence or when the meeting app releases the mic.

**The live pass is the final transcript (local models).** Live segments are
VAD-cut at natural pauses (≤ 22 s, merged up to 30 s) and transcribed by the
meeting model with the finalize options (`transcribe_meeting_finalize`). When
the worker falls behind, segments go to the session's `LiveBacklog` instead
of being dropped; the worker drains it whenever it idles, failed segments are
kept for one retry, and `finalize_session` only finishes the backlog — stop
takes seconds, not a full re-read. Only an overflowing backlog (> 30 min of
audio) falls back to a full pass over the buffers, also with the meeting
model (there is no separate "final model" any more). Gemini
(batch or Live) and other cloud meeting models are unchanged.

**Session lifecycle:** each meeting is one `meeting/session.rs` `Session`
owned by the manager's slot; the slot is `Idle → Running → Finalizing → Idle`.
`Finalizing` (stop in progress) refuses start/import/recover and keeps
`is_active()` true, so dictation never swaps the engine mid-finalize. Delete,
discard, recover and retranscribe refuse the live/finalizing meeting id. The
manager is split into `capture.rs`, `finalize.rs`, `live.rs`, `exclusive.rs`,
`buffers.rs` (capture buffers live in `{app_data}/meeting_buffers`), `dsp.rs`,
`text.rs`, `summarize.rs`. Quitting mid-meeting flushes and leaves the row
recoverable (`MeetingManager::shutdown`, bounded ~6 s). The frontend mirrors
the session in `src/stores/meetingStore.ts` (initialised once in `main.tsx`,
driven by `meeting-session-changed`), so live notes autosave to the
in-progress row and survive navigation.

**Implementation files:**

- `src-tauri/src/meeting_detector.rs` - poll thread (3s cadence) + pure
  `DetectionSm` state machine + the auto-end grace-timer controller
- `src-tauri/src/meeting_prompt.rs` - the small always-on-top clickable prompt
  window (label `meeting_prompt`); React page in `src/meeting-prompt/`
- `src-tauri/src/meeting/manager.rs` - prolonged-silence tracking in the
  capture loop (`silence_anchor`, reset by speech frames from either VAD)
- Settings UI: the Meetings group of Settings → General
  (`src/components/settings/meeting/MeetingPreferences.tsx`); helpers in
  `src/lib/meeting.ts`

**Settings (`AppSettings`):** `meeting_auto_detect` (default false),
`meeting_auto_end` (default true), `meeting_silence_timeout_secs` (180),
`meeting_auto_end_grace_secs` (60).

**Key design decisions:**

- Detection uses **CoreAudio process objects** (macOS 14+, via `cidre`):
  `kAudioHardwarePropertyProcessObjectList` → per-process bundle id +
  `IsRunningInput`. A process from the allowlist in `MEETING_APPS`
  (dedicated apps + browsers, matched exact-or-dotted-prefix so helper
  subprocesses count) that is actively pulling mic input = "in a meeting".
  Our own PID is excluded (the capture tap makes Fisilti itself report input).
- Linux uses the PulseAudio/PipeWire recording streams (`audio/pulse.rs`,
  `LINUX_MEETING_APPS`). Windows reads the microphone privacy consent store
  (`HKCU\…\CapabilityAccessManager\ConsentStore\microphone`: an entry with
  `LastUsedTimeStop == 0` is recording now) in `audio/wasapi.rs`, matched by
  exe stem / Store package name against `WINDOWS_MEETING_APPS`.
- Meeting capture per platform (`cfg(meeting_capture)`, set in `build.rs`):
  CoreAudio tap (macOS), default sink monitor (Linux), WASAPI loopback on the
  default output (Windows, `audio/wasapi.rs`). Loopback delivers nothing while
  no app plays audio, so the Windows stream pads gaps > 200 ms with silence to
  stay real-time.
- Start prompt is debounced (2 polls ≈ 6s); dismissing snoozes until the
  signal clears; stopping a session while the app still holds the mic also
  snoozes (no instant re-prompt for the same meeting).
- The end prompt is armed once (generation counter guards the grace thread
  against stale timers); unanswered prompts auto-stop via the shared
  `stop_meeting_session` path so finalize/summary run normally.
- The prompt window is a plain focusable `WebviewWindowBuilder` window (NOT
  `tauri_nspanel` — the overlay is deliberately non-clickable, this one must
  accept clicks). A `meeting-prompt-ready` handshake re-emits the payload so
  the first show never races the page mount.
- Commands: `accept_meeting_prompt`, `dismiss_meeting_prompt`,
  `respond_meeting_auto_end`, `get_meeting_detection_status`. Events:
  `meeting-prompt-update`, `meeting-detection-changed`.
- Tray: "Open Fısıltı" opens the main window where it was left.

## Meeting Naming

New sessions are titled after the real meeting instead of the datetime
default, in priority order: calendar event in progress (EventKit, opt-in
`meeting_calendar_names` setting → Calendars TCC prompt) → the detected
meeting app's window/tab title (AX API; reuses the accessibility permission,
cleaned of product suffixes and rejected when generic, e.g. "Zoom Meeting" or
a bare Meet room code) → the existing LLM auto-title on stop → datetime.
Linux reads window captions from KWin (KDE only); Windows enumerates the
detected app's top-level windows (`wasapi::window_titles_for`). Neither has a
calendar source.

- `src-tauri/src/meeting_naming.rs` - `resolve_meeting_context` gathers a
  `MeetingContext` (calendar event with organizer/attendees/location/notes,
  meeting app name, cleaned window title) and the pure `clean_window_title`
  heuristics (unit-tested)
- `MeetingManager::resolve_session_title` runs on a background thread at
  start (2 attempts, 12s apart); the context is kept on the session
  (`Session::naming`) and its title names the in-progress row
- On stop, `maybe_auto_title` builds a `summarize::TitleContext` (labelled
  transcript, the naming context, notes, duration, the 15 most recent real
  titles for recurring-meeting consistency). With an API provider the
  explicit calendar/window name still wins and the AI only replaces the
  datetime default; with a CLI engine (`ai_decides_titles`) the AI makes the
  final call with the explicit name as a hint (also for imports, with the
  file name as a hint). A title the user typed during the meeting is never
  overwritten.
- The `meeting-title-update` event carries `{ id, title }` so the UI renames
  only the matching meeting
- Commands: `get_calendar_access_status`, `request_calendar_access`,
  `change_meeting_calendar_names_setting`. The toggle lives in the Meetings
  group of Settings → General (`MeetingPreferences.tsx`) and requests calendar access
  before persisting the setting

## Speaker Identification (on-device diarization)

One switch, `meeting_identify_speakers` (row "Identify speakers" in the
Meetings group, `meeting/IdentifySpeakersRow.tsx`; read from the old
`meeting_gemini_diarize` key via a serde alias). With Gemini as the meeting
model the batch pass diarizes; otherwise — and when Gemini returned no labels
(> 30 min) — an on-device speaker model labels the "others" segments as
`Speaker N` (the UI shows them in the UI language, `speakerName` in
`meeting/shared.tsx`, and only where the speaker changes). A meeting held on
headphones (`Session::headphones`, from the capture's output route) also
labels the mic segments `You` and, when the remote side is one voice, its
segments `Other` (`diarize::label_you_and_other`); on speakers the mic also
hears the remote side, so it stays unlabelled.

- `vendor/transcribe-rs/src/diarize/`: Kaldi fbank (`fbank.rs`, matches
  `torchaudio.compliance.kaldi.fbank` to 1e-5), ONNX speaker embedder
  (`embedder.rs`, sherpa-onnx layout), NN-chain average-linkage clustering +
  centroid merge (`cluster.rs`, `label_windows`), 10 ms voting → turns.
  Defaults (`DiarizeOptions`: AHC cut 0.4, centroid merge 0.6) were tuned
  jointly on AMI EN2002a-c (clean + Opus 20 kbps) and synthetic Turkish
  meetings built from Common Voice 17 tr (2–6 speakers, Opus): ~2.4 % of
  non-overlapped utterances ≥ 1 s get a wrong label. Merge 0.5 looked best
  on AMI alone but merged distinct Turkish speakers. Known limit: one person
  whose audio path changes (CV clips from several sessions) can be split into
  two labels. Harness: `diarize::eval::real_eval` (ignored test, needs wav +
  rttm + `.vad.u8`).
- `src-tauri/src/meeting/diarize.rs`: Silero speech regions, then
  `apply_turns` attributes each segment; a segment spanning a speaker change
  is split along the engine's timed pieces (`TranscriptSegment::pieces`, from
  `transcribe_meeting_timed`; memory only, never persisted), otherwise it gets
  the speaker with ≥ 70 % of it, or no label. One speaker → no labels; a
  "speaker" with < 15 s and < 5 % of the labelled speech → no label (noise
  clusters). `real_pipeline` (ignored) runs Whisper + diarization + labelling
  end to end against an RTTM (CV Turkish, 2–6 speakers: 99 %+ of the text on
  the right speaker); `real_meeting` on a saved meeting's mixed MP3 (not a
  fair test: the mix ducks the mic and carries echo).
- Runs at stop between finalize and persist (`label_session_speakers`,
  before `save_session_audio` deletes the system buffer), in recovery, and at
  the end of `transcribe_import` (imports and re-transcription, whose single
  source is the whole mix, so "you" becomes a speaker too).
- Model: WeSpeaker ResNet34-LM (`meeting/speaker_model.rs`, 26.5 MB,
  SHA-pinned, `{app_data}/models/speaker/`), downloaded in the background at
  startup / when the switch is turned on. Missing model = no labels, never a
  failed stop. CAM++ (3D-Speaker and WeSpeaker) scored worse on the harness.
  Commands: `get_speaker_model_status`, `download_speaker_model`; event
  `speaker-model-status`.

## Recording Import & Markdown Export (macOS)

**Import** turns a recording made elsewhere (phone voice memo, conference
recording) into a normal completed meeting.

- `src-tauri/src/meeting/import.rs` - symphonia decode → 16 kHz mono, the
  recording date (file tag → creation time → mtime − duration), and
  `title_from_path` (recorder default names like "New Recording 12" return
  `None` so the LLM auto-title runs instead). Opus is unsupported (no
  symphonia decoder).
- `MeetingManager::import_recording` reuses the finalize machinery: Gemini
  batch when Gemini is the meeting model (pieces ≤ 50 min, diarized only when
  the whole file fits the 30-min limit), else the local final model over
  `chunk_for_finalize` windows. The whole file is one source labelled
  `others`. Title and summary run inline, so the meeting opens complete.
- An import and a live meeting exclude each other (`importing` flag checked
  under the `state` lock); `is_active()` covers both so the engine stays put.
- Nothing is saved when transcription fails — the user still has the file.
- Commands: `import_meeting_recording`, `cancel_meeting_import`,
  `get_meeting_import_progress`, `get_supported_import_extensions`. Events:
  `meeting-import-progress`, `meeting-import-finished`. UI:
  `meeting/ImportRecording.tsx` (under the idle hero and atop History; file
  picker + window drag-and-drop).

**Re-transcription**: `MeetingManager::retranscribe_meeting(id)` runs the
same pipeline over a completed meeting's saved audio and replaces its
transcript in place (notes/title kept; summary regenerated when it had one;
a datetime placeholder title gets the LLM title). It shares the import's
exclusive slot (`run_exclusive`), progress/finished events and cancel. UI: the
`RetranscribePanel` in `MeetingDetail.tsx`, highlighted when the transcript
looks failed (empty, or < ~30 chars per minute). Interrupted (`recording`)
rows still go through Recover, which has the per-source buffers.

**Audio is MP3** (`audio_toolkit/mp3.rs`, LAME via `mp3lame-encoder`): the
saved playback copy at 48 kbps (`{id}.mp3`, ~22 MB/h) and every cloud upload
(OpenRouter `input_audio` format `mp3`, Gemini Files API `audio/mpeg`) at
64 kbps. Older 32-bit float `{id}.wav` files are converted once in the
background at startup (`convert_wav_audio_to_mp3`); deleting a meeting now
deletes its audio file too.

**Export**: `src-tauri/src/meeting/export.rs` renders Markdown with YAML front
matter (`fisilti_id`). With `meeting_export_dir` set, `MeetingManager::
export_markdown(id)` rewrites the meeting's file whenever it completes or its
title/summary/notes change; the previous file is found by date prefix +
`fisilti_id` and removed after a rename. Only `completed` rows are exported.

## App Structure (Information Architecture)

Apple-style: the sidebar holds only **content**, and all configuration lives
in one Settings view, like a macOS Settings window.

| Sidebar entry       | Page                                                |
| ------------------- | --------------------------------------------------- |
| Dictations          | `dictations/DictationsPage.tsx` (opens first)       |
| Meetings            | `meeting/MeetingSettings.tsx` (`MeetingsPage`)      |
| Dictionary          | `dictionary/DictionaryPage.tsx`                     |
| Settings (⌘/Ctrl+,) | `SettingsPage.tsx`: segmented General / Models / AI |

`App.tsx` owns `AppSection` + `SettingsTab`; `navigate-section` events are
mapped through `NAVIGATION_TARGETS` (old names like `models`, `meeting`,
`history`, `advanced` still work, so backend emits need no change).

**Meetings is one view, no tabs:** title + Import + Start in the header, the
meeting list below; while recording, `LiveSession` (live workspace only)
replaces the list; a meeting's detail opens on click, and the meeting that
just finished opens by itself after finalize.

**Rules to keep it from drifting back:**

- **Few settings on screen.** Settings → General shows only Dictation
  (shortcut, push-to-talk, microphone, feedback sound, paste method),
  Meetings (`MeetingPreferences part="general"`) and App (language,
  appearance, autostart). Everything else keeps its default and is listed
  only in the **Developer** group at the bottom of General, visible with
  `debug_mode` (⌘/Ctrl+Shift+D). Do not add a row to the visible groups
  unless most users need to change it.
- **One home per setting.** Model-specific options (language, translate, API
  keys, the Gemini meeting options via `MeetingPreferences part="gemini"`,
  shown only when Gemini is in use) live on Models.
- **One set of primitives.** `SettingsGroup` + `SettingContainer` /
  `ToggleSwitch` / `Dropdown`; tabs are `ui/SegmentedControl.tsx`, search is
  `ui/SearchField.tsx`. No serif type: tokens in `theme.css` are macOS neutral
  greys with the purple only as the accent.
- **One typeface.** `lib/typography.ts` is the first import of every window:
  it loads `fonts.css` (Inter, bundled; macOS keeps San Francisco) and sets
  `data-platform`. Use `var(--font-app)`, never a font list.
- **One mark.** The app, tray and in-app icons are the same "f" whose bar
  trails off as sound. Never edit the PNGs: change
  `scripts/generate-icons.py` (needs `rsvg-convert`, ImageMagick and a Mac
  for the `.icns`) and `components/icons/FisiltiMark.tsx` together.
- **Turkish copy says "sen"**, calls the action "yazıya dökmek", a meeting's
  text "döküm" and a dictation "dikte". No "transkripsiyon", no "siz".

The catalogue is curated: `CURATED_MODEL_IDS` in `managers/model.rs` (Whisper
Large v3, Whisper Turbo, the Turkish models below, Gemini batch + Live, and the
OpenRouter ASR models MAI-Transcribe 2 and Gemini 3.5 Transcribe). Every other built-in entry stays
defined but is listed only when it is custom, already on disk, or selected
(`prune_catalog`), so nobody loses a model they use. Add a model to the list
only if it is genuinely good for this user's languages (Turkish first).

The models list (`models/ModelsSettings.tsx`) renders the entries as compact
`ModelRow`s bucketed into Installed / Cloud / Multilingual / English only /
Specific languages. Only the first non-empty bucket is expanded. The search box
matches names, descriptions **and** supported languages, which is why there is
no separate language-filter dropdown.

**Model selection is two settings, one page.** `selected_model` drives
dictation; `meeting_selected_model` drives meetings and is empty by default,
meaning "follow the dictation model". Never read `selected_model` from a
meeting code path — go through `AppSettings::meeting_model_id()`, or the two
silently diverge (the loader warms one engine while metadata lookups describe
another). Both pickers live on the Models page: the big list sets the
dictation model, `models/MeetingModelPanel.tsx` sets the meeting one.

**Qwen3-ASR 1.7B** (`EngineType::Qwen3Asr`, id `qwen3-asr-1.7b`, not in the
curated list: weak on Turkish) is a speech LLM run over ONNX by `vendor/transcribe-rs/src/onnx/qwen3_asr/` (Whisper
128-mel front end, encoder + token-embedding + KV-cached decoder graphs, greedy
decode). It uses the int8 export, which is unreliable past ~15 s, so audio is
cut at the quietest point into ≤ 15 s pieces. It is not a tarball: it is
downloaded file by file from a commit-pinned Hugging Face repo by
`managers/model/multi_file.rs` into `{filename}.partial/`, which is renamed
into place only when every file has passed its size/SHA-256 check. Add another
loose-file model by giving it a `RemoteSet` in `remote_set()`. End-to-end check:
`QWEN3_ASR_DIR=… QWEN3_ASR_WAV=a.wav[:lang] cargo test --release --features onnx
--lib qwen3_asr::tests::real_model -- --ignored --nocapture` (in the vendor crate).

**Turkish models** (compared Dec 2026; harness not in the repo). WER on 150
short Common Voice clips / 120 FLEURS / 120 broadcast clips, then the share of
English developer terms kept in 96 synthetic Turkish sentences:

| Model (engine)                  | Short | FLEURS | Broadcast | Terms |
| ------------------------------- | ----- | ------ | --------- | ----- |
| Bitig Large (Whisper)           | 6.0   | 5.8    | 11.1      | 46 %  |
| TurkMedSTT General (Whisper)    | 4.8   | 6.7    | 7.1       | 43 %  |
| mihu 66M v2 (`Zipformer`, CPU)  | 4.3   | 7.6    | 10.3      | 33 %  |
| TinyASR tr-az (`TinyAsr`, CPU)  | 5.6   | 9.1    | 11.3      | 53 %  |
| Whisper Large v3, for reference | 7.3   | 8.2    | 11.5      | –     |

Custom words as the Whisper prompt help Bitig (46 → 57 %) but make TurkMedSTT
drop punctuation and add stray words. `Zipformer` is
`vendor/transcribe-rs/src/onnx/zipformer/` (sherpa-onnx layout, modified beam
search). mihu's licence forbids redistribution (always download from its own
repo, `LICENSE` included) and requires "Powered by mihu" in the UI.

**TinyASR** (Telegram) is vendored in `vendor/tinyasr/`: engine and model are
Apache-2.0 since 2026-12-29, but the crates.io release is an older GPL-3.0
version (do not switch to it) and the git repo carries > 1 GB of models.

**Custom words in Turkish** go through `audio_toolkit/turkish_terms.rs` after
every engine, Whisper included: split the suffix off, compare the stem by
sound, put the suffix back ("github'a" → "GitHub'a"). Words in
`data/tr_words.txt` (Common Voice, CC0) are never replaced. On the 96 term
sentences with a 100-term list: TinyASR 53 → 77 %, mihu 33 → 65 %, Bitig with
the prompt 57 → 81 %; 5–6 of 390 ordinary sentences change. Other languages
use `apply_custom_words`. The AI edit gets the list too (`with_custom_words`).

**Streaming dictation (Gemini Live) is push-to-talk**: the server's activity
detection is off and the client sends `activityStart` / `activityEnd`. The end
must be sent before waiting for the text; the final text then arrives
0.3–0.4 s later (1.1 s after 75 s of speech). If audio was lost, the recording
goes through the batch path. Check: `real_dictation_live`.

**Never log dictated or meeting text**, only lengths. `Dictation timing:` in
the log says where the time after a key release went.

**Dictation is off while a meeting is running or finalizing**
(`meeting_in_progress` in `actions.rs`): a lost push-to-talk key-up used to
record minutes of meeting as one dictation and paste it into the focused app.

Only ONE engine is resident at a time, so `initiate_model_load_for` swaps
whenever the resident model is not the requested one, and the dictation
entry point `initiate_model_load` no-ops entirely while a meeting is running —
the meeting owns the engine for its duration.

Cloud engines are `EngineType::is_cloud()`: OpenRouter (chat + ASR, keyed by
`post_process_api_keys["openrouter"]`) and Gemini (direct to Google, keyed by
`gemini_api_key`). Adding a cloud engine means adding it to `is_cloud()` — that
one predicate drives download status, deletion, local paths, idle-unload
exemption and tray grouping. On the frontend use `lib/utils/model.ts`
(`isCloudModel` / `cloudProviderOf`), never an inline `engine_type ===` check.

**Cloud ASR choice (OpenRouter).** All 29 OpenRouter STT models were scored on
a 14-minute Turkish TEDx talk against its human subtitles (Nov 2026; harness
not in the repo): Gemini 3.5 Transcribe 4.3 % WER (~$0.35/h), MAI-Transcribe
2 5.1 % (~$0.10/h, 14 min in ~6 s), Scribe v2 / GPT Transcribe ~5 %, hosted
Whisper large-v3 8.0 %, Nemotron 3.5 Transcribe 12–13.5 % (defined, not
curated). gpt-4o-transcribe truncates long single requests and Chirp 3 takes
≤ 60 s, which the client's 60 s chunking already handles.

Per-model capabilities live in `cloud_transcription.rs` as slug-prefix lists,
checked against the live API: `SEGMENT_MODELS` (`asr_reports_segments`) get
`verbose_json` with word timestamps; segments longer than 20 s (most
providers return one per request) are rebuilt from the words into
sentence-sized pieces, which become the meeting `pieces` for on-device
speaker labelling. `KEYTERM_MODELS` get the custom words as `keyterms`,
except Gemini 3.5 Transcribe when timestamps are wanted
(`KEYTERMS_WITHOUT_TIMESTAMPS`: it rejects the combination). A segment model
as the meeting model gets its finalize windows merged into ≤ 10 min pieces
(`merge_windows_for_cloud`; a 20 s silence still splits) that the client
cuts into parallel 60 s requests, and each piece is regrouped into ~25 s
segments (`segments_from_pieces`). Real check: `CLOUD_ASR_MODEL=… CLOUD_ASR_WAV=…
OPENROUTER_API_KEY=… cargo test --lib real_cloud_asr -- --ignored --nocapture`.

**Choosing Gemini as the meeting model is the only switch for Gemini
transcription.** There is deliberately no "finalize with Gemini" toggle: it
used to exist alongside the model choice, which meant two Gemini paths of
different quality picked by a hidden boolean.
`MeetingManager::gemini_finalize_config` keys off the meeting model's engine
type and routes finalize through the per-source `finalize_via_gemini` (which
keeps you/others labels and can diarize) rather than the generic single-blob
cloud path. `meeting_gemini_finalize` survives in `AppSettings` only so
`migrate_gemini_finalize_to_meeting_model` can read it off existing installs;
nothing else may read it.

API keys have one home each: the **API keys** panel on the Models page
(`models/CloudKeysPanel.tsx`). No other page grows a key field — it links to
Models instead, via `emit("navigate-section", "models")` (`App.tsx` listens for
it). Meetings does this because Gemini Live needs the key even when the meeting
model is local; AI editing does it because Google and OpenRouter bill the same
account as the transcription engines.

Two credentials, two storage locations, and the mapping is
`lib/utils/model.ts`'s `keyHomeForProvider` on the frontend:

| Key        | Stored in                             | Post-processing provider |
| ---------- | ------------------------------------- | ------------------------ |
| OpenRouter | `post_process_api_keys["openrouter"]` | `openrouter`             |
| Gemini     | `gemini_api_key` (top level)          | `google`                 |

The Google provider deliberately has **no** entry in `post_process_api_keys`.
Reads go through `AppSettings::post_process_key_for`, which returns
`gemini_api_key` for `GOOGLE_PROVIDER_ID` and ignores the map; writes are
redirected the same way in `change_post_process_api_key_setting`; and
`migrate_google_post_process_key_into_gemini_key` folds away entries left by
older builds. Two copies of one credential means whichever was edited last
silently decides whether the feature works, with nothing on screen saying which
won — do not reintroduce a per-provider Google key "for separate billing".

Every key field anywhere is `PostProcessingSettingsApi/ApiKeyField` — a
password input with draft-then-commit-on-blur. Do not hand-roll a second key
control (an earlier `CloudKeysPanel` mixed a bound field with a write-only one
that showed its state in the placeholder; they read as unrelated widgets).

Meeting settings are one component, `meeting/MeetingPreferences.tsx`, in two
parts: `part="general"` (shortcut, auto-summarize, calendar names, automatic
detection / auto-end, export folder) on Settings → General, and
`part="gemini"` (live mode, subtitles, diarize, smart) on Models, rendered
only when Gemini is in use. The general part renders a spacer until settings
load so the page does not jump.

## Coding-agent CLIs as AI providers (Claude Code, Codex)

`src-tauri/src/agent_cli.rs` runs an installed Claude Code / Codex CLI as a
one-shot text model; it is the only place that spawns them. Both AI
post-processing and the meeting AI treat a CLI like any other provider:

- **One mapping.** `AgentCli` serializes as its id (`"claude_code"`,
  `"codex"`), the same string used as the post-processing provider id and the
  `meeting_ai_engine` value. `PostProcessProvider::agent_cli()` and
  `MeetingAiEngine::agent_cli()` are the only ways to ask "is this a CLI";
  on the frontend, `lib/agentCli.ts` (`isAgentCli`, `CLI_NAMES`,
  `useAgentClis`, `meetingAiCli`). No inline id comparisons.
- **Providers.** Both CLIs are in `default_post_process_providers` on every
  platform (`base_url` `cli://…`, no key: `post_process_api_keys` never gets
  an entry). The AI tab lists them only when installed and shows the shared
  `components/settings/CliModelRow.tsx` instead of the key/URL fields.
  `post_process_models["claude_code"]` defaults to `sonnet`: as accurate as
  the CLI default on a sentence at about half the delay (~1 s per dictation);
  an empty value means the CLI's own default (hence no "Default" option where
  a preset exists).
- **Running.** Locked down because the input is other people's speech or the
  user's dictation: Claude `--tools "" --strict-mcp-config
--setting-sources ""` (the user's hooks/plugins never see the text; sign-in
  is unaffected), Codex `--sandbox read-only`, no saved session, an empty
  scratch cwd, input on stdin. Dictation wraps the text in
  `<transcription>` tags declared as data (dictating "write me a poem" gets
  cleaned up, not answered) with a 30 s timeout, then pastes the original;
  meeting tasks get 5 min. `locate` searches the usual install dirs and
  hands them to the child's `PATH` (a GUI app has a minimal `PATH`). A
  signed-out CLI gets a "run `claude` / `codex login`" message.
- **Models** come from the CLI itself (as in the Raycast CLI assistant):
  Claude Code answers an `initialize` control request on stream-json input
  with the plan's models (no model call), Codex has `codex debug models`;
  cached for an hour. Commands: `get_agent_clis`, `get_agent_cli_models`.
- End-to-end checks with a logged-in Claude Code:
  `cargo test --lib real_claude -- --ignored --nocapture`.

## Meeting AI (summary, title, Ask this meeting)

All three meeting AI tasks run on one engine, `meeting_ai_engine` (row
"Meeting AI" in the Meetings group of Settings → General, shown only when a
CLI is installed): `llm` (whatever the AI tab's provider is — which may
itself be a CLI, then with the AI tab's model), `claude_code` or `codex`
(with their own model, `meeting_ai_models`, keyed by engine id, empty = the
CLI's default), so dictation can stay fast while meetings use a stronger
model. Everything goes through `meeting/summarize.rs` (`resolve_meeting_ai` +
`complete`); do not call `llm_client` or `agent_cli` directly from a meeting
path or the engine choice is silently ignored. `SummaryLocationNote` reports
a CLI as cloud, and the AI tab's note says where meetings run when they do
not follow it.

The chat card (`meeting/MeetingChat.tsx`, state in `stores/meetingChatStore.ts`,
in memory only, keyed by meeting id) uses the stateless `ask_meeting` command,
which also answers for the running meeting from the live transcript so far
(`MeetingManager::live_meeting_snapshot`), so a chat started live continues in
the finished meeting's detail.

## Recording Overlay, Dictations and Dictionary

- **Overlay** (`overlay.rs`, `src/overlay/`): one pill for the whole
  dictation. `show-overlay` carries an `OverlayUpdate` (state `recording` |
  `transcribing` | `processing` | `done` | `error`), `overlay-text` the words
  so far (`settled` / `pending`). The page measures itself and calls
  `resize_recording_overlay`, because a transparent window still swallows
  clicks; on Linux the window keeps its size and only the clickable area
  changes. Buttons: `skip_ai_edit` (the cancel key does the same while the AI
  edit runs), `undo_last_dictation` (only when the text went in as one paste,
  not into a terminal, without auto-submit, and the same app still has the
  focus), `retry_last_insert`. A text that cannot be inserted is left on the
  clipboard.
- **Words while speaking**: Gemini Live sends its own; for every other model a
  second TinyASR instance listens along (`live_preview.rs`), only for Turkish
  and only when TinyASR is downloaded. It is display only and is unloaded
  2 minutes after the last dictation.
- **Dictations** store the target app (`focused_app.rs`), speech length and
  time to insertion. Search runs in Rust (`HistoryEntry::matches`) because
  SQLite does not fold "İ/ı".
- **Dictionary**: `custom_words` (terms, may have spaces) and
  `word_replacements` (exact phrase → text, `audio_toolkit/replacements.rs`,
  applied last to every dictation). The developer pack is
  `src/lib/developerTerms.ts`. The page and "Add to dictionary" on a
  dictation share `hooks/useDictionary.ts`.
- **Insert again** (`insert_dictation_again` → `actions::insert_again`): the
  main window hides, `focused_app::return_focus` waits for the app behind it to
  get the focus, then the text goes in like a dictation.
- **Term suggestions** (`audio_toolkit/term_suggestions.rs`): words the AI edit
  corrected to the same sound-alike term in ≥ 2 dictations. Only words that sound
  alike count, so rephrasing is not suggested. A dismissed one goes to
  `dismissed_terms` and never comes back.
- **TinyASR gets the terms while decoding** (`set_context_phrases`, score
  1.3): terms 53 → 79 %, with the corrector 86 %; ordinary sentences do not
  get worse (WER 7.84 → 7.62). A higher score hurts them (2.5: 8.16).

## Correcting Selected Text

A shortcut (`fix_selection`, unbound by default; Settings → General → Typing)
corrects the text selected in any app: missing Turkish letters, typos, endings,
the user's terms (`custom_words`). `src-tauri/src/text_fix.rs` with the Android
keyboard's engine, on this machine only.

- **Engine** (`engine/typing/src/text.rs`): `correct_text` types every word on a
  keyboard with real keys (`Tuning::real_keys`: letters left out, doubled or the
  wrong way round are likelier than the key beside). Code in backticks, paths,
  addresses and words with digits stay. `is_sure` is stricter than typing on the
  phone, because nobody looks at each word: no letter edits in unknown names or
  in short words that exist ("aws"), no apostrophe taken away, capitals written
  with care stay. In a text with Turkish letters a plain "s" is meant.
- **Measuring**: `SCORE=1 correct typing.bin [terms] < pairs.tsv` (typed, tab,
  meant). With no Turkish letters and a slip in every tenth word, wrong words go
  from 49 to 3.9 % (Common Voice); about 1 ms a word.
- **Reading the selection** (`clipboard::replace_selection`): Ctrl/Cmd+C, wait
  for the clipboard to change (its counter on macOS and Windows, a mark put there
  first on Linux), paste, give the old clipboard back. Never in a terminal, where
  Ctrl+C stops the program. Editors that copy the whole line without a selection
  are recognised (`COPY_THE_LINE`). It runs when the shortcut is let go and waits
  for held modifiers, or Cmd+C would become another shortcut.
- The overlay says how many words were corrected and offers "undo".

## First Run and Command Menu

- **First run** (`components/onboarding/`, one `OnboardingFrame`): permissions
  (macOS / Windows only) → language and model → a real dictation into a field
  on the page (`TryDictation`). Shortcuts are registered from the last step on.
  `PICKS` in `Onboarding.tsx` holds the suggested local models per language
  (Turkish: TinyASR first, because it runs anywhere). No cloud models here: they
  need a key first.
- **Command menu** (`components/CommandMenu.tsx`, Cmd/Ctrl+K or the sidebar's
  search): pages, actions, the always-visible settings, dictations and meetings.
  A result opens through a request in `dictationsStore` / `meetingStore` that the
  page takes. Add a new visible setting to its `SETTINGS` list. Cmd/Ctrl+1–3 open
  the pages.
- **Palette**: `src/theme.css`, shared by the main window and the meeting prompt.
  Overlay, subtitles and mascot are dark glass in both themes. No raw Tailwind
  colours (`red-500`, `neutral-200`); use the tokens.

## Desktop Mascot

Opt-in (`show_mascot`, toggle in the Developer group of Settings → General): a draggable character in
an always-on-top window that opens quick actions on click. `src-tauri/src/mascot.rs`

- `src/mascot/`. Every action reuses the tray's path (`mascot_action`). On
  macOS it is a **non-activating NSPanel that can never become key**, so a click
  does not take focus away from the app dictation pastes into. Do not replace it
  with a plain window. The window is 88×88 and only grows while the menu is open
  (`set_mascot_menu_open`): transparent areas still swallow clicks. After a drag
  the position is saved to `mascot_position` (debounced) and checked against the
  connected monitors at the next show. Dictation state reaches it through
  `dictation-state-changed`, which `tray::change_tray_icon` emits.

## Android App (android/, engine/)

A native keyboard: letters and dictation in one place. Kotlin, no web view;
the engines are Rust. No emoji panel (the user does not want one).

- **Crates.** `engine/` (`fisilti-engine`): TinyASR + `turkish_terms.rs`,
  shared with the site's demo (`site/engine`). `engine/typing/`
  (`fisilti-typing`): what the typed letters mean. `android/engine/`: JNI for
  both, built by Gradle's `cargoBuild<Variant>` (NDK 28.2, 16 KB pages).
- **Typing** (`engine/typing/src/lib.rs`): one beam search over a trie of
  Turkish and English words by their plain letters, so `calisiyorum` →
  "çalışıyorum" and there is no language to switch. Every tap counts for the
  keys around it. A stem may be followed by any Turkish ending that fits its
  vowels, English stems and the user's terms too ("commitlediğim",
  "GitHub'a"); an unknown word is left as typed. Costs are -ln p.
- **Wild fingers.** `Touch` learns from every written word how far this user
  lands from the keys and to which side, and is saved with the learned words;
  the decoder trusts the keys accordingly. With 21 / 35 / 46 % of the letters on
  the wrong key 94 / 92 / 88 % of everyday words are right (92 / 84 / 68 % with a
  fixed spread; `NOISE=0.35 / 0.45 / 0.55 evaluate`). `Tuning::aim` makes the hits count
  more against the words as the fingers get wilder; it changes nothing for tidy ones. Around the letters the word
  decides too (`KeyboardView.keyMeant`): `means_space` between the last row and
  the space bar, `means_letter` at the edge of backspace, shift inside a word is a
  letter. A space left out is found ("birsey" → "bir şey"), and one that was
  guessed is taken back when a real one follows. `SPACES=1 evaluate` measures it.
- **Second thought.** `finish` keeps the other readings of a word, and the next
  word may still change it (`second_thought`, `Tuning::again`): "tarım" + "saat" →
  "yarım saat"; backspace brings both back. With 21–35 % wrong keys it repairs
  0.4–0.8 % of all words and breaks a sixth as many; never a word the user chose.
- **`engine/typing/data/typing.bin`** comes from `data/build.py` (AOSP word
  lists, Apache 2.0; Tatoeba sentences, CC BY 2.0; word and pair counts of 47 M
  words of Turkish web pages, FineWeb-2, ODC-BY, made first by `data/web.py`).
  Android's Turkish list lacks everyday forms ("üç", "söylemedin"), which is why
  Tatoeba is in it; the web brought current web text from 85.8 to 92.4 % with 21 %
  wrong keys. New web words are taken only when they are not English, not two
  words ("birsey") and not a word without its marks. Names get their capital
  from `given.txt` (the commonest given names, Wikidata, CC0) unless the web
  mostly writes them small ("can", "barış"). An ending
  seen after one kind of stem is made for the others by the rules (`general` /
  `after`: "yapabilmeli" → "seçebilmeli"), and slips in the lists ("bilgisyar")
  count as such. No language model: Gemma 3 270M gave 1–1.5 points more for
  300 MB, and the user does not want one. After a
  change to either, run `evaluate typing.bin sentences.txt [terms]`: words
  right without Turkish letters / with a sloppy finger as well (Dec 2026):
  everyday sentences 99.0 / 96.6 %, Common Voice 98.8 / 95.8 %, web pages
  98.2 / 94.8 %, developer sentences 99.1 / 95.2 %, English 98.9 / 97.6 %
  (`AGAIN=2.5` counts the second thought too). 0.35 ms a key on a Galaxy A54.
- **Keyboard**: `KeyboardView` draws and follows fingers, `FisiltiKeyboard`
  decides. The word stays composing until a space or mark; backspace right
  after a correction restores what was typed and learns it. Hold the space bar
  to dictate, slide on it to move the cursor, tap the microphone to talk hands
  free; the gear on the strip opens the app at its settings. No learning in password fields or with
  `IME_FLAG_NO_PERSONALIZED_LEARNING`; learned words are in `noBackupFilesDir`.
- **Dictation** (`Dictation.kt`): TinyASR always shows the words while speaking;
  the chosen `SpeechModel` writes the final text, TinyASR again if a cloud model
  does not answer. A54: 6.5 s of speech in 0.35 s, mihu 1.5 s. The models are
  read straight out of the APK (`.bin`, stored uncompressed).
- **INTERNET** is only for downloading a model, for a cloud model and for the
  update check. Never send typed text anywhere, and never log typed or dictated
  text. Open connections with `connect()`: Android's own User-Agent names the
  phone.
- **Updates** (`Updates.kt`): once a day at most the app or the keyboard reads
  `docs/android.json` from the site (off with "Tell me about new versions"). A
  newer version shows as a dot on the gear and a card in the app; the browser
  downloads the APK.
- **Licences**: `python3 android/licenses.py` writes `assets/licenses.txt`, shown by
  `LicensesActivity`. Run it when a dependency changes.
- **Release**: raise `versionCode` / `versionName`, build, then
  `gh release create android-v<version> --prerelease --latest=false` with
  `Fisilti_<version>_android.apk` (never "latest": the desktop updater and the site
  read that one). After it, set `ANDROID` in `site/build.ts`, build and push the site.
- **Build**: `cd android && ./gradlew :app:assembleDebug` (phone + emulator) or
  `:app:assembleRelease` (phone; `-Pemulator` for x86_64). The model is
  downloaded once into `android/model/`. Release key:
  `~/.fisilti-signing/android.{jks,properties}`; an update signed with another
  key cannot be installed.
- **Testing without a microphone**: debug builds take
  `files/speech.pcm` (16 kHz, 16-bit) as the recording. mihu runs on phones
  only (no ONNX Runtime for x86_64 Android).

## Website (docs/, GitHub Pages)

- `bun site/build.ts` writes `docs/index.html` (Turkish) and `docs/en/index.html`
  from one template with both texts side by side. Never edit the HTML. Styles,
  the demo's script and its worker are hand-written in `docs/assets/`.
- **The live demo runs the app's engine**: `site/engine` is TinyASR plus
  `turkish_terms.rs` (the same source file as the app) as WebAssembly, built by
  `scripts/build-site-engine.sh` into two files: `relaxed` SIMD is a third
  faster, `simd` is for Safari. Rebuild after changing the vendored engine or
  the corrector. The 33 MB model comes from the same pinned Hugging Face commit
  as in the app and is kept in the browser's cache; audio never leaves the
  worker.
- The before / after sentences and the model table are measured results. Replace
  them only with new measurements.
- `scripts/site-shots.ts` makes the screenshots and link previews.
- Pushing `main` publishes the site, so it must not describe features that the
  latest release does not have.

## Debug Mode

Access debug features: `Cmd+Shift+D` (macOS) or `Ctrl+Shift+D` (Windows/Linux).
This reveals the "Developer" group at the bottom of Settings → General
(there is no separate Debug or Advanced section) and navigates there.

## Platform Notes

- **macOS**: Metal acceleration, accessibility permissions required
- **Windows**: Vulkan acceleration; release builds are unsigned unless
  `bundle.windows.signCommand` is configured. Cross-check from Linux without a
  Windows machine: `cargo install cargo-xwin`, then in `src-tauri`
  `DOCS_RS=1 cargo xwin check --target x86_64-pc-windows-msvc` (`DOCS_RS`
  skips the whisper.cpp/onnxruntime native builds; tauri-winres also needs an
  `llvm-rc` on PATH)
- **Linux**: OpenBLAS + Vulkan, overlay disabled by default. KDE Plasma 6 on
  Wayland is the main target:
  - Floating windows (recording overlay, subtitles, meeting prompt) go through
    `layer_shell::pin`. A normal Wayland window cannot be placed or kept on
    top, and it takes the keyboard focus from the app being dictated into.
    Give `pin` the size: GTK otherwise makes the surface 200×200.
  - Without `kwtype`/`dotool`/`ydotool`, "Direct" pastes through the
    RemoteDesktop portal (`portal_input.rs`), which also sends the auto-submit
    key: enigo only reaches X11 apps. `kwin.rs` asks KWin for the focused
    window, and terminals get Ctrl+Shift+V.
  - `APP_ID` (the GTK program name) must equal the identifier and the name of
    `linux/com.umitaltintas.fisilti.desktop`; KDE takes icons from that file.
    The visible launcher is generated from `linux/launcher.desktop.hbs`.
  - WebKitGTK runs with `WEBKIT_DMABUF_RENDERER_FORCE_SHM` (`main.rs`), not
    `WEBKIT_DISABLE_DMABUF_RENDERER`: with the latter, transparent windows
    show only the part that just changed.
  - Test without touching your session in a nested KWin with its own `HOME`
    and `XDG_RUNTIME_DIR`:
    `dbus-run-session -- kwin_wayland --virtual --exit-with-session script.sh`.
