//! Coding-agent CLIs (Claude Code, Codex) as text models: which are
//! installed and which models they offer. Shared by AI post-processing and the
//! meeting AI, which both treat a CLI like any other model provider.

use crate::agent_cli::{AgentCli, AgentModel};
use serde::Serialize;
use specta::Type;

/// Whether a CLI is installed on this machine.
#[derive(Clone, Debug, Serialize, Type)]
pub struct AgentCliStatus {
    pub cli: AgentCli,
    pub available: bool,
}

/// Every supported CLI and whether its command was found.
#[tauri::command]
#[specta::specta]
pub async fn get_agent_clis() -> Result<Vec<AgentCliStatus>, String> {
    // Probes the filesystem; keep it off the main thread.
    tauri::async_runtime::spawn_blocking(|| {
        AgentCli::ALL
            .into_iter()
            .map(|cli| AgentCliStatus {
                cli,
                available: crate::agent_cli::locate(cli).is_some(),
            })
            .collect()
    })
    .await
    .map_err(|e| e.to_string())
}

/// The models `cli` offers on the signed-in account (cached for an hour;
/// `refresh` asks the CLI again).
#[tauri::command]
#[specta::specta]
pub async fn get_agent_cli_models(cli: AgentCli, refresh: bool) -> Result<Vec<AgentModel>, String> {
    crate::agent_cli::list_models(cli, refresh).await
}
