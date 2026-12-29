import React, { useEffect, useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import { toast } from "sonner";
import { ArrowRight, Plus, Trash2, X } from "lucide-react";
import { commands, type TermSuggestion } from "@/bindings";

import { Button } from "../ui/Button";
import { IconButton } from "../ui/IconButton";
import { Input } from "../ui/Input";
import { SearchField } from "../ui/SearchField";
import { MAX_TERM_LENGTH, useDictionary } from "@/hooks/useDictionary";
import { DEVELOPER_TERMS } from "@/lib/developerTerms";
import { errorMessage } from "@/lib/utils/errors";

/** Below this a list is quicker to read than to search. */
const SEARCHABLE_FROM = 15;

const Section: React.FC<{
  title: string;
  description: string;
  children: React.ReactNode;
}> = ({ title, description, children }) => (
  <section className="space-y-2">
    <div className="px-1">
      <h2 className="text-[13px] font-semibold">{title}</h2>
      <p className="mt-0.5 text-xs text-sub">{description}</p>
    </div>
    <div className="card divide-y divide-line">{children}</div>
  </section>
);

/** Words the AI edit keeps correcting. As terms they come out right at once,
 * also without the edit. */
const Suggestions: React.FC = () => {
  const { t } = useTranslation();
  const { hasWord, addWords } = useDictionary();
  const [suggestions, setSuggestions] = useState<TermSuggestion[]>([]);

  useEffect(() => {
    void commands.getTermSuggestions().then((result) => {
      if (result.status === "ok") setSuggestions(result.data);
    });
  }, []);

  const dismiss = async (term: string) => {
    setSuggestions((all) => all.filter((s) => s.term !== term));
    const result = await commands.dismissTermSuggestion(term);
    if (result.status === "error") toast.error(errorMessage(result.error));
  };

  const shown = suggestions.filter(({ term }) => !hasWord(term));
  if (shown.length === 0) return null;
  return (
    <Section
      title={t("dictionary.suggestions.title")}
      description={t("dictionary.suggestions.description")}
    >
      {shown.map(({ term, heard, count }) => (
        <div key={term} className="flex items-center gap-2 py-1.5 ps-4 pe-2">
          <div className="min-w-0 flex-1">
            <p className="truncate text-[13px] font-medium">{term}</p>
            <p className="truncate text-xs text-sub">
              {t("dictionary.suggestions.heard", { heard, count })}
            </p>
          </div>
          <Button
            variant="secondary"
            size="sm"
            aria-label={t("dictionary.suggestions.add", { term })}
            onClick={() => void addWords([term])}
          >
            <Plus width={13} height={13} aria-hidden />
            {t("common.add")}
          </Button>
          <IconButton
            label={t("dictionary.suggestions.dismiss", { term })}
            onClick={() => void dismiss(term)}
          >
            <X width={15} height={15} />
          </IconButton>
        </div>
      ))}
    </Section>
  );
};

const Terms: React.FC = () => {
  const { t, i18n } = useTranslation();
  const { words, hasWord, addWords, removeWord } = useDictionary();
  const [term, setTerm] = useState("");
  const [query, setQuery] = useState("");

  const missing = DEVELOPER_TERMS.filter((word) => !hasWord(word));
  const shown = useMemo(() => {
    const wanted = query.trim().toLocaleLowerCase("tr");
    return words
      .filter((word) => word.toLocaleLowerCase("tr").includes(wanted))
      .sort((a, b) => a.localeCompare(b, i18n.language));
  }, [words, query, i18n.language]);

  const add = async (event: React.FormEvent) => {
    event.preventDefault();
    if (term.trim() === "") return;
    if (hasWord(term)) {
      toast.info(t("dictionary.terms.duplicate", { term: term.trim() }));
      return;
    }
    await addWords([term]);
    setTerm("");
  };

  return (
    <Section
      title={t("dictionary.terms.title")}
      description={t("dictionary.terms.description")}
    >
      <form
        onSubmit={(event) => void add(event)}
        className="flex items-center gap-2 px-4 py-3"
      >
        <Input
          type="text"
          variant="compact"
          className="min-w-0 flex-1"
          value={term}
          maxLength={MAX_TERM_LENGTH}
          onChange={(event) => setTerm(event.target.value)}
          placeholder={t("dictionary.terms.placeholder")}
          aria-label={t("dictionary.terms.placeholder")}
        />
        <Button type="submit" disabled={term.trim() === ""}>
          {t("common.add")}
        </Button>
      </form>

      {missing.length > 0 && (
        <div className="flex items-center gap-3 px-4 py-3">
          <div className="min-w-0 flex-1">
            <p className="text-[13px] font-medium">
              {t("dictionary.developer.title")}
            </p>
            <p className="text-xs text-sub">
              {t("dictionary.developer.description")}
            </p>
          </div>
          <Button
            variant="secondary"
            onClick={() => void addWords(DEVELOPER_TERMS)}
          >
            {t("dictionary.developer.add", { count: missing.length })}
          </Button>
        </div>
      )}

      {words.length > 0 && (
        <div className="space-y-3 px-4 py-3">
          {words.length >= SEARCHABLE_FROM && (
            <SearchField
              value={query}
              onChange={setQuery}
              placeholder={t("dictionary.terms.search")}
              label={t("dictionary.terms.search")}
            />
          )}
          {shown.length === 0 ? (
            <p className="py-2 text-center text-[13px] text-sub" role="status">
              {t("dictionary.terms.noResults")}
            </p>
          ) : (
            <ul className="flex flex-wrap gap-1.5">
              {shown.map((word) => (
                <li
                  key={word}
                  className="inline-flex max-w-full items-center rounded-md bg-chip ps-2 text-[13px]"
                >
                  <span className="truncate select-text">{word}</span>
                  <IconButton
                    size="sm"
                    tone="danger"
                    label={t("dictionary.remove", { term: word })}
                    onClick={() => void removeWord(word)}
                  >
                    <X width={12} height={12} />
                  </IconButton>
                </li>
              ))}
            </ul>
          )}
        </div>
      )}
    </Section>
  );
};

const Rules: React.FC = () => {
  const { t } = useTranslation();
  const { rules, addRule, removeRule } = useDictionary();
  const [from, setFrom] = useState("");
  const [to, setTo] = useState("");
  const complete = from.trim() !== "" && to.trim() !== "";

  const add = async (event: React.FormEvent) => {
    event.preventDefault();
    if (!complete) return;
    await addRule(from, to);
    setFrom("");
    setTo("");
  };

  return (
    <Section
      title={t("dictionary.rules.title")}
      description={t("dictionary.rules.description")}
    >
      <form
        onSubmit={(event) => void add(event)}
        className="flex items-center gap-2 px-4 py-3"
      >
        <Input
          type="text"
          variant="compact"
          className="min-w-0 flex-1"
          value={from}
          maxLength={MAX_TERM_LENGTH}
          onChange={(event) => setFrom(event.target.value)}
          placeholder={t("dictionary.rules.from")}
          aria-label={t("dictionary.rules.from")}
        />
        <ArrowRight
          width={14}
          height={14}
          className="shrink-0 text-faint rtl:rotate-180"
          aria-hidden
        />
        <Input
          type="text"
          variant="compact"
          className="min-w-0 flex-1"
          value={to}
          maxLength={MAX_TERM_LENGTH}
          onChange={(event) => setTo(event.target.value)}
          placeholder={t("dictionary.rules.to")}
          aria-label={t("dictionary.rules.to")}
        />
        <Button type="submit" disabled={!complete}>
          {t("common.add")}
        </Button>
      </form>
      {rules.map((rule) => (
        <div
          key={rule.from}
          className="flex items-center gap-2 py-1.5 ps-4 pe-2 text-[13px]"
        >
          <span className="min-w-0 flex-1 truncate text-sub">{rule.from}</span>
          <ArrowRight
            width={14}
            height={14}
            className="shrink-0 text-faint rtl:rotate-180"
            aria-hidden
          />
          <span className="min-w-0 flex-1 truncate font-medium">{rule.to}</span>
          <IconButton
            tone="danger"
            label={t("dictionary.remove", { term: rule.from })}
            onClick={() => void removeRule(rule.from)}
          >
            <Trash2 width={15} height={15} />
          </IconButton>
        </div>
      ))}
    </Section>
  );
};

/** Terms and phrases the transcription should get right. */
export const DictionaryPage: React.FC = () => {
  const { t } = useTranslation();
  return (
    <div className="mx-auto w-full max-w-3xl space-y-6">
      <h1 className="text-[26px] leading-tight font-bold tracking-tight">
        {t("sidebar.dictionary")}
      </h1>
      <Suggestions />
      <Terms />
      <Rules />
    </div>
  );
};
