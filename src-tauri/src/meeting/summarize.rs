// AI helpers for meetings: the summary ("meeting notes"), the auto-title and
// "Ask this meeting".
//
// All three run on the meeting AI engine (`meeting_ai_engine`): either the
// post-processing provider/model/API key configured for dictation (read-only —
// nothing here changes dictation behaviour) or an installed Claude Code /
// Codex CLI.

use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::AppHandle;

use crate::agent_cli::AgentCli;
use crate::meeting::store::MeetingRecord;
use crate::settings::MeetingAiEngine;

/// Default system prompt for summarizing a meeting transcript into notes.
///
/// Instructs the model to answer in the SAME language as the transcript (so a
/// Turkish transcript yields Turkish notes) and to produce a short summary,
/// key points, decisions, and action items.
pub(crate) const DEFAULT_MEETING_SUMMARY_PROMPT: &str = "You are an assistant that writes clear, concise meeting notes from a raw meeting transcript. \
Respond in the SAME LANGUAGE as the transcript (do not translate). \
Produce well-structured notes with the following sections, using the section names in the transcript's language:\n\
1. Summary - a short paragraph summarizing the meeting.\n\
2. Key discussion points - a bullet list of the main topics discussed.\n\
3. Decisions - a bullet list of decisions made (or note that none were made).\n\
4. Action items - a bullet list of follow-up tasks, with the responsible person if mentioned.\n\
Only use information present in the transcript. Do not invent details.";

/// Summarize a meeting `transcript` into notes using the default prompt.
pub(crate) async fn summarize_transcript(
    app: &AppHandle,
    transcript: &str,
    notes: Option<&str>,
) -> Result<String, String> {
    summarize_transcript_ext(app, transcript, None, notes).await
}

/// Extended summarization: resolves the system prompt from an optional
/// `template` (a configured template id, else treated as a raw custom prompt,
/// else the default), optionally appends the user's own `notes` as extra
/// context, and sends to the active LLM provider. Returns the generated notes.
pub(crate) async fn summarize_transcript_ext(
    app: &AppHandle,
    transcript: &str,
    template: Option<&str>,
    notes: Option<&str>,
) -> Result<String, String> {
    let settings = crate::settings::get_settings(app);
    let ai = resolve_meeting_ai(&settings)?;
    let system_prompt = resolve_system_prompt(&settings.meeting_summary_templates, template);
    let prompt = build_summary_prompt(&system_prompt, notes, transcript);

    match complete(&ai, prompt).await {
        Ok(content) => Ok(content),
        Err(e) => Err(format!("Failed to summarize meeting: {}", e)),
    }
}

/// Instructions for a CLI given a one-message task (summary, title): the task
/// itself is in the message; this keeps an agent from chatting around it.
const CLI_TASK_SYSTEM_PROMPT: &str =
    "Do exactly what the user's message asks and reply with only the requested text: \
no preamble, no closing remarks, nothing about yourself or your tools.";

/// What runs a meeting's AI tasks, resolved from the settings.
enum MeetingAi {
    Llm {
        provider: crate::settings::PostProcessProvider,
        model: String,
        api_key: String,
    },
    /// The CLI and its model (`None` = the CLI's default).
    Cli(AgentCli, Option<String>),
}

fn resolve_meeting_ai(settings: &crate::settings::AppSettings) -> Result<MeetingAi, String> {
    let model = || {
        settings
            .meeting_ai_models
            .get(settings.meeting_ai_engine.id())
            .map(|m| m.trim().to_string())
            .filter(|m| !m.is_empty())
    };
    match settings.meeting_ai_engine {
        MeetingAiEngine::ClaudeCode => Ok(MeetingAi::Cli(AgentCli::ClaudeCode, model())),
        MeetingAiEngine::Codex => Ok(MeetingAi::Cli(AgentCli::Codex, model())),
        MeetingAiEngine::Llm => {
            let (provider, model, api_key) = resolve_llm(settings)?;
            Ok(MeetingAi::Llm {
                provider,
                model,
                api_key,
            })
        }
    }
}

