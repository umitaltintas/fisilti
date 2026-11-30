import i18n from "@/i18n";
import React, { useEffect, useId, useState } from "react";
import { useTranslation } from "react-i18next";
import type { TFunction } from "i18next";
import {
  AlertCircle,
  Check,
  ChevronRight,
  Cloud,
  Copy,
  Loader2,
  Lock,
} from "lucide-react";

import { Select, type SelectOption } from "../../ui/Select";
import { IconButton } from "../../ui/IconButton";
import { useCopyToClipboard } from "@/hooks/useCopyToClipboard";
import {
  getTranscriptionLocation,
  type SummaryProviderInfo,
  type TranscriptSegment,
} from "@/lib/meeting";
import type { NotesSaveState } from "@/stores/meetingStore";

/** Copy-to-clipboard icon button. Shows a check only after the copy
 * actually succeeded. */
export const CopyButton: React.FC<{
  text: string;
  disabled?: boolean;
  label: string;
}> = ({ text, disabled, label }) => {
  const { t } = useTranslation();
  const { copied, copy } = useCopyToClipboard();

  return (
    <IconButton
      onClick={() => void copy(text)}
      disabled={disabled}
      label={copied ? t("meeting.copied") : label}
    >
      {copied ? (
        <Check width={16} height={16} />
      ) : (
        <Copy width={16} height={16} />
      )}
    </IconButton>
  );
};

/** Truthful save indicator for notes: says "Saved" only once the backend
 * confirmed it, and says so plainly when a save failed or cannot happen. */
export const NotesSaveIndicator: React.FC<{
  state: NotesSaveState;
  error?: string | null;
}> = ({ state, error }) => {
  const { t } = useTranslation();
  if (state === "idle") return null;
  const base = "inline-flex items-center gap-1 text-[11px] font-medium";
  if (state === "saving") {
    return (
      <span className={`${base} text-sub`} role="status">
        <Loader2 width={10} height={10} className="animate-spin" aria-hidden />
        {t("meeting.notesSaving")}
      </span>
    );
  }
  if (state === "saved") {
    return (
      <span className={`${base} text-sub`} role="status">
        <Check width={10} height={10} aria-hidden />
        {t("meeting.notesSaved")}
      </span>
    );
  }
  if (state === "pending") {
    return (
      <span className={`${base} text-sub`} role="status">
        {t("meeting.notesNotSavedYet")}
      </span>
    );
  }
  return (
    <span
      className={`${base} text-rec`}
      role="alert"
      title={error ?? undefined}
    >
      <AlertCircle width={10} height={10} aria-hidden />
      {t("meeting.notesSaveFailed")}
    </span>
  );
};

// Render a transcript as a clean, chronological flow of plain text lines.
//
// Speaker attribution ("You" / "Others") was removed: it was source-based
// (mic vs system audio), not real diarization, and broke down on speaker
// output where the mic re-captures the remote voice and mislabels it. The
// backend still de-duplicates echoed segments, so this stays a single clean
// transcript without doubled lines.
//
// With `onSeek`, every segment gets its start time as a button that plays the
// recording from there, and `activeIndex` marks the segment being played.
export const PlainTranscript: React.FC<{
  segments: TranscriptSegment[];
  /** Smaller text, for the live transcript rail. The default is body-sized:
   * the transcript of a finished meeting is content, not a caption. */
  compact?: boolean;
  /** Play the recording from a segment's start (milliseconds). */
  onSeek?: (timestampMs: number) => void;
  /** Index of the segment under the playhead, if any. */
  activeIndex?: number | null;
  /** While listening to one speaker: their lines stay, the rest fade. */
  focusSpeaker?: string | null;
}> = ({
  segments,
  compact = false,
  onSeek,
  activeIndex = null,
  focusSpeaker = null,
}) => {
  const { t } = useTranslation();
  return (
    <div
      className={
        compact
          ? "space-y-2.5 text-xs leading-relaxed"
          : "space-y-2 text-[13px] leading-relaxed"
      }
    >
      {segments.map((seg, i) => {
        const body = (
          <>
            {/* Speaker labels come from speaker identification (Gemini or
                on-device); shown where the speaker changes, not on every
                line of the same turn. */}
            {seg.speaker &&
              seg.speaker.trim().length > 0 &&
              seg.speaker !== segments[i - 1]?.speaker && (
                <p className="text-[11px] font-semibold text-sub select-text">
                  {speakerName(seg.speaker, t)}
                </p>
              )}
            <p className="whitespace-pre-wrap break-words select-text text-text">
              {seg.text}
            </p>
            {/* Live-translated segments carry both directions; the translation
                sits under the original so the original stays the primary
                reading. */}
            {seg.translation && seg.translation.trim().length > 0 && (
              <p className="whitespace-pre-wrap break-words select-text text-brand-text ps-3 border-s border-logo-primary/30">
                {seg.translation}
              </p>
            )}
          </>
        );
        if (!onSeek) {
          return (
            <div key={i} className="space-y-0.5">
              {body}
            </div>
          );
        }
        const active = i === activeIndex;
        const faded = focusSpeaker !== null && seg.speaker !== focusSpeaker;
        const time = formatElapsed(seg.timestamp_ms / 1000);
        return (
          <div
            key={i}
            aria-current={active ? "true" : undefined}
            className={`-mx-1.5 flex scroll-mt-24 gap-2 rounded-md px-1.5 py-0.5 transition-[background-color,opacity] ${active ? "bg-logo-primary/10" : ""} ${faded ? "opacity-35" : ""}`}
          >
            <button
              type="button"
              onClick={() => onSeek(seg.timestamp_ms)}
              aria-label={t("meeting.playFrom", { time })}
              className={`-my-1 min-w-[2.75rem] shrink-0 self-start cursor-pointer scroll-mt-24 rounded px-1 py-[5px] text-start text-[11px] leading-4 tabular-nums transition-colors hover:text-logo-primary focus:outline-none focus-visible:ring-2 focus-visible:ring-logo-primary/60 ${active ? "font-semibold text-brand-text" : "text-sub"}`}
            >
              {time}
            </button>
            <div className="min-w-0 flex-1 space-y-0.5">{body}</div>
          </div>
        );
      })}
    </div>
  );
};

