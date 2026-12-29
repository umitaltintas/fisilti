import { useCallback } from "react";
import type { WordReplacement } from "@/bindings";
import { useSettingsStore } from "@/stores/settingsStore";

const NO_WORDS: string[] = [];
const NO_RULES: WordReplacement[] = [];

/** Longest term or phrase the dictionary takes. */
export const MAX_TERM_LENGTH = 60;

const tidy = (text: string) =>
  text.trim().replace(/\s+/g, " ").slice(0, MAX_TERM_LENGTH);

const same = (a: string, b: string) =>
  a.toLocaleLowerCase("tr") === b.toLocaleLowerCase("tr");

/**
 * The user's dictionary: terms that are recognised by their sound, and rules
 * that turn one phrase into another.
 */
export function useDictionary() {
  const words = useSettingsStore((s) => s.settings?.custom_words ?? NO_WORDS);
  const rules = useSettingsStore(
    (s) => s.settings?.word_replacements ?? NO_RULES,
  );
  const updateSetting = useSettingsStore((s) => s.updateSetting);

  const hasWord = useCallback(
    (term: string) => words.some((word) => same(word, tidy(term))),
    [words],
  );

  /** Adds the terms that are not there yet and returns how many those were. */
  const addWords = async (terms: readonly string[]) => {
    const added = terms
      .map(tidy)
      .filter((term) => term !== "" && !words.some((word) => same(word, term)));
    if (added.length > 0) {
      await updateSetting("custom_words", [...words, ...added]);
    }
    return added.length;
  };

  const removeWord = (term: string) =>
    updateSetting(
      "custom_words",
      words.filter((word) => word !== term),
    );

  /** Adds a rule; one with the same `from` is replaced. */
  const addRule = (from: string, to: string) =>
    updateSetting("word_replacements", [
      ...rules.filter((rule) => !same(rule.from, tidy(from))),
      { from: tidy(from), to: tidy(to) },
    ]);

  const removeRule = (from: string) =>
    updateSetting(
      "word_replacements",
      rules.filter((rule) => rule.from !== from),
    );

  return { words, rules, hasWord, addWords, removeWord, addRule, removeRule };
}
