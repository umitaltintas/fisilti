import React, { useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { AlertCircle, Check, MicOff, X } from "lucide-react";
import "./RecordingOverlay.css";
import { commands } from "@/bindings";
import i18n, { syncLanguageFromSettings } from "@/i18n";
import { getLanguageDirection } from "@/lib/utils/rtl";
import { useTauriEvent } from "@/hooks/useTauriEvent";

/** Payload of `show-overlay` (`OverlayUpdate` in overlay.rs). */
interface OverlayUpdate {
  state: "recording" | "transcribing" | "processing" | "done" | "error";
  /** done: the app the text went into. */
  app: string | null;
  /** done: the AI edit changed something. */
  corrected: boolean;
  /** done: how many words of the selected text were corrected. */
  fixed: number | null;
  /** done: one undo takes the text back. */
  can_undo: boolean;
  /** error: which step failed. */
  stage: string | null;
  /** error: the text is on the clipboard instead. */
  on_clipboard: boolean;
}

/** Words heard so far: `settled` no longer changes, `pending` still may. */
interface LiveText {
  settled: string;
  pending: string;
}

const NO_TEXT: LiveText = { settled: "", pending: "" };
const BAR_COUNT = 7;
/** Room around the pill for its shadow. */
const MARGIN = 10;

/** The microphone level. Writes to the bars directly: the level changes many
 * times a second and nothing else on the overlay depends on it. */
const LevelBars: React.FC<{ active: boolean }> = ({ active }) => {
  const barsRef = useRef<HTMLSpanElement>(null);
  const levelsRef = useRef<number[]>(Array(BAR_COUNT).fill(0));

  const draw = () => {
    const bars = barsRef.current?.children;
    if (!bars) return;
    levelsRef.current.forEach((level, i) => {
      const height = Math.min(20, 4 + Math.pow(level, 0.7) * 16);
      (bars[i] as HTMLElement).style.height = `${height}px`;
    });
  };

  useTauriEvent<number[]>(
    "mic-level",
    (levels) => {
      levelsRef.current = levelsRef.current.map(
        (previous, i) => previous * 0.6 + (levels[i] || 0) * 0.4,
      );
      draw();
    },
    active,
  );

  useEffect(() => {
    if (active) return;
    levelsRef.current = Array(BAR_COUNT).fill(0);
    barsRef.current
      ?.querySelectorAll("i")
      .forEach((bar) => bar.style.removeProperty("height"));
  }, [active]);

  return (
    <span
      ref={barsRef}
      className={`bars ${active ? "" : "bars-working"}`}
      aria-hidden
    >
      {Array.from({ length: BAR_COUNT }, (_, i) => (
        <i key={i} style={{ animationDelay: `${i * 90}ms` }} />
      ))}
    </span>
  );
};

const RecordingOverlay: React.FC = () => {
  const { t } = useTranslation();
  const [visible, setVisible] = useState(false);
  const [update, setUpdate] = useState<OverlayUpdate | null>(null);
  const [text, setText] = useState<LiveText>(NO_TEXT);
  const [undoFailed, setUndoFailed] = useState(false);
  const pillRef = useRef<HTMLDivElement>(null);
  const state = update?.state ?? "recording";

  useTauriEvent<OverlayUpdate>("show-overlay", (next) => {
    if (next.state === "recording") {
      setText(NO_TEXT);
      void syncLanguageFromSettings().catch(() => undefined);
    }
    setUndoFailed(false);
    setUpdate(next);
    setVisible(true);
  });

  useTauriEvent("hide-overlay", () => setVisible(false));

  useTauriEvent<LiveText>("overlay-text", (next) => {
    if (state === "recording") setText(next);
  });

  // The window is only as large as the pill, because a transparent window
  // still catches the clicks meant for whatever is behind it.
  useEffect(() => {
    const pill = pillRef.current;
    if (!pill) return;
    const fit = () =>
      void commands.resizeRecordingOverlay(
        pill.offsetWidth + 2 * MARGIN,
        pill.offsetHeight + 2 * MARGIN,
      );
    fit();
    const observer = new ResizeObserver(fit);
    observer.observe(pill);
    return () => observer.disconnect();
  }, []);

  const hasText = text.settled !== "" || text.pending !== "";
  const showText =
    hasText && (state === "recording" || state === "transcribing");

  const undo = async () => {
    const result = await commands.undoLastDictation();
    if (result.status === "error") setUndoFailed(true);
  };

  let content: React.ReactNode;
  if (state === "recording" || state === "transcribing") {
    content = (
      <>
        <LevelBars active={state === "recording"} />
        {showText ? (
          <span className="live">
            <span>
              {text.settled}
              <span className="pending">
                {text.settled && text.pending ? " " : ""}
                {text.pending}
              </span>
            </span>
          </span>
        ) : (
          state === "transcribing" && <span>{t("overlay.transcribing")}</span>
        )}
        {state === "recording" && (
          <button
            type="button"
            className="round"
            aria-label={t("overlay.cancel")}
            title={t("overlay.cancel")}
            onClick={() => void commands.cancelOperation()}
          >
            <X width={14} height={14} aria-hidden />
          </button>
        )}
      </>
    );
  } else if (state === "processing") {
    content = (
      <>
        <LevelBars active={false} />
        <span>{t("overlay.processing")}</span>
        <button
          type="button"
          className="action"
          onClick={() => void commands.skipAiEdit()}
        >
          {t("overlay.skipEdit")}
        </button>
      </>
    );
  } else if (state === "done") {
    content = (
      <>
        <Check width={16} height={16} className="ok" aria-hidden />
        <span className="one-line">
          {undoFailed
            ? t("overlay.undoFailed")
            : update?.fixed === 0
              ? t("overlay.nothingToFix")
              : update?.fixed
                ? t("overlay.fixed", { count: update.fixed })
                : update?.corrected
                  ? t("overlay.doneCorrected")
                  : t("overlay.done")}
          {!undoFailed && update?.app && (
            <span className="quiet"> {update.app}</span>
          )}
        </span>
        {update?.can_undo && !undoFailed && (
          <button type="button" className="action" onClick={() => void undo()}>
            {t("overlay.undo")}
          </button>
        )}
      </>
    );
  } else {
    const stage = update?.stage ?? "generic";
    const unheard = stage === "no_speech";
    const Icon = unheard ? MicOff : AlertCircle;
    content = (
      <>
        <Icon
          width={16}
          height={16}
          className={unheard ? "quiet" : "warn"}
          aria-hidden
        />
        <span>
          {update?.on_clipboard
            ? t("overlay.error.pasteClipboard")
            : t(`overlay.error.${stage}`, {
                defaultValue: t("overlay.error.generic"),
              })}
        </span>
        {stage === "paste" && (
          <button
            type="button"
            className="action"
            onClick={() => void commands.retryLastInsert()}
          >
            {t("common.retry")}
          </button>
        )}
      </>
    );
  }

  return (
    <div
      ref={pillRef}
      dir={getLanguageDirection(i18n.language)}
      className={`pill ${visible ? "visible" : ""} ${showText ? "with-text" : ""}`}
      role={state === "error" ? "alert" : "status"}
      // Live words would be read out again with every change.
      aria-live={state === "recording" ? "off" : undefined}
    >
      {content}
    </div>
  );
};

export default RecordingOverlay;
