// Coding-agent CLIs (Claude Code, Codex) as a one-shot text answerer.
//
// Used by "Ask this meeting" for people who already pay for one of these
// tools: the CLI brings its own login and model, so no API key is needed.
// Every run is locked down — no tools / a read-only sandbox, no saved
// session, an empty scratch directory as the working directory — because the
// prompt carries a meeting transcript, i.e. text other people spoke.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use log::debug;
use tokio::io::AsyncWriteExt;

/// A long meeting through a slow model still answers well within this.
pub const LONG_TASK_TIMEOUT: Duration = Duration::from_secs(300);

/// Instructions for a one-message task (summary, title): the task itself is
/// in the message; this keeps an agent from chatting around it.
pub const ONE_SHOT_SYSTEM_PROMPT: &str =
    "Do exactly what the user's message asks and reply with only the requested text: \
no preamble, no closing remarks, nothing about yourself or your tools.";

/// A coding-agent CLI used as a text model. Serialized as its provider /
/// engine id (`"claude_code"`, `"codex"`), the same string the
/// post-processing provider list and `meeting_ai_engine` use.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize, specta::Type,
)]
#[serde(rename_all = "snake_case")]
pub enum AgentCli {
    ClaudeCode,
    Codex,
}

impl AgentCli {
    pub const ALL: [AgentCli; 2] = [AgentCli::ClaudeCode, AgentCli::Codex];

    /// Provider / engine id.
    pub fn id(self) -> &'static str {
        match self {
            AgentCli::ClaudeCode => "claude_code",
            AgentCli::Codex => "codex",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|cli| cli.id() == id)
    }

    fn binary(self) -> &'static str {
        match self {
            AgentCli::ClaudeCode => "claude",
            AgentCli::Codex => "codex",
        }
    }

    /// What to run in a terminal to sign in.
    fn sign_in_command(self) -> &'static str {
        match self {
            AgentCli::ClaudeCode => "claude",
            AgentCli::Codex => "codex login",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            AgentCli::ClaudeCode => "Claude Code",
            AgentCli::Codex => "Codex",
        }
    }
}

fn home_dir() -> Option<PathBuf> {
    std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
        .filter(|h| !h.is_empty())
        .map(PathBuf::from)
}

/// Where these CLIs usually live besides `PATH`. An app started from the
/// Finder / Start menu gets a minimal `PATH` without the user's shell
/// additions, so the common install locations are searched explicitly.
fn extra_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(home) = home_dir() {
        for rel in [
            ".local/bin",
            ".claude/local",
            ".bun/bin",
            ".npm-global/bin",
            ".volta/bin",
            ".cargo/bin",
        ] {
            dirs.push(home.join(rel));
        }
        // nvm: every installed Node version has its own global bin.
        if let Ok(versions) = std::fs::read_dir(home.join(".nvm/versions/node")) {
            let mut bins: Vec<PathBuf> = versions.flatten().map(|v| v.path().join("bin")).collect();
            bins.sort();
            bins.reverse(); // newest-looking version first
            dirs.extend(bins);
        }
    }
    if cfg!(windows) {
        if let Some(appdata) = std::env::var_os("APPDATA") {
            dirs.push(PathBuf::from(appdata).join("npm"));
        }
    } else {
        dirs.push(PathBuf::from("/opt/homebrew/bin"));
        dirs.push(PathBuf::from("/usr/local/bin"));
    }
    dirs
}

fn candidates(dir: &Path, name: &str) -> Vec<PathBuf> {
    if cfg!(windows) {
        ["exe", "cmd", "bat"]
            .iter()
            .map(|ext| dir.join(format!("{name}.{ext}")))
            .collect()
    } else {
        vec![dir.join(name)]
    }
}

/// Full path of the CLI, or `None` when it is not installed.
pub fn locate(cli: AgentCli) -> Option<PathBuf> {
    let path_dirs: Vec<PathBuf> = std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).collect())
        .unwrap_or_default();
    path_dirs
        .iter()
        .cloned()
        .chain(extra_dirs())
        .flat_map(|dir| candidates(&dir, cli.binary()))
        .find(|c| c.is_file())
}

