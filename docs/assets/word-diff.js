// Generated from src/lib/wordDiff.ts by site/build.ts.
const MAX_WORDS = 600;
export function changedWords(before, after) {
  const plain = (word) => word.toLocaleLowerCase("tr").replace(/[^\p{L}\p{N}+#]/gu, "");
  const oldWords = before.split(/\s+/).filter(Boolean).map(plain);
  const tokens = after.split(/(\s+)/).filter((token) => token !== "");
  const words = tokens.filter((token) => token.trim() !== "");
  if (oldWords.length > MAX_WORDS || words.length > MAX_WORDS) {
    return [{ text: after, changed: false }];
  }
  const newWords = words.map(plain);
  const width = newWords.length + 1;
  const table = new Uint16Array((oldWords.length + 1) * width);
  for (let i = oldWords.length - 1;i >= 0; i--) {
    for (let j = newWords.length - 1;j >= 0; j--) {
      table[i * width + j] = oldWords[i] === newWords[j] ? table[(i + 1) * width + j + 1] + 1 : Math.max(table[(i + 1) * width + j], table[i * width + j + 1]);
    }
  }
  const changed = [];
  let i = 0;
  for (let j = 0;j < newWords.length; j++) {
    while (i < oldWords.length && oldWords[i] !== newWords[j] && table[(i + 1) * width + j] > table[i * width + j + 1]) {
      i++;
    }
    if (i < oldWords.length && oldWords[i] === newWords[j]) {
      changed.push(false);
      i++;
    } else {
      changed.push(newWords[j] !== "");
    }
  }
  const parts = [];
  let word = 0;
  tokens.forEach((token, index) => {
    const isSpace = token.trim() === "";
    const isChanged = isSpace ? index > 0 && !!changed[word - 1] && !!changed[word] : changed[word++];
    const last = parts[parts.length - 1];
    if (last && last.changed === isChanged)
      last.text += token;
    else
      parts.push({ text: token, changed: isChanged });
  });
  return parts;
}
