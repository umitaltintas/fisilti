import React, {
  useCallback,
  useEffect,
  useId,
  useMemo,
  useRef,
  useState,
} from "react";
import { createPortal } from "react-dom";
import { useTranslation } from "react-i18next";
import { toast } from "sonner";
import {
  BookA,
  Copy,
  Mic,
  Radio,
  Search,
  Settings,
  SlidersHorizontal,
  Square,
  type LucideIcon,
} from "lucide-react";
import { commands, type HistoryEntry } from "@/bindings";
import { useOsType } from "@/hooks/useOsType";
import { listMeetings, type MeetingListItem } from "@/lib/meeting";
import { useDictationsStore } from "@/stores/dictationsStore";
import { useMeetingStore } from "@/stores/meetingStore";
import type { AppSection } from "./Sidebar";
import type { SettingsTab } from "./settings/SettingsPage";

const SEARCH_DELAY_MS = 120;
const RESULTS_PER_GROUP = 5;

/** Settings people look for by name, and the tab each is on. Only rows that
 * are always there: the Developer group is not listed. */
const SETTINGS: [titleKey: string, tab: SettingsTab][] = [
  ["settings.general.shortcut.bindings.transcribe.name", "general"],
  ["settings.general.pushToTalk.label", "general"],
  ["settings.sound.microphone.title", "general"],
  ["settings.sound.audioFeedback.label", "general"],
  ["settings.advanced.pasteMethod.title", "general"],
  ["settings.general.shortcut.bindings.fix_selection.name", "general"],
  ["settings.general.shortcut.bindings.toggle_meeting.name", "general"],
  ["appLanguage.title", "general"],
  ["settings.general.appearance.title", "general"],
  ["settings.advanced.autostart.label", "general"],
  ["settings.models.keys.title", "models"],
];

interface Command {
  id: string;
  group: string;
  icon: LucideIcon;
  label: string;
  detail?: string;
  run: () => void;
}

interface CommandMenuProps {
  onClose: () => void;
  onNavigate: (section: AppSection, tab?: SettingsTab) => void;
}

const typedText = (entry: HistoryEntry) =>
  (entry.post_processed_text?.trim() || entry.transcription_text).trim();