/// `PATH` for the child: the CLI's own directory and the usual install
/// locations first, so a Node-based CLI (`#!/usr/bin/env node`) finds `node`
/// even when the app itself was started with a minimal `PATH`.
fn child_path(binary: &Path) -> Option<OsString> {
    let mut dirs: Vec<PathBuf> = binary.parent().map(Path::to_path_buf).into_iter().collect();
    dirs.extend(extra_dirs());
    if let Some(current) = std::env::var_os("PATH") {
        dirs.extend(std::env::split_paths(&current));
    }
    std::env::join_paths(dirs).ok()
}

/// A fresh, empty working directory, removed on drop: the agent must not see
/// (or pick up instructions from) whatever directory the app runs in.
struct ScratchDir(PathBuf);

impl ScratchDir {
    fn new() -> Result<Self, String> {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or_default();
        let dir = std::env::temp_dir().join(format!("fisilti-ask-{}-{nanos}", std::process::id()));
        std::fs::create_dir_all(&dir)
            .map_err(|e| format!("Couldn't create a scratch directory: {e}"))?;
        Ok(Self(dir))
    }
}

impl Drop for ScratchDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn locate_or_err(cli: AgentCli) -> Result<PathBuf, String> {
    locate(cli).ok_or_else(|| {
        format!(
            "{} is not installed (no `{}` command found).",
            cli.label(),
            cli.binary()
        )
    })
}

/// A command for `binary` running in `cwd`, with the usual install dirs on
/// `PATH`, no console window on Windows, and killed when dropped.
fn base_command(binary: &Path, cwd: &Path) -> tokio::process::Command {
    let mut command = tokio::process::Command::new(binary);
    command.current_dir(cwd).kill_on_drop(true);
    if let Some(path) = child_path(binary) {
        command.env("PATH", path);
    }
    #[cfg(windows)]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}

/// Run `cli` once with `system` as its instructions and `prompt` (sent on
/// stdin, so a long transcript never hits a command-line length limit) as
/// the question, and return the answer text. `model` is one of
/// [`list_models`]' ids; `None` leaves the CLI on its own default. The run is
/// killed after `timeout`.
pub async fn ask(
    cli: AgentCli,
    model: Option<&str>,
    system: &str,
    prompt: &str,
    timeout: Duration,
) -> Result<String, String> {
    let binary = locate_or_err(cli)?;
    let scratch = ScratchDir::new()?;
    let last_message = scratch.0.join("answer.txt");
    let model = model.map(str::trim).filter(|m| !m.is_empty());

    let mut command = base_command(&binary, &scratch.0);
    let stdin_text = match cli {
        AgentCli::ClaudeCode => {
            command.args([
                "-p",
                "--output-format",
                "json",
                "--tools",
                "",
                "--strict-mcp-config",
                // The user's own hooks and plugins must not see (or slow
                // down) a transcript; sign-in is unaffected.
                "--setting-sources",
                "",
                "--no-session-persistence",
                "--system-prompt",
                system,
            ]);
            if let Some(model) = model {
                command.args(["--model", model]);
            }
            prompt.to_string()
        }
        AgentCli::Codex => {
            command
                .args([
                    "exec",
                    "--skip-git-repo-check",
                    "--ephemeral",
                    "--sandbox",
                    "read-only",
                    "--color",
                    "never",
                    "--output-last-message",
                ])
                .arg(&last_message);
            if let Some(model) = model {
                command.args(["-m", model]);
            }
            command.arg("-");
            // `codex exec` has no system-prompt flag.
            format!("{system}\n\n{prompt}")
        }
    };
    command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    debug!(
        "agent-cli: running {} ({}, model {})",
        cli.label(),
        binary.display(),
        model.unwrap_or("default")
    );
    let mut child = command
        .spawn()
        .map_err(|e| format!("Couldn't start {}: {e}", cli.label()))?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(stdin_text.as_bytes())
            .await
            .map_err(|e| format!("Couldn't send the question to {}: {e}", cli.label()))?;
        // Dropping stdin closes it: the CLI reads to EOF before it starts.
    }
    let output = tokio::time::timeout(timeout, child.wait_with_output())
        .await
        .map_err(|_| {
            format!(
                "{} did not answer within {} seconds.",
                cli.label(),
                timeout.as_secs()
            )
        })?
        .map_err(|e| format!("{} failed: {e}", cli.label()))?;

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    let answer = match cli {
        AgentCli::ClaudeCode => parse_claude_output(&stdout),
        AgentCli::Codex if output.status.success() => std::fs::read_to_string(&last_message)
            .map_err(|_| "Codex finished without an answer.".to_string()),
        AgentCli::Codex => Err(String::new()),
    };
    match answer {
        Ok(text) if !text.trim().is_empty() => Ok(text.trim().to_string()),
        Ok(_) => Err(format!("{} returned an empty answer.", cli.label())),
        Err(message) => {
            let detail = if !message.is_empty() {
                message
            } else {
                tail(&stderr, &stdout)
            };
            if looks_signed_out(&detail) {
                return Err(format!(
                    "{} is not signed in. Open a terminal, run `{}` once to sign in, then try again.",
                    cli.label(),
                    cli.sign_in_command()
                ));
            }
            Err(format!("{} failed: {detail}", cli.label()))
        }
    }
}

