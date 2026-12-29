import React, { useMemo } from "react";
import { useTranslation } from "react-i18next";
import { Dropdown } from "../ui/Dropdown";
import { SettingContainer } from "../ui/SettingContainer";
import { ResetButton } from "../ui/ResetButton";
import { useSettings } from "../../hooks/useSettings";
import { localizedLanguages } from "../../lib/constants/languages";

interface LanguageSelectorProps {
  descriptionMode?: "inline" | "tooltip";
  grouped?: boolean;
  supportedLanguages?: string[];
}

export const LanguageSelector: React.FC<LanguageSelectorProps> = ({
  descriptionMode = "inline",
  grouped = false,
  supportedLanguages,
}) => {
  const { t, i18n } = useTranslation();
  const { getSetting, updateSetting, resetSetting, isUpdating } = useSettings();
  const updating = isUpdating("selected_language");
  const selected = getSetting("selected_language") || "auto";

  const languages = useMemo(
    () => localizedLanguages(i18n.language, t),
    [i18n.language, t],
  );
  // The chosen language stays listed even when this model does not know it.
  const available = supportedLanguages?.length
    ? languages.filter(
        ({ value }) =>
          value === "auto" ||
          value === selected ||
          supportedLanguages.includes(value),
      )
    : languages;

  return (
    <SettingContainer
      title={t("settings.general.language.title")}
      description={t("settings.general.language.description")}
      descriptionMode={descriptionMode}
      grouped={grouped}
    >
      <div className="flex items-center gap-1">
        <Dropdown
          options={available}
          selectedValue={selected}
          onSelect={(value) => void updateSetting("selected_language", value)}
          searchPlaceholder={t("settings.general.language.searchPlaceholder")}
          disabled={updating}
        />
        <ResetButton
          onClick={() => void resetSetting("selected_language")}
          disabled={updating}
        />
      </div>
    </SettingContainer>
  );
};
