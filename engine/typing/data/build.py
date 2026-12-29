#!/usr/bin/env python3
"""Builds typing.bin, what the phone keyboard knows about Turkish and English.

    engine/typing/data/build.py <cache dir> <output>

Sources (downloaded into the cache dir once):
- word lists with frequencies of Android's own keyboard (AOSP LatinIME, Apache 2.0)
- sentences of tatoeba.org (CC BY 2.0), for the words of everyday speech and
  for which word follows which
- counts from Turkish web pages (FineWeb-2, ODC-BY 1.0), made by web.py: there
  is little Turkish in Tatoeba, all of it short and simple

Every 50th Tatoeba sentence is left out and written to <cache dir>/heldout-*.txt
for `evaluate`.
"""
import base64, bz2, collections, gzip, math, os, pickle, re, struct, sys, urllib.request

CACHE, OUT = sys.argv[1], sys.argv[2]
HERE = os.path.dirname(os.path.abspath(__file__))
AOSP = "https://android.googlesource.com/platform/packages/inputmethods/LatinIME/+/refs/heads/main/dictionaries/%s_wordlist.combined.gz?format=TEXT"
TATOEBA = "https://downloads.tatoeba.org/exports/per_language/%s/%s_sentences.tsv.bz2"
# The people in Tatoeba's sentences would otherwise be the likeliest words.
LEAST = tuple(map(int, os.environ.get("LEAST", "3,6").split(",")))
# How much an ending seen after other stems counts, the least it takes, and how
# likely a verb's stem is next to its infinitive and a known slip next to a word.
SHARED, RARE, VERB, TYPO = 1, 1, 0.3, 0.02
# The web's part in how common a word is and in what follows it, and how often it
# has to have a word or a pair.
WEB, WEB_PAIRS, WEB_WORD, WEB_PAIR = 0.35, 0.1, 15, 8
# "kaymakamlığı" has a capital only as part of a title.
INSTITUTION = re.compile("(l[ıiuü][ğk][ıiuü]?|[ıiuü]|s[ıiuü]|l[ae]r[ıi])(n[ıiuüae]|n[ıiuü]n|n?d[ae]n?)?$")
CAST = set("tom mary sami leyla layla fadıl fadil john boston ziri yanni skura mennad dan bill jim ken jack emily tom'un mike bob linda alice jane".split())
WORD = re.compile(r"[^\W\d_]+(?:['’][^\W\d_]+)*")
APART = re.compile("(bir|her|hiçbir|çok|başka|hiç|bazı|aynı|öyle|böyle|şöyle)şey|yada$|yinede$|yanısıra$")
FOLD = str.maketrans("ıçğöşüâîûéèêëáàäåãíìïóòôõúùñ", "icgosuaiueeeeaaaaaiiioooouun")
VOWELS = "aıeiouöüâîû"


def fetch(url, name):
    path = os.path.join(CACHE, name)
    if not os.path.exists(path):
        os.makedirs(CACHE, exist_ok=True)
        urllib.request.urlretrieve(url, path + ".part")
        os.rename(path + ".part", path)
    return path


def lower(word, lang):
    if lang == "tr":
        word = word.replace("I", "ı").replace("İ", "i")
    return word.lower()


def fold(word):
    word = word.lower().replace("i̇", "i").translate(FOLD)
    return re.sub("[^a-z]", "", word)


def word_list(lang, name):
    with open(fetch(AOSP % name, name + ".b64"), "rb") as file:
        text = gzip.decompress(base64.b64decode(file.read())).decode()
    words = {}
    for word, f, flags in re.findall(r"^ word=([^,]*),f=(\d+),flags=([^,]*)", text, re.M):
        if "offensive" in flags or "nonword" in flags or int(f) < 2:
            continue
        words[word] = max(words.get(word, 0), 1.15 ** (int(f) - 255))
    total = sum(words.values())
    return {w: p / total for w, p in words.items()}


def sentences(lang, code):
    path = fetch(TATOEBA % (code, code), f"tatoeba-{lang}.bz2")
    held = open(os.path.join(CACHE, f"heldout-{lang}.txt"), "w")
    with bz2.open(path, "rt") as file:
        for number, line in enumerate(file):
            text = line.rstrip("\n").split("\t")[2].replace("’", "'")
            if number % 50 == 0:
                held.write(text + "\n")
            else:
                yield text


