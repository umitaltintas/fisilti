import React, { useEffect, useMemo, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { toast } from "sonner";
import { Check, ChevronDown, Download } from "lucide-react";
import type { ModelInfo } from "@/bindings";
import { localizedLanguages } from "@/lib/constants/languages";
import { formatModelSize } from "@/lib/utils/format";
import { isCloudModel } from "@/lib/utils/model";
import {
  getTranslatedModelDescription,
  getTranslatedModelName,
} from "@/lib/utils/modelTranslation";
import { useModelStore } from "@/stores/modelStore";
import { useSettingsStore } from "@/stores/settingsStore";
import { Button } from "../ui/Button";
import { Dropdown } from "../ui/Dropdown";
import { SettingContainer } from "../ui/SettingContainer";
import { OnboardingFrame } from "./OnboardingFrame";

/** Best first choices per spoken language, the default one first. Small and
 * instant beats a little more accurate here: it runs on any computer, and a
 * bigger model is one click away. */
const PICKS: Record<string, string[]> = {
  tr: ["tinyasr-tr-az", "bitig-large-v1.0", "turbo"],
  az: ["tinyasr-tr-az", "turbo"],
};
const DEFAULT_PICKS = ["turbo", "large"];

interface OnboardingProps {
  onModelSelected: () => void;
}

/** First run: the language spoken and a model that fits it. */
const Onboarding: React.FC<OnboardingProps> = ({ onModelSelected }) => {
  const { t, i18n } = useTranslation();
  const {
    models,
    downloadModel,
    selectModel,
    downloadingModels,
    verifyingModels,
    extractingModels,
    downloadProgress,
    downloadStats,
  } = useModelStore();
  const updateSetting = useSettingsStore((s) => s.updateSetting);
  const [language, setLanguage] = useState(i18n.language.split("-")[0]);
  const [picked, setPicked] = useState<string | null>(null);
  const [showAll, setShowAll] = useState(false);
  /** The model being downloaded and then switched to. */
  const [pendingId, setPendingId] = useState<string | null>(null);
  /** The model store changes several times while a model is being loaded;
   * only the first of those may ask for it. */
  const selecting = useRef(false);

  const languages = useMemo(
    () => localizedLanguages(i18n.language, t),
    [i18n.language, t],
  );

  // Local models only: a cloud model needs an API key first, which is set up
  // on the Models page once the app is running.
  const usable = models.filter(
    (m) =>
      !isCloudModel(m) &&
      (language === "auto" ||
        m.supported_languages.length === 0 ||
        m.supported_languages.includes(language)),
  );
  const picks = (PICKS[language] ?? DEFAULT_PICKS)
    .map((id) => usable.find((m) => m.id === id))
    .filter((m): m is ModelInfo => m !== undefined);
  const others = usable
    .filter((m) => !picks.includes(m))
    .sort((a, b) => Number(a.size_mb) - Number(b.size_mb));
  // Nothing recommended for this language: show what there is.
  const listed = showAll || picks.length === 0 ? [...picks, ...others] : picks;
  const chosen = listed.find((m) => m.id === picked) ?? listed[0];

  // Once the chosen model is downloaded, verified and unpacked, switch to it.
  // On failure it stays in the list, so it can be picked again without
  // another download.
  useEffect(() => {
    if (!pendingId) return;
    const ready =
      models.find((m) => m.id === pendingId)?.is_downloaded &&
      !(pendingId in downloadingModels) &&
      !(pendingId in verifyingModels) &&
      !(pendingId in extractingModels);
    if (!ready || selecting.current) return;
    selecting.current = true;
    void selectModel(pendingId, { silent: true }).then((success) => {
      selecting.current = false;
      if (success) {
        onModelSelected();
      } else {
        toast.error(t("onboarding.errors.selectModel"));
        setPendingId(null);
      }
    });
  }, [
    pendingId,
    models,
    downloadingModels,
    verifyingModels,
    extractingModels,
    selectModel,
    onModelSelected,
    t,
  ]);

  const proceed = async () => {
    if (!chosen) return;
    await updateSetting("selected_language", language);
    setPendingId(chosen.id);
    // A failed download is reported by the model store.
    if (!chosen.is_downloaded && !(await downloadModel(chosen.id))) {
      setPendingId(null);
    }
  };

  const percentage = pendingId
    ? downloadProgress[pendingId]?.percentage
    : undefined;
  const speed = pendingId ? downloadStats[pendingId]?.speed : undefined;
  const busyLabel =
    pendingId === null
      ? null
      : pendingId in verifyingModels
        ? t("modelSelector.verifyingGeneric")
        : pendingId in extractingModels
          ? t("modelSelector.extractingGeneric")
          : pendingId in downloadingModels
            ? t("modelSelector.downloading", {
                percentage: Math.round(percentage ?? 0),
              })
            : t("modelSelector.loadingGeneric");

  return (
    <OnboardingFrame
      step="model"
      title={t("onboarding.model.title")}
      description={t("onboarding.model.description")}
      footer={
        busyLabel ? (
          <div className="w-full space-y-1.5 py-1" role="status">
            <div className="h-1.5 w-full overflow-hidden rounded-full bg-mid-gray/20">
              <div
                className={`h-full rounded-full bg-background-ui transition-all duration-300 ${percentage === undefined ? "animate-pulse" : ""}`}
                style={{ width: `${percentage ?? 100}%` }}
              />
            </div>
            <p className="flex justify-between text-xs text-sub tabular-nums">
              <span>{busyLabel}</span>
              {speed !== undefined && speed > 0 && (
                <span>
                  {t("modelSelector.downloadSpeed", {
                    speed: speed.toFixed(1),
                  })}
                </span>
              )}
            </p>
          </div>
        ) : (
          <Button
            size="lg"
            disabled={!chosen}
            onClick={() => void proceed()}
            className="min-w-44"
          >
            {!chosen?.is_downloaded && (
              <Download width={15} height={15} aria-hidden />
            )}
            {chosen?.is_downloaded
              ? t("onboarding.continue")
              : t("onboarding.model.download")}
          </Button>
        )
      }
    >
      <div className="card">
        <SettingContainer
          title={t("onboarding.model.language")}
          description={t("onboarding.model.languageHint")}
          grouped
        >
          <Dropdown
            options={languages}
            selectedValue={language}
            onSelect={(value) => {
              setLanguage(value);
              setPicked(null);
            }}
            searchPlaceholder={t("settings.general.language.searchPlaceholder")}
            disabled={pendingId !== null}
          />
        </SettingContainer>
      </div>

      <div className="space-y-2">
        <div
          role="radiogroup"
          aria-label={t("onboarding.model.title")}
          className="card divide-y divide-line overflow-hidden"
        >
          {listed.map((model) => {
            const selected = model.id === chosen?.id;
            return (
              <button
                key={model.id}
                type="button"
                role="radio"
                aria-checked={selected}
                disabled={pendingId !== null}
                onClick={() => setPicked(model.id)}
                className={`flex w-full items-start gap-3 px-4 py-3 text-start transition-colors focus:outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-logo-primary/60 ${
                  selected ? "bg-brand-soft/60" : "hover:bg-chip/40"
                } ${pendingId !== null ? "cursor-default" : "cursor-pointer"}`}
              >
                <span
                  className={`mt-0.5 grid h-[18px] w-[18px] shrink-0 place-items-center rounded-full border ${
                    selected
                      ? "border-transparent bg-background-ui text-white"
                      : "border-faint"
                  }`}
                  aria-hidden
                >
                  {selected && <Check width={12} height={12} strokeWidth={3} />}
                </span>
                <span className="min-w-0 flex-1">
                  <span className="flex flex-wrap items-center gap-2 text-sm font-medium">
                    {getTranslatedModelName(model, t)}
                    {model === picks[0] && (
                      <span className="rounded-full bg-brand-soft px-2 py-0.5 text-[11px] text-brand-text">
                        {t("onboarding.recommended")}
                      </span>
                    )}
                  </span>
                  <span className="mt-0.5 block text-xs text-sub">
                    {getTranslatedModelDescription(model, t)}
                  </span>
                </span>
                <span className="shrink-0 text-xs text-sub tabular-nums">
                  {model.is_downloaded
                    ? t("settings.models.downloaded")
                    : formatModelSize(Number(model.size_mb))}
                </span>
              </button>
            );
          })}
        </div>
        {picks.length > 0 && others.length > 0 && !showAll && (
          <Button
            variant="ghost"
            size="sm"
            disabled={pendingId !== null}
            onClick={() => setShowAll(true)}
            className="text-sub"
          >
            <ChevronDown width={14} height={14} aria-hidden />
            {t("onboarding.model.more", { count: others.length })}
          </Button>
        )}
      </div>
    </OnboardingFrame>
  );
};

export default Onboarding;