/** A stretch of the recording, in milliseconds. */
export interface TimeRange {
  start: number;
  end: number;
}

/** Longest a segment without an end time is assumed to last. */
const MAX_SEGMENT_MS = 30_000;
/** Gaps shorter than this between one speaker's lines are played through. */
const JOIN_GAP_MS = 400;

/** The labelled speakers of a transcript in order of first appearance, with
 * how long each talks (milliseconds). */
export function speakersOf(
  segments: TranscriptSegment[],
): { speaker: string; ms: number }[] {
  const out: { speaker: string; ms: number }[] = [];
  segments.forEach((seg, i) => {
    const speaker = seg.speaker?.trim();
    if (!speaker) return;
    const range = segmentRange(segments, i);
    const entry = out.find((e) => e.speaker === speaker);
    if (entry) entry.ms += range.end - range.start;
    else out.push({ speaker, ms: range.end - range.start });
  });
  return out;
}

/** Where segment `i` sits in the recording: its own end when known, else up
 * to the next segment (capped). */
function segmentRange(segments: TranscriptSegment[], i: number): TimeRange {
  const seg = segments[i];
  const start = seg.timestamp_ms;
  const cap = start + MAX_SEGMENT_MS;
  if (seg.end_ms != null && seg.end_ms > start) {
    return { start, end: Math.min(seg.end_ms, cap) };
  }
  const next = segments.slice(i + 1).find((s) => s.timestamp_ms > start);
  return {
    start,
    end: Math.min(next ? next.timestamp_ms : start + 5_000, cap),
  };
}

/** The parts of the recording where `speaker` talks, sorted and merged. */
export function speakerRanges(
  segments: TranscriptSegment[],
  speaker: string,
): TimeRange[] {
  const ranges = segments
    .map((seg, i) =>
      seg.speaker?.trim() === speaker ? segmentRange(segments, i) : null,
    )
    .filter((r): r is TimeRange => r !== null)
    .sort((a, b) => a.start - b.start);
  const merged: TimeRange[] = [];
  for (const r of ranges) {
    const last = merged[merged.length - 1];
    if (last && r.start - last.end < JOIN_GAP_MS) {
      last.end = Math.max(last.end, r.end);
    } else {
      merged.push({ ...r });
    }
  }
  return merged;
}

/** Index of the last segment starting at or before `ms`, or null before the
 * first one. Segments are sorted by start time. */
export function segmentIndexAt(
  segments: TranscriptSegment[],
  ms: number,
): number | null {
  let lo = 0;
  let hi = segments.length - 1;
  let found: number | null = null;
  while (lo <= hi) {
    const mid = (lo + hi) >> 1;
    if (segments[mid].timestamp_ms <= ms) {
      found = mid;
      lo = mid + 1;
    } else {
      hi = mid - 1;
    }
  }
  return found;
}