class Language:
    def __init__(self, lang, list_name, code, keep, seen):
        self.lang = lang
        listed = word_list(lang, list_name)
        self.listed = listed
        count, pairs, upper, inner = (collections.Counter() for _ in range(4))
        self.endings = collections.Counter()  # after an apostrophe
        for text in sentences(lang, code):
            previous = "<s>"
            for match in WORD.finditer(text):
                raw = match.group()
                if lang == "tr" and "'" in raw:
                    raw, _, ending = raw.partition("'")
                    self.endings[(raw, ending.lower())] += 1
                word = lower(raw, lang)
                if previous != "<s>":
                    inner[word] += 1
                    upper[word] += raw[0].isupper()
                if word in CAST:
                    previous = None
                    continue
                count[word] += 1
                if previous:
                    pairs[(previous, word)] += 1
                previous = word
                # A new sentence or clause.
                if text[match.end():match.end() + 1] in tuple(".!?"):
                    previous = "<s>"
        total = sum(count.values())
        self.count, self.pairs, self.total = count, pairs, total
        self.before = collections.Counter()
        for (first, _), n in pairs.items():
            self.before[first] += n

        # One spelling per lower-case word, with the capitals it usually has.
        spelling = {}
        for word, p in sorted(listed.items(), key=lambda item: -item[1]):
            spelling.setdefault(lower(word, lang), word)
        for word in count:
            if inner[word] >= 4 and upper[word] / inner[word] > 0.8:
                # The Turkish list has no capitals at all.
                capital = {"i": "İ", "ı": "I"}.get(word[0], word[0].upper()) if lang == "tr" else word[0].upper()
                if spelling.get(word, word) == word:
                    spelling[word] = capital + word[1:]
            elif inner[word] >= 4 and upper[word] / inner[word] < 0.2:
                spelling[word] = word
        with open(os.path.join(HERE, "names.txt")) as file:
            for name in file.read().split():
                if lang == "tr":
                    spelling[lower(name, lang)] = name
        p_listed = collections.defaultdict(float)
        for word, p in listed.items():
            p_listed[lower(word, lang)] += p
        self.p = {}
        for word in set(p_listed) | set(count) | set(spelling):
            if len(word) == 1 and word not in ("o", "e", "a", "i"):
                continue
            if not fold(word):
                continue
            # Two words often written as one: the keyboard puts the space back.
            if lang == "tr" and APART.match(word):
                continue
            p = 0.55 * p_listed.get(word, 0) + 0.45 * count[word] / total
            name = spelling.get(word, word)
            if name[0] != word[0]:
                p = max(p, 3e-7)
            if p >= keep or count[word] >= seen:
                if lang == "en" and word.endswith("'s") and count[word] < 20:
                    continue
                self.p[word] = p
        # What developers write and neither list has.
        with open(os.path.join(HERE, "extra.txt")) as file:
            for word in file.read().split():
                key = lower(word, lang)
                if lang == "en":
                    known = self.p.get(key, 0)
                    self.p[key] = max(known, 3e-6)
                    # "rest" and "swift" are words, too.
                    if word != key and known < 3e-6:
                        spelling[key] = word
        self.spelling = spelling
        print(lang, "tokens", total, "words", len(self.p), "listed", len(listed))


