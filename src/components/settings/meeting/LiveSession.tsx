import React, { useEffect, useId, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { useShallow } from "zustand/react/shallow";
import { toast } from "sonner";
import { Loader2, RefreshCw, Square } from "lucide-react";

import { Button } from "../../ui/Button";
import { useConfirm } from "../../ui/ConfirmDialog";
import { MeetingChat } from "./MeetingChat";
import { MeetingSignal } from "./MeetingSignal";
import {
  CopyButton,
  InlineError,
  NotesSaveIndicator,
  PlainTranscript,
  SectionHeading,
  formatElapsed,
  formatMeetingDate,
  formatDuration,
  plainTranscriptText,
} from "./shared";
import type { InterruptedMeeting } from "@/lib/meeting";
import { useMeetingStore } from "@/stores/meetingStore";
import { errorMessage } from "@/lib/utils/errors";

interface LiveSessionProps {
  /** The meeting model is a cloud engine: there is no live preview. */
  selectedIsCloud: boolean;
}

/** Seconds since `startedAtMs`, ticking while `active`. Derived from the
 * timestamp rather than counted, so it stays right after the window was
 * hidden or opened mid-meeting. */
const useElapsedSeconds = (startedAtMs: number | null, active: boolean) => {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    if (!active) return;
    setNow(Date.now());
    const id = setInterval(() => setNow(Date.now()), 1000);
    return () => clearInterval(id);
  }, [active]);
  if (startedAtMs == null) return 0;
  return Math.max(0, Math.floor((now - startedAtMs) / 1000));
};

// The "Session" tab: a state-driven workspace. Idle shows a start hero +
// recent meetings; recording shows the live notes/transcript workspace;
// just-finished keeps the workspace and adds the summary panel.
//
// All session state comes from the meeting store, which lives for the whole
// app — switching pages mid-meeting loses nothing.
export const LiveSession: React.FC<LiveSessionProps> = (props) => {
  const { t } = useTranslation();
  const session = useMeetingStore(
    useShallow((s) => ({
      status: s.status,
      busy: s.busy,
      startedAtMs: s.startedAtMs,
      error: s.error,
      transcript: s.transcript,
      summary: s.summary,
      notes: s.notes,
      meetingId: s.meetingId,
      interrupted: s.interrupted,
      meetings: s.meetings,
      start: s.start,
      stop: s.stop,
    })),
  );

  const isRunning = session.status === "running";
  const finalizing = session.status === "finalizing";
  const elapsed = useElapsedSeconds(session.startedAtMs, isRunning);

  const errorLine = session.error && <InlineError>{session.error}</InlineError>;

  return (
    <div className="space-y-6">
      {session.interrupted.length > 0 && (
        <InterruptedBanner interrupted={session.interrupted} />
      )}

      {isRunning || finalizing ? (
        <div>
          {/* Title on the leading side, the recording controls on the trailing
              side: Stop sits where Start was, and the bar stays in reach while
              the notes scroll. It is at the top on purpose: the bottom edge of
              a Mac window is often off screen. */}
          <header className="sticky top-0 z-10 -mx-1 flex flex-wrap items-end justify-between gap-x-4 gap-y-2 bg-background px-1 pt-1 pb-3">
            <SessionHeader />
            <div
              role="group"
              aria-label={t("meeting.recording")}
              className="flex max-w-full items-center gap-3 rounded-full bg-surface py-1 ps-3.5 pe-1 shadow-[0_0_0_0.5px_var(--color-line),0_1px_2px_rgb(0_0_0/0.06)]"
            >
              {finalizing ? (
                <div className="flex min-w-0 items-center gap-2" role="status">
                  <Loader2
                    width={14}
                    height={14}
                    className="shrink-0 animate-spin text-logo-primary"
                    aria-hidden
                  />
                  <span className="truncate text-[13px] text-sub">
                    {t("meeting.finalizing")}
                  </span>
                </div>
              ) : (
                // A timer, not a status: a live region here would have a
                // screen reader read out every second.
                <div className="flex items-center gap-2">
                  <span className="rec-dot" aria-hidden />
                  <span className="sr-only">{t("meeting.recording")}</span>
                  <span
                    role="timer"
                    className="text-[13px] font-semibold tabular-nums"
                  >
                    {formatElapsed(elapsed)}
                  </span>
                </div>
              )}
              {isRunning && (
                <div className="hidden w-20 @md:block">
                  <MeetingSignal active={isRunning} variant="compact" />
                </div>
              )}
              <button
                type="button"
                onClick={() => void session.stop()}
                disabled={session.busy || finalizing}
                className="flex shrink-0 cursor-pointer items-center gap-1.5 rounded-full bg-text px-3.5 py-1.5 text-[13px] font-medium whitespace-nowrap text-background transition-opacity hover:opacity-90 focus:outline-none focus-visible:ring-2 focus-visible:ring-logo-primary focus-visible:ring-offset-2 focus-visible:ring-offset-surface disabled:cursor-not-allowed disabled:opacity-50"
              >
                <Square
                  width={11}
                  height={11}
                  fill="currentColor"
                  aria-hidden
                />
                <span>{t("meeting.stopMeeting")}</span>
              </button>
            </div>
          </header>
          {errorLine}
          <Workspace selectedIsCloud={props.selectedIsCloud} />
        </div>
      ) : null}
    </div>
  );
};

