/** A stretch of the new text, and whether it differs from the old one. */
export interface DiffPart {
  text: string;
  changed: boolean;
}

/** Texts longer than this are not compared; the table grows quadratically. */
const MAX_WORDS = 600;

/**
 * Which words of `after` are not in `before`, in order. Case and punctuation
 * count as part of a word only for letters: "tamam" → "Tamam." is no change
 * worth pointing at.
 */
export function changedWords(before: string, after: string): DiffPart[] {
  const plain = (word: string) =>
    word.toLocaleLowerCase("tr").replace(/[^\p{L}\p{N}+#]/gu, "");
  const oldWords = before.split(/\s+/).filter(Boolean).map(plain);
  // Keeps the whitespace, so the parts add up to `after`.
  const tokens = after.split(/(\s+)/).filter((token) => token !== "");
  const words = tokens.filter((token) => token.trim() !== "");
  if (oldWords.length > MAX_WORDS || words.length > MAX_WORDS) {
    return [{ text: after, changed: false }];
  }
  const newWords = words.map(plain);

  // Longest common subsequence, from the end.
  const width = newWords.length + 1;
  const table = new Uint16Array((oldWords.length + 1) * width);
  for (let i = oldWords.length - 1; i >= 0; i--) {
    for (let j = newWords.length - 1; j >= 0; j--) {
      table[i * width + j] =
        oldWords[i] === newWords[j]
          ? table[(i + 1) * width + j + 1] + 1
          : Math.max(table[(i + 1) * width + j], table[i * width + j + 1]);
    }
  }
  const changed: boolean[] = [];
  let i = 0;
  for (let j = 0; j < newWords.length; j++) {
    while (
      i < oldWords.length &&
      oldWords[i] !== newWords[j] &&
      table[(i + 1) * width + j] > table[i * width + j + 1]
    ) {
      i++;
    }
    if (i < oldWords.length && oldWords[i] === newWords[j]) {
      changed.push(false);
      i++;
    } else {
      // Punctuation on its own (a dash) is not a changed word.
      changed.push(newWords[j] !== "");
    }
  }

  const parts: DiffPart[] = [];
  let word = 0;
  tokens.forEach((token, index) => {
    const isSpace = token.trim() === "";
    // Space between two changed words belongs to the change.
    const isChanged = isSpace
      ? index > 0 && !!changed[word - 1] && !!changed[word]
      : changed[word++];
    const last = parts[parts.length - 1];
    if (last && last.changed === isChanged) last.text += token;
    else parts.push({ text: token, changed: isChanged });
  });
  return parts;
}
