import React, { useCallback, useEffect, useRef, useState } from "react";
import { convertFileSrc } from "@tauri-apps/api/core";
import { readFile } from "@tauri-apps/plugin-fs";
import { FolderOpen, Loader2, Mic } from "lucide-react";
import { useTranslation } from "react-i18next";
import { toast } from "sonner";
import { commands, events, type HistoryEntry } from "@/bindings";
import { useDictationShortcut } from "@/hooks/useDictationShortcut";
import { useOsType } from "@/hooks/useOsType";
import { groupByDay } from "@/lib/dayGroups";
import { errorMessage } from "@/lib/utils/errors";
import { useDictationsStore } from "@/stores/dictationsStore";
import { useSettingsStore } from "@/stores/settingsStore";
import { SectionHeading } from "../settings/meeting/shared";
import { Button } from "../ui/Button";
import { useConfirm } from "../ui/ConfirmDialog";
import { IconButton } from "../ui/IconButton";
import { SearchField } from "../ui/SearchField";
import { DictationRow } from "./DictationRow";

const PAGE_SIZE = 30;
const SEARCH_DELAY_MS = 200;

/** What this page will hold and how to fill it. */
const FirstRun: React.FC = () => {
  const { t } = useTranslation();
  const shortcut = useDictationShortcut();
  const pushToTalk = useSettingsStore((s) => s.settings?.push_to_talk ?? true);
  return (
    <div className="card flex flex-col items-center gap-2 px-6 py-10 text-center">
      <span className="grid h-10 w-10 place-items-center rounded-full bg-brand-soft text-brand-text">
        <Mic width={18} height={18} aria-hidden />
      </span>
      <h2 className="text-[15px] font-semibold">{t("dictations.empty")}</h2>
      {shortcut && (
        <p className="max-w-sm text-[13px] text-sub">
          {t(pushToTalk ? "dictations.emptyHold" : "dictations.emptyPress", {
            shortcut,
          })}
        </p>
      )}
    </div>
  );
};