// The backend stores speaker labels as "Speaker N" (the Gemini path and the
// on-device one alike), plus "You" / "Other" for a meeting held on
// headphones; show them in the UI language.
export const speakerName = (
  raw: string,
  t: (key: string, options?: Record<string, unknown>) => string,
): string => {
  const label = raw.trim();
  if (label === "You") return t("meeting.speakerYou");
  if (label === "Other") return t("meeting.speakerOthers");
  const match = /^Speaker (\d+)$/.exec(label);
  return match ? t("meeting.speakerLabel", { n: Number(match[1]) }) : label;
};

// Build a copy-friendly transcript: one line per segment.
// Falls back to the plain joined transcript when no segments are available.
export const plainTranscriptText = (
  segments: TranscriptSegment[],
  fallback: string,
): string => {
  if (segments.length === 0) return fallback;
  return segments
    .map((seg) => {
      const speaker = seg.speaker?.trim();
      const line = speaker ? `${speaker}: ${seg.text}` : seg.text;
      return seg.translation && seg.translation.trim().length > 0
        ? `${line}\n${seg.translation}`
        : line;
    })
    .join("\n");
};

// Honest indicator for where TRANSCRIPTION runs. This used to claim
// "100% on-device" unconditionally, which stopped being true the moment a cloud
// transcription model or a Gemini path could be selected. A privacy claim that
// is only usually right is worse than none: it is exactly when someone stops
// checking that it misleads them.
export const OnDeviceBadge: React.FC = () => {
  const { t } = useTranslation();
  const [cloudProviders, setCloudProviders] = useState<string[] | null>(null);

  useEffect(() => {
    let cancelled = false;
    void getTranscriptionLocation().then((info) => {
      if (!cancelled) setCloudProviders(info.cloudProviders);
    });
    return () => {
      cancelled = true;
    };
  }, []);

  // Say nothing until we know. Showing the on-device claim optimistically and
  // correcting it a moment later is the same lie, just briefer.
  if (cloudProviders === null) return null;

  if (cloudProviders.length > 0) {
    return (
      <span className="inline-flex items-center gap-1.5 rounded-full bg-mid-gray/15 px-2.5 py-1 text-[11px] font-medium text-sub">
        <Cloud width={12} height={12} aria-hidden />
        {t("meeting.cloudBadge", { providers: cloudProviders.join(", ") })}
      </span>
    );
  }

  return (
    <span className="inline-flex items-center gap-1.5 rounded-full bg-logo-primary/10 px-2.5 py-1 text-[11px] font-medium text-logo-primary">
      <Lock width={12} height={12} aria-hidden />
      {t("meeting.onDeviceBadge")}
    </span>
  );
};

// Honest indicator for where the SUMMARY runs (local vs a cloud provider).
export const SummaryLocationNote: React.FC<{
  info: SummaryProviderInfo | null;
}> = ({ info }) => {
  const { t } = useTranslation();
  if (!info) return null;
  if (info.location === "none") {
    return (
      <p className="text-[11px] text-sub">{t("meeting.summaryNoProvider")}</p>
    );
  }
  if (info.location === "local") {
    return (
      <p className="inline-flex items-center gap-1.5 text-[11px] text-sub">
        <Lock width={11} height={11} className="text-ok" aria-hidden />
        {t("meeting.summaryLocal")}
      </p>
    );
  }
  return (
    <p className="inline-flex items-center gap-1.5 text-[11px] text-sub">
      <Cloud width={11} height={11} className="shrink-0" aria-hidden />
      {t("meeting.summaryCloud", { provider: info.label })}
    </p>
  );
};

// Small uppercase section heading used across the meeting panels.
export const SectionHeading: React.FC<{
  children: React.ReactNode;
  className?: string;
  id?: string;
}> = ({ children, className = "", id }) => (
  <h2 id={id} className={`text-xs font-semibold text-sub ${className}`}>
    {children}
  </h2>
);

/** Inline error line, the same everywhere on the meeting pages. */
export const InlineError: React.FC<{
  children: React.ReactNode;
  className?: string;
}> = ({ children, className = "" }) => (
  <p
    role="alert"
    className={`text-sm text-rec whitespace-pre-wrap break-words ${className}`}
  >
    {children}
  </p>
);

export function formatElapsed(seconds: number): string {
  const total = Math.max(0, Math.floor(seconds));
  const hours = Math.floor(total / 3600);
  const mins = Math.floor((total % 3600) / 60);
  const secs = total % 60;
  const mm = mins.toString().padStart(2, "0");
  const ss = secs.toString().padStart(2, "0");
  // Past one hour, render h:mm:ss so the minutes don't roll over past 59.
  return hours > 0 ? `${hours}:${mm}:${ss}` : `${mm}:${ss}`;
}

