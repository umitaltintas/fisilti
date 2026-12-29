import React, { useMemo, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { toast } from "sonner";
import {
  BookPlus,
  Check,
  ChevronUp,
  Copy,
  CornerDownLeft,
  Loader2,
  Play,
  RotateCcw,
  Star,
  Trash2,
} from "lucide-react";
import { commands, type HistoryEntry } from "@/bindings";
import { useCopyToClipboard } from "@/hooks/useCopyToClipboard";
import { errorMessage } from "@/lib/utils/errors";
import { changedWords } from "@/lib/wordDiff";
import { AudioPlayer } from "../ui/AudioPlayer";
import { Button } from "../ui/Button";
import { IconButton } from "../ui/IconButton";
import { AddToDictionary } from "./AddToDictionary";

interface DictationRowProps {
  entry: HistoryEntry;
  open: boolean;
  onToggle: () => void;
  onToggleSaved: () => void;
  onDelete: () => void;
  onRetry: () => Promise<void>;
  getAudioUrl: (fileName: string) => Promise<string>;
}

/** App, time and how long it took, in one quiet line. */
const Facts: React.FC<{ entry: HistoryEntry }> = ({ entry }) => {
  const { t, i18n } = useTranslation();
  const seconds = (ms: number, digits: number) =>
    new Intl.NumberFormat(i18n.language, {
      maximumFractionDigits: digits,
    }).format(ms / 1000);
  const facts = [
    entry.app_name,
    new Intl.DateTimeFormat(i18n.language, {
      hour: "2-digit",
      minute: "2-digit",
    }).format(new Date(entry.timestamp * 1000)),
    entry.audio_ms
      ? t("dictations.speech", {
          seconds: seconds(Math.max(entry.audio_ms, 1000), 0),
        })
      : null,
    entry.insert_ms
      ? t("dictations.insertedIn", { seconds: seconds(entry.insert_ms, 1) })
      : null,
  ].filter(Boolean);
  return (
    <span className="flex flex-wrap gap-x-2 text-xs text-sub tabular-nums">
      {facts.map((fact, index) => (
        <React.Fragment key={index}>
          {index > 0 && <span aria-hidden>·</span>}
          <span>{fact}</span>
        </React.Fragment>
      ))}
    </span>
  );
};

/** One dictation: a line or two in the list, everything about it when open. */
export const DictationRow: React.FC<DictationRowProps> = ({
  entry,
  open,
  onToggle,
  onToggleSaved,
  onDelete,
  onRetry,
  getAudioUrl,
}) => {
  const { t } = useTranslation();
  const { copied, copy } = useCopyToClipboard();
  const [retrying, setRetrying] = useState(false);
  const [audioUrl, setAudioUrl] = useState<string | null>(null);
  const [teaching, setTeaching] = useState<string | null>(null);
  const textRef = useRef<HTMLDivElement>(null);

  const heard = entry.transcription_text.trim();
  // What was actually typed: the corrected text when there is one.
  const typed = entry.post_processed_text?.trim() || heard;
  const failed = typed === "";
  const corrected = typed !== heard;
  const parts = useMemo(
    () => (open && corrected ? changedWords(heard, typed) : null),
    [open, corrected, heard, typed],
  );

  const play = async () => {
    try {
      setAudioUrl(await getAudioUrl(entry.file_name));
    } catch (error) {
      toast.error(t("dictations.audioMissing"), {
        description: errorMessage(error),
      });
    }
  };

  const retry = async () => {
    setRetrying(true);
    try {
      await onRetry();
    } catch (error) {
      toast.error(t("settings.history.retranscribeError"), {
        description: errorMessage(error),
      });
    } finally {
      setRetrying(false);
    }
  };

  const insertAgain = async () => {
    const result = await commands.insertDictationAgain(entry.id);
    if (result.status === "error") {
      toast.error(t("dictations.insertAgainError"), {
        description: errorMessage(result.error),
      });
    }
  };

  /** The words selected in this dictation, as a start for the form. */
  const teach = () => {
    const selection = window.getSelection();
    const inside =
      selection?.anchorNode && textRef.current?.contains(selection.anchorNode);
    setTeaching(inside ? selection.toString().trim() : "");
  };

  const message = retrying ? (
    <span className="inline-flex items-center gap-2 text-sub" role="status">
      <Loader2 width={14} height={14} className="animate-spin" aria-hidden />
      {t("settings.history.transcribing")}
    </span>
  ) : failed ? (
    <span className="text-sub">
      {t("settings.history.transcriptionFailed")}
    </span>
  ) : null;

  // Quiet until the row is pointed at or focused; a kept one shows its star.
  const quiet = open
    ? ""
    : "opacity-0 transition-opacity group-hover/row:opacity-100 group-focus-within/row:opacity-100 [@media(hover:none)]:opacity-100";
  const quickActions = (
    <div className="flex shrink-0 pe-2 pt-2">
      {!failed && (
        <IconButton
          onClick={() => void copy(typed)}
          className={quiet}
          label={
            copied ? t("meeting.copied") : t("settings.history.copyToClipboard")
          }
        >
          {copied ? (
            <Check width={16} height={16} />
          ) : (
            <Copy width={16} height={16} />
          )}
        </IconButton>
      )}
      <IconButton
        onClick={onToggleSaved}
        className={entry.saved ? "" : quiet}
        tone={entry.saved ? "active" : "default"}
        aria-pressed={entry.saved}
        label={
          entry.saved
            ? t("settings.history.unsave")
            : t("settings.history.save")
        }
      >
        <Star
          width={16}
          height={16}
          fill={entry.saved ? "currentColor" : "none"}
        />
      </IconButton>
      {open && (
        <IconButton onClick={onToggle} label={t("dictations.collapse")}>
          <ChevronUp width={16} height={16} />
        </IconButton>
      )}
    </div>
  );

  if (!open) {
    return (
      <li className="group/row flex items-start transition-colors hover:bg-chip/40 focus-within:bg-chip/40">
        <button
          type="button"
          onClick={onToggle}
          aria-expanded={false}
          className="min-w-0 flex-1 cursor-pointer space-y-1 py-3 ps-4 pe-2 text-start focus:outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-logo-primary/60"
        >
          <span className="line-clamp-2 text-sm break-words">
            {message ?? typed}
          </span>
          <Facts entry={entry} />
        </button>
        {quickActions}
      </li>
    );
  }

  return (
    <li className="group/row">
      <div className="flex items-start">
        <div ref={textRef} className="min-w-0 flex-1 space-y-1 py-3 ps-4 pe-2">
          <p className="cursor-text text-sm break-words whitespace-pre-wrap select-text">
            {message ??
              (parts
                ? parts.map((part, index) =>
                    part.changed ? (
                      <mark
                        key={index}
                        className="rounded-[4px] bg-brand-soft px-0.5 text-brand-text"
                      >
                        {part.text}
                      </mark>
                    ) : (
                      part.text
                    ),
                  )
                : typed)}
          </p>
          <Facts entry={entry} />
          {corrected && heard !== "" && !retrying && (
            <div className="mt-3 border-t border-line pt-3">
              <p className="text-xs font-medium text-sub">
                {t("dictations.heard")}
              </p>
              <p className="mt-0.5 cursor-text text-[13px] text-sub break-words whitespace-pre-wrap select-text">
                {heard}
              </p>
            </div>
          )}
        </div>
        {quickActions}
      </div>
      <div className="space-y-3 px-4 pb-4">
        {audioUrl && <AudioPlayer src={audioUrl} autoPlay className="w-full" />}
        {teaching !== null && (
          <AddToDictionary heard={teaching} onClose={() => setTeaching(null)} />
        )}
        <div className="flex flex-wrap gap-1.5">
          {!failed && (
            <Button
              variant="secondary"
              size="sm"
              disabled={retrying}
              title={t("dictations.insertAgainHint")}
              onClick={() => void insertAgain()}
            >
              <CornerDownLeft width={13} height={13} aria-hidden />
              {t("dictations.insertAgain")}
            </Button>
          )}
          {!audioUrl && (
            <Button variant="secondary" size="sm" onClick={() => void play()}>
              <Play width={13} height={13} aria-hidden />
              {t("dictations.listen")}
            </Button>
          )}
          {!failed && teaching === null && (
            <Button
              variant="secondary"
              size="sm"
              // Keeps the selection the form starts from.
              onMouseDown={(event) => event.preventDefault()}
              onClick={teach}
            >
              <BookPlus width={13} height={13} aria-hidden />
              {t("dictations.addToDictionary")}
            </Button>
          )}
          <Button
            variant="secondary"
            size="sm"
            disabled={retrying}
            onClick={() => void retry()}
          >
            <RotateCcw width={13} height={13} aria-hidden />
            {t("settings.history.retranscribe")}
          </Button>
          <Button
            variant="danger-ghost"
            size="sm"
            disabled={retrying}
            onClick={onDelete}
            className="ms-auto"
          >
            <Trash2 width={13} height={13} aria-hidden />
            {t("common.delete")}
          </Button>
        </div>
      </div>
    </li>
  );
};