/// Whether a CLI's error means "sign in first" (both CLIs say so in their own
/// words; matching the gist keeps it working across versions).
fn looks_signed_out(detail: &str) -> bool {
    let d = detail.to_lowercase();
    [
        "not logged in",
        "/login",
        "codex login",
        "please log in",
        "unauthorized",
        "invalid api key",
        "authentication",
    ]
    .iter()
    .any(|needle| d.contains(needle))
}

/// A model a CLI offers on the signed-in account.
#[derive(Clone, Debug, PartialEq, serde::Serialize, specta::Type)]
pub struct AgentModel {
    /// What to pass to `--model` / `-m` (an alias like "sonnet" resolves to
    /// the newest version).
    pub id: String,
    /// Short name, e.g. "Sonnet 5.5".
    pub name: String,
    /// One line about what it is good at, when the CLI says.
    pub description: Option<String>,
}

const LIST_TIMEOUT: Duration = Duration::from_secs(15);
const LIST_CACHE_TTL: Duration = Duration::from_secs(60 * 60);

type ModelCache = std::sync::Mutex<Vec<(AgentCli, std::time::Instant, Vec<AgentModel>)>>;
static MODEL_CACHE: ModelCache = std::sync::Mutex::new(Vec::new());

/// The models `cli` offers on the signed-in account, cached for an hour
/// (`refresh` skips the cache). Claude Code answers its `initialize` control
/// request with the plan's models without calling a model; Codex lists them
/// with `codex debug models`.
pub async fn list_models(cli: AgentCli, refresh: bool) -> Result<Vec<AgentModel>, String> {
    if !refresh {
        if let Ok(cache) = MODEL_CACHE.lock() {
            if let Some((_, at, models)) = cache.iter().find(|(c, ..)| *c == cli) {
                if at.elapsed() < LIST_CACHE_TTL {
                    return Ok(models.clone());
                }
            }
        }
    }
    let models = tokio::time::timeout(LIST_TIMEOUT, fetch_models(cli))
        .await
        .map_err(|_| format!("{} did not list its models in time.", cli.label()))??;
    if models.is_empty() {
        return Err(format!("{} returned no models.", cli.label()));
    }
    if let Ok(mut cache) = MODEL_CACHE.lock() {
        cache.retain(|(c, ..)| *c != cli);
        cache.push((cli, std::time::Instant::now(), models.clone()));
    }
    Ok(models)
}