// Format an epoch-ms timestamp using the user's locale (no hardcoded format).
export function formatMeetingDate(epochMs: number, locale: string): string {
  try {
    const date = new Date(epochMs);
    if (isNaN(date.getTime())) return "";
    return new Intl.DateTimeFormat(locale, {
      year: "numeric",
      month: "short",
      day: "numeric",
      hour: "2-digit",
      minute: "2-digit",
    }).format(date);
  } catch {
    return "";
  }
}

// Format only the time-of-day portion (used under day group headers where the
// date would be redundant).
export function formatMeetingTime(epochMs: number, locale: string): string {
  try {
    const date = new Date(epochMs);
    if (isNaN(date.getTime())) return "";
    return new Intl.DateTimeFormat(locale, {
      hour: "2-digit",
      minute: "2-digit",
    }).format(date);
  } catch {
    return "";
  }
}

// Format a duration in ms as a localized "1 h 5 min" (>= 1h) or `mm:ss`.
export function formatDuration(durationMs: number, t: TFunction): string {
  const totalSeconds = Math.max(0, Math.floor(durationMs / 1000));
  const hours = Math.floor(totalSeconds / 3600);
  const mins = Math.floor((totalSeconds % 3600) / 60);
  const secs = totalSeconds % 60;
  if (hours > 0) {
    return t("meeting.durationHoursMinutes", { hours, minutes: mins });
  }
  const unit = (value: number, name: "minute" | "second") =>
    new Intl.NumberFormat(i18n.language, {
      style: "unit",
      unit: name,
      unitDisplay: "short",
    }).format(value);
  return mins > 0 ? unit(mins, "minute") : unit(secs, "second");
}

// Build a safe-ish default export filename from a meeting title.
export function exportFilename(title: string): string {
  const base = title.trim() || "meeting";
  const slug = base
    .replace(/[\\/:*?"<>|]/g, "")
    .replace(/\s+/g, "-")
    .slice(0, 60);
  return `${slug || "meeting"}.md`;
}

// Summary template picker + custom-prompt field, tucked behind a disclosure so
// the default flow stays a single "Generate" button. Used by both the live
// summary panel and the detail view's regenerate controls.
interface SummaryControlsProps {
  templateOptions: SelectOption[];
  selectedTemplate: string | null;
  onSelectTemplate: (value: string | null) => void;
  customPrompt: string;
  onCustomPromptChange: (value: string) => void;
  disabled?: boolean;
}

export const SummaryControls: React.FC<SummaryControlsProps> = ({
  templateOptions,
  selectedTemplate,
  onSelectTemplate,
  customPrompt,
  onCustomPromptChange,
  disabled,
}) => {
  const { t } = useTranslation();
  const promptId = useId();
  return (
    <details className="group">
      <summary className="flex w-fit items-center gap-1 cursor-pointer list-none rounded text-xs text-sub hover:text-logo-primary transition-colors select-none focus:outline-none focus-visible:ring-2 focus-visible:ring-logo-primary/60 [&::-webkit-details-marker]:hidden">
        <ChevronRight
          width={14}
          height={14}
          className="transition-transform group-open:rotate-90 rtl:rotate-180 rtl:group-open:rotate-90"
          aria-hidden
        />
        <span>{t("meeting.summaryOptions")}</span>
      </summary>
      <div className="mt-3 space-y-2">
        <div className="space-y-1">
          <p className="text-[11px] font-medium text-sub">
            {t("meeting.template")}
          </p>
          <Select
            value={selectedTemplate}
            options={templateOptions}
            onChange={onSelectTemplate}
            isClearable={false}
            disabled={disabled}
            placeholder={t("meeting.template")}
          />
        </div>
        <div className="space-y-1">
          <label
            htmlFor={promptId}
            className="text-[11px] font-medium text-sub"
          >
            {t("meeting.customPrompt")}
          </label>
          <textarea
            id={promptId}
            value={customPrompt}
            onChange={(e) => onCustomPromptChange(e.target.value)}
            placeholder={t("meeting.customPromptPlaceholder")}
            disabled={disabled}
            className="w-full min-h-[3rem] resize-y rounded-md border border-line bg-mid-gray/5 p-2 text-sm text-text/90 placeholder:text-faint focus:border-logo-primary focus:outline-none focus:ring-1 focus:ring-logo-primary disabled:opacity-50"
          />
        </div>
      </div>
    </details>
  );
};
