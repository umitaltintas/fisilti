import React, {
  useCallback,
  useEffect,
  useId,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import { useTranslation } from "react-i18next";
import { convertFileSrc } from "@tauri-apps/api/core";
import { emit } from "@tauri-apps/api/event";
import { save } from "@tauri-apps/plugin-dialog";
import { writeTextFile } from "@tauri-apps/plugin-fs";
import { toast } from "sonner";
import {
  AudioLines,
  ChevronLeft,
  Download,
  Loader2,
  Pencil,
  RefreshCw,
  Sparkles,
  X,
} from "lucide-react";

import { Button } from "../../ui/Button";
import { IconButton } from "../../ui/IconButton";
import { AudioPlayer, type AudioPlayerHandle } from "../../ui/AudioPlayer";
import { useConfirm } from "../../ui/ConfirmDialog";
import type { SelectOption } from "../../ui/Select";
import { Markdown } from "./Markdown";
import { MeetingChat } from "./MeetingChat";
import {
  CopyButton,
  InlineError,
  NotesSaveIndicator,
  PlainTranscript,
  SectionHeading,
  SummaryControls,
  SummaryLocationNote,
  exportFilename,
  formatDuration,
  formatMeetingDate,
  plainTranscriptText,
  segmentIndexAt,
  speakerRanges,
  speakersOf,
} from "./shared";
import { SpeakerFilter } from "./SpeakerFilter";
import {
  MEETING_EVENTS,
  MEETING_IMPORT_CANCELLED,
  cancelMeetingImport,
  estimateMeetingCost,
  exportMeetingMarkdown,
  generateMeetingTitle,
  getMeeting,
  getMeetingAudioPath,
  listenMeetingImportProgress,
  regenerateMeetingSummary,
  retranscribeMeeting,
  updateMeetingNotes,
  updateMeetingTitle,
  type MeetingImportProgress,
  type MeetingRecord,
  type MeetingSummaryTemplate,
  type MeetingSummaryUpdate,
  type MeetingTitleUpdate,
  type SummaryProviderInfo,
} from "@/lib/meeting";
import {
  NOTES_AUTOSAVE_MS,
  useMeetingStore,
  type NotesSaveState,
} from "@/stores/meetingStore";
import { useTauriEvent } from "@/hooks/useTauriEvent";
import { errorMessage } from "@/lib/utils/errors";

interface MeetingDetailProps {
  meetingId: number;
  templates: MeetingSummaryTemplate[];
  providerInfo: SummaryProviderInfo | null;
  onBack: () => void;
}

/** Whether the element's query container (the nearest `@container`
 * ancestor) is at least `minRem` wide. Mirrors the CSS container query
 * `@[<minRem>rem]:` for the one case CSS cannot express: mounting a component
 * in one of two places. */
function useContainerWide(
  ref: React.RefObject<HTMLElement | null>,
  minRem: number,
): boolean {
  const [wide, setWide] = useState(false);
  useLayoutEffect(() => {
    const container = ref.current?.closest<HTMLElement>(".\\@container");
    if (!container) return;
    const rem = parseFloat(getComputedStyle(document.documentElement).fontSize);
    const update = () => setWide(container.clientWidth >= minRem * rem);
    update();
    const observer = new ResizeObserver(update);
    observer.observe(container);
    return () => observer.disconnect();
  }, [ref, minRem]);
  return wide;
}

/** Container width, in rem, from which the chat sits beside the reading
 * column. Keep in step with the `@[64rem]:` classes below. */
const WIDE_REM = 64;

/** Sub-cent meetings are the common case for a short transcription, and
 * "$0.00" reads as "free" rather than "too small to show". */
const formatCost = (usd: number): string =>
  usd > 0 && usd < 0.01 ? "<0.01" : usd.toFixed(2);

// Full-page detail view of a saved meeting (takes over the History tab).
// Render with `key={meetingId}` so every piece of local state starts fresh for
// each meeting.
export const MeetingDetail: React.FC<MeetingDetailProps> = ({
  meetingId,
  templates,
  providerInfo,
  onBack,
}) => {
  const { t, i18n } = useTranslation();
  const locale = i18n.language;
  const patchMeeting = useMeetingStore((s) => s.patchMeeting);
  const loadMeetings = useMeetingStore((s) => s.loadMeetings);
  const { confirm, dialog } = useConfirm();

  const [detail, setDetail] = useState<MeetingRecord | null>(null);
  const [loading, setLoading] = useState(true);
  const [loadError, setLoadError] = useState<string | null>(null);

  // Editable notes, seeded once from the loaded record — never re-seeded from
  // it afterwards, which used to overwrite whatever was being typed.
  const [notes, setNotes] = useState("");
  const [notesSave, setNotesSave] = useState<NotesSaveState>("idle");
  const [notesError, setNotesError] = useState<string | null>(null);
  const notesTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const notesSeqRef = useRef(0);

  // Inline title rename.
  const [editingTitle, setEditingTitle] = useState(false);
  const [titleDraft, setTitleDraft] = useState("");
  const [titleError, setTitleError] = useState<string | null>(null);
  const titleInputRef = useRef<HTMLInputElement>(null);
  // AI title generation.
  const [generatingTitle, setGeneratingTitle] = useState(false);
  const [generateTitleError, setGenerateTitleError] = useState<string | null>(
    null,
  );

  // Regenerate controls.
  const [selectedTemplate, setSelectedTemplate] = useState<string | null>(null);
  const [customPrompt, setCustomPrompt] = useState("");
  const [regenerating, setRegenerating] = useState(false);
  const [regenError, setRegenError] = useState<string | null>(null);

  // Transcribe again from the saved audio.
  const [retranscribing, setRetranscribing] = useState(false);
  const [cancellingRetranscribe, setCancellingRetranscribe] = useState(false);
  const [retranscribeProgress, setRetranscribeProgress] =
    useState<MeetingImportProgress | null>(null);
  const [retranscribeError, setRetranscribeError] = useState<string | null>(
    null,
  );

  const [exporting, setExporting] = useState(false);
  const notesId = useId();

  const rootRef = useRef<HTMLDivElement>(null);
  const backRef = useRef<HTMLButtonElement>(null);
  // The chat is one component with its own draft, so it is mounted in exactly
  // one place: beside the reading column when there is room, inside it when
  // there is not. Measured on the page's container, like the CSS around it.
  const wide = useContainerWide(rootRef, WIDE_REM);

  // Opening a meeting starts at its top with focus on the way back, and
  // Escape goes back, unless a field or a dialog has a use for the key.
  useEffect(() => {
    rootRef.current
      ?.closest(".overflow-y-auto")
      ?.scrollTo({ top: 0, behavior: "instant" });
    backRef.current?.focus({ preventScroll: true });
  }, []);
  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key !== "Escape" || e.defaultPrevented) return;
      const target = e.target as HTMLElement | null;
      if (
        target?.closest(
          "input, textarea, select, [contenteditable], [role=dialog], [role=alertdialog], [role=listbox], [role=menu]",
        ) ||
        document.querySelector("[role=dialog], [role=alertdialog]")
      )
        return;
      onBack();
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [onBack]);

  const load = useCallback(async () => {
    setLoading(true);
    setLoadError(null);
    try {
      const record = await getMeeting(meetingId);
      setDetail(record);
      return record;
    } catch (error) {
      setLoadError(errorMessage(error));
      return null;
    } finally {
      setLoading(false);
    }
  }, [meetingId]);

  useEffect(() => {
    void load().then((record) => {
      if (record) setNotes(record.notes ?? "");
    });
  }, [load]);

  useEffect(() => {
    setSelectedTemplate((cur) => cur ?? templates[0]?.id ?? null);
  }, [templates]);

  useEffect(() => {
    if (editingTitle) titleInputRef.current?.focus();
  }, [editingTitle]);

  // Automatic renames and summaries for this meeting land while it is open.
  useTauriEvent<MeetingTitleUpdate>(MEETING_EVENTS.title, ({ id, title }) => {
    if (id === meetingId) {
      setDetail((prev) => (prev ? { ...prev, title } : prev));
    }
  });
  useTauriEvent<MeetingSummaryUpdate>(MEETING_EVENTS.summary, (payload) => {
    if (typeof payload === "object" && payload.id === meetingId) {
      setDetail((prev) =>
        prev ? { ...prev, summary: payload.summary } : prev,
      );
    }
  });

  useEffect(() => {
    if (!retranscribing) return;
    let unlisten: (() => void) | undefined;
    let cancelled = false;
    void listenMeetingImportProgress((p) => setRetranscribeProgress(p)).then(
      (fn) => {
        if (cancelled) fn();
        else unlisten = fn;
      },
    );
    return () => {
      cancelled = true;
      unlisten?.();
      setRetranscribeProgress(null);
    };
  }, [retranscribing]);

  // Flush a pending notes save when leaving the meeting.
  const notesRef = useRef(notes);
  notesRef.current = notes;
  useEffect(
    () => () => {
      if (notesTimerRef.current) {
        clearTimeout(notesTimerRef.current);
        void updateMeetingNotes(meetingId, notesRef.current).catch(
          (error: unknown) =>
            toast.error(
              t("meeting.errors.notesSaveFailed", {
                error: errorMessage(error),
              }),
            ),
        );
      }
    },
    [meetingId, t],
  );

  const title = detail
    ? detail.title.trim() || t("meeting.untitledMeeting")
    : "";
  const hasTranscript = !!detail && detail.transcript.trim().length > 0;
  // A few words for many minutes of audio means the transcription failed
  // (outage, wrong model) rather than that nobody spoke.
  const transcriptLooksFailed =
    !!detail &&
    (!hasTranscript ||
      (detail.duration_ms > 60_000 &&
        detail.transcript.trim().length < (detail.duration_ms / 60_000) * 30));
  const segments = detail?.segments;
  const labeledSegments = useMemo(() => segments ?? [], [segments]);
  const summary = detail?.summary?.trim() ?? "";
  // Null when no cloud model ran, which must read differently from "$0.00" —
  // the latter would claim a paid path was free.
  const cost = estimateMeetingCost(detail?.usage);
  const hasAudio = !!detail?.audio_path;

  // Transcript ↔ audio: a segment's time plays the recording from there, and
  // the segment under the playhead is highlighted.
  const playerRef = useRef<AudioPlayerHandle>(null);
  const [activeSegment, setActiveSegment] = useState<number | null>(null);
  const handleTimeUpdate = useCallback(
    (seconds: number) =>
      setActiveSegment(segmentIndexAt(labeledSegments, seconds * 1000)),
    [labeledSegments],
  );
  // Listening to one speaker: the player plays only their parts of the
  // recording, skipping everyone else's, and stops after their last line.
  const speakers = useMemo(
    () => speakersOf(labeledSegments),
    [labeledSegments],
  );
  const [focusSpeaker, setFocusSpeaker] = useState<string | null>(null);
  const focusRanges = useMemo(
    () => (focusSpeaker ? speakerRanges(labeledSegments, focusSpeaker) : []),
    [labeledSegments, focusSpeaker],
  );
  useEffect(() => {
    // Another meeting, or a transcript without that speaker any more.
    if (focusSpeaker && !speakers.some((s) => s.speaker === focusSpeaker)) {
      setFocusSpeaker(null);
    }
  }, [speakers, focusSpeaker]);
  useEffect(() => {
    if (focusRanges.length === 0) return;
    const timer = window.setInterval(() => {
      const player = playerRef.current;
      if (!player?.isPlaying()) return;
      const ms = player.currentTime() * 1000;
      if (focusRanges.some((r) => ms >= r.start - 150 && ms < r.end)) return;
      const next = focusRanges.find((r) => r.start > ms);
      if (next) void player.playFrom(next.start / 1000);
      else player.pause();
    }, 80);
    return () => window.clearInterval(timer);
  }, [focusRanges]);
  const handleFocusSpeaker = useCallback(
    (speaker: string | null) => {
      setFocusSpeaker(speaker);
      if (speaker) {
        const first = speakerRanges(labeledSegments, speaker)[0];
        if (first) void playerRef.current?.playFrom(first.start / 1000);
      }
    },
    [labeledSegments],
  );

  const handleSeek = useCallback(
    (timestampMs: number) => {
      // Jumping to someone else's line means listening to everyone again.
      const seg = labeledSegments.find((s) => s.timestamp_ms === timestampMs);
      if (focusSpeaker && seg?.speaker?.trim() !== focusSpeaker) {
        setFocusSpeaker(null);
      }
      void playerRef.current?.playFrom(timestampMs / 1000);
    },
    [labeledSegments, focusSpeaker],
  );

  const loadAudio = useCallback(async () => {
    try {
      return convertFileSrc(await getMeetingAudioPath(meetingId));
    } catch (error) {
      toast.error(t("meeting.errors.audioFailed"), {
        description: errorMessage(error),
      });
      return null;
    }
  }, [meetingId, t]);

  const handleNotesChange = (value: string) => {
    setNotes(value);
    setNotesSave("saving");
    setNotesError(null);
    if (notesTimerRef.current) clearTimeout(notesTimerRef.current);
    notesTimerRef.current = setTimeout(() => {
      notesTimerRef.current = null;
      const seq = ++notesSeqRef.current;
      updateMeetingNotes(meetingId, value)
        .then(() => {
          if (seq !== notesSeqRef.current) return;
          setNotesSave("saved");
          // Keep the record in step, so nothing reads the stale copy later.
          setDetail((prev) => (prev ? { ...prev, notes: value } : prev));
        })
        .catch((error: unknown) => {
          if (seq !== notesSeqRef.current) return;
          setNotesSave("error");
          setNotesError(errorMessage(error));
        });
    }, NOTES_AUTOSAVE_MS);
  };

  const startEditingTitle = () => {
    setTitleDraft(detail?.title ?? "");
    setTitleError(null);
    setEditingTitle(true);
  };

  const handleSaveTitle = async () => {
    const next = titleDraft.trim();
    if (next === (detail?.title ?? "").trim()) {
      setEditingTitle(false);
      return;
    }
    try {
      await updateMeetingTitle(meetingId, next);
      setDetail((prev) => (prev ? { ...prev, title: next } : prev));
      patchMeeting(meetingId, { title: next });
      setEditingTitle(false);
    } catch (error) {
      // Stay in edit mode with the draft intact, error under the field.
      setTitleError(
        t("meeting.errors.renameFailed", { error: errorMessage(error) }),
      );
    }
  };

  const handleGenerateTitle = async () => {
    setGenerateTitleError(null);
    setGeneratingTitle(true);
    try {
      const next = await generateMeetingTitle(meetingId);
      setDetail((prev) => (prev ? { ...prev, title: next } : prev));
      patchMeeting(meetingId, { title: next });
    } catch (error) {
      setGenerateTitleError(
        t("meeting.errors.generateTitleFailed", {
          error: errorMessage(error),
        }),
      );
    } finally {
      setGeneratingTitle(false);
    }
  };

  const handleRetranscribe = async () => {
    const ok = await confirm({
      title: t("meeting.retranscribe.confirmTitle"),
      description: t("meeting.retranscribe.confirmText"),
      confirmLabel: t("meeting.retranscribe.button"),
    });
    if (!ok) return;
    setRetranscribeError(null);
    setCancellingRetranscribe(false);
    setRetranscribing(true);
    try {
      await retranscribeMeeting(meetingId);
      await load();
      void loadMeetings();
    } catch (error) {
      const message = errorMessage(error);
      if (message !== MEETING_IMPORT_CANCELLED) {
        setRetranscribeError(
          t("meeting.errors.retranscribeFailed", { error: message }),
        );
      }
    } finally {
      setRetranscribing(false);
      setCancellingRetranscribe(false);
    }
  };

  const handleCancelRetranscribe = async () => {
    setCancellingRetranscribe(true);
    try {
      await cancelMeetingImport();
    } catch (error) {
      setCancellingRetranscribe(false);
      toast.error(t("meeting.errors.cancelFailed"), {
        description: errorMessage(error),
      });
    }
  };

  const handleRegenerate = async () => {
    setRegenError(null);
    setRegenerating(true);
    const custom = customPrompt.trim();
    const arg = custom.length > 0 ? custom : (selectedTemplate ?? undefined);
    try {
      const result = await regenerateMeetingSummary(meetingId, arg);
      setDetail((prev) => (prev ? { ...prev, summary: result } : prev));
      patchMeeting(meetingId, { has_summary: result.trim().length > 0 });
    } catch (error) {
      setRegenError(
        t("meeting.errors.summaryFailed", { error: errorMessage(error) }),
      );
    } finally {
      setRegenerating(false);
    }
  };

  const handleExport = async () => {
    setExporting(true);
    try {
      const markdown = await exportMeetingMarkdown(meetingId);
      const path = await save({
        defaultPath: exportFilename(title),
        filters: [{ name: t("meeting.markdownFilter"), extensions: ["md"] }],
      });
      if (!path) return; // user cancelled
      await writeTextFile(path, markdown);
      toast.success(t("meeting.exported"));
    } catch (error) {
      toast.error(t("meeting.exportError"), {
        description: errorMessage(error),
      });
    } finally {
      setExporting(false);
    }
  };

  const templateOptions: SelectOption[] = templates.map((tpl) => ({
    value: tpl.id,
    label: tpl.name,
  }));

  // The panel is for when there is something to say: the transcript looks
  // failed, a run is under way, or the last one failed. Otherwise "Transcribe
  // again" is one quiet button in the transcript's own header.
  const canRetranscribe = !!detail && hasAudio && detail.status === "completed";
  const retranscribePanel = canRetranscribe &&
    (transcriptLooksFailed || retranscribing || !!retranscribeError) && (
      <RetranscribePanel
        looksFailed={transcriptLooksFailed}
        running={retranscribing}
        cancelling={cancellingRetranscribe}
        progress={retranscribeProgress}
        error={retranscribeError}
        onRequest={() => void handleRetranscribe()}
        onCancel={() => void handleCancelRetranscribe()}
      />
    );

  return (
    <div ref={rootRef} className="space-y-4">
      {dialog}
      <div className="flex flex-wrap items-center justify-between gap-2">
        <button
          ref={backRef}
          type="button"
          onClick={onBack}
          className="-ms-1.5 flex items-center gap-1 rounded-md px-1.5 py-1 text-[13px] text-sub hover:text-logo-primary transition-colors cursor-pointer focus:outline-none focus-visible:ring-2 focus-visible:ring-logo-primary/60"
        >
          <ChevronLeft width={16} height={16} className="rtl:rotate-180" />
          <span>{t("sidebar.meeting")}</span>
        </button>
        {detail && (
          <Button
            onClick={() => void handleExport()}
            variant="secondary"
            size="sm"
            disabled={exporting}
            className="shrink-0 whitespace-nowrap"
          >
            {exporting ? (
              <Loader2
                width={14}
                height={14}
                className="animate-spin"
                aria-hidden
              />
            ) : (
              <Download width={14} height={14} aria-hidden />
            )}
            <span>
              {exporting ? t("meeting.exporting") : t("meeting.export")}
            </span>
          </Button>
        )}
      </div>

      {loading && !detail && (
        <p className="flex items-center gap-2 text-sm text-sub" role="status">
          <Loader2
            width={14}
            height={14}
            className="animate-spin"
            aria-hidden
          />
          {t("meeting.loading")}
        </p>
      )}

      {loadError && (
        <div className="flex flex-wrap items-center gap-3">
          <InlineError>
            {t("meeting.loadError")} ({loadError})
          </InlineError>
          <Button variant="secondary" size="sm" onClick={() => void load()}>
            {t("common.retry")}
          </Button>
        </div>
      )}

      {detail && (
        <>
          {/* Title, then when and how long: one block, so the date never has
              to fight the toolbar for room. */}
          <header className="space-y-1.5">
            {editingTitle ? (
              <div className="space-y-1">
                <div className="flex flex-wrap items-center gap-2">
                  <input
                    ref={titleInputRef}
                    type="text"
                    value={titleDraft}
                    aria-label={t("meeting.renameTitle")}
                    aria-invalid={titleError ? true : undefined}
                    onChange={(e) => setTitleDraft(e.target.value)}
                    onKeyDown={(e) => {
                      if (e.key === "Enter") void handleSaveTitle();
                      if (e.key === "Escape") {
                        // Leave the field, not the meeting.
                        e.stopPropagation();
                        setEditingTitle(false);
                      }
                    }}
                    className="min-w-0 flex-1 basis-48 rounded-md border border-line bg-surface px-2 py-1 text-xl font-semibold text-text focus:border-logo-primary focus:ring-2 focus:ring-logo-primary/30 focus:outline-none"
                  />
                  <div className="flex items-center gap-2">
                    <Button
                      onClick={() => void handleSaveTitle()}
                      variant="primary-soft"
                      size="sm"
                    >
                      {t("meeting.save")}
                    </Button>
                    <Button
                      onClick={() => setEditingTitle(false)}
                      variant="secondary"
                      size="sm"
                    >
                      {t("meeting.cancel")}
                    </Button>
                  </div>
                </div>
                {titleError && (
                  <InlineError className="text-xs">{titleError}</InlineError>
                )}
              </div>
            ) : (
              <div className="space-y-1">
                <div className="flex items-start gap-1.5">
                  <h1 className="min-w-0 text-[22px] leading-tight font-bold tracking-tight break-words @md:text-[26px]">
                    {title}
                  </h1>
                  <div className="mt-0.5 flex shrink-0 items-center @md:mt-1">
                    <IconButton
                      onClick={startEditingTitle}
                      label={t("meeting.renameTitle")}
                    >
                      <Pencil width={14} height={14} />
                    </IconButton>
                    <IconButton
                      onClick={() => void handleGenerateTitle()}
                      label={t("meeting.generateTitle")}
                      disabled={
                        generatingTitle || detail.transcript.trim().length === 0
                      }
                    >
                      {generatingTitle ? (
                        <Loader2
                          width={14}
                          height={14}
                          className="animate-spin"
                        />
                      ) : (
                        <Sparkles width={14} height={14} />
                      )}
                    </IconButton>
                  </div>
                </div>
                {generateTitleError && (
                  <div className="flex flex-wrap items-center gap-2">
                    <InlineError className="text-xs">
                      {generateTitleError}
                    </InlineError>
                    {/* Almost every failure here is the AI provider/model
                        setup, which lives on Settings → AI. */}
                    <Button
                      variant="secondary"
                      size="sm"
                      onClick={() => void emit("navigate-section", "ai")}
                    >
                      {t("meeting.chooseAiModel")}
                    </Button>
                  </div>
                )}
              </div>
            )}
            <p className="flex flex-wrap items-center gap-x-2 gap-y-0.5 text-xs text-sub">
              <span>{formatMeetingDate(detail.started_at, locale)}</span>
              <span aria-hidden>•</span>
              <span className="tabular-nums">
                {formatDuration(detail.duration_ms, t)}
              </span>
              {cost && (
                <>
                  <span aria-hidden>•</span>
                  {/* Labelled as an estimate on purpose: the price table is a
                      snapshot of preview pricing, and free-tier quota and
                      billing discounts are invisible from here. */}
                  <span
                    className="tabular-nums"
                    title={t("meeting.costTooltip")}
                  >
                    {t("meeting.costEstimate", {
                      amount: formatCost(cost.usd),
                    })}
                    {!cost.complete && "+"}
                  </span>
                </>
              )}
            </p>
          </header>

          {/* A transcript that looks failed is the first thing to deal with. */}
          {transcriptLooksFailed && retranscribePanel}

          {/* One column of reading; on a wide window the chat moves beside it
              and stays in view, so a question can be asked while reading. */}
          <div className="grid grid-cols-1 gap-6 @[64rem]:grid-cols-[minmax(0,1fr)_22rem] @[64rem]:items-start @[64rem]:gap-8">
            <div className="min-w-0 space-y-6">
              {/* AI summary: the content first, its controls after. */}
              <section className="card space-y-3 p-4">
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <h2 className="flex items-center gap-1.5 text-xs font-semibold text-brand-text">
                    <Sparkles width={13} height={13} aria-hidden />
                    {t("meeting.summary")}
                  </h2>
                  {summary.length > 0 && (
                    <div className="flex items-center gap-1">
                      <Button
                        onClick={() => void handleRegenerate()}
                        variant="ghost"
                        size="sm"
                        disabled={!hasTranscript || regenerating}
                        className="whitespace-nowrap text-sub"
                      >
                        <RefreshCw
                          width={13}
                          height={13}
                          className={
                            regenerating
                              ? "animate-spin motion-reduce:animate-none"
                              : ""
                          }
                          aria-hidden
                        />
                        <span>
                          {regenerating
                            ? t("meeting.regenerating")
                            : t("meeting.regenerate")}
                        </span>
                      </Button>
                      <CopyButton
                        text={summary}
                        label={t("meeting.copySummary")}
                      />
                    </div>
                  )}
                </div>

                {summary.length > 0 ? (
                  <div
                    aria-busy={regenerating || undefined}
                    className={`transition-opacity ${regenerating ? "opacity-50" : ""}`}
                  >
                    <Markdown>{summary}</Markdown>
                  </div>
                ) : (
                  <div className="flex flex-col items-start gap-3 py-1">
                    <p className="text-[13px] text-sub">
                      {hasTranscript
                        ? t("meeting.noSummary")
                        : t("meeting.chat.noTranscript")}
                    </p>
                    <Button
                      onClick={() => void handleRegenerate()}
                      variant="primary-soft"
                      size="md"
                      disabled={!hasTranscript || regenerating}
                    >
                      {regenerating ? (
                        <Loader2
                          width={14}
                          height={14}
                          className="animate-spin"
                          aria-hidden
                        />
                      ) : (
                        <Sparkles width={14} height={14} aria-hidden />
                      )}
                      <span>
                        {regenerating
                          ? t("meeting.summarizing")
                          : t("meeting.generateSummary")}
                      </span>
                    </Button>
                  </div>
                )}

                {regenError && <InlineError>{regenError}</InlineError>}

                <div className="space-y-2 border-t border-line pt-3">
                  <SummaryLocationNote info={providerInfo} />
                  <SummaryControls
                    templateOptions={templateOptions}
                    selectedTemplate={selectedTemplate}
                    onSelectTemplate={setSelectedTemplate}
                    customPrompt={customPrompt}
                    onCustomPromptChange={setCustomPrompt}
                    disabled={!hasTranscript || regenerating}
                  />
                </div>
              </section>

              {/* Below the wide breakpoint the chat sits right under the
                  summary, where the side column would otherwise put it. */}
              {!wide && (
                <MeetingChat
                  meetingId={meetingId}
                  hasTranscript={hasTranscript}
                />
              )}

              {/* Editable user notes */}
              <section className="space-y-2">
                <div className="flex items-center justify-between gap-2">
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
                  aria-labelledby={`${notesId}-heading`}
                  value={notes}
                  onChange={(e) => handleNotesChange(e.target.value)}
                  placeholder={t("meeting.myNotesPlaceholder")}
                  className="field-sizing-content min-h-[5rem] w-full resize-none border-s-2 border-line bg-transparent ps-3.5 text-[14px] leading-relaxed text-text placeholder:text-faint focus:border-logo-primary focus:outline-none"
                />
                {notesSave === "error" && notesError && (
                  <InlineError className="text-xs">
                    {t("meeting.errors.notesSaveFailed", { error: notesError })}
                  </InlineError>
                )}
              </section>

              {/* Transcript with its recording: the player belongs to the
                  text it plays, and sticks to the top while the lines scroll
                  so the controls stay in reach after jumping to one. */}
              <section className="space-y-2">
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <SectionHeading>{t("meeting.transcript")}</SectionHeading>
                  <div className="flex items-center gap-1">
                    {canRetranscribe && !retranscribePanel && (
                      <Button
                        onClick={() => void handleRetranscribe()}
                        variant="ghost"
                        size="sm"
                        title={t("meeting.retranscribe.hint")}
                        className="whitespace-nowrap text-sub"
                      >
                        <AudioLines width={13} height={13} aria-hidden />
                        <span>{t("meeting.retranscribe.button")}</span>
                      </Button>
                    )}
                    <CopyButton
                      text={plainTranscriptText(
                        labeledSegments,
                        detail.transcript,
                      )}
                      disabled={!hasTranscript}
                      label={t("meeting.copyTranscript")}
                    />
                  </div>
                </div>

                {!transcriptLooksFailed && retranscribePanel}

                {hasAudio ? (
                  <div className="sticky top-0 z-10 -mx-1 bg-background px-1 py-2">
                    <div className="card px-3 py-2">
                      <AudioPlayer
                        ref={playerRef}
                        onLoadRequest={loadAudio}
                        onTimeUpdate={handleTimeUpdate}
                        className="w-full"
                      />
                      {speakers.length >= 2 && (
                        <div className="mt-2 border-t border-line pt-2">
                          <SpeakerFilter
                            speakers={speakers}
                            value={focusSpeaker}
                            onChange={handleFocusSpeaker}
                          />
                        </div>
                      )}
                    </div>
                  </div>
                ) : (
                  <p className="text-xs text-sub">{t("meeting.noAudio")}</p>
                )}

                {labeledSegments.length > 0 ? (
                  <PlainTranscript
                    segments={labeledSegments}
                    onSeek={hasAudio ? handleSeek : undefined}
                    activeIndex={activeSegment}
                    focusSpeaker={focusSpeaker}
                  />
                ) : hasTranscript ? (
                  <p className="text-[13px] leading-relaxed text-text whitespace-pre-wrap break-words select-text">
                    {detail.transcript}
                  </p>
                ) : (
                  <p className="text-[13px] text-sub">
                    {t("meeting.transcriptEmpty")}
                  </p>
                )}
              </section>
            </div>

            {wide && (
              <aside className="sticky top-4 min-w-0">
                <MeetingChat
                  meetingId={meetingId}
                  hasTranscript={hasTranscript}
                />
              </aside>
            )}
          </div>
        </>
      )}
    </div>
  );
};

