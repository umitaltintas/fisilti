import React, { useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { Check } from "lucide-react";
import { useDictationShortcut } from "@/hooks/useDictationShortcut";
import { useTauriEvent } from "@/hooks/useTauriEvent";
import { useSettingsStore } from "@/stores/settingsStore";
import { MicrophoneSelector } from "../settings/MicrophoneSelector";
import { ShortcutInput } from "../settings/ShortcutInput";
import { Button } from "../ui/Button";
import { OnboardingFrame } from "./OnboardingFrame";

interface TryDictationProps {
  onDone: () => void;
}

/** First run, last step: a real dictation into a field on this page. It goes
 * through the same steps as in any other app, so it proves the microphone,
 * the shortcut, the model and the insertion at once. */
const TryDictation: React.FC<TryDictationProps> = ({ onDone }) => {
  const { t } = useTranslation();
  const shortcut = useDictationShortcut();
  const pushToTalk = useSettingsStore((s) => s.settings?.push_to_talk ?? true);
  const [text, setText] = useState("");
  const levelRef = useRef<HTMLDivElement>(null);
  const worked = text.trim() !== "";

  // Sent only while recording.
  useTauriEvent<number[]>("mic-level", (levels) => {
    const loudest = Math.min(1, Math.max(0, ...levels));
    if (levelRef.current) levelRef.current.style.width = `${loudest * 100}%`;
  });
  useTauriEvent("dictation-state-changed", () => {
    if (levelRef.current) levelRef.current.style.width = "0%";
  });

  return (
    <OnboardingFrame
      step="try"
      title={t(worked ? "onboarding.try.worked" : "onboarding.try.title")}
      description={
        worked
          ? t("onboarding.try.workedText")
          : shortcut
            ? t(pushToTalk ? "onboarding.try.hold" : "onboarding.try.press", {
                shortcut,
              })
            : t("onboarding.try.noShortcut")
      }
      footer={
        <Button
          size="lg"
          variant={worked ? "primary" : "secondary"}
          onClick={onDone}
          className="min-w-44"
        >
          {worked && <Check width={15} height={15} aria-hidden />}
          {t(worked ? "onboarding.try.finish" : "onboarding.try.skip")}
        </Button>
      }
    >
      <div className="card overflow-hidden focus-within:ring-2 focus-within:ring-logo-primary/40">
        <textarea
          value={text}
          onChange={(event) => setText(event.target.value)}
          placeholder={t("onboarding.try.placeholder")}
          aria-label={t("onboarding.try.placeholder")}
          rows={4}
          // The dictation is inserted where the cursor is.
          // eslint-disable-next-line jsx-a11y/no-autofocus
          autoFocus
          className="block w-full resize-none bg-transparent px-4 py-3 text-[15px] select-text placeholder:text-faint focus:outline-none"
        />
        <div className="h-1 bg-mid-gray/15" aria-hidden>
          <div
            ref={levelRef}
            className="h-full bg-background-ui transition-[width] duration-75"
            style={{ width: 0 }}
          />
        </div>
      </div>
      <div className="card divide-y divide-line">
        <ShortcutInput shortcutId="transcribe" grouped />
        <MicrophoneSelector grouped />
      </div>
    </OnboardingFrame>
  );
};

export default TryDictation;
