// Coding-agent CLIs (Claude Code, Codex) used as text models. AI
// post-processing lists them as providers, the meeting AI as engines; both go
// through these helpers so "is this a CLI", its name and its model list have
// one source.

import { useEffect, useState } from "react";
import {
  commands,
  type AgentCli,
  type AgentCliStatus,
  type AgentModel,
  type AppSettings,
  type Result,
} from "@/bindings";

export type { AgentCli, AgentCliStatus, AgentModel };

/** Product names (not translated). */
export const CLI_NAMES: Record<AgentCli, string> = {
  claude_code: "Claude Code",
  codex: "Codex",
};

/** Whether a provider / engine id names a CLI. */
export function isAgentCli(id: string | null | undefined): id is AgentCli {
  return id === "claude_code" || id === "codex";
}

async function unwrap<T>(promise: Promise<Result<T, string>>): Promise<T> {
  const result = await promise;
  if (result.status === "error") throw new Error(result.error);
  return result.data;
}

let clisProbe: Promise<AgentCliStatus[]> | null = null;

/** Which CLIs are installed. Probed once per app run; a failed probe is
 * retried on the next call. */
export function getAgentClis(): Promise<AgentCliStatus[]> {
  clisProbe ??= unwrap(commands.getAgentClis()).catch((error: unknown) => {
    clisProbe = null;
    throw error;
  });
  return clisProbe;
}

/** The models `cli` offers on the signed-in account (the backend caches the
 * list for an hour; `refresh` asks the CLI again). */
export function getAgentCliModels(
  cli: AgentCli,
  refresh = false,
): Promise<AgentModel[]> {
  return unwrap(commands.getAgentCliModels(cli, refresh));
}

/** Installed state per CLI; `null` until the probe answers (or if it fails,
 * which only hides CLI options). */
export function useAgentClis(): Partial<Record<AgentCli, boolean>> | null {
  const [installed, setInstalled] = useState<Partial<
    Record<AgentCli, boolean>
  > | null>(null);
  useEffect(() => {
    let cancelled = false;
    getAgentClis()
      .then((list) => {
        if (cancelled) return;
        setInstalled(
          Object.fromEntries(list.map((s) => [s.cli, s.available])) as Partial<
            Record<AgentCli, boolean>
          >,
        );
      })
      .catch(() => {
        if (!cancelled) setInstalled({});
      });
    return () => {
      cancelled = true;
    };
  }, []);
  return installed;
}

/** The CLI that runs meeting summaries, titles and questions: the meeting
 * engine itself, or the AI provider when that is a CLI. Mirrors
 * `resolve_meeting_ai` in the backend. */
export function meetingAiCli(
  settings: Pick<
    AppSettings,
    "meeting_ai_engine" | "post_process_provider_id"
  > | null,
): AgentCli | null {
  if (!settings) return null;
  const engine = settings.meeting_ai_engine ?? "llm";
  if (isAgentCli(engine)) return engine;
  return isAgentCli(settings.post_process_provider_id)
    ? settings.post_process_provider_id
    : null;
}
