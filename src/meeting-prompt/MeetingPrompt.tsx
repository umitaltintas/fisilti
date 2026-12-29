import { emit, listen } from "@tauri-apps/api/event";
import { invoke } from "@tauri-apps/api/core";
import React, { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import i18n, { getLanguageDirection, syncLanguageFromSettings } from "@/i18n";
import { Button } from "@/components/ui/Button";
import { applyTheme, getThemePreference } from "@/lib/utils/theme";
import {
  MEETING_PROMPT_UPDATE_EVENT,
  MEETING_PROMPT_READY_EVENT,
} from "./events";

/** Payload pushed by the backend, mirrors `MeetingPromptPayload` in Rust. */
type MeetingPromptPayload =
  | { kind: "start"; appName: string }
  | { kind: "end"; reason: "silence" | "app_closed"; graceSecs: number };

/** Fire a backend command and swallow/log errors so a rejected promise never
 * leaves the prompt in a half-disabled state. */
const runCommand = (command: string, args?: Record<string, unknown>): void => {
  invoke(command, args).catch((error) => {
    console.error(`Meeting prompt command "${command}" failed:`, error);
  });
};

const MeetingPrompt: React.FC = () => {
  const { t } = useTranslation();
  const [payload, setPayload] = useState<MeetingPromptPayload | null>(null);
  const [seconds, setSeconds] = useState(0);
  // Disables the buttons after a click; the backend hides the window in
  // response, so no client-side hide is needed.
  const [submitted, setSubmitted] = useState(false);
  const direction = getLanguageDirection(i18n.language);

  useEffect(() => {
    const unlistenPromise = listen<MeetingPromptPayload>(
      MEETING_PROMPT_UPDATE_EVENT,
      (event) => {
        // Match the app's current theme and language each time a prompt is
        // shown.
        applyTheme(getThemePreference());
        void syncLanguageFromSettings().then(() => {
          setSubmitted(false);
          setPayload(event.payload);
        });
      },
    );

    // Signal the backend we are mounted so it can (re)send the current payload,
    // closing the race where the first emit happens before this listener binds.
    void emit(MEETING_PROMPT_READY_EVENT);

    return () => {
      void unlistenPromise.then((unlisten) => unlisten());
    };
  }, []);

  // Client-side countdown for the "end" prompt. Display only — the backend owns
  // the real auto-end timer and hides the window when it fires.
  useEffect(() => {
    if (payload?.kind !== "end") return;
    setSeconds(payload.graceSecs);
    const id = setInterval(() => {
      setSeconds((value) => (value > 0 ? value - 1 : 0));
    }, 1000);
    return () => clearInterval(id);
  }, [payload]);

  if (!payload) return null;

  let title: string;
  let body: string;
  let primaryLabel: string;
  let secondaryLabel: string;
  let onPrimary: () => void;
  let onSecondary: () => void;

  if (payload.kind === "start") {
    title = t("meetingPrompt.startTitle");
    body = payload.appName
      ? t("meetingPrompt.startBody", { app: payload.appName })
      : t("meetingPrompt.startBodyGeneric");
    primaryLabel = t("meetingPrompt.start");
    secondaryLabel = t("meetingPrompt.dismiss");
    onPrimary = () => runCommand("accept_meeting_prompt");
    onSecondary = () => runCommand("dismiss_meeting_prompt");
  } else {
    title =
      payload.reason === "silence"
        ? t("meetingPrompt.endTitleSilence")
        : t("meetingPrompt.endTitleAppClosed");
    body =
      payload.reason === "silence"
        ? t("meetingPrompt.endBodySilence")
        : t("meetingPrompt.endBodyAppClosed");
    // Keep recording is the safe, non-destructive action → make it primary.
    primaryLabel = t("meetingPrompt.continue");
    secondaryLabel = t("meetingPrompt.end");
    onPrimary = () =>
      runCommand("respond_meeting_auto_end", { continueMeeting: true });
    onSecondary = () =>
      runCommand("respond_meeting_auto_end", { continueMeeting: false });
  }

  const handle = (action: () => void) => () => {
    if (submitted) return;
    setSubmitted(true);
    action();
  };

  return (
    <div
      dir={direction}
      className="flex h-full w-full flex-col justify-between rounded-2xl border border-line bg-surface p-4 text-text"
    >
      <div className="min-h-0">
        <h1 className="text-sm font-semibold">{title}</h1>
        <p className="mt-1 text-xs text-sub">{body}</p>
        {payload.kind === "end" && (
          <p className="mt-1 text-[11px] text-sub tabular-nums">
            {t("meetingPrompt.autoEndIn", { seconds })}
          </p>
        )}
      </div>

      <div className="mt-3 flex gap-2">
        <Button
          disabled={submitted}
          onClick={handle(onPrimary)}
          className="flex-1"
        >
          {primaryLabel}
        </Button>
        <Button
          variant="secondary"
          disabled={submitted}
          onClick={handle(onSecondary)}
          className="flex-1"
        >
          {secondaryLabel}
        </Button>
      </div>
    </div>
  );
};

export default MeetingPrompt;