// Notes + live transcript, side by side on wide windows.
const Workspace: React.FC<{ selectedIsCloud: boolean }> = ({
  selectedIsCloud,
}) => {
  const { t } = useTranslation();
  const notesId = useId();
  const {
    status,
    transcript,
    segments,
    notes,
    notesSave,
    notesError,
    setNotes,
    meetingId,
  } = useMeetingStore(
    useShallow((s) => ({
      meetingId: s.meetingId,
      status: s.status,
      transcript: s.transcript,
      segments: s.segments,
      notes: s.notes,
      notesSave: s.notesSave,
      notesError: s.notesError,
      setNotes: s.setNotes,
    })),
  );
  const isRunning = status === "running";
  const finalizing = status === "finalizing";
  const transcriptRef = useRef<HTMLDivElement>(null);
  const hasTranscript = transcript.trim().length > 0 || segments.length > 0;
  // Questions about the meeting so far. A cloud meeting model without a live
  // preview has nothing to answer from until it ends, so the card waits.
  const showChat = meetingId != null && (!selectedIsCloud || hasTranscript);

  // Follow the newest line, but only while the reader is already at the end:
  // scrolling up to re-read something must not be undone by the next line.
  const followRef = useRef(true);
  const handleTranscriptScroll = () => {
    const el = transcriptRef.current;
    if (!el) return;
    followRef.current = el.scrollHeight - el.scrollTop - el.clientHeight < 48;
  };
  useEffect(() => {
    const el = transcriptRef.current;
    if (el && followRef.current) {
      el.scrollTop = el.scrollHeight;
    }
  }, [transcript, segments]);

  return (
    <div className="grid grid-cols-1 gap-6 @[44rem]:grid-cols-[minmax(0,1fr)_minmax(15rem,22rem)]">
      {/* My notes: the page itself, not a boxed field. */}
      <div className="min-w-0">
        <div className="flex items-center justify-between gap-2 pb-1">
          <SectionHeading id={`${notesId}-heading`}>
            {t("meeting.myNotes")}
          </SectionHeading>
          <div className="flex items-center gap-2">
            <NotesSaveIndicator state={notesSave} error={notesError} />
            <CopyButton
              text={notes}
              disabled={notes.trim().length === 0}
              label={t("meeting.copyMyNotes")}
            />
          </div>
        </div>
        <textarea
          id={notesId}
          aria-labelledby={`${notesId}-heading`}
          value={notes}
          onChange={(e) => setNotes(e.target.value)}
          placeholder={t("meeting.myNotesPlaceholder")}
          className="field-sizing-content min-h-[9rem] w-full resize-none bg-transparent text-[15px] leading-7 text-text placeholder:text-faint focus:outline-none @[44rem]:min-h-[18rem]"
        />
        {notesSave === "error" && notesError && (
          <InlineError className="text-xs">
            {t("meeting.errors.notesSaveFailed", { error: notesError })}
          </InlineError>
        )}
      </div>

      {/* Live transcript: a quiet rail beside the notes. */}
      <div className="min-w-0 border-t border-line pt-4 @[44rem]:border-t-0 @[44rem]:border-s @[44rem]:pt-0 @[44rem]:ps-5">
        <div className="flex items-center justify-between pb-2">
          <SectionHeading>{t("meeting.transcript")}</SectionHeading>
          <div className="flex items-center gap-1.5">
            {isRunning && (
              <span className="text-[11px] text-sub">
                {t("meeting.livePreview")}
              </span>
            )}
            <CopyButton
              text={plainTranscriptText(segments, transcript)}
              disabled={!hasTranscript && segments.length === 0}
              label={t("meeting.copyTranscript")}
            />
          </div>
        </div>
        <div
          ref={transcriptRef}
          // A scrollable region must be reachable by keyboard.
          // eslint-disable-next-line jsx-a11y/no-noninteractive-tabindex
          tabIndex={0}
          aria-label={t("meeting.transcript")}
          aria-live={isRunning ? "polite" : undefined}
          onScroll={handleTranscriptScroll}
          className={`max-h-[22rem] overflow-y-auto rounded focus:outline-none focus-visible:ring-2 focus-visible:ring-logo-primary/40 ${
            showChat
              ? "@[44rem]:max-h-[max(16rem,calc(100vh-30rem))]"
              : "@[44rem]:max-h-[max(22rem,calc(100vh-14rem))]"
          }`}
        >
          {segments.length > 0 ? (
            <PlainTranscript segments={segments} compact />
          ) : hasTranscript ? (
            <p className="text-xs leading-relaxed whitespace-pre-wrap break-words text-sub select-text">
              {transcript}
            </p>
          ) : (
            <p className="text-xs text-sub">
              {isRunning
                ? selectedIsCloud
                  ? t("meeting.cloudLivePreviewOff")
                  : t("meeting.listening")
                : finalizing
                  ? t("meeting.finalizing")
                  : t("meeting.transcriptEmpty")}
            </p>
          )}
        </div>

        {showChat && (
          <div className="mt-5">
            <MeetingChat
              meetingId={meetingId}
              hasTranscript={hasTranscript}
              live
            />
          </div>
        )}
      </div>
    </div>
  );
};