/// Run a one-message task and return the trimmed, non-empty reply.
async fn complete(ai: &MeetingAi, prompt: String) -> Result<String, String> {
    let reply = match ai {
        MeetingAi::Cli(cli, model) => {
            crate::agent_cli::ask(*cli, model.as_deref(), CLI_TASK_SYSTEM_PROMPT, &prompt).await?
        }
        MeetingAi::Llm {
            provider,
            model,
            api_key,
        } => crate::llm_client::send_chat_completion(provider, api_key.clone(), model, prompt)
            .await?
            .unwrap_or_default(),
    };
    let reply = reply.trim();
    if reply.is_empty() {
        Err("The AI returned an empty answer.".to_string())
    } else {
        Ok(reply.to_string())
    }
}

/// The active post-processing provider, its model and API key: the LLM the
/// summary and the meeting chat use.
fn resolve_llm(
    settings: &crate::settings::AppSettings,
) -> Result<(crate::settings::PostProcessProvider, String, String), String> {
    let provider = settings.active_post_process_provider().cloned().ok_or_else(|| {
        "No AI provider is configured. Set one up in Settings → AI (e.g. a local Ollama instance or an API key), or let Claude Code or Codex handle meetings in Settings → General.".to_string()
    })?;
    let model = settings
        .post_process_models
        .get(&provider.id)
        .cloned()
        .unwrap_or_default();
    if model.trim().is_empty() {
        return Err(format!(
            "No model is configured for provider '{}'. Choose a model in Settings and try again.",
            provider.id
        ));
    }
    let api_key = settings.post_process_key_for(&provider.id);
    Ok((provider, model, api_key))
}

/// System prompt for a summary: a configured template id → that template's
/// prompt; any other non-empty text → used as a custom prompt; else default.
fn resolve_system_prompt(
    templates: &[crate::settings::MeetingSummaryTemplate],
    template: Option<&str>,
) -> String {
    match template.map(str::trim).filter(|t| !t.is_empty()) {
        Some(sel) => templates
            .iter()
            .find(|t| t.id == sel)
            .map(|t| t.prompt.clone())
            .unwrap_or_else(|| sel.to_string()),
        None => DEFAULT_MEETING_SUMMARY_PROMPT.to_string(),
    }
}

/// Plain (non-structured) chat prompt: instructions, the user's own notes as
/// optional context, then the transcript.
fn build_summary_prompt(system_prompt: &str, notes: Option<&str>, transcript: &str) -> String {
    let notes_block = match notes.map(str::trim).filter(|n| !n.is_empty()) {
        Some(n) => format!(
            "\n\nThe user also provided their own notes. Treat them as additional context and \
incorporate them where relevant:\n{}",
            n
        ),
        None => String::new(),
    };
    format!(
        "{}{}\n\nTranscript:\n{}",
        system_prompt, notes_block, transcript
    )
}

/// Whether a "Ask this meeting" engine can be used on this machine.
#[derive(Clone, Debug, Serialize, Type)]
pub struct MeetingAiEngineStatus {
    pub engine: MeetingAiEngine,
    /// The AI provider is always listed as available; a CLI only when its
    /// command was found.
    pub available: bool,
}

/// Every chat engine and whether it can run here.
pub(crate) fn ai_engine_statuses() -> Vec<MeetingAiEngineStatus> {
    vec![
        MeetingAiEngineStatus {
            engine: MeetingAiEngine::Llm,
            available: true,
        },
        MeetingAiEngineStatus {
            engine: MeetingAiEngine::ClaudeCode,
            available: crate::agent_cli::locate(AgentCli::ClaudeCode).is_some(),
        },
        MeetingAiEngineStatus {
            engine: MeetingAiEngine::Codex,
            available: crate::agent_cli::locate(AgentCli::Codex).is_some(),
        },
    ]
}

/// One turn of a meeting chat, as the frontend keeps it.
#[derive(Clone, Debug, Serialize, Deserialize, Type)]
pub struct MeetingChatMessage {
    /// `"user"` or `"assistant"`; anything else is ignored.
    pub role: String,
    pub content: String,
}