/** Go to a page, start something or find an old text, without the mouse. */
export const CommandMenu: React.FC<CommandMenuProps> = ({
  onClose,
  onNavigate,
}) => {
  const { t, i18n } = useTranslation();
  const listId = useId();
  const listRef = useRef<HTMLDivElement>(null);
  const [query, setQuery] = useState("");
  const [active, setActive] = useState(0);
  const [found, setFound] = useState<{
    query: string;
    dictations: HistoryEntry[];
    meetings: MeetingListItem[];
  }>({ query: "", dictations: [], meetings: [] });
  const meetingStatus = useMeetingStore((s) => s.status);
  const search = query.trim();

  // Focus goes back to where it was.
  useEffect(() => {
    const before = document.activeElement as HTMLElement | null;
    return () => before?.focus();
  }, []);

  useEffect(() => {
    if (search === "") return;
    let stale = false;
    const timer = setTimeout(() => {
      void Promise.all([
        commands.getHistoryEntries(null, RESULTS_PER_GROUP, search),
        listMeetings(search).catch(() => []),
      ]).then(([history, meetings]) => {
        if (stale) return;
        setFound({
          query: search,
          dictations: history.status === "ok" ? history.data.entries : [],
          meetings: meetings.slice(0, RESULTS_PER_GROUP),
        });
      });
    }, SEARCH_DELAY_MS);
    return () => {
      stale = true;
      clearTimeout(timer);
    };
  }, [search]);

  const copyLast = useCallback(async () => {
    const result = await commands.getHistoryEntries(null, 10, null);
    const last =
      result.status === "ok"
        ? result.data.entries.map(typedText).find((text) => text !== "")
        : undefined;
    if (last === undefined) {
      toast.info(t("dictations.empty"));
      return;
    }
    try {
      await navigator.clipboard.writeText(last);
      toast.success(t("commandMenu.lastCopied"));
    } catch {
      toast.error(t("common.copyFailed"));
    }
  }, [t]);

  const items = useMemo(() => {
    const pages = t("commandMenu.pages");
    const actions = t("commandMenu.actions");
    const settingsName = t("sidebar.settings");
    const fold = (text: string) => text.toLocaleLowerCase(i18n.language);
    const words = fold(search).split(/\s+/).filter(Boolean);
    const matches = ({ label, detail }: Command) => {
      const text = fold(`${label} ${detail ?? ""}`);
      return words.every((word) => text.includes(word));
    };
    const tabName: Record<SettingsTab, string> = {
      general: t("sidebar.general"),
      models: t("sidebar.models"),
      ai: t("sidebar.postProcessing"),
    };

    const fixed: Command[] = [];
    if (meetingStatus === "idle") {
      fixed.push({
        id: "meeting-start",
        group: actions,
        icon: Radio,
        label: t("meeting.startMeeting"),
        run: () => {
          onNavigate("meetings");
          void useMeetingStore.getState().start();
        },
      });
    } else if (meetingStatus === "running") {
      fixed.push({
        id: "meeting-stop",
        group: actions,
        icon: Square,
        label: t("commandMenu.stopMeeting"),
        run: () => {
          onNavigate("meetings");
          void useMeetingStore.getState().stop();
        },
      });
    }
    fixed.push(
      {
        id: "copy-last",
        group: actions,
        icon: Copy,
        label: t("commandMenu.copyLast"),
        run: () => void copyLast(),
      },
      {
        id: "dictations",
        group: pages,
        icon: Mic,
        label: t("sidebar.history"),
        run: () => onNavigate("dictation"),
      },
      {
        id: "meetings",
        group: pages,
        icon: Radio,
        label: t("sidebar.meeting"),
        run: () => onNavigate("meetings"),
      },
      {
        id: "dictionary",
        group: pages,
        icon: BookA,
        label: t("sidebar.dictionary"),
        run: () => onNavigate("dictionary"),
      },
      ...(["general", "models", "ai"] as const).map(
        (tab): Command => ({
          id: `settings-${tab}`,
          group: pages,
          icon: Settings,
          label: tabName[tab],
          detail: settingsName,
          run: () => onNavigate("settings", tab),
        }),
      ),
    );
    if (search === "") return fixed;

    const settings = SETTINGS.map(
      ([key, tab]): Command => ({
        id: key,
        group: settingsName,
        icon: SlidersHorizontal,
        label: t(key),
        detail: tabName[tab],
        run: () => onNavigate("settings", tab),
      }),
    );
    const date = new Intl.DateTimeFormat(i18n.language, {
      day: "numeric",
      month: "short",
    });
    return [
      ...[...fixed, ...settings].filter(matches),
      ...found.dictations.map(
        (entry): Command => ({
          id: `dictation-${entry.id}`,
          group: t("sidebar.history"),
          icon: Mic,
          label: typedText(entry),
          detail: date.format(entry.timestamp * 1000),
          run: () => {
            useDictationsStore
              .getState()
              .requestOpen({ id: entry.id, query: found.query });
            onNavigate("dictation");
          },
        }),
      ),
      ...found.meetings.map(
        (meeting): Command => ({
          id: `meeting-${meeting.id}`,
          group: t("sidebar.meeting"),
          icon: Radio,
          label: meeting.title || t("meeting.untitledMeeting"),
          detail: date.format(meeting.started_at),
          run: () => {
            useMeetingStore.getState().requestOpen(meeting.id);
            onNavigate("meetings");
          },
        }),
      ),
    ];
  }, [search, found, meetingStatus, copyLast, onNavigate, t, i18n.language]);

  const current = Math.min(active, items.length - 1);
  useEffect(() => {
    listRef.current
      ?.querySelector('[aria-selected="true"]')
      ?.scrollIntoView({ block: "nearest" });
  }, [current, items]);

  const choose = (item: Command | undefined) => {
    if (!item) return;
    onClose();
    item.run();
  };

  const onKeyDown = (event: React.KeyboardEvent) => {
    // The Enter that picks a word in an input method is not ours.
    if (event.nativeEvent.isComposing) return;
    if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      event.preventDefault();
      if (items.length === 0) return;
      const step = event.key === "ArrowDown" ? 1 : -1;
      setActive((current + step + items.length) % items.length);
    } else if (event.key === "Enter") {
      event.preventDefault();
      choose(items[current]);
    } else if (event.key === "Escape") {
      event.preventDefault();
      event.stopPropagation();
      onClose();
    } else if (event.key === "Tab") {
      // The field is the only stop in here.
      event.preventDefault();
    }
  };

  const optionId = (index: number) => `${listId}-${index}`;
  const pending = search !== "" && found.query !== search;

  return createPortal(
    <div
      className="fixed inset-0 z-50 flex items-start justify-center bg-black/25 px-4 pt-[14vh]"
      role="presentation"
      onMouseDown={(event) => {
        if (event.target === event.currentTarget) onClose();
      }}
    >
      <div
        role="dialog"
        aria-modal="true"
        aria-label={t("commandMenu.title")}
        className="flex max-h-[62vh] w-full max-w-[540px] flex-col overflow-hidden rounded-xl bg-surface shadow-[0_0_0_1px_var(--color-line),0_24px_60px_-12px_rgb(0_0_0/0.4)]"
      >
        <div className="flex items-center gap-2.5 border-b border-line px-4">
          <Search
            width={16}
            height={16}
            className="shrink-0 text-faint"
            aria-hidden
          />
          <input
            type="text"
            role="combobox"
            aria-expanded
            aria-controls={listId}
            aria-activedescendant={
              items.length > 0 ? optionId(current) : undefined
            }
            aria-label={t("commandMenu.title")}
            placeholder={t("commandMenu.placeholder")}
            value={query}
            onChange={(event) => {
              setQuery(event.target.value);
              setActive(0);
            }}
            onKeyDown={onKeyDown}
            // Opened to type into.
            // eslint-disable-next-line jsx-a11y/no-autofocus
            autoFocus
            spellCheck={false}
            className="min-w-0 flex-1 bg-transparent py-3 text-[15px] placeholder:text-faint focus:outline-none"
          />
        </div>
        <div
          ref={listRef}
          id={listId}
          role="listbox"
          aria-label={t("commandMenu.title")}
          className="overflow-y-auto p-1.5"
        >
          {items.map((item, index) => (
            <React.Fragment key={item.id}>
              {item.group !== items[index - 1]?.group && (
                <div
                  role="presentation"
                  className="px-2.5 pt-2 pb-1 text-[11px] font-medium text-sub"
                >
                  {item.group}
                </div>
              )}
              {/* The field handles the keys; the option is only pointed at. */}
              {/* eslint-disable-next-line jsx-a11y/click-events-have-key-events */}
              <div
                id={optionId(index)}
                role="option"
                tabIndex={-1}
                aria-selected={index === current}
                // Keeps the field focused.
                onMouseDown={(event) => event.preventDefault()}
                onMouseMove={() => setActive(index)}
                onClick={() => choose(item)}
                className={`flex cursor-pointer items-center gap-2.5 rounded-lg px-2.5 py-2 text-[13px] ${
                  index === current ? "bg-brand-soft" : ""
                }`}
              >
                <item.icon
                  width={15}
                  height={15}
                  aria-hidden
                  className={`shrink-0 ${index === current ? "text-brand-text" : "text-sub"}`}
                />
                <span className="min-w-0 flex-1 truncate">{item.label}</span>
                {item.detail && (
                  <span className="shrink-0 text-xs text-sub">
                    {item.detail}
                  </span>
                )}
              </div>
            </React.Fragment>
          ))}
          {items.length === 0 && (
            <p
              className="px-3 py-8 text-center text-[13px] text-sub"
              role="status"
            >
              {!pending && t("commandMenu.noResults", { query: search })}
            </p>
          )}
        </div>
      </div>
    </div>,
    document.body,
  );
};

/** The key that goes with a letter for the app's own shortcuts. */
export const useCommandKey = (): string =>
  useOsType() === "macos" ? "⌘" : "Ctrl ";