async fn fetch_models(cli: AgentCli) -> Result<Vec<AgentModel>, String> {
    use tokio::io::AsyncBufReadExt;

    let binary = locate_or_err(cli)?;
    let scratch = ScratchDir::new()?;
    let mut command = base_command(&binary, &scratch.0);
    match cli {
        AgentCli::ClaudeCode => {
            command
                .args([
                    "-p",
                    "--input-format",
                    "stream-json",
                    "--output-format",
                    "stream-json",
                    "--verbose",
                    "--tools",
                    "",
                    "--strict-mcp-config",
                    "--setting-sources",
                    "",
                    "--no-session-persistence",
                ])
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::null());
            let mut child = command
                .spawn()
                .map_err(|e| format!("Couldn't start {}: {e}", cli.label()))?;
            // Keep stdin open until the reply: closing it can make the CLI
            // exit before answering.
            let mut stdin = child.stdin.take().ok_or("no stdin")?;
            stdin
                .write_all(
                    b"{\"type\":\"control_request\",\"request_id\":\"models\",\"request\":{\"subtype\":\"initialize\"}}\n",
                )
                .await
                .map_err(|e| format!("Couldn't ask {} for its models: {e}", cli.label()))?;
            let stdout = child.stdout.take().ok_or("no stdout")?;
            let mut lines = tokio::io::BufReader::new(stdout).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                if let Some(models) = parse_claude_models(&line) {
                    drop(stdin);
                    let _ = child.kill().await;
                    return Ok(models);
                }
            }
            Err(format!(
                "{} exited without listing its models.",
                cli.label()
            ))
        }
        AgentCli::Codex => {
            command
                .args(["debug", "models"])
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::null());
            let output = command
                .output()
                .await
                .map_err(|e| format!("Couldn't start {}: {e}", cli.label()))?;
            parse_codex_models(&String::from_utf8_lossy(&output.stdout))
                .ok_or_else(|| "Could not read the Codex model list.".to_string())
        }
    }
}

/// Models from Claude Code's `initialize` control response (`None` for any
/// other line). "default" is only an alias; among entries resolving to the
/// same model the first (the alias) is kept.
fn parse_claude_models(line: &str) -> Option<Vec<AgentModel>> {
    let event: serde_json::Value = serde_json::from_str(line).ok()?;
    if event.get("type")?.as_str()? != "control_response" {
        return None;
    }
    let list = event.pointer("/response/response/models")?.as_array()?;
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for m in list {
        let str_of = |k: &str| {
            m.get(k)
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|v| !v.is_empty())
        };
        let Some(id) = str_of("value") else { continue };
        if id == "default" || !seen.insert(str_of("resolvedModel").unwrap_or(id).to_string()) {
            continue;
        }
        // "Opus 5.5 · Best for everyday, complex tasks": the part before the
        // dot is the versioned name, the rest says what it is for.
        let (name, description) = match str_of("description").and_then(|d| d.split_once(" · ")) {
            Some((name, rest)) => (name.trim().to_string(), Some(rest.trim().to_string())),
            None => (
                str_of("displayName").unwrap_or(id).to_string(),
                str_of("description").map(str::to_string),
            ),
        };
        out.push(AgentModel {
            id: id.to_string(),
            name,
            description,
        });
    }
    Some(out)
}

/// Models from `codex debug models`: the listed (not hidden) ones.
fn parse_codex_models(stdout: &str) -> Option<Vec<AgentModel>> {
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).ok()?;
    let list = value.get("models")?.as_array()?;
    Some(
        list.iter()
            .filter(|m| m.get("visibility").and_then(|v| v.as_str()) == Some("list"))
            .filter_map(|m| {
                let id = m.get("slug")?.as_str()?.trim().to_string();
                (!id.is_empty()).then(|| AgentModel {
                    name: m
                        .get("display_name")
                        .and_then(|v| v.as_str())
                        .filter(|n| !n.trim().is_empty())
                        .unwrap_or(&id)
                        .to_string(),
                    description: m
                        .get("description")
                        .and_then(|v| v.as_str())
                        .map(str::to_string),
                    id,
                })
            })
            .collect(),
    )
}

/// The answer from `claude -p --output-format json`: `result`, or the error
/// it reports (`is_error`, e.g. "Not logged in"). `Err("")` when stdout is
/// not that JSON at all, so the caller falls back to stderr.
fn parse_claude_output(stdout: &str) -> Result<String, String> {
    let value: serde_json::Value = match serde_json::from_str(stdout.trim()) {
        Ok(v) => v,
        Err(_) => return Err(String::new()),
    };
    let result = value
        .get("result")
        .and_then(|r| r.as_str())
        .unwrap_or_default()
        .to_string();
    if value.get("is_error").and_then(|e| e.as_bool()) == Some(true) {
        Err(result)
    } else {
        Ok(result)
    }
}