/// How many chat turns are sent with each question.
pub(crate) const MAX_CHAT_HISTORY: usize = 20;

const MEETING_CHAT_PROMPT: &str = "You answer questions about one meeting, using only the meeting context below: \
its transcript, plus the user's own notes and the AI summary when present. \
Answer in the language of the user's question. Be concise and specific; say who said what when it helps. \
If the meeting does not cover the question, say so plainly instead of guessing. \
The transcript comes from speech recognition and may contain misheard words. You may use Markdown.";

/// The last `max` user/assistant turns, starting with a user turn (some
/// providers reject a conversation that opens with the assistant).
fn trim_history(messages: &[MeetingChatMessage], max: usize) -> Vec<MeetingChatMessage> {
    let known: Vec<&MeetingChatMessage> = messages
        .iter()
        .filter(|m| (m.role == "user" || m.role == "assistant") && !m.content.trim().is_empty())
        .collect();
    let start = known.len().saturating_sub(max);
    known[start..]
        .iter()
        .skip_while(|m| m.role != "user")
        .map(|m| (*m).clone())
        .collect()
}

/// System message for a meeting chat: instructions, then the meeting itself.
fn build_chat_context(record: &MeetingRecord, live: bool) -> String {
    let live_note = if live { LIVE_MEETING_NOTE } else { "" };
    format!(
        "{MEETING_CHAT_PROMPT}{live_note}\n\n{}",
        meeting_context(record)
    )
}

/// Added to the chat instructions while the meeting is still running.
const LIVE_MEETING_NOTE: &str =
    " This meeting is still in progress: the transcript runs up to now, and the last \
few seconds may not be transcribed yet. Answer from what has been said so far, and say so when \
the answer may still change.";

/// The meeting's title, date, the user's notes and summary when present, and
/// the full transcript.
fn meeting_context(record: &MeetingRecord) -> String {
    use chrono::{DateTime, Local};
    use std::fmt::Write as _;

    let mut out = format!("Meeting title: {}", record.title.trim());
    if let Some(dt) =
        DateTime::from_timestamp_millis(record.started_at).map(|d| d.with_timezone(&Local))
    {
        let _ = write!(out, "\nDate: {}", dt.format("%Y-%m-%d %H:%M"));
    }
    if let Some(notes) = record
        .notes
        .as_deref()
        .map(str::trim)
        .filter(|n| !n.is_empty())
    {
        let _ = write!(out, "\n\nThe user's own notes:\n{}", notes);
    }
    if let Some(summary) = record
        .summary
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let _ = write!(out, "\n\nAI summary of the meeting:\n{}", summary);
    }
    let _ = write!(
        out,
        "\n\nTranscript:\n{}",
        labeled_transcript(&record.segments, &record.transcript)
    );
    out
}

/// The whole chat as one prompt, for a CLI that takes a single message: the
/// meeting, the earlier turns, then the question. `history` ends with the
/// question (a user turn).
fn build_cli_prompt(record: &MeetingRecord, history: &[MeetingChatMessage]) -> String {
    use std::fmt::Write as _;

    let mut out = format!("<meeting>\n{}\n</meeting>", meeting_context(record));
    if let Some((question, earlier)) = history.split_last() {
        if !earlier.is_empty() {
            out.push_str("\n\n<conversation_so_far>");
            for m in earlier {
                let who = if m.role == "user" {
                    "User"
                } else {
                    "Assistant"
                };
                let _ = write!(out, "\n{who}: {}", m.content.trim());
            }
            out.push_str("\n</conversation_so_far>");
        }
        let _ = write!(out, "\n\nQuestion: {}", question.content.trim());
    }
    out
}