def add_web(turkish, english):
    with open(os.path.join(CACHE, "web.pickle"), "rb") as file:
        web = pickle.load(file)
    for word in turkish.p:
        turkish.p[word] *= 1 - WEB
    # Many write "birsey", "herzaman" and "degil": what is far more often two
    # words, or the same letters with their marks, is not a word of its own.
    marked = collections.Counter()
    for word, (n, *_) in web["words"].items():
        marked[fold(word)] = max(marked[fold(word)], n)
    apart = collections.Counter()
    for (first, second), n in web["pairs"].items():
        apart[fold(first) + fold(second)] = max(apart[fold(first) + fold(second)], n)

    def careless(word, n):
        return marked[fold(word)] > 5 * n or apart[fold(word)] > 2 * n

    # The thousand commonest given names of people from Turkey (Wikidata, CC0).
    with open(os.path.join(HERE, "given.txt")) as file:
        names = {lower(name, "tr"): name for name in file.read().split()}
    new = 0
    for word, (n, upper, inner, capitals) in web["words"].items():
        if word in CAST or APART.match(word) or not fold(word) or len(word) == 1 and word != "o":
            continue
        if word not in turkish.p:
            if n < WEB_WORD or not any(c in VOWELS for c in word) or careless(word, n):
                continue
            if not re.fullmatch("[a-zçğıöşüâîû']+", word):
                continue
            # "server" stays English: its endings follow how it is said.
            if word in english.p:
                continue
            new += 1
            built = INSTITUTION.search(word) and turkish.p.get(INSTITUTION.sub("", word), 0) > 1e-7
            if capitals > 0.6 * n:
                turkish.spelling[word] = word.replace("i", "İ").upper()
            elif inner >= 4 and upper / inner > 0.8 and not built:
                turkish.spelling[word] = {"i": "İ", "ı": "I"}.get(word[0], word[0].upper()) + word[1:]
        elif inner >= 50 and upper / inner < 0.55:
            # "Can", "Barış" and "Güven" are names, but sooner words.
            turkish.spelling[word] = word
        turkish.p[word] = turkish.p.get(word, 0) + WEB * n / web["total"]
        turkish.count[word] += int(WEB * n)
    for word, name in names.items():
        _, upper, inner, _ = web["words"].get(word, (0, 0, 0, 0))
        if inner < 50 or upper / inner >= 0.55:
            turkish.spelling[word] = name
            turkish.p[word] = max(turkish.p.get(word, 0), 3e-7)
    before = collections.Counter()
    for (first, _), n in turkish.pairs.items():
        before[first] += n
    for first, n in web["before"].items():
        before[first] += WEB_PAIRS * n
    pairs = {pair: n for pair, n in turkish.pairs.items() if n > 1}
    for pair, n in web["pairs"].items():
        if n >= WEB_PAIR or pair in pairs:
            pairs[pair] = pairs.get(pair, 0) + WEB_PAIRS * n
    turkish.pairs, turkish.before = pairs, before
    print("web: new words", new, "pairs", len(pairs))


def harmony(stem):
    """Which endings a stem takes: its last vowel, and how it ends."""
    last = next((c for c in reversed(stem) if c in VOWELS), "e")
    group = 0 if last in "aıâ" else 1 if last in "eiî" else 2 if last in "ouû" else 3
    ending = 0 if stem[-1] in VOWELS else 1 if stem[-1] in "fstkçşhp" else 2
    return group * 3 + ending


def general(ending):
    """An ending without what the stem decides: "tılar", "düler" -> "DIlAr".
    E and i in "-ebil", "-ken" and "-ki" are the same after every stem."""
    ending = re.sub("(?<=[ae])bil", "bĭl", ending)
    ending = re.sub("ken$", "kĕn", ending)
    ending = re.sub("(?<=[dt][ae])ki|(?<=[ıiuü]n)ki", "kĭ", ending)
    ending = {"d": "D", "t": "D", "c": "C", "ç": "C"}.get(ending[0], ending[0]) + ending[1:]
    return re.sub("[ae]", "A", re.sub("[ıiuü]", "I", ending))


def after(form, kind):
    """The ending a stem of this kind takes: "DIlAr" -> "tılar", "düler"."""
    group, ending = divmod(kind, 3)
    out = []
    for c in form:
        if c == "D":
            c = "t" if ending == 1 else "d"
        elif c == "C":
            c = "ç" if ending == 1 else "c"
        elif c == "A":
            group = 0 if group in (0, 2) else 1
            c = "ae"[group]
        elif c == "I":
            c = "ıiuü"[group]
        elif c in "oö":
            group = 2 if c == "o" else 3
        elif c in "ĭĕ":
            group, c = 1, "i" if c == "ĭ" else "e"
        out.append(c)
    return "".join(out)


def verbs(turkish):
    """The stem of every infinitive: a word by itself ("tasarla"), and what
    the endings of a verb follow."""
    stems = {}
    for word, p in turkish.p.items():
        if len(word) > 4 and word.endswith(("mak", "mek")) and any(c in VOWELS for c in word[:-3]):
            if after("mAk", harmony(word[:-3])) == word[-3:]:
                stems[word[:-3]] = p
    return stems