/** Date and title of the current (or just-finished) meeting, set like the top
 * of a notebook page. */
const SessionHeader: React.FC = () => {
  const { t, i18n } = useTranslation();
  const { startedAtMs, sessionTitle } = useMeetingStore(
    useShallow((s) => ({
      startedAtMs: s.startedAtMs,
      sessionTitle: s.sessionTitle,
    })),
  );
  return (
    <div className="min-w-0 flex-1 basis-56">
      {startedAtMs != null && (
        <p className="text-xs text-sub">
          {formatMeetingDate(startedAtMs, i18n.language)}
        </p>
      )}
      <h1 className="mt-0.5 text-[22px] leading-tight font-bold tracking-tight break-words @md:text-[26px]">
        {sessionTitle?.trim() || t("meeting.untitledMeeting")}
      </h1>
    </div>
  );
};

/** One card per meeting that never finished. Says which kind of unfinished it
 * is, when it was and how long, and keeps errors next to the card they
 * belong to. */
const InterruptedBanner: React.FC<{
  interrupted: InterruptedMeeting[];
}> = ({ interrupted }) => {
  const { t, i18n } = useTranslation();
  const { recover, discard, meetings } = useMeetingStore(
    useShallow((s) => ({
      recover: s.recover,
      discard: s.discard,
      meetings: s.meetings,
    })),
  );
  const { confirm, dialog } = useConfirm();
  const [busyId, setBusyId] = useState<number | null>(null);
  const [errors, setErrors] = useState<Record<number, string>>({});

  const setError = (id: number, message: string | null) =>
    setErrors((prev) => {
      const next = { ...prev };
      if (message) next[id] = message;
      else delete next[id];
      return next;
    });

  const handleRecover = async (id: number) => {
    setError(id, null);
    setBusyId(id);
    try {
      await recover(id);
      toast.success(t("meeting.recovered"));
    } catch (error) {
      setError(
        id,
        t("meeting.errors.recoverFailed", { error: errorMessage(error) }),
      );
    } finally {
      setBusyId(null);
    }
  };

  const handleDiscard = async (m: InterruptedMeeting) => {
    const ok = await confirm({
      title: t("meeting.discardConfirmTitle"),
      description: m.has_buffers
        ? t("meeting.discardConfirmWithAudio")
        : t("meeting.discardConfirmText"),
      confirmLabel: t("meeting.discard"),
      destructive: true,
    });
    if (!ok) return;
    setError(m.id, null);
    setBusyId(m.id);
    try {
      await discard(m.id);
    } catch (error) {
      setError(
        m.id,
        t("meeting.errors.discardFailed", { error: errorMessage(error) }),
      );
    } finally {
      setBusyId(null);
    }
  };

  return (
    <div className="space-y-2">
      {dialog}
      {interrupted.map((m) => {
        // The interrupted record carries no duration; the list row does.
        const duration = meetings.find((x) => x.id === m.id)?.duration_ms;
        const error = errors[m.id];
        return (
          <div
            key={m.id}
            className="bg-logo-primary/5 border border-logo-primary/30 rounded-xl p-4 flex flex-wrap items-start justify-between gap-3"
          >
            <div className="min-w-0 flex-1 basis-64 space-y-0.5">
              <p className="text-sm font-medium text-text">
                {m.has_buffers
                  ? t("meeting.recoverTitleUnfinished")
                  : t("meeting.recoverTitleInterrupted")}
              </p>
              <p className="flex flex-wrap items-center gap-x-2 text-xs text-sub">
                <span className="min-w-0 break-words">
                  {m.title.trim() || t("meeting.untitledMeeting")}
                </span>
                <span aria-hidden>•</span>
                <span>{formatMeetingDate(m.started_at, i18n.language)}</span>
                {duration != null && duration > 0 && (
                  <>
                    <span aria-hidden>•</span>
                    <span className="tabular-nums">
                      {formatDuration(duration, t)}
                    </span>
                  </>
                )}
              </p>
              <p className="text-xs text-sub">
                {m.has_buffers
                  ? t("meeting.recoverDescriptionWithAudio")
                  : t("meeting.recoverDescriptionPartial")}
              </p>
              {error && <InlineError className="text-xs">{error}</InlineError>}
            </div>
            <div className="shrink-0 flex items-center gap-1.5">
              <Button
                onClick={() => void handleRecover(m.id)}
                variant="primary-soft"
                size="sm"
                disabled={busyId !== null}
                className="flex items-center gap-1.5"
              >
                {busyId === m.id ? (
                  <Loader2
                    width={14}
                    height={14}
                    className="animate-spin"
                    aria-hidden
                  />
                ) : (
                  <RefreshCw width={14} height={14} aria-hidden />
                )}
                <span>
                  {busyId === m.id
                    ? t("meeting.recovering")
                    : t("meeting.recover")}
                </span>
              </Button>
              <Button
                onClick={() => void handleDiscard(m)}
                variant="secondary"
                size="sm"
                disabled={busyId !== null}
              >
                {t("meeting.discard")}
              </Button>
            </div>
          </div>
        );
      })}
    </div>
  );
};