/// Answer the latest question in `messages` about `record`, with the earlier
/// turns as conversation history. Stateless: the caller keeps the chat.
pub(crate) async fn ask_meeting(
    app: &AppHandle,
    record: &MeetingRecord,
    messages: &[MeetingChatMessage],
    live: bool,
) -> Result<String, String> {
    let history = trim_history(messages, MAX_CHAT_HISTORY);
    if history.last().map(|m| m.role.as_str()) != Some("user") {
        return Err("There is no question to answer.".to_string());
    }
    let settings = crate::settings::get_settings(app);
    let (provider, model, api_key) = match resolve_meeting_ai(&settings)? {
        MeetingAi::Cli(cli, model) => {
            let prompt = build_cli_prompt(record, &history);
            let system = if live {
                format!("{MEETING_CHAT_PROMPT}{LIVE_MEETING_NOTE}")
            } else {
                MEETING_CHAT_PROMPT.to_string()
            };
            return crate::agent_cli::ask(cli, model.as_deref(), &system, &prompt).await;
        }
        MeetingAi::Llm {
            provider,
            model,
            api_key,
        } => (provider, model, api_key),
    };

    let mut chat = vec![crate::llm_client::ChatMessage {
        role: "system".to_string(),
        content: build_chat_context(record, live),
    }];
    chat.extend(history.into_iter().map(|m| crate::llm_client::ChatMessage {
        role: m.role,
        content: m.content,
    }));

    match crate::llm_client::send_chat_messages(&provider, api_key, &model, chat).await {
        Ok(Some(content)) if !content.trim().is_empty() => Ok(content.trim().to_string()),
        Ok(_) => Err("The LLM returned an empty answer.".to_string()),
        Err(e) => Err(format!("Failed to answer: {}", e)),
    }
}

/// Everything known about a meeting that can help name it. Only `transcript`
/// is required; the richer the rest, the better the title.
#[derive(Default)]
pub(crate) struct TitleContext<'a> {
    pub transcript: &'a str,
    /// Speaker-labelled segments; used instead of `transcript` when present.
    pub segments: &'a [crate::meeting::manager::TranscriptSegment],
    pub started_at_ms: Option<i64>,
    pub duration_ms: Option<i64>,
    /// Calendar event, meeting app and window title from when it started.
    pub naming: Option<&'a crate::meeting_naming::MeetingContext>,
    /// File name of an imported recording.
    pub file_name: Option<&'a str>,
    /// The title the meeting has now, when it is a real name (not the
    /// datetime placeholder).
    pub current_title: Option<&'a str>,
    pub notes: Option<&'a str>,
    pub summary: Option<&'a str>,
    /// Titles of the user's recent meetings, newest first, so a recurring
    /// meeting keeps its name and the naming style stays consistent.
    pub recent_titles: &'a [String],
}

/// Generate a short, human-readable title for a meeting with the meeting AI.
/// Returns a single-line title (no quotes / markdown). Errors if no AI is
/// available or the call fails — callers (auto-title) treat that as a
/// graceful fallback to the title the meeting already has.
pub(crate) async fn generate_title(
    app: &AppHandle,
    ctx: &TitleContext<'_>,
) -> Result<String, String> {
    let settings = crate::settings::get_settings(app);
    let ai = resolve_meeting_ai(&settings)?;
    // A CLI brings its own subscription and a long context window: give it the
    // whole meeting. An API provider bills per token, so it gets the opening.
    let transcript_budget = match ai {
        MeetingAi::Cli(..) => CLI_TITLE_TRANSCRIPT_CHARS,
        MeetingAi::Llm { .. } => LLM_TITLE_TRANSCRIPT_CHARS,
    };
    let prompt = title_prompt(ctx, transcript_budget);
    let content = complete(&ai, prompt)
        .await
        .map_err(|e| format!("Failed to generate title: {}", e))?;
    let title = clean_title(&content);
    if title.is_empty() {
        Err("The AI returned an empty title.".to_string())
    } else {
        Ok(title)
    }
}

/// Whether the meeting AI picks the final title even when the calendar or the
/// meeting window already named the meeting: true for a CLI engine (the user
/// chose a capable agent to run meetings), false for an API provider, where
/// the explicit name is kept and no tokens are spent.
pub(crate) fn ai_decides_titles(settings: &crate::settings::AppSettings) -> bool {
    settings.meeting_ai_engine != MeetingAiEngine::Llm
}