/// The last few hundred characters of whichever stream said something.
fn tail(stderr: &str, stdout: &str) -> String {
    let text = if stderr.trim().is_empty() {
        stdout.trim()
    } else {
        stderr.trim()
    };
    let chars: Vec<char> = text.chars().collect();
    let start = chars.len().saturating_sub(400);
    let tail: String = chars[start..].iter().collect();
    if tail.is_empty() {
        "no output".to_string()
    } else {
        tail
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_round_trip_and_match_serde() {
        for cli in AgentCli::ALL {
            assert_eq!(AgentCli::from_id(cli.id()), Some(cli));
            assert_eq!(serde_json::to_value(cli).unwrap(), cli.id());
        }
        assert_eq!(AgentCli::from_id("openai"), None);
    }

    #[test]
    fn claude_json_answers_and_errors() {
        assert_eq!(
            parse_claude_output(r#"{"is_error":false,"result":"Burak."}"#),
            Ok("Burak.".to_string())
        );
        assert_eq!(
            parse_claude_output(r#"{"is_error":true,"result":"Not logged in"}"#),
            Err("Not logged in".to_string())
        );
        assert_eq!(parse_claude_output("boom"), Err(String::new()));
    }

    #[test]
    fn claude_models_skip_the_default_alias_and_duplicates() {
        let line = r#"{"type":"control_response","response":{"response":{"models":[
            {"value":"default","resolvedModel":"claude-opus-5-5","displayName":"Default (recommended)","description":"Opus 5.5 · Best for everyday, complex tasks"},
            {"value":"opus","resolvedModel":"claude-opus-5-5","displayName":"Opus","description":"Opus 5.5 · Best for everyday, complex tasks"},
            {"value":"claude-opus-5-5","resolvedModel":"claude-opus-5-5","displayName":"Opus"},
            {"value":"haiku","resolvedModel":"claude-haiku-5-5","displayName":"Haiku"}
        ]}}}"#;
        let models = parse_claude_models(line).unwrap();
        assert_eq!(
            models,
            vec![
                AgentModel {
                    id: "opus".into(),
                    name: "Opus 5.5".into(),
                    description: Some("Best for everyday, complex tasks".into()),
                },
                AgentModel {
                    id: "haiku".into(),
                    name: "Haiku".into(),
                    description: None,
                },
            ]
        );
        assert!(parse_claude_models(r#"{"type":"system"}"#).is_none());
    }

    #[test]
    fn codex_models_keep_only_listed_ones() {
        let out = r#"{"models":[
            {"slug":"gpt-6","display_name":"GPT-6","description":"Frontier","visibility":"list"},
            {"slug":"internal","visibility":"hide"}
        ]}"#;
        let models = parse_codex_models(out).unwrap();
        assert_eq!(models.len(), 1);
        assert_eq!(models[0].id, "gpt-6");
        assert_eq!(models[0].name, "GPT-6");
        assert!(parse_codex_models("not json").is_none());
    }

    #[test]
    fn sign_in_errors_are_recognised() {
        assert!(looks_signed_out("Not logged in · Please run /login"));
        assert!(looks_signed_out("Error: not logged in. Run `codex login`."));
        assert!(looks_signed_out("401 Unauthorized"));
        assert!(!looks_signed_out("Prompt is too long"));
    }

    #[test]
    fn tail_prefers_stderr_and_caps_length() {
        assert_eq!(tail("  err  ", "out"), "err");
        assert_eq!(tail("", " out "), "out");
        assert_eq!(tail("", ""), "no output");
        assert_eq!(tail(&"x".repeat(1000), "").len(), 400);
    }

    /// Needs an installed, logged-in Claude Code:
    /// `cargo test --lib agent_cli::tests::real_claude -- --ignored --nocapture`
    #[tokio::test]
    #[ignore = "runs the real claude CLI"]
    async fn real_claude() {
        let models = list_models(AgentCli::ClaudeCode, true)
            .await
            .expect("models");
        println!("models: {models:?}");
        assert!(models.iter().any(|m| m.id == "haiku"));
        let answer = ask(
            AgentCli::ClaudeCode,
            Some("sonnet"),
            "Answer only from the meeting below, in the language of the question.",
            "<meeting>\nTranscript:\nAli: We ship on Friday. Burak writes the notes.\n</meeting>\n\nQuestion: Notları kim yazacak?",
            LONG_TASK_TIMEOUT,
        )
        .await
        .expect("claude answered");
        println!("{answer}");
        assert!(answer.contains("Burak"));
    }
}
