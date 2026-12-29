import type { TFunction } from "i18next";

export interface DayGroup<T> {
  key: string;
  label: string;
  items: T[];
}

function dayKey(epochMs: number): string {
  const d = new Date(epochMs);
  return `${d.getFullYear()}-${d.getMonth()}-${d.getDate()}`;
}

function dayLabel(epochMs: number, locale: string, t: TFunction): string {
  const date = new Date(epochMs);
  if (isNaN(date.getTime())) return "";
  const now = new Date();
  const startOfDay = (d: Date) =>
    new Date(d.getFullYear(), d.getMonth(), d.getDate()).getTime();
  const diffDays = Math.round(
    (startOfDay(now) - startOfDay(date)) / 86_400_000,
  );
  if (diffDays === 0) return t("meeting.today");
  if (diffDays === 1) return t("meeting.yesterday");
  try {
    return new Intl.DateTimeFormat(locale, {
      weekday: "short",
      month: "short",
      day: "numeric",
      ...(date.getFullYear() !== now.getFullYear()
        ? { year: "numeric" as const }
        : {}),
    }).format(date);
  } catch {
    return date.toDateString();
  }
}

/** Chunk a newest-first list into consecutive same-day groups. */
export function groupByDay<T>(
  items: T[],
  epochMs: (item: T) => number,
  locale: string,
  t: TFunction,
): DayGroup<T>[] {
  const groups: DayGroup<T>[] = [];
  for (const item of items) {
    const at = epochMs(item);
    const key = dayKey(at);
    const last = groups[groups.length - 1];
    if (last && last.key === key) last.items.push(item);
    else groups.push({ key, label: dayLabel(at, locale, t), items: [item] });
  }
  return groups;
}
