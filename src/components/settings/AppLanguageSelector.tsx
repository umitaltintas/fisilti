import React from "react";
import { useTranslation } from "react-i18next";
import { Dropdown } from "../ui/Dropdown";
import { SettingContainer } from "../ui/SettingContainer";
import { SUPPORTED_LANGUAGES, type SupportedLanguageCode } from "../../i18n";
import { useSettings } from "@/hooks/useSettings";
import { languageName } from "@/lib/constants/languages";

interface AppLanguageSelectorProps {
  descriptionMode?: "inline" | "tooltip";
  grouped?: boolean;
}

export const AppLanguageSelector: React.FC<AppLanguageSelectorProps> =
  React.memo(({ descriptionMode = "inline", grouped = false }) => {
    const { t, i18n } = useTranslation();
    const { settings, updateSetting } = useSettings();

    const currentLanguage = (settings?.app_language ||
      i18n.language) as SupportedLanguageCode;

    // Its own name, so it can be found in an interface nobody here can read,
    // and the name in the current language.
    const languageOptions = SUPPORTED_LANGUAGES.map((lang) => {
      const localized = languageName(lang.code, i18n.language);
      const same =
        localized.toLocaleLowerCase(i18n.language) ===
        lang.nativeName.toLocaleLowerCase(i18n.language);
      return {
        value: lang.code,
        label: same ? lang.nativeName : `${lang.nativeName} (${localized})`,
      };
    });

    const handleLanguageChange = (langCode: string) => {
      void i18n.changeLanguage(langCode);
      void updateSetting("app_language", langCode);
    };

    return (
      <SettingContainer
        title={t("appLanguage.title")}
        description={t("appLanguage.description")}
        descriptionMode={descriptionMode}
        grouped={grouped}
      >
        <Dropdown
          options={languageOptions}
          selectedValue={currentLanguage}
          onSelect={handleLanguageChange}
        />
      </SettingContainer>
    );
  });

AppLanguageSelector.displayName = "AppLanguageSelector";
