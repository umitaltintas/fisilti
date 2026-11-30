import React, { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { listen } from "@tauri-apps/api/event";

import { ToggleSwitch } from "../../ui";
import { Button } from "../../ui/Button";
import { InlineError } from "./shared";
import { commands, type SpeakerModelStatus } from "@/bindings";
import { useSettingsStore } from "@/stores/settingsStore";

/** Status of the on-device speaker model, kept current by its event. */
const useSpeakerModelStatus = (): SpeakerModelStatus | null => {
  const [status, setStatus] = useState<SpeakerModelStatus | null>(null);
  useEffect(() => {
    let cancelled = false;
    void commands.getSpeakerModelStatus().then((s) => {
      if (!cancelled) setStatus(s);
    });
    const unlisten = listen<SpeakerModelStatus>(
      "speaker-model-status",
      (event) => setStatus(event.payload),
    );
    return () => {
      cancelled = true;
      void unlisten.then((fn) => fn());
    };
  }, []);
  return status;
};

// "Identify speakers": one switch for both the Gemini pass and the on-device
// speaker model. Turning it on fetches the model (~27 MB) in the background;
// its progress and any failure show here.
export const IdentifySpeakersRow: React.FC = () => {
  const { t } = useTranslation();
  const enabled = useSettingsStore(
    (s) => s.settings?.meeting_identify_speakers ?? true,
  );
  const busy = useSettingsStore(
    (s) => s.isUpdating.meeting_identify_speakers === true,
  );
  const updateSetting = useSettingsStore((s) => s.updateSetting);
  const status = useSpeakerModelStatus();
  const [retrying, setRetrying] = useState(false);

  const retry = async () => {
    setRetrying(true);
    try {
      await commands.downloadSpeakerModel();
    } finally {
      setRetrying(false);
    }
  };

  const description =
    enabled && status?.state === "downloading"
      ? t("meeting.identifySpeakers.downloading", {
          percent: Math.round(status.progress * 100),
        })
      : t("meeting.identifySpeakers.description");

  return (
    <>
      <ToggleSwitch
        checked={enabled}
        isUpdating={busy}
        onChange={(value) =>
          void updateSetting("meeting_identify_speakers", value)
        }
        label={t("meeting.identifySpeakers.title")}
        description={description}
        grouped
      />
      {enabled && status?.state === "failed" && (
        <div className="flex items-center gap-2 px-4 pb-2">
          <InlineError className="text-xs">
            {t("meeting.identifySpeakers.failed", { error: status.message })}
          </InlineError>
          <Button
            variant="secondary"
            size="sm"
            disabled={retrying}
            onClick={() => void retry()}
          >
            {t("common.retry")}
          </Button>
        </div>
      )}
    </>
  );
};