def endings(turkish):
    """How likely each ending is after each kind of stem, from all the words
    that are another word plus something."""
    known = {w for w, p in turkish.p.items() if p > 1e-6 and len(w) >= 2 and any(c in VOWELS for c in w)}
    found = [collections.Counter() for _ in range(12)]
    words = set(turkish.p) | {lower(w, "tr") for w in turkish.listed}
    for word in words:
        if APART.match(word):
            continue
        weight = 1 + math.log1p(turkish.count[word])
        # The longest stem is nearly always the right one; shorter ones too
        # when the rest is itself an ending with parts ("ev" + "lerimizden").
        splits = [i for i in range(2, len(word)) if word[:i] in known]
        for rank, i in enumerate(reversed(splits[-8:])):
            found[harmony(word[:i])][word[i:]] += weight * (1, 0.6, 0.4, 0.3)[min(rank, 3)]
    for (stem, ending), n in turkish.endings.items():
        stem = lower(stem, "tr")
        if len(stem) > 1 and re.fullmatch("[a-zçğıöşü]+", ending):
            found[harmony(stem)][ending] += min(n, 3)
    # What was seen after one kind of stem also follows the others, each in its
    # own form: "yazabilmeli", so "seçebilmeli".
    pooled = [collections.Counter(), collections.Counter()]
    size = [sum(counts.values()) for counts in found]
    for kind, counts in enumerate(found):
        for ending, n in counts.items():
            form = general(ending)
            if after(form, kind) == ending:
                pooled[kind % 3 == 0][form] += n
                # "yapabileceğine", so "tasarlayabileceğine".
                if kind % 3 and form[0] == "A" and len(form) > 3:
                    pooled[1]["y" + form] += n / 4
    for kind in range(12):
        same = [k for k in range(12) if (k % 3 == 0) == (kind % 3 == 0)]
        share = SHARED * size[kind] / sum(size[k] for k in same)
        for form, n in pooled[kind % 3 == 0].items():
            if n >= LEAST[1]:
                found[kind][after(form, kind)] += n * share
    costs = [{} for _ in range(12)]
    spread = collections.Counter()
    for counts in found:
        for ending in counts:
            spread[ending] += counts[ending]
    for kind, counts in enumerate(found):
        counts = {e: n for e, n in counts.items() if n >= RARE and spread[e] >= LEAST[1] and len(e) <= 18
                  and (len(e) == 1 or any(c in VOWELS for c in e) or e in ("yd", "lk", "nc", "ş", "r", "k", "m", "n", "z", "t"))}
        total = sum(counts.values())
        costs[kind] = {e: -math.log(n / total) for e, n in counts.items()}
    # Any noun, above all an English one, makes a verb with -la: "commitledim",
    # "deployladığımızda". Its endings are those of a stem in -a.
    for kind in range(12):
        verb, group = ("la", 0) if kind // 3 in (0, 2) else ("le", 3)
        for ending, cost in list(costs[group].items()):
            made = verb + ending
            costs[kind][made] = min(costs[kind].get(made, 99), cost + 3)
    result = [(e, kind, c) for kind in range(12) for e, c in costs[kind].items() if c < 16]
    print("endings", len(result), "of", len({e for e, _, _ in result}))
    return result


def typos(turkish):
    """Both lists have words with a letter too few or two the wrong way round.
    They stay, but no longer pass for right: "bilgisyar"."""
    found = []
    known = turkish.p
    slips = {}
    for word, p in known.items():
        if len(word) < 6 or p < 3e-6:
            continue
        for i in range(1, len(word) - 1):
            slip = word[:i] + word[i + 1:]
            swap = word[:i] + word[i + 1] + word[i] + word[i + 2:]
            for wrong in (slip, swap):
                if wrong != word and p > slips.get(wrong, 0):
                    slips[wrong] = p
    tails = {after(general(e), k) for k in range(12) for e in
             "lar ı a da dan ın ım yı ya nın la m n sı ları lık lı sız dı mış ır ar acak ıyor mak ma sa mı dır ca cı".split()}
    for word, p in known.items():
        right = slips.get(word, 0)
        if right < 300 * p or any(word[i:] in tails and known.get(word[:i], 0) > 1e-6 for i in range(2, len(word))):
            continue
        found.append(word)
    for word in found:
        known[word] *= TYPO
    print("typos", len(found), " ".join(sorted(found, key=lambda w: -known[w])[:20]))


