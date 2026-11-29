import React, { useEffect, useId, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { Loader2, MessageCircleQuestion, Send, Trash2 } from "lucide-react";

import { IconButton } from "../../ui/IconButton";
import { Markdown } from "./Markdown";
import { CopyButton, InlineError } from "./shared";
import { useSettings } from "@/hooks/useSettings";
import { CLI_ENGINE_NAMES } from "@/lib/meeting";
import { EMPTY_CHAT, useMeetingChatStore } from "@/stores/meetingChatStore";

interface MeetingChatProps {
  meetingId: number;
  hasTranscript: boolean;
  /** The meeting is still running: answers come from the transcript so far,
   * and the chat carries on in the meeting's detail once it ends. */
  live?: boolean;
}

/** "Ask this meeting": questions answered from the meeting's transcript,
 * notes and summary. The chat stays while the app runs. */
export const MeetingChat: React.FC<MeetingChatProps> = ({
  meetingId,
  hasTranscript,
  live = false,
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

  // Who answers is the meeting AI engine (Settings → General → Meetings).
  const { settings } = useSettings();
  const engine = settings?.meeting_ai_engine ?? "llm";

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
    // Beside the reading column the card scrolls by itself; aligning to the
    // page's top there would drag the whole page along with it.
    const inSidePanel = !!target?.closest("aside");
    const reduceMotion = window.matchMedia(
      "(prefers-reduced-motion: reduce)",
    ).matches;
    target?.scrollIntoView({
      block: pending || inSidePanel ? "nearest" : "start",
      behavior: reduceMotion ? "auto" : "smooth",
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
    <section className="card space-y-3 p-4 @[64rem]:flex @[64rem]:max-h-[calc(100vh-4.5rem)] @[64rem]:flex-col">
      <div className="flex items-center justify-between">
        <h2 className="flex items-center gap-1.5 text-xs font-semibold text-brand-text">
          <MessageCircleQuestion width={13} height={13} aria-hidden />
          {t("meeting.chat.title")}
        </h2>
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

      {messages.length > 0 || pending ? (
        <div
          className="space-y-3 @[64rem]:-me-2 @[64rem]:min-h-0 @[64rem]:overflow-y-auto @[64rem]:pe-2"
          aria-live="polite"
        >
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
            <p className="flex items-center gap-2 text-[13px] text-sub">
              <Loader2
                width={14}
                height={14}
                className="animate-spin"
                aria-hidden
              />
              {engine === "llm"
                ? t("meeting.chat.thinking")
                : t("meeting.chat.thinkingWith", {
                    name: CLI_ENGINE_NAMES[engine],
                  })}
            </p>
          )}
        </div>
      ) : (
        <p className="text-[13px] text-sub">
          {live
            ? hasTranscript
              ? t("meeting.chat.liveEmpty")
              : t("meeting.chat.liveWaiting")
            : hasTranscript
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
          className="field-sizing-content max-h-40 min-h-[2.25rem] flex-1 resize-none rounded-md border border-line bg-transparent px-3 py-2 text-sm text-text placeholder:text-faint focus:border-logo-primary focus:ring-2 focus:ring-logo-primary/30 focus:outline-none disabled:opacity-50"
        />
        <IconButton
          onClick={() => void send()}
          label={t("meeting.chat.send")}
          disabled={!canSend}
          tone={canSend ? "active" : "default"}
          className="mb-0.5"
        >
          <Send width={16} height={16} className="rtl:-scale-x-100" />
        </IconButton>
      </div>
      <div ref={endRef} />
    </section>
  );
};