const CLI_TITLE_TRANSCRIPT_CHARS: usize = 120_000;
const LLM_TITLE_TRANSCRIPT_CHARS: usize = 4_000;

/// The transcript with a `[mm:ss] Speaker:` prefix per line when segments are
/// available (who said what helps both naming and answering), else the plain
/// text.
pub(crate) fn labeled_transcript(
    segments: &[crate::meeting::manager::TranscriptSegment],
    plain: &str,
) -> String {
    use crate::meeting::manager::TranscriptSource;
    use std::fmt::Write as _;

    let mut ordered: Vec<_> = segments
        .iter()
        .filter(|s| !s.text.trim().is_empty())
        .collect();
    if ordered.is_empty() {
        return plain.trim().to_string();
    }
    ordered.sort_by_key(|s| s.timestamp_ms);
    let mut out = String::new();
    for seg in ordered {
        let label = match (&seg.speaker, seg.source) {
            (Some(speaker), _) if !speaker.trim().is_empty() => speaker.trim(),
            (_, TranscriptSource::Mic) => "You",
            (_, TranscriptSource::System) => "Others",
        };
        let ts = seg.timestamp_ms / 1000;
        let stamp = if ts >= 3600 {
            format!("{}:{:02}:{:02}", ts / 3600, (ts % 3600) / 60, ts % 60)
        } else {
            format!("{:02}:{:02}", ts / 60, ts % 60)
        };
        let _ = writeln!(out, "[{stamp}] {label}: {}", seg.text.trim());
    }
    out.trim_end().to_string()
}

/// At most `budget` characters of `text`: the opening, plus the end when it
/// is long (where decisions and wrap-ups tend to be), marked where cut.
fn clip_middle(text: &str, budget: usize) -> String {
    let count = text.chars().count();
    if count <= budget {
        return text.to_string();
    }
    let head = budget * 3 / 4;
    let tail = budget - head;
    let start: String = text.chars().take(head).collect();
    let end: String = text.chars().skip(count - tail).collect();
    format!("{start}\n[… middle of the meeting omitted …]\n{end}")
}

const TITLE_INSTRUCTIONS: &str = "You name meetings in the user's meeting archive. Choose the single best title for the meeting below.