interface RetranscribePanelProps {
  looksFailed: boolean;
  running: boolean;
  cancelling: boolean;
  progress: MeetingImportProgress | null;
  error: string | null;
  onRequest: () => void;
  onCancel: () => void;
}

// One row offering to transcribe the meeting again from its saved audio.
// Prominent when the transcript looks failed (empty or far too short),
// otherwise a quiet secondary action.
const RetranscribePanel: React.FC<RetranscribePanelProps> = ({
  looksFailed,
  running,
  cancelling,
  progress,
  error,
  onRequest,
  onCancel,
}) => {
  const { t } = useTranslation();
  const pct =
    progress?.progress != null ? Math.round(progress.progress * 100) : null;

  return (
    <div
      className={`rounded-xl px-3 py-2 space-y-1 ${
        looksFailed
          ? "border border-logo-primary/40 bg-logo-primary/10"
          : "border border-line bg-mid-gray/5"
      }`}
    >
      <div className="flex flex-wrap items-center gap-x-3 gap-y-2">
        {running ? (
          <Loader2
            width={15}
            height={15}
            className="shrink-0 animate-spin text-logo-primary"
            aria-hidden
          />
        ) : (
          <AudioLines
            width={15}
            height={15}
            className="shrink-0 text-sub"
            aria-hidden
          />
        )}
        <p
          className={`min-w-0 flex-1 basis-40 text-xs ${looksFailed && !running ? "text-text" : "text-sub"}`}
          role={running ? "status" : undefined}
        >
          {running
            ? cancelling
              ? t("meeting.retranscribe.cancelling")
              : `${t(`meeting.import.stage.${progress?.stage ?? "decoding"}`)}${
                  pct != null ? ` · ${pct}%` : ""
                }`
            : looksFailed
              ? t("meeting.retranscribe.failedHint")
              : t("meeting.retranscribe.hint")}
        </p>
        {running ? (
          <Button
            onClick={onCancel}
            variant="secondary"
            size="sm"
            disabled={cancelling}
            className="flex items-center gap-1 shrink-0"
          >
            <X width={13} height={13} aria-hidden />
            <span>{t("meeting.cancel")}</span>
          </Button>
        ) : (
          <Button
            onClick={onRequest}
            variant={looksFailed ? "primary-soft" : "secondary"}
            size="sm"
            className="shrink-0"
          >
            {t("meeting.retranscribe.button")}
          </Button>
        )}
      </div>
      {error && <InlineError className="text-xs">{error}</InlineError>}
    </div>
  );
};