def trie(keys):
    """Breadth-first nodes of sorted (folded word, value) pairs. A node is
    `first child << 8 | last sibling << 7 | word ends here << 6 | letter`;
    the values are returned in node order, with how many each node has."""
    root = {}
    for key, value in keys:
        node = root
        for letter in key:
            node = node.setdefault(letter, {})
        node.setdefault("", []).append(value)
    nodes, values, best = [], [], []
    level = [("a", root, True)]
    order = []
    while level:
        following = []
        for letter, node, last in level:
            order.append((letter, node, last))
            children = sorted(k for k in node if k)
            for i, k in enumerate(children):
                following.append((k, node[k], i == len(children) - 1))
        level = following
    index = {id(node): i for i, (_, node, _) in enumerate(order)}
    for letter, node, last in order:
        children = sorted(k for k in node if k)
        first = index[id(node[children[0]])] if children else 0
        ends = "" in node
        nodes.append(first << 8 | last << 7 | ends << 6 | (ord(letter) - 97))
        if ends:
            entries = sorted(node[""], key=lambda v: v[0])
            for i, value in enumerate(entries):
                values.append((value, i == len(entries) - 1))
    low = [25.5] * len(order)
    for i in range(len(order) - 1, -1, -1):
        _, node, _ = order[i]
        for key, child in node.items():
            low[i] = min(low[i], min(v[0] for v in child) if key == "" else low[index[id(child)]])
    return nodes, low, values


def q(cost):
    """A cost (-ln p) in tenths, in one byte."""
    return max(0, min(255, round(cost * 10)))


def main():
    turkish = Language("tr", "tr", "tur", 1.1e-7, 2)
    english = Language("en", "en_US", "eng", 3e-7, 5)
    add_web(turkish, english)
    for stem, p in verbs(turkish).items():
        turkish.p[stem] = max(turkish.p.get(stem, 0), VERB * p)
    typos(turkish)
    blunt = set(open(os.path.join(HERE, "blunt.txt")).read().split())

    # A Turkish and an English word written alike are one entry.
    merged = {}
    for number, language in enumerate((turkish, english)):
        for word, p in language.p.items():
            surface = language.spelling.get(word, word)
            entry = merged.setdefault(surface, [25.5, 25.5])
            entry[number] = min(25.5, -math.log(p))
    keys = []
    for surface, (tr, en) in merged.items():
        keys.append((fold(surface), (min(tr, en), surface, tr, en)))
    nodes, low, values = trie(sorted(keys))
    print("entries", len(values), "nodes", len(nodes))

    identity = {}
    text, offsets, costs = bytearray(), [], bytearray()
    for i, ((_, surface, tr, en), last) in enumerate(values):
        offsets.append(len(text))
        text += surface.encode()
        rude = any(surface.lower().startswith(b) for b in blunt)
        costs += bytes((q(tr), q(en), last | rude << 1))
        identity[surface] = i
    offsets.append(len(text))

    tail_nodes, tail_low, tail_values = trie(sorted((fold(e), (c, e, k)) for e, k, c in endings(turkish)))
    tail_text, tail_entries = bytearray(), []
    for (cost, ending, kind), last in tail_values:
        raw = ending.encode()
        tail_entries.append((len(tail_text), len(raw), kind << 1 | last, q(cost)))
        tail_text += raw

    sections = [
        struct.pack(f"<{len(nodes)}I", *nodes), bytes(q(c) for c in low),
        struct.pack(f"<{len(offsets)}I", *offsets), bytes(costs), bytes(text),
        struct.pack(f"<{len(tail_nodes)}I", *tail_nodes), bytes(q(c) for c in tail_low),
        b"".join(struct.pack("<IBBBB", o, n, k, c, 0) for o, n, k, c in tail_entries), bytes(tail_text),
    ]
    for language, least in ((turkish, 0), (english, 5)):
        table = collections.defaultdict(list)
        before = language.before
        for (a, b), n in language.pairs.items():
            if n < least or b not in language.p or (a != "<s>" and a not in language.p):
                continue
            p = max(n - 0.5, 0.7 * n) / before[a]
            # Not worth its place when the word alone says as much.
            if p < 1.5 * language.p[b]:
                continue
            first = len(values) if a == "<s>" else identity[language.spelling.get(a, a)]
            table[first].append((identity[language.spelling.get(b, b)], q(-math.log(p))))
        firsts, starts, seconds = [], [], []
        for first in sorted(table):
            firsts.append(first)
            starts.append(len(seconds))
            seconds += [b << 8 | c for b, c in sorted(table[first])]
        starts.append(len(seconds))
        print(language.lang, "pairs", len(seconds))
        sections += [struct.pack(f"<{len(x)}I", *x) for x in (firsts, starts, seconds)]
    with open(OUT, "wb") as file:
        file.write(b"FTY1" + struct.pack("<I", len(sections)))
        file.write(struct.pack(f"<{len(sections)}I", *(len(s) for s in sections)))
        for section in sections:
            file.write(section + b"\0" * (-len(section) % 4))
    print(OUT, os.path.getsize(OUT))


main()
