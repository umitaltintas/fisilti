// LLM helpers for meetings: the summary ("meeting notes") and the auto-title.
//
// Both reuse the post-processing provider/model/API key the user configured
// for dictation, read-only — nothing here changes dictation behaviour.

use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::AppHandle;

use crate::agent_cli::AgentCli;
use crate::meeting::store::MeetingRecord;
use crate::settings::MeetingChatEngine;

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
    let (provider, model, api_key) = resolve_llm(&settings)?;
    let system_prompt = resolve_system_prompt(&settings.meeting_summary_templates, template);
    let prompt = build_summary_prompt(&system_prompt, notes, transcript);

    match crate::llm_client::send_chat_completion(&provider, api_key, &model, prompt).await {
        Ok(Some(content)) => {
            let content = content.trim().to_string();
            if content.is_empty() {
                Err("The LLM returned an empty summary.".to_string())
            } else {
                Ok(content)
            }
        }
        Ok(None) => Err("The LLM response contained no content.".to_string()),
        Err(e) => Err(format!("Failed to summarize meeting: {}", e)),
    }
}

/// The active post-processing provider, its model and API key: the LLM the
/// summary and the meeting chat use.
fn resolve_llm(
    settings: &crate::settings::AppSettings,
) -> Result<(crate::settings::PostProcessProvider, String, String), String> {
    let provider = settings.active_post_process_provider().cloned().ok_or_else(|| {
        "No LLM provider is configured. Set up a post-processing provider in Settings (e.g. a local Ollama instance or an API key) and try again.".to_string()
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
pub struct MeetingChatEngineStatus {
    pub engine: MeetingChatEngine,
    /// The AI provider is always listed as available; a CLI only when its
    /// command was found.
    pub available: bool,
}

/// Every chat engine and whether it can run here.
pub(crate) fn chat_engine_statuses() -> Vec<MeetingChatEngineStatus> {
    vec![
        MeetingChatEngineStatus {
            engine: MeetingChatEngine::Llm,
            available: true,
        },
        MeetingChatEngineStatus {
            engine: MeetingChatEngine::ClaudeCode,
            available: crate::agent_cli::locate(AgentCli::ClaudeCode).is_some(),
        },
        MeetingChatEngineStatus {
            engine: MeetingChatEngine::Codex,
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
fn build_chat_context(record: &MeetingRecord) -> String {
    format!("{MEETING_CHAT_PROMPT}\n\n{}", meeting_context(record))
}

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
    let _ = write!(out, "\n\nTranscript:\n{}", record.transcript.trim());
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
) -> Result<String, String> {
    let history = trim_history(messages, MAX_CHAT_HISTORY);
    if history.last().map(|m| m.role.as_str()) != Some("user") {
        return Err("There is no question to answer.".to_string());
    }
    let settings = crate::settings::get_settings(app);
    let cli = match settings.meeting_chat_engine {
        MeetingChatEngine::Llm => None,
        MeetingChatEngine::ClaudeCode => Some(AgentCli::ClaudeCode),
        MeetingChatEngine::Codex => Some(AgentCli::Codex),
    };
    if let Some(cli) = cli {
        let prompt = build_cli_prompt(record, &history);
        return crate::agent_cli::ask(cli, MEETING_CHAT_PROMPT, &prompt).await;
    }
    let (provider, model, api_key) = resolve_llm(&settings)?;

    let mut chat = vec![crate::llm_client::ChatMessage {
        role: "system".to_string(),
        content: build_chat_context(record),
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

/// Generate a short, human-readable title from a meeting `transcript` using the
/// active post-process LLM provider. Returns a single-line title (no quotes /
/// markdown). Errors if no provider is configured or the call fails — callers
/// (auto-title) treat that as a graceful fallback to the datetime title.
pub(crate) async fn generate_title(app: &AppHandle, transcript: &str) -> Result<String, String> {
    let settings = crate::settings::get_settings(app);
    let provider = settings
        .active_post_process_provider()
        .cloned()
        .ok_or_else(|| "No LLM provider configured for title generation.".to_string())?;
    let model = settings
        .post_process_models
        .get(&provider.id)
        .cloned()
        .unwrap_or_default();
    if model.trim().is_empty() {
        return Err(format!(
            "No model configured for provider '{}'.",
            provider.id
        ));
    }
    let api_key = settings.post_process_key_for(&provider.id);

    // Cap the transcript fed to the title prompt: the opening is plenty for a
    // title and keeps the request small.
    let snippet: String = transcript.chars().take(4000).collect();
    let prompt = format!(
        "Generate a short, descriptive title (at most 8 words) for the following meeting \
transcript. Respond in the SAME LANGUAGE as the transcript. Output ONLY the title text with no \
quotes, no markdown, and no trailing punctuation.\n\nTranscript:\n{}",
        snippet
    );

    match crate::llm_client::send_chat_completion(&provider, api_key, &model, prompt).await {
        Ok(Some(content)) => {
            let title = clean_title(&content);
            if title.is_empty() {
                Err("The LLM returned an empty title.".to_string())
            } else {
                Ok(title)
            }
        }
        Ok(None) => Err("The LLM response contained no content.".to_string()),
        Err(e) => Err(format!("Failed to generate title: {}", e)),
    }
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
        let full = build_chat_context(&record(Some("my notes"), Some("the summary")));
        assert!(full.starts_with(MEETING_CHAT_PROMPT));
        assert!(full.contains("Meeting title: Firmware sync"));
        assert!(full.contains("The user's own notes:\nmy notes"));
        assert!(full.contains("AI summary of the meeting:\nthe summary"));
        assert!(full.ends_with("Transcript:\nWe ship on Friday."));

        let bare = build_chat_context(&record(Some("  "), None));
        assert!(!bare.contains("The user's own notes:"));
        assert!(!bare.contains("AI summary of the meeting:"));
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

    #[test]
    fn titles_lose_quotes_markdown_and_extra_lines() {
        assert_eq!(clean_title("\n\"Q3 Planning\"\nextra"), "Q3 Planning");
        assert_eq!(clean_title("**Roadmap**"), "Roadmap");
        assert_eq!(clean_title("# Roadmap"), "Roadmap");
        assert_eq!(clean_title("  "), "");
    }
}
