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
const RUN_TIMEOUT: Duration = Duration::from_secs(300);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AgentCli {
    ClaudeCode,
    Codex,
}

impl AgentCli {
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

    fn label(self) -> &'static str {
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

/// Run `cli` once with `system` as its instructions and `prompt` (sent on
/// stdin, so a long transcript never hits a command-line length limit) as
/// the question, and return the answer text.
pub async fn ask(cli: AgentCli, system: &str, prompt: &str) -> Result<String, String> {
    let binary = locate(cli).ok_or_else(|| {
        format!(
            "{} is not installed (no `{}` command found).",
            cli.label(),
            cli.binary()
        )
    })?;
    let scratch = ScratchDir::new()?;
    let last_message = scratch.0.join("answer.txt");

    let mut command = tokio::process::Command::new(&binary);
    let stdin_text = match cli {
        AgentCli::ClaudeCode => {
            command.args([
                "-p",
                "--output-format",
                "json",
                "--tools",
                "",
                "--strict-mcp-config",
                "--no-session-persistence",
                "--system-prompt",
                system,
            ]);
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
                .arg(&last_message)
                .arg("-");
            // `codex exec` has no system-prompt flag.
            format!("{system}\n\n{prompt}")
        }
    };
    command
        .current_dir(&scratch.0)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    if let Some(path) = child_path(&binary) {
        command.env("PATH", path);
    }
    #[cfg(windows)]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }

    debug!("agent-cli: running {} ({})", cli.label(), binary.display());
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
    let output = tokio::time::timeout(RUN_TIMEOUT, child.wait_with_output())
        .await
        .map_err(|_| format!("{} did not answer within 5 minutes.", cli.label()))?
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
        let answer = ask(
            AgentCli::ClaudeCode,
            "Answer only from the meeting below, in the language of the question.",
            "<meeting>\nTranscript:\nAli: We ship on Friday. Burak writes the notes.\n</meeting>\n\nQuestion: Notları kim yazacak?",
        )
        .await
        .expect("claude answered");
        println!("{answer}");
        assert!(answer.contains("Burak"));
    }
}
