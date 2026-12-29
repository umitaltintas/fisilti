#!/usr/bin/env python3
"""Counts words and pairs of words in Turkish web pages for build.py.

    uv run --no-project --with pyarrow,fsspec,aiohttp,requests web.py <cache dir>

The pages are a sample (some 55 million words) of FineWeb-2, Hugging Face
(ODC-BY 1.0). Only the counts are used. Sentences of its test split, which are
not counted, go to <cache dir>/heldout-web.txt for `evaluate`.
"""
import collections, gc, multiprocessing, os, pickle, random, re, sys

URL = "https://huggingface.co/datasets/HuggingFaceFW/fineweb-2/resolve/af9c13333eb981300149d5ca60a8e9d659b276b9/data/tur_Latn/%s"
FILES, WORDS = 4, 14_000_000
WORD = re.compile(r"[^\W\d_]+(?:['’][^\W\d_]+)*")


def lower(word):
    return word.replace("I", "ı").replace("İ", "i").lower()


def pages(name, words):
    """Texts from row groups all over the file."""
    import fsspec, pyarrow.parquet
    with fsspec.open(URL % name, block_size=8 << 20) as file:
        parquet = pyarrow.parquet.ParquetFile(file)
        groups = parquet.metadata.num_row_groups
        for group in range(0, groups, max(1, groups // 40)):
            for text in parquet.read_row_group(group, columns=["text"]).column(0).to_pylist():
                words -= text.count(" ")
                yield text
            if words < 0:
                return


def is_prose(line):
    return (line.count(" ") >= 4 and line.rstrip()[-1:] in tuple('.!?…"') and "|" not in line
            and sum(c.isalpha() or c == " " for c in line) > 0.88 * len(line)
            and sum(c.isupper() for c in line) < 0.3 * len(line))


def count(job):
    part, cache = job
    gc.disable()
    words, pairs, upper, inner, capitals, endings = (collections.Counter() for _ in range(6))
    seen = set()
    for text in pages(f"train/000_0000{part}.parquet", WORDS):
        for line in text.split("\n"):
            if not is_prose(line) or hash(line) in seen:
                continue
            seen.add(hash(line))
            line = line.replace("’", "'")
            previous = "<s>"
            for match in WORD.finditer(line):
                raw = match.group()
                if "'" in raw:
                    raw, _, ending = raw.partition("'")
                    endings[(raw, ending.lower())] += 1
                word = lower(raw)
                if previous != "<s>":
                    inner[word] += 1
                    upper[word] += raw[0].isupper()
                words[word] += 1
                capitals[word] += raw.isupper()
                if previous:
                    pairs[(previous, word)] += 1
                previous = word
                following = line[match.end():match.end() + 1]
                if following and following in ".!?":
                    previous = "<s>"
                elif following and following in ",;:()\"":
                    previous = None
    path = os.path.join(cache, f"web-{part}.pickle")
    with open(path, "wb") as file:
        pickle.dump((words, pairs, upper, inner, capitals, endings), file, 5)
    return path


def main():
    cache = sys.argv[1]
    os.makedirs(cache, exist_ok=True)
    with multiprocessing.Pool(FILES) as pool:
        paths = pool.map(count, [(part, cache) for part in range(FILES)])
    gc.disable()
    total = None
    for path in paths:
        with open(path, "rb") as file:
            part = pickle.load(file)
        os.remove(path)
        if total is None:
            total = part
        else:
            for a, b in zip(total, part):
                a.update(b)
    words, pairs, upper, inner, capitals, endings = total
    before = collections.Counter()
    for (first, _), n in pairs.items():
        before[first] += n
    result = {
        "total": sum(words.values()), "before": dict(before),
        "words": {w: (n, upper[w], inner[w], capitals[w]) for w, n in words.items() if n > 3},
        "pairs": {p: n for p, n in pairs.items() if n > 3},
        "endings": {e: n for e, n in endings.items() if n > 1},
    }
    print(result["total"], "words,", len(result["words"]), "different,", len(result["pairs"]), "pairs")
    with open(os.path.join(cache, "web.pickle"), "wb") as file:
        pickle.dump(result, file, 5)

    lines = [line for text in pages("test/000_00000.parquet", 1_000_000) for line in text.split("\n") if is_prose(line)]
    random.seed(1)
    random.shuffle(lines)
    first = (re.split(r"(?<=[.!?]) ", line)[0].strip() for line in lines)
    with open(os.path.join(cache, "heldout-web.txt"), "w") as file:
        file.writelines(line + "\n" for line in first if 5 <= len(line.split()) <= 20)


if __name__ == "__main__":
    main()
