import React, { useEffect, useId, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { Loader2, MessageCircleQuestion, Send, Trash2 } from "lucide-react";

import { Dropdown, type DropdownOption } from "../../ui/Dropdown";
import { IconButton } from "../../ui/IconButton";
import { Markdown } from "./Markdown";
import { CopyButton, InlineError } from "./shared";
import { useSettings } from "@/hooks/useSettings";
import {
  getMeetingChatEngines,
  type MeetingChatEngineStatus,
} from "@/lib/meeting";
import { EMPTY_CHAT, useMeetingChatStore } from "@/stores/meetingChatStore";
import type { MeetingChatEngine } from "@/bindings";

/** Product names, not translated. */
const CLI_NAMES: Record<Exclude<MeetingChatEngine, "llm">, string> = {
  claude_code: "Claude Code",
  codex: "Codex",
};

interface MeetingChatProps {
  meetingId: number;
  hasTranscript: boolean;
}

/** "Ask this meeting": questions answered from the meeting's transcript,
 * notes and summary. The chat stays while the app runs. */
export const MeetingChat: React.FC<MeetingChatProps> = ({
  meetingId,
  hasTranscript,
}) => {
  const { t } = useTranslation();
  const inputId = useId();
  const chat = useMeetingChatStore((s) => s.chats[meetingId] ?? EMPTY_CHAT);
  const ask = useMeetingChatStore((s) => s.ask);
  const clear = useMeetingChatStore((s) => s.clear);
  const [draft, setDraft] = useState("");
  const endRef = useRef<HTMLDivElement>(null);
  const lastRef = useRef<HTMLDivElement>(null);
  const mounted = useRef(false);

  const { settings, updateSetting, isUpdating } = useSettings();
  const engine: MeetingChatEngine = settings?.meeting_chat_engine ?? "llm";
  const [engines, setEngines] = useState<MeetingChatEngineStatus[]>([]);

  useEffect(() => {
    let cancelled = false;
    getMeetingChatEngines()
      .then((list) => {
        if (!cancelled) setEngines(list);
      })
      .catch(() => {
        // Not knowing which CLIs exist only hides the picker.
      });
    return () => {
      cancelled = true;
    };
  }, []);

  const engineName = (id: MeetingChatEngine) =>
    id === "llm" ? t("meeting.chat.engineLlm") : CLI_NAMES[id];
  // Offered: the AI provider, every installed CLI, and the current choice
  // even when its CLI has gone missing (so the picker shows the truth).
  const engineOptions: DropdownOption[] = engines
    .filter((e) => e.available || e.engine === engine)
    .map((e) => ({
      value: e.engine,
      label: e.available
        ? engineName(e.engine)
        : t("meeting.chat.engineMissing", { name: engineName(e.engine) }),
    }));
  // Most people have no CLI: then there is nothing to choose.
  const showEnginePicker = engineOptions.length > 1;

  const { messages, pending, error } = chat;
  const canSend = hasTranscript && !pending && draft.trim().length > 0;

  // As the chat grows (not when the page opens): while waiting keep the box
  // in view; when an answer lands, scroll to where it starts.
  useEffect(() => {
    if (!mounted.current) {
      mounted.current = true;
      return;
    }
    const target = pending ? endRef.current : lastRef.current;
    target?.scrollIntoView({
      block: pending ? "nearest" : "start",
      behavior: "smooth",
    });
  }, [messages.length, pending]);

  const send = async () => {
    if (!canSend) return;
    const question = draft;
    setDraft("");
    const answered = await ask(meetingId, question);
    // On failure hand the question back so it can be retried or edited.
    if (!answered)
      setDraft((current) => (current.length > 0 ? current : question));
  };

  const onKeyDown = (e: React.KeyboardEvent<HTMLTextAreaElement>) => {
    if (e.key === "Enter" && !e.shiftKey && !e.nativeEvent.isComposing) {
      e.preventDefault();
      void send();
    }
  };

  return (
    <section className="card space-y-3 p-4">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <h3 className="flex items-center gap-1.5 text-xs font-semibold text-brand-text">
          <MessageCircleQuestion width={13} height={13} aria-hidden />
          {t("meeting.chat.title")}
        </h3>
        <div className="flex items-center gap-1">
          {showEnginePicker && (
            <div className="flex items-center gap-1.5">
              <span className="text-xs text-faint">
                {t("meeting.chat.engineLabel")}
              </span>
              <Dropdown
                className="[&>button]:min-w-[8rem]"
                options={engineOptions}
                selectedValue={engine}
                disabled={pending || isUpdating("meeting_chat_engine")}
                onSelect={(value) =>
                  void updateSetting(
                    "meeting_chat_engine",
                    value as MeetingChatEngine,
                  )
                }
              />
            </div>
          )}
          {messages.length > 0 && (
            <IconButton
              onClick={() => clear(meetingId)}
              label={t("meeting.chat.clear")}
              size="sm"
            >
              <Trash2 width={14} height={14} />
            </IconButton>
          )}
        </div>
      </div>

      {messages.length > 0 || pending ? (
        <div className="space-y-3" aria-live="polite">
          {messages.map((message, index) =>
            message.role === "user" ? (
              <div
                key={index}
                ref={index === messages.length - 1 ? lastRef : undefined}
                className="flex justify-end"
              >
                <p className="max-w-[85%] rounded-lg bg-logo-primary/10 px-3 py-2 text-sm whitespace-pre-wrap break-words text-text select-text">
                  <span className="sr-only">{t("meeting.chat.you")}: </span>
                  {message.content}
                </p>
              </div>
            ) : (
              <div
                key={index}
                ref={index === messages.length - 1 ? lastRef : undefined}
                className="group flex scroll-mt-4 items-start gap-1"
              >
                <div className="min-w-0 flex-1">
                  <Markdown>{message.content}</Markdown>
                </div>
                <div className="opacity-0 transition-opacity group-hover:opacity-100 focus-within:opacity-100">
                  <CopyButton
                    text={message.content}
                    label={t("meeting.chat.copyAnswer")}
                  />
                </div>
              </div>
            ),
          )}
          {pending && (
            <p className="flex items-center gap-2 text-sm text-faint">
              <Loader2 width={14} height={14} className="animate-spin" />
              {engine === "llm"
                ? t("meeting.chat.thinking")
                : t("meeting.chat.thinkingWith", { name: engineName(engine) })}
            </p>
          )}
        </div>
      ) : (
        <p className="text-sm text-faint">
          {hasTranscript
            ? t("meeting.chat.empty")
            : t("meeting.chat.noTranscript")}
        </p>
      )}

      {error && (
        <InlineError className="text-xs">
          {t("meeting.errors.askFailed", { error })}
        </InlineError>
      )}

      <div className="flex items-end gap-2">
        <label htmlFor={inputId} className="sr-only">
          {t("meeting.chat.placeholder")}
        </label>
        <textarea
          id={inputId}
          value={draft}
          onChange={(e) => setDraft(e.target.value)}
          onKeyDown={onKeyDown}
          disabled={!hasTranscript || pending}
          rows={1}
          placeholder={t("meeting.chat.placeholder")}
          className="field-sizing-content max-h-40 min-h-[2.25rem] flex-1 resize-none rounded-md border border-line bg-transparent px-3 py-2 text-sm text-text placeholder:text-faint focus:border-logo-primary focus:outline-none disabled:opacity-50"
        />
        <IconButton
          onClick={() => void send()}
          label={t("meeting.chat.send")}
          disabled={!canSend}
        >
          <Send width={16} height={16} />
        </IconButton>
      </div>
      <div ref={endRef} />
    </section>
  );
};
