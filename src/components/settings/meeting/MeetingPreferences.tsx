import React, { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { open } from "@tauri-apps/plugin-dialog";

import {
  Dropdown,
  SettingContainer,
  SettingsGroup,
  ToggleSwitch,
} from "../../ui";
import type { DropdownOption } from "../../ui/Dropdown";
import { ShortcutInput } from "../ShortcutInput";
import { Alert } from "../../ui/Alert";
import { Button } from "../../ui/Button";
import { MoreOptions } from "../../ui/MoreOptions";
import { InlineError } from "./shared";
import { useModelStore } from "@/stores/modelStore";
import { useSettingsStore, type Settings } from "@/stores/settingsStore";
import { cloudProviderOf, meetingModelId } from "@/lib/utils/model";
import { errorMessage } from "@/lib/utils/errors";
import {
  CLI_ENGINE_NAMES,
  getMeetingAiEngines,
  getMeetingAiModels,
  type AgentModel,
  requestCalendarAccess,
  toLiveMode,
  type MeetingAiEngine,
  type MeetingAiEngineStatus,
} from "@/lib/meeting";
import { useOsType } from "@/hooks/useOsType";

// Languages offered for live translation. BCP-47 codes, matching what the
// Live API expects. Each is shown in its own language (an endonym), like the
// app-language picker, so it is not translated.
const LIVE_TRANSLATE_LANGUAGES: DropdownOption[] = [
  { value: "en", label: "English" },
  { value: "tr", label: "Türkçe" },
  { value: "de", label: "Deutsch" },
  { value: "es", label: "Español" },
  { value: "fr", label: "Français" },
  { value: "it", label: "Italiano" },
  { value: "pt", label: "Português" },
  { value: "nl", label: "Nederlands" },
  { value: "pl", label: "Polski" },
  { value: "ru", label: "Русский" },
  { value: "ar", label: "العربية" },
  { value: "hi", label: "हिन्दी" },
  { value: "ja", label: "日本語" },
  { value: "ko", label: "한국어" },
  { value: "zh", label: "中文" },
];

// The "Settings" tab: everything you configure once and rarely revisit.
//
// Built from the same primitives as every other settings page, and — like
// them — reads and writes through the settings store, so a failed write rolls
// back that one value and says so, and the rest of the app sees changes made
// here. The two cloud/automation blocks are collapsed unless they are actually
// in use.
interface MeetingPreferencesProps {
  /** "general": the meeting switches on Settings → General.
   * "gemini": the Gemini options next to the meeting model on Models. */
  part: "general" | "gemini";
}

export const MeetingPreferences: React.FC<MeetingPreferencesProps> = ({
  part,
}) => {
  const { t } = useTranslation();
  const models = useModelStore((s) => s.models);
  const settings = useSettingsStore((s) => s.settings);
  const isLoading = useSettingsStore((s) => s.isLoading);
  const loadError = useSettingsStore((s) => s.loadError);
  const refreshSettings = useSettingsStore((s) => s.refreshSettings);
  const updateSetting = useSettingsStore((s) => s.updateSetting);
  const isUpdating = useSettingsStore((s) => s.isUpdating);
  // Calendar naming reads EventKit; there is no Linux/Windows source.
  const hasCalendarNaming = useOsType() === "macos";

  const [calendarError, setCalendarError] = useState<string | null>(null);
  const [requestingCalendar, setRequestingCalendar] = useState(false);
  const [exportDirError, setExportDirError] = useState<string | null>(null);
  const [aiEngines, setAiEngines] = useState<MeetingAiEngineStatus[]>([]);

  useEffect(() => {
    if (part !== "general") return;
    let cancelled = false;
    getMeetingAiEngines()
      .then((list) => {
        if (!cancelled) setAiEngines(list);
      })
      .catch(() => {
        // Not knowing which CLIs exist only hides the row.
      });
    return () => {
      cancelled = true;
    };
  }, [part]);

  // The groups' open/closed state is derived from the loaded values and must
  // not flip after the first paint, so nothing renders until settings exist.
  if (!settings) {
    if (isLoading) {
      // Reserve roughly the group's height so switching tabs does not jump.
      return part === "general" ? <div className="h-48" /> : null;
    }
    if (part !== "general") return null;
    return (
      <div className="flex flex-col items-center gap-3 rounded-lg border border-line px-4 py-8 text-center">
        <InlineError>
          {t("meeting.settingsLoadError")}
          {loadError ? ` (${loadError})` : ""}
        </InlineError>
        <Button
          variant="secondary"
          size="sm"
          onClick={() => void refreshSettings()}
        >
          {t("common.retry")}
        </Button>
      </div>
    );
  }

  const busy = (key: keyof Settings) => isUpdating[key] === true;
  const autoSummarize = settings.meeting_auto_summarize ?? false;
  const calendarNames = settings.meeting_calendar_names ?? false;
  const exportDir = settings.meeting_export_dir ?? "";
  const autoDetect = settings.meeting_auto_detect ?? false;
  const autoEnd = settings.meeting_auto_end ?? true;
  const silenceTimeoutSecs = settings.meeting_silence_timeout_secs ?? 180;
  const autoEndGraceSecs = settings.meeting_auto_end_grace_secs ?? 60;
  const liveMode = toLiveMode(settings.meeting_live_mode);
  const liveTarget = settings.meeting_live_translate_target || "en";
  const geminiDiarize = settings.meeting_gemini_diarize ?? true;
  const geminiSmart = settings.meeting_gemini_smart ?? true;
  const subtitles = settings.meeting_subtitles ?? true;
  const hasGeminiKey = (settings.gemini_api_key ?? "").trim().length > 0;
  const aiEngine: MeetingAiEngine = settings.meeting_ai_engine ?? "llm";
  const aiEngineName = (id: MeetingAiEngine) =>
    id === "llm" ? t("meeting.aiEngine.llm") : CLI_ENGINE_NAMES[id];
  // The AI provider, every installed CLI, and the current choice even when its
  // CLI has gone missing (so the row shows the truth).
  const aiEngineOptions: DropdownOption[] = aiEngines
    .filter((e) => e.available || e.engine === aiEngine)
    .map((e) => ({
      value: e.engine,
      label: e.available
        ? aiEngineName(e.engine)
        : t("meeting.aiEngine.missing", { name: aiEngineName(e.engine) }),
    }));
  const aiEngineMissing = aiEngines.some(
    (e) => e.engine === aiEngine && !e.available,
  );

  const handleToggleCalendarNames = async (enabled: boolean) => {
    setCalendarError(null);
    if (!enabled) {
      await updateSetting("meeting_calendar_names", false);
      return;
    }
    // Enabling: get calendar access first; only persist once granted.
    setRequestingCalendar(true);
    try {
      const granted = await requestCalendarAccess();
      if (!granted) {
        setCalendarError(t("meeting.calendarAccessDenied"));
        return;
      }
      await updateSetting("meeting_calendar_names", true);
    } catch (error) {
      setCalendarError(
        t("meeting.errors.calendarFailed", { error: errorMessage(error) }),
      );
    } finally {
      setRequestingCalendar(false);
    }
  };

  const handleExportDir = async (pick: boolean) => {
    setExportDirError(null);
    let next = "";
    if (pick) {
      try {
        const picked = await open({ directory: true, multiple: false });
        if (typeof picked !== "string") return; // cancelled
        next = picked;
      } catch (error) {
        setExportDirError(
          t("meeting.errors.folderPickerFailed", {
            error: errorMessage(error),
          }),
        );
        return;
      }
    }
    await updateSetting("meeting_export_dir", next);
  };

  const silenceTimeoutOptions: DropdownOption[] = [60, 120, 180, 300, 600].map(
    (secs) => ({
      value: String(secs),
      label: t("meeting.durationMinutes", { count: secs / 60 }),
    }),
  );
  const autoEndGraceOptions: DropdownOption[] = [30, 60, 120].map((secs) => ({
    value: String(secs),
    label: t("meeting.durationSeconds", { count: secs }),
  }));
  const liveModeOptions: DropdownOption[] = [
    { value: "off", label: t("meeting.liveModeOff") },
    { value: "transcribe", label: t("meeting.liveModeTranscribe") },
    { value: "translate", label: t("meeting.liveModeTranslate") },
  ];

  // Whether THIS meeting's model is Gemini. It decides whether the on-stop pass
  // can attribute speakers, so the diarize toggle only makes sense then.
  const meetingModel = models.find((m) => m.id === meetingModelId(settings));
  const meetingModelIsGemini =
    cloudProviderOf(meetingModel?.engine_type) === "gemini";

  // A key is only actually required once something needs it; before that an
  // empty key is normal, not an error.
  const needsKey =
    !hasGeminiKey && (meetingModelIsGemini || liveMode !== "off");
  // Shown only to people already using Gemini; on-device users never see it.
  const geminiInUse =
    meetingModelIsGemini || liveMode !== "off" || hasGeminiKey;

  if (part === "gemini") {
    // Only for people who use Gemini at all; the key itself lives in the
    // API keys panel on the same page.
    if (!geminiInUse) return null;
    return (
      <SettingsGroup title={t("meeting.geminiSection")}>
        {/* Live streaming needs the key even when the meeting model is
            local; the field is in the API keys panel on this page. */}
        {needsKey && (
          <div className="px-4 py-3">
            <Alert variant="warning">
              <span>{t("meeting.geminiNeedsKey")}</span>
            </Alert>
          </div>
        )}

        {/* Speaker attribution only exists on the Gemini on-stop pass. */}
        {meetingModelIsGemini && (
          <ToggleSwitch
            checked={geminiDiarize}
            isUpdating={busy("meeting_gemini_diarize")}
            onChange={(value) =>
              void updateSetting("meeting_gemini_diarize", value)
            }
            label={t("meeting.geminiDiarizeToggle")}
            description={t("meeting.geminiDiarizeDescription")}
            grouped
          />
        )}

        {/* Live streaming: off, translate, or transcribe. */}
        <SettingContainer
          title={t("meeting.liveModeLabel")}
          description={t(`meeting.liveModeNote.${liveMode}`)}
          descriptionMode="inline"
          grouped
        >
          <Dropdown
            options={liveModeOptions}
            selectedValue={liveMode}
            disabled={busy("meeting_live_mode")}
            onSelect={(v) => void updateSetting("meeting_live_mode", v)}
          />
        </SettingContainer>

        {liveMode === "translate" && (
          <SettingContainer
            title={t("meeting.liveTranslateTargetLabel")}
            description={t("meeting.liveTranslateTargetDescription")}
            descriptionMode="inline"
            grouped
          >
            <Dropdown
              options={LIVE_TRANSLATE_LANGUAGES}
              selectedValue={liveTarget}
              disabled={busy("meeting_live_translate_target")}
              onSelect={(v) =>
                void updateSetting("meeting_live_translate_target", v)
              }
            />
          </SettingContainer>
        )}

        {/* Shared by every Gemini path. */}
        <ToggleSwitch
          checked={geminiSmart}
          isUpdating={busy("meeting_gemini_smart")}
          onChange={(value) =>
            void updateSetting("meeting_gemini_smart", value)
          }
          label={t("meeting.geminiSmartToggle")}
          description={t("meeting.geminiSmartDescription")}
          grouped
        />
      </SettingsGroup>
    );
  }

  return (
    <SettingsGroup title={t("sidebar.meeting")}>
      {/* Optional global shortcut to start/stop a meeting without opening
            the window. Unbound by default; mirrors the tray quick-start. */}
      <ShortcutInput
        shortcutId="toggle_meeting"
        descriptionMode="inline"
        grouped
      />

      <ToggleSwitch
        checked={autoSummarize}
        isUpdating={busy("meeting_auto_summarize")}
        onChange={(value) =>
          void updateSetting("meeting_auto_summarize", value)
        }
        label={t("meeting.autoSummarize")}
        description={t("meeting.autoSummarizeDescription")}
        grouped
      />

      {/* Only when there is a choice: most people have no CLI installed. */}
      {aiEngineOptions.length > 1 && (
        <SettingContainer
          title={t("meeting.aiEngine.title")}
          description={
            aiEngineMissing
              ? t("meeting.aiEngine.missingDescription", {
                  name: aiEngineName(aiEngine),
                })
              : aiEngine === "llm"
                ? t("meeting.aiEngine.descriptionLlm")
                : t("meeting.aiEngine.descriptionCli", {
                    name: aiEngineName(aiEngine),
                  })
          }
          descriptionMode="inline"
          grouped
        >
          <Dropdown
            options={aiEngineOptions}
            selectedValue={aiEngine}
            disabled={busy("meeting_ai_engine")}
            onSelect={(v) =>
              void updateSetting("meeting_ai_engine", v as MeetingAiEngine)
            }
          />
        </SettingContainer>
      )}
      {aiEngine !== "llm" && !aiEngineMissing && (
        <AiModelRow
          engine={aiEngine}
          models={settings.meeting_ai_models ?? {}}
          busy={busy("meeting_ai_models")}
          onChange={(next) => void updateSetting("meeting_ai_models", next)}
        />
      )}

      {/* Fed by Gemini Live when a live mode is on, else by the local
          meeting model, so it belongs here rather than with Gemini. */}
      <ToggleSwitch
        checked={subtitles}
        isUpdating={busy("meeting_subtitles")}
        onChange={(value) => void updateSetting("meeting_subtitles", value)}
        label={t("meeting.subtitlesToggle")}
        description={t("meeting.subtitlesDescription")}
        grouped
      />

      {hasCalendarNaming && (
        <ToggleSwitch
          checked={calendarNames}
          isUpdating={requestingCalendar || busy("meeting_calendar_names")}
          onChange={(value) => void handleToggleCalendarNames(value)}
          label={t("meeting.calendarNamesToggle")}
          description={t("meeting.calendarNamesDescription")}
          grouped
        />
      )}
      {calendarError && (
        <InlineError className="px-4 pb-2 text-xs">{calendarError}</InlineError>
      )}

      <ToggleSwitch
        checked={autoDetect}
        isUpdating={busy("meeting_auto_detect")}
        onChange={(value) => void updateSetting("meeting_auto_detect", value)}
        label={t("meeting.autoDetectToggle")}
        description={t("meeting.autoDetectDescription")}
        grouped
      />
      {autoDetect && (
        <ToggleSwitch
          checked={autoEnd}
          isUpdating={busy("meeting_auto_end")}
          onChange={(value) => void updateSetting("meeting_auto_end", value)}
          label={t("meeting.autoEndToggle")}
          description={t("meeting.autoEndDescription")}
          grouped
        />
      )}

      <MoreOptions>
        <SettingContainer
          title={t("meeting.exportDir.title")}
          description={t("meeting.exportDir.description")}
          descriptionMode="inline"
          grouped
        >
          <div className="flex items-center gap-2 min-w-0">
            {exportDir && (
              <span
                className="max-w-56 truncate text-xs font-mono text-sub"
                title={exportDir}
                dir="rtl"
              >
                {exportDir}
              </span>
            )}
            <Button
              onClick={() => void handleExportDir(true)}
              variant="secondary"
              size="sm"
              disabled={busy("meeting_export_dir")}
            >
              {exportDir
                ? t("meeting.exportDir.change")
                : t("meeting.exportDir.choose")}
            </Button>
            {exportDir && (
              <Button
                onClick={() => void handleExportDir(false)}
                variant="ghost"
                size="sm"
                disabled={busy("meeting_export_dir")}
              >
                {t("meeting.exportDir.off")}
              </Button>
            )}
          </div>
        </SettingContainer>
        {exportDirError && (
          <InlineError className="px-4 pb-2 text-xs">
            {exportDirError}
          </InlineError>
        )}
        {autoDetect && autoEnd && (
          <>
            <SettingContainer
              title={t("meeting.silenceTimeoutLabel")}
              description={t("meeting.silenceTimeoutDescription")}
              descriptionMode="inline"
              grouped
            >
              <Dropdown
                options={silenceTimeoutOptions}
                selectedValue={String(silenceTimeoutSecs)}
                onSelect={(v) =>
                  void updateSetting("meeting_silence_timeout_secs", Number(v))
                }
                disabled={busy("meeting_silence_timeout_secs")}
              />
            </SettingContainer>
            <SettingContainer
              title={t("meeting.autoEndGraceLabel")}
              description={t("meeting.autoEndGraceDescription")}
              descriptionMode="inline"
              grouped
            >
              <Dropdown
                options={autoEndGraceOptions}
                selectedValue={String(autoEndGraceSecs)}
                onSelect={(v) =>
                  void updateSetting("meeting_auto_end_grace_secs", Number(v))
                }
                disabled={busy("meeting_auto_end_grace_secs")}
              />
            </SettingContainer>
          </>
        )}
      </MoreOptions>
    </SettingsGroup>
  );
};

/** "Model" for a CLI meeting AI engine: the models the CLI offers on the
 * signed-in account, plus "Default" (the CLI's own choice). */
const AiModelRow: React.FC<{
  engine: Exclude<MeetingAiEngine, "llm">;
  models: Partial<Record<string, string>>;
  busy: boolean;
  onChange: (models: Partial<Record<string, string>>) => void;
}> = ({ engine, models, busy, onChange }) => {
  const { t } = useTranslation();
  const [list, setList] = useState<AgentModel[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [refreshing, setRefreshing] = useState(false);
  const selected = models[engine] ?? "";

  const load = React.useCallback(
    async (refresh: boolean) => {
      setRefreshing(true);
      try {
        setList(await getMeetingAiModels(engine, refresh));
        setError(null);
      } catch (e) {
        setError(errorMessage(e));
      } finally {
        setRefreshing(false);
      }
    },
    [engine],
  );

  useEffect(() => {
    setList(null);
    setError(null);
    void load(false);
  }, [load]);

  const name = CLI_ENGINE_NAMES[engine];
  const options: DropdownOption[] = [
    { value: "", label: t("meeting.aiEngine.modelDefault", { name }) },
    ...(list ?? []).map((m) => ({ value: m.id, label: m.name })),
  ];
  // A saved model the list no longer has (or a list that failed to load)
  // still shows what is selected rather than a blank control.
  if (selected && !options.some((o) => o.value === selected)) {
    options.push({ value: selected, label: selected });
  }
  // The CLIs describe their models in English only; a translated note on
  // the trade-off says more in every language.
  const description = error
    ? t("meeting.aiEngine.modelListFailed", { error })
    : list === null
      ? t("meeting.aiEngine.modelLoading", { name })
      : selected === ""
        ? t("meeting.aiEngine.modelDefaultDescription", { name })
        : t("meeting.aiEngine.modelChosenDescription");

  return (
    <SettingContainer
      title={t("meeting.aiEngine.modelTitle")}
      description={description}
      descriptionMode="inline"
      grouped
    >
      <Dropdown
        options={options}
        selectedValue={selected}
        disabled={busy}
        // Opening the menu re-reads the list (the backend caches it).
        onRefresh={() => {
          if (!refreshing) void load(error !== null);
        }}
        onSelect={(value) => {
          const next = { ...models };
          if (value) next[engine] = value;
          else delete next[engine];
          onChange(next);
        }}
      />
    </SettingContainer>
  );
};