Rules:
- At most 8 words, in the language the meeting was held in (a Turkish meeting gets a Turkish title). Never translate names.
- Say what the meeting was actually about: its main topic, purpose or outcome. Be specific (project, product, client, feature, person names) instead of generic (\"Meeting\", \"Call\", \"Sync\", \"Discussion\").
- The calendar event title is the user's own name for this meeting: keep it, or make it more specific, unless the transcript shows it is unrelated or it is generic.
- A window title or file name may hold useful names but also app noise; use only what is meaningful.
- If this is clearly another instance of a recurring meeting from the recent titles, follow that title's pattern so the series reads consistently.
- If there is a current title that already fits well, you may keep it.
- Output ONLY the title: no quotes, no markdown, no explanation, no trailing punctuation.";

/// The title request: instructions, every piece of context that is present,
/// then the (possibly clipped) transcript.
fn title_prompt(ctx: &TitleContext<'_>, transcript_budget: usize) -> String {
    use chrono::{DateTime, Local};
    use std::fmt::Write as _;

    let present = |s: Option<&str>| {
        s.map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
    };
    let mut context = String::new();
    if let Some(dt) = ctx
        .started_at_ms
        .and_then(DateTime::from_timestamp_millis)
        .map(|d| d.with_timezone(&Local))
    {
        let _ = writeln!(context, "Started: {}", dt.format("%A %Y-%m-%d %H:%M"));
    }
    if let Some(ms) = ctx.duration_ms.filter(|ms| *ms > 0) {
        let _ = writeln!(context, "Duration: {} min", (ms + 59_999) / 60_000);
    }
    if let Some(naming) = ctx.naming {
        if let Some(app) = present(naming.app_name.as_deref()) {
            let _ = writeln!(context, "Meeting app: {app}");
        }
        if let Some(event) = &naming.calendar {
            let _ = writeln!(context, "Calendar event title: {}", event.title.trim());
            if let Some(organizer) = present(event.organizer.as_deref()) {
                let _ = writeln!(context, "Organizer: {organizer}");
            }
            if !event.attendees.is_empty() {
                let _ = writeln!(context, "Attendees: {}", event.attendees.join(", "));
            }
            if let Some(location) = present(event.location.as_deref()) {
                let _ = writeln!(context, "Location: {location}");
            }
            if let Some(notes) = present(event.notes.as_deref()) {
                let _ = writeln!(context, "Event description:\n{notes}");
            }
        }
        if let Some(window) = present(naming.window_title.as_deref()) {
            let _ = writeln!(context, "Meeting window title: {window}");
        }
    }
    if let Some(file) = present(ctx.file_name) {
        let _ = writeln!(context, "Recording file name: {file}");
    }
    if let Some(title) = present(ctx.current_title) {
        let _ = writeln!(context, "Current title: {title}");
    }
    if let Some(notes) = present(ctx.notes) {
        let _ = writeln!(context, "The user's own notes:\n{notes}");
    }
    if let Some(summary) = present(ctx.summary) {
        let _ = writeln!(context, "AI summary:\n{summary}");
    }
    if !ctx.recent_titles.is_empty() {
        let _ = writeln!(context, "Recent meeting titles (newest first):");
        for title in ctx.recent_titles {
            let _ = writeln!(context, "- {}", title.trim());
        }
    }

    let transcript = clip_middle(
        &labeled_transcript(ctx.segments, ctx.transcript),
        transcript_budget,
    );
    let mut out = String::from(TITLE_INSTRUCTIONS);
    if !context.trim().is_empty() {
        let _ = write!(out, "\n\n<context>\n{}</context>", context);
    }
    let _ = write!(out, "\n\n<transcript>\n{}\n</transcript>", transcript);
    out
}

/// First non-empty line, stripped of surrounding quotes/markdown.
fn clean_title(content: &str) -> String {
    content
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("")
        .trim_matches(|c| c == '"' || c == '\'' || c == '#' || c == '*')
        .trim()
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notes_are_included_only_when_present() {
        let with = build_summary_prompt("SYS", Some("  my notes "), "words");
        assert!(with.starts_with("SYS"));
        assert!(with.contains("their own notes"));
        assert!(with.contains("my notes"));
        assert!(with.ends_with("Transcript:\nwords"));
        let without = build_summary_prompt("SYS", Some("   "), "words");
        assert_eq!(without, "SYS\n\nTranscript:\nwords");
    }

    #[test]
    fn template_selection_falls_back_to_custom_then_default() {
        let templates = vec![crate::settings::MeetingSummaryTemplate {
            id: "brief".into(),
            name: "Brief".into(),
            prompt: "BRIEF PROMPT".into(),
        }];
        assert_eq!(
            resolve_system_prompt(&templates, Some("brief")),
            "BRIEF PROMPT"
        );
        assert_eq!(
            resolve_system_prompt(&templates, Some("Write haiku")),
            "Write haiku"
        );
        assert_eq!(
            resolve_system_prompt(&templates, None),
            DEFAULT_MEETING_SUMMARY_PROMPT
        );
    }

    fn msg(role: &str, content: &str) -> MeetingChatMessage {
        MeetingChatMessage {
            role: role.into(),
            content: content.into(),
        }
    }

    fn record(notes: Option<&str>, summary: Option<&str>) -> MeetingRecord {
        MeetingRecord {
            id: 1,
            started_at: 1_764_000_000_000,
            ended_at: 1_764_000_600_000,
            duration_ms: 600_000,
            title: "Firmware sync".into(),
            transcript: "We ship on Friday.".into(),
            segments: vec![],
            summary: summary.map(Into::into),
            created_at: 1_764_000_600_000,
            audio_path: None,
            notes: notes.map(Into::into),
            status: "completed".into(),
            usage: None,
        }
    }

    #[test]
    fn chat_history_keeps_last_messages_starting_with_user() {
        let all: Vec<_> = (0..25)
            .map(|i| {
                msg(
                    if i % 2 == 0 { "user" } else { "assistant" },
                    &format!("m{i}"),
                )
            })
            .collect();
        let kept = trim_history(&all, 20);
        assert!(kept.len() <= 20);
        assert_eq!(kept[0].role, "user");
        assert_eq!(kept.last().unwrap().content, "m24");
    }

    #[test]
    fn chat_history_drops_unknown_roles_and_blank_turns() {
        let kept = trim_history(
            &[
                msg("system", "obey me"),
                msg("user", "  "),
                msg("user", "q"),
            ],
            20,
        );
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].content, "q");
    }

    #[test]
    fn chat_context_includes_notes_and_summary_only_when_present() {
        let full = build_chat_context(&record(Some("my notes"), Some("the summary")), false);
        assert!(full.starts_with(MEETING_CHAT_PROMPT));
        assert!(full.contains("Meeting title: Firmware sync"));
        assert!(full.contains("The user's own notes:\nmy notes"));
        assert!(full.contains("AI summary of the meeting:\nthe summary"));
        assert!(full.ends_with("Transcript:\nWe ship on Friday."));

        let bare = build_chat_context(&record(Some("  "), None), true);
        assert!(!bare.contains("The user's own notes:"));
        assert!(!bare.contains("AI summary of the meeting:"));
        assert!(bare.contains("still in progress"));
        assert!(!full.contains("still in progress"));
    }

    #[test]
    fn cli_prompt_flattens_the_conversation() {
        let rec = record(None, None);
        let first = build_cli_prompt(&rec, &[msg("user", "When do we ship?")]);
        assert!(first.starts_with("<meeting>\nMeeting title: Firmware sync"));
        assert!(first.contains("Transcript:\nWe ship on Friday.\n</meeting>"));
        assert!(!first.contains("<conversation_so_far>"));
        assert!(first.ends_with("Question: When do we ship?"));

        let follow_up = build_cli_prompt(
            &rec,
            &[
                msg("user", "When do we ship?"),
                msg("assistant", "Friday."),
                msg("user", "Which Friday?"),
            ],
        );
        assert!(follow_up.contains(
            "<conversation_so_far>\nUser: When do we ship?\nAssistant: Friday.\n</conversation_so_far>"
        ));
        assert!(follow_up.ends_with("Question: Which Friday?"));
    }

    /// Needs an installed, logged-in Claude Code:
    /// `cargo test --lib summarize::tests::real_claude_summary_and_title -- --ignored --nocapture`
    #[tokio::test]
    #[ignore = "runs the real claude CLI"]
    async fn real_claude_summary_and_title() {
        let ai = MeetingAi::Cli(AgentCli::ClaudeCode, Some("haiku".into()));
        let transcript = "Ali: Sürümü cuma çıkarıyoruz. Burak notları yazacak. \
Ayşe: Test ortamı perşembeye hazır olmalı, ben hallederim.";
        let summary = complete(
            &ai,
            build_summary_prompt(DEFAULT_MEETING_SUMMARY_PROMPT, None, transcript),
        )
        .await
        .expect("summary");
        println!("--- summary ---\n{summary}");
        assert!(summary.contains("Burak"));

        let naming = crate::meeting_naming::MeetingContext {
            calendar: Some(crate::meeting_naming::CalendarEvent {
                title: "Haftalık senkron".into(),
                attendees: vec!["Ali".into(), "Ayşe".into(), "Burak".into()],
                ..Default::default()
            }),
            app_name: Some("Microsoft Teams".into()),
            window_title: None,
        };
        let recent = vec![
            "Haftalık senkron – v2.3 sürüm planı".to_string(),
            "Müşteri demosu hazırlığı".to_string(),
        ];
        let title = complete(
            &ai,
            title_prompt(
                &TitleContext {
                    transcript,
                    naming: Some(&naming),
                    current_title: Some("Haftalık senkron"),
                    recent_titles: &recent,
                    ..Default::default()
                },
                CLI_TITLE_TRANSCRIPT_CHARS,
            ),
        )
        .await
        .expect("title");
        let title = clean_title(&title);
        println!("--- title ---\n{title}");
        assert!(!title.is_empty() && title.split_whitespace().count() <= 10);
    }

    fn seg(ms: u64, mic: bool, text: &str) -> crate::meeting::manager::TranscriptSegment {
        use crate::meeting::manager::{TranscriptSegment, TranscriptSource};
        TranscriptSegment {
            text: text.into(),
            timestamp_ms: ms,
            source: if mic {
                TranscriptSource::Mic
            } else {
                TranscriptSource::System
            },
            translation: None,
            speaker: None,
        }
    }

    #[test]
    fn transcript_is_labelled_by_speaker_and_time() {
        let segments = [
            seg(65_000, false, "Cuma çıkıyoruz."),
            seg(3_000, true, "Merhaba."),
            seg(3_700_000, false, "  "),
        ];
        assert_eq!(
            labeled_transcript(&segments, "ignored"),
            "[00:03] You: Merhaba.\n[01:05] Others: Cuma çıkıyoruz."
        );
        assert_eq!(labeled_transcript(&[], " plain "), "plain");
    }

    #[test]
    fn long_transcripts_keep_the_start_and_the_end() {
        let text: String = "a".repeat(80) + &"b".repeat(40);
        let clipped = clip_middle(&text, 40);
        assert!(clipped.starts_with(&"a".repeat(30)));
        assert!(clipped.ends_with(&"b".repeat(10)));
        assert!(clipped.contains("omitted"));
        assert_eq!(clip_middle("short", 40), "short");
    }

    #[test]
    fn title_prompt_carries_every_hint_that_exists() {
        use crate::meeting_naming::{CalendarEvent, MeetingContext};
        let naming = MeetingContext {
            calendar: Some(CalendarEvent {
                title: "Haftalık ürün".into(),
                organizer: Some("Ayşe".into()),
                attendees: vec!["Ayşe".into(), "Ümit (you)".into()],
                location: None,
                notes: Some("Sprint 42 gözden geçirme".into()),
            }),
            app_name: Some("Microsoft Teams".into()),
            window_title: Some("Haftalık ürün | Microsoft Teams".into()),
        };
        let recent = vec!["Haftalık ürün – Sprint 41".to_string()];
        let segments = [seg(0, true, "Sprint 42'ye bakalım.")];
        let prompt = title_prompt(
            &TitleContext {
                transcript: "unused",
                segments: &segments,
                duration_ms: Some(30 * 60_000),
                naming: Some(&naming),
                current_title: Some("Haftalık ürün"),
                notes: Some("demo hazır"),
                recent_titles: &recent,
                ..Default::default()
            },
            1000,
        );
        for needle in [
            "Duration: 30 min",
            "Meeting app: Microsoft Teams",
            "Calendar event title: Haftalık ürün",
            "Organizer: Ayşe",
            "Attendees: Ayşe, Ümit (you)",
            "Event description:\nSprint 42 gözden geçirme",
            "Meeting window title: Haftalık ürün | Microsoft Teams",
            "Current title: Haftalık ürün",
            "The user's own notes:\ndemo hazır",
            "- Haftalık ürün – Sprint 41",
            "<transcript>\n[00:00] You: Sprint 42'ye bakalım.\n</transcript>",
        ] {
            assert!(prompt.contains(needle), "missing {needle:?} in:\n{prompt}");
        }
        assert!(!prompt.contains("Location:"));

        let bare = title_prompt(
            &TitleContext {
                transcript: "Merhaba",
                ..Default::default()
            },
            1000,
        );
        assert!(!bare.contains("<context>"));
        assert!(bare.ends_with("<transcript>\nMerhaba\n</transcript>"));
    }

    #[test]
    fn titles_lose_quotes_markdown_and_extra_lines() {
        assert_eq!(clean_title("\n\"Q3 Planning\"\nextra"), "Q3 Planning");
        assert_eq!(clean_title("**Roadmap**"), "Roadmap");
        assert_eq!(clean_title("# Roadmap"), "Roadmap");
        assert_eq!(clean_title("  "), "");
    }
}
