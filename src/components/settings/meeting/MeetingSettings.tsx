import React, { useEffect, useMemo, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { Loader2, Mic } from "lucide-react";

import { LiveSession } from "./LiveSession";
import { MeetingHistory } from "./MeetingHistory";
import { MeetingDetail } from "./MeetingDetail";
import { ImportRecording } from "./ImportRecording";
import { Button } from "../../ui/Button";
import { InlineError } from "./shared";
import { summaryProviderInfo } from "@/lib/meeting";
import { useModelStore } from "@/stores/modelStore";
import { useSettingsStore } from "@/stores/settingsStore";
import { isLiveMeeting, useMeetingStore } from "@/stores/meetingStore";
import { isCloudModel, meetingModelId } from "@/lib/utils/model";

// The Meetings page, one view instead of tabs: the list of meetings with a
// Start button, the live workspace while recording, and a meeting's detail
// when one is opened. When a meeting finishes, its detail opens by itself.
//
// The session lives in the app-wide meeting store, so this page can unmount
// without losing a running meeting's transcript, notes or status.
export const MeetingsPage: React.FC = () => {
  const { t } = useTranslation();
  const [detailId, setDetailId] = useState<number | null>(null);

  const status = useMeetingStore((s) => s.status);
  const busy = useMeetingStore((s) => s.busy);
  const start = useMeetingStore((s) => s.start);
  const error = useMeetingStore((s) => s.error);
  const interrupted = useMeetingStore((s) => s.interrupted);
  const liveMeetingId = useMeetingStore((s) => s.meetingId);
  const isActive = status !== "idle";

  const settings = useSettingsStore((s) => s.settings);
  const models = useModelStore((s) => s.models);

  // Cloud meeting models have no live per-segment pass; the workspace says so
  // instead of "listening…". Read from the MEETING model, not dictation's.
  const selectedIsCloud = isCloudModel(
    models.find((m) => m.id === meetingModelId(settings)),
  );
  const templates = useMemo(
    () => settings?.meeting_summary_templates ?? [],
    [settings?.meeting_summary_templates],
  );
  const providerInfo = useMemo(() => summaryProviderInfo(settings), [settings]);

  const openDetail = (id: number) => {
    // The live meeting is shown by the workspace, not as a saved record.
    if (isLiveMeeting(id, { status, meetingId: liveMeetingId })) {
      setDetailId(null);
      return;
    }
    returnFocusRef.current = id;
    setDetailId(id);
  };

  // Coming back from a meeting puts keyboard focus on the row it was opened
  // from, instead of dropping it at the top of the document.
  const returnFocusRef = useRef<number | null>(null);
  useEffect(() => {
    if (detailId !== null || returnFocusRef.current === null) return;
    const id = returnFocusRef.current;
    returnFocusRef.current = null;
    const frame = requestAnimationFrame(() => {
      document
        .querySelector<HTMLElement>(`[data-meeting-row="${id}"]`)
        ?.focus({ preventScroll: false });
    });
    return () => cancelAnimationFrame(frame);
  }, [detailId]);

  // Starting a meeting always shows the live workspace.
  useEffect(() => {
    if (status === "running") setDetailId(null);
  }, [status]);

  // Stop → finalize → idle: open the meeting that just ended, where its
  // transcript, notes and (auto) summary are. The store reports it only once
  // the row is known to be saved: an empty session is discarded, and opening
  // its in-progress id would show "Meeting N not found".
  useEffect(
    () =>
      useMeetingStore.subscribe(
        (s) => s.finishedMeetingId,
        (id) => {
          if (id != null) setDetailId(id);
        },
      ),
    [],
  );

  // The tray / mascot / another page asks for a meeting to be opened.
  const openRequest = useMeetingStore((s) => s.openRequest);
  const clearOpenRequest = useMeetingStore((s) => s.clearOpenRequest);
  useEffect(() => {
    if (openRequest === null) return;
    clearOpenRequest();
    openDetail(openRequest);
    // openDetail only reads the current status; the request is the trigger.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [openRequest, clearOpenRequest]);

  if (detailId !== null) {
    return (
      // The pages size themselves from this container, not the viewport: the
      // sidebar takes a fixed slice of the window, so viewport breakpoints
      // fire long before the content has the room they assume.
      <div className="@container w-full">
        <div className="mx-auto w-full max-w-3xl @[64rem]:max-w-[72rem]">
          <MeetingDetail
            key={detailId}
            meetingId={detailId}
            templates={templates}
            providerInfo={providerInfo}
            onBack={() => setDetailId(null)}
          />
        </div>
      </div>
    );
  }

  return (
    <div className="@container w-full">
      <div
        className={`mx-auto w-full max-w-3xl space-y-5 ${isActive ? "@[64rem]:max-w-[64rem]" : ""}`}
      >
        {/* While a meeting runs, the session's own header (title, timer, Stop)
            is the page header; a second title above it only pushed it down. */}
        {!isActive && (
          <header className="flex flex-wrap items-center justify-between gap-x-3 gap-y-2">
            <h1 className="text-[26px] leading-tight font-bold tracking-tight">
              {t("sidebar.meeting")}
            </h1>
            <div className="flex flex-wrap items-center gap-2">
              <ImportRecording
                compact
                disabled={false}
                onImported={openDetail}
              />
              <Button
                variant="primary"
                size="md"
                disabled={busy}
                className="whitespace-nowrap"
                onClick={() => void start()}
              >
                {busy ? (
                  <Loader2
                    width={14}
                    height={14}
                    className="animate-spin"
                    aria-hidden
                  />
                ) : (
                  <Mic width={14} height={14} aria-hidden />
                )}
                <span>{t("meeting.startMeeting")}</span>
              </Button>
            </div>
          </header>
        )}

        {(isActive || interrupted.length > 0) && (
          <LiveSession selectedIsCloud={selectedIsCloud} />
        )}

        {!isActive && (
          <>
            {error && (
              <InlineError className="px-1 text-xs">{error}</InlineError>
            )}
            <MeetingHistory
              onOpen={openDetail}
              onDeleted={(id) => {
                if (detailId === id) setDetailId(null);
              }}
            />
          </>
        )}
      </div>
    </div>
  );
};
