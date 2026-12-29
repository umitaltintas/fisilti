import React from "react";
import { useTranslation } from "react-i18next";
import { platform } from "@tauri-apps/plugin-os";
import { getLanguageDirection } from "@/lib/utils/rtl";
import FisiltiWordmark from "../icons/FisiltiWordmark";

export type OnboardingStepName = "permissions" | "model" | "try";

const steps = (): OnboardingStepName[] => {
  const current = platform();
  return current === "macos" || current === "windows"
    ? ["permissions", "model", "try"]
    : ["model", "try"];
};

interface OnboardingFrameProps {
  /** Leave out when this is the only step (someone who lost a permission). */
  step?: OnboardingStepName;
  title: string;
  description?: React.ReactNode;
  children: React.ReactNode;
  /** The way on, always at the same place. */
  footer?: React.ReactNode;
}

/** The shape every first-run step shares. */
export const OnboardingFrame: React.FC<OnboardingFrameProps> = ({
  step,
  title,
  description,
  children,
  footer,
}) => {
  const { t, i18n } = useTranslation();
  const all = steps();
  const index = step ? all.indexOf(step) : -1;

  return (
    <div
      dir={getLanguageDirection(i18n.language)}
      className="flex h-screen w-screen cursor-default flex-col overflow-y-auto px-6 py-8 select-none"
    >
      <main className="m-auto flex w-full max-w-[520px] flex-col gap-6">
        <header className="flex flex-col items-center gap-3 text-center">
          <FisiltiWordmark className="mb-2" />
          {index >= 0 && (
            <div
              className="flex gap-1.5"
              role="img"
              aria-label={t("onboarding.step", {
                current: index + 1,
                total: all.length,
              })}
            >
              {all.map((name, i) => (
                <span
                  key={name}
                  className={`h-1.5 rounded-full transition-all ${
                    i === index
                      ? "w-5 bg-logo-primary"
                      : i < index
                        ? "w-1.5 bg-logo-primary/50"
                        : "w-1.5 bg-mid-gray/30"
                  }`}
                />
              ))}
            </div>
          )}
          <h1 className="text-[22px] leading-tight font-bold tracking-tight">
            {title}
          </h1>
          {description && (
            <p className="max-w-md text-[13px] text-sub">{description}</p>
          )}
        </header>
        {children}
        {footer && (
          <footer className="flex items-center justify-center gap-2">
            {footer}
          </footer>
        )}
      </main>
    </div>
  );
};
