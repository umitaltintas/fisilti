import React from "react";
import { useTranslation } from "react-i18next";

import { formatElapsed, speakerName } from "./shared";

interface SpeakerFilterProps {
  speakers: { speaker: string; ms: number }[];
  /** The speaker being listened to alone, or null for everyone. */
  value: string | null;
  onChange: (speaker: string | null) => void;
}

// "Everyone · You · Speaker 1 · …": picking a speaker plays only their parts
// of the recording, one after another.
export const SpeakerFilter: React.FC<SpeakerFilterProps> = ({
  speakers,
  value,
  onChange,
}) => {
  const { t } = useTranslation();
  const chip = (selected: boolean) =>
    `cursor-pointer rounded-full px-2.5 py-0.5 text-[12px] font-medium transition-colors focus:outline-none focus-visible:ring-2 focus-visible:ring-logo-primary/50 ${
      selected
        ? "bg-logo-primary text-white"
        : "bg-chip text-sub hover:text-text"
    }`;
  return (
    <div
      role="group"
      aria-label={t("meeting.speakerFilter.label")}
      className="flex flex-wrap items-center gap-1.5"
    >
      <button
        type="button"
        aria-pressed={value === null}
        onClick={() => onChange(null)}
        className={chip(value === null)}
      >
        {t("meeting.speakerFilter.all")}
      </button>
      {speakers.map(({ speaker, ms }) => (
        <button
          key={speaker}
          type="button"
          aria-pressed={value === speaker}
          title={t("meeting.speakerFilter.hint")}
          onClick={() => onChange(value === speaker ? null : speaker)}
          className={chip(value === speaker)}
        >
          {speakerName(speaker, t)}
          <span className="ms-1 tabular-nums opacity-70">
            {formatElapsed(ms / 1000)}
          </span>
        </button>
      ))}
    </div>
  );
};