/** Everything dictated so far, newest first. */
export const DictationsPage: React.FC = () => {
  const { t, i18n } = useTranslation();
  const osType = useOsType();
  const { confirm, dialog } = useConfirm();
  const [entries, setEntries] = useState<HistoryEntry[]>([]);
  const [loading, setLoading] = useState(true);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [hasMore, setHasMore] = useState(false);
  const [query, setQuery] = useState("");
  const [search, setSearch] = useState("");
  const [openId, setOpenId] = useState<number | null>(null);
  const sentinelRef = useRef<HTMLDivElement>(null);
  // Numbers the requests, so an answer to an older search is dropped.
  const requestRef = useRef(0);

  useEffect(() => {
    const timer = setTimeout(() => setSearch(query.trim()), SEARCH_DELAY_MS);
    return () => clearTimeout(timer);
  }, [query]);

  // The command menu asks for a dictation: show it among what was searched.
  const openRequest = useDictationsStore((s) => s.openRequest);
  const clearOpenRequest = useDictationsStore((s) => s.clearOpenRequest);
  useEffect(() => {
    if (!openRequest) return;
    clearOpenRequest();
    setQuery(openRequest.query);
    setSearch(openRequest.query);
    setOpenId(openRequest.id);
  }, [openRequest, clearOpenRequest]);

  const loadPage = useCallback(
    async (cursor: number | null) => {
      const request = ++requestRef.current;
      if (cursor === null) setLoadError(null);
      try {
        const result = await commands.getHistoryEntries(
          cursor,
          PAGE_SIZE,
          search || null,
        );
        if (request !== requestRef.current) return;
        if (result.status === "error") throw result.error;
        const page = result.data;
        setEntries((prev) =>
          cursor === null ? page.entries : [...prev, ...page.entries],
        );
        setHasMore(page.has_more);
      } catch (error) {
        if (request !== requestRef.current) return;
        if (cursor === null) {
          setLoadError(errorMessage(error));
        } else {
          // Stop the infinite scroll from hammering a failing backend.
          setHasMore(false);
          toast.error(t("settings.history.loadMoreError"), {
            description: errorMessage(error),
          });
        }
      }
      setLoading(false);
    },
    [search, t],
  );

  useEffect(() => {
    void loadPage(null);
  }, [loadPage]);

  // Load the next page when the end of the list scrolls into view.
  const lastId = entries[entries.length - 1]?.id;
  useEffect(() => {
    const sentinel = sentinelRef.current;
    if (!sentinel || !hasMore || lastId === undefined) return;
    const observer = new IntersectionObserver(([first]) => {
      if (first.isIntersecting) void loadPage(lastId);
    });
    observer.observe(sentinel);
    return () => observer.disconnect();
  }, [hasMore, lastId, loadPage]);

  useEffect(() => {
    const unlisten = events.historyUpdatePayload.listen(({ payload }) => {
      if (payload.action === "added") {
        // Whether it matches a search is for the backend to say.
        if (search) void loadPage(null);
        else setEntries((prev) => [payload.entry, ...prev]);
      } else if (payload.action === "updated") {
        setEntries((prev) =>
          prev.map((e) => (e.id === payload.entry.id ? payload.entry : e)),
        );
      }
      // "deleted" and "toggled" come from this page, which already did them.
    });
    return () => {
      void unlisten.then((fn) => fn());
    };
  }, [search, loadPage]);

  const setSaved = (id: number, saved: boolean) =>
    setEntries((prev) => prev.map((e) => (e.id === id ? { ...e, saved } : e)));

  const toggleSaved = async (entry: HistoryEntry) => {
    setSaved(entry.id, !entry.saved);
    const result = await commands.toggleHistoryEntrySaved(entry.id);
    if (result.status === "error") {
      setSaved(entry.id, entry.saved);
      toast.error(t("settings.history.saveError"), {
        description: errorMessage(result.error),
      });
    }
  };

  const remove = async (id: number) => {
    const ok = await confirm({
      title: t("settings.history.deleteConfirmTitle"),
      description: t("settings.history.deleteConfirmText"),
      destructive: true,
    });
    if (!ok) return;
    const result = await commands.deleteHistoryEntry(id);
    if (result.status === "error") {
      toast.error(t("settings.history.deleteError"), {
        description: errorMessage(result.error),
      });
      return;
    }
    setEntries((prev) => prev.filter((e) => e.id !== id));
  };

  const retry = async (id: number) => {
    const result = await commands.retryHistoryEntryTranscription(id);
    if (result.status === "error") throw result.error;
  };

  const getAudioUrl = useCallback(
    async (fileName: string) => {
      const result = await commands.getAudioFilePath(fileName);
      if (result.status === "error") throw result.error;
      // WebKitGTK cannot play from the asset protocol.
      if (osType === "linux") {
        const data = await readFile(result.data);
        return URL.createObjectURL(new Blob([data], { type: "audio/wav" }));
      }
      return convertFileSrc(result.data, "asset");
    },
    [osType],
  );

  const openFolder = async () => {
    const result = await commands.openRecordingsFolder();
    if (result.status === "error") {
      toast.error(t("settings.history.openFolderError"), {
        description: errorMessage(result.error),
      });
    }
  };

  let content: React.ReactNode;
  if (loading) {
    content = (
      <p
        className="flex items-center justify-center gap-2 py-8 text-sm text-sub"
        role="status"
      >
        <Loader2 width={14} height={14} className="animate-spin" aria-hidden />
        {t("settings.history.loading")}
      </p>
    );
  } else if (loadError !== null) {
    content = (
      <div className="card flex flex-col items-center gap-3 px-4 py-6 text-center">
        <p role="alert" className="text-sm text-rec break-words">
          {t("settings.history.loadError")} ({loadError})
        </p>
        <Button
          variant="secondary"
          size="sm"
          onClick={() => void loadPage(null)}
        >
          {t("common.retry")}
        </Button>
      </div>
    );
  } else if (entries.length === 0) {
    content = search ? (
      <p className="card px-4 py-8 text-center text-sm text-sub" role="status">
        {t("dictations.noResults", { query: search })}
      </p>
    ) : (
      <FirstRun />
    );
  } else {
    content = (
      <>
        {groupByDay(entries, (e) => e.timestamp * 1000, i18n.language, t).map(
          (group) => (
            <section key={group.key} className="space-y-2">
              <SectionHeading className="px-1">{group.label}</SectionHeading>
              <ul className="card divide-y divide-line overflow-hidden">
                {group.items.map((entry) => (
                  <DictationRow
                    key={entry.id}
                    entry={entry}
                    open={openId === entry.id}
                    onToggle={() =>
                      setOpenId((id) => (id === entry.id ? null : entry.id))
                    }
                    onToggleSaved={() => void toggleSaved(entry)}
                    onDelete={() => void remove(entry.id)}
                    onRetry={() => retry(entry.id)}
                    getAudioUrl={getAudioUrl}
                  />
                ))}
              </ul>
            </section>
          ),
        )}
        <div ref={sentinelRef} className="h-1" />
      </>
    );
  }

  const nothingYet =
    !loading && entries.length === 0 && query === "" && search === "";
  return (
    <div className="mx-auto w-full max-w-3xl space-y-5">
      {dialog}
      <header className="flex items-center gap-3">
        <h1 className="me-auto text-[26px] leading-tight font-bold tracking-tight">
          {t("sidebar.history")}
        </h1>
        {!nothingYet && (
          <SearchField
            value={query}
            onChange={setQuery}
            placeholder={t("dictations.search")}
            label={t("dictations.search")}
            className="w-56"
          />
        )}
        <IconButton
          onClick={() => void openFolder()}
          label={t("settings.history.openFolder")}
        >
          <FolderOpen width={16} height={16} />
        </IconButton>
      </header>
      {content}
    </div>
  );
};
