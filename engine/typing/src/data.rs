//! typing.bin (made by data/build.py) and the tries in it.

/// A trie whose nodes are laid out level by level. A node is
/// `first child << 8 | last sibling << 7 | word ends here << 6 | letter`.
pub struct Trie {
    nodes: Vec<u32>,
    /// The lowest cost (tenths of -ln p) of anything below a node.
    low: Vec<u8>,
    /// How many words end before node 64 * i, for the first entry of a node.
    before: Vec<u32>,
    /// The first entry of the n-th node where words end.
    firsts: Vec<u32>,
}

impl Trie {
    fn new(nodes: Vec<u32>, low: Vec<u8>, is_last: impl Fn(usize) -> bool) -> Self {
        let mut before = Vec::with_capacity(nodes.len() / 64 + 1);
        let mut ends = 0;
        for (i, node) in nodes.iter().enumerate() {
            if i % 64 == 0 {
                before.push(ends);
            }
            ends += node >> 6 & 1;
        }
        let mut firsts = Vec::with_capacity(ends as usize);
        let mut entry = 0;
        for _ in 0..ends {
            firsts.push(entry as u32);
            while !is_last(entry) {
                entry += 1;
            }
            entry += 1;
        }
        Self {
            nodes,
            low,
            before,
            firsts,
        }
    }

    /// Words given as (letters `a`..`z`, cost), sorted by letters; entry `n`
    /// is the n-th of them in the order [`Trie::entries`] gives, returned as
    /// the second value.
    pub fn build(words: &[(Vec<u8>, u8)]) -> (Self, Vec<usize>) {
        struct Pending {
            letter: u8,
            last: bool,
            from: usize,
            to: usize,
            depth: usize,
        }
        let mut order = Vec::new();
        let mut level = vec![Pending {
            letter: 0,
            last: true,
            from: 0,
            to: words.len(),
            depth: 0,
        }];
        let mut nodes: Vec<u32> = Vec::new();
        let mut last_entry = Vec::new();
        while !level.is_empty() {
            let mut following = Vec::new();
            let base = nodes.len() + level.len();
            for node in &level {
                let mut from = node.from;
                while from < node.to && words[from].0.len() == node.depth {
                    order.push(from);
                    last_entry.push(false);
                    from += 1;
                }
                let ends = from > node.from;
                if ends {
                    *last_entry.last_mut().unwrap() = true;
                }
                let first = base + following.len();
                let children = from < node.to;
                while from < node.to {
                    let letter = words[from].0[node.depth];
                    let to =
                        from + words[from..node.to].partition_point(|w| w.0[node.depth] == letter);
                    following.push(Pending {
                        letter,
                        last: to == node.to,
                        from,
                        to,
                        depth: node.depth + 1,
                    });
                    from = to;
                }
                nodes.push(
                    if children { (first as u32) << 8 } else { 0 }
                        | (node.last as u32) << 7
                        | (ends as u32) << 6
                        | node.letter as u32,
                );
            }
            level = following;
        }
        let mut trie = Self::new(nodes, Vec::new(), |i| last_entry[i]);
        let mut low = vec![255u8; trie.nodes.len()];
        for node in (0..trie.nodes.len()).rev() {
            if trie.ends(node as u32) {
                let first = trie.first_entry(node as u32) as usize;
                for (i, &word) in order.iter().enumerate().skip(first) {
                    low[node] = low[node].min(words[word].1);
                    if last_entry[i] {
                        break;
                    }
                }
            }
            for (child, _) in trie.children(node as u32) {
                low[node] = low[node].min(low[child as usize]);
            }
        }
        trie.low = low;
        (trie, order)
    }

    pub fn is_empty(&self) -> bool {
        self.firsts.is_empty()
    }

    /// The nodes one letter on, with that letter (0..26).
    #[inline]
    pub fn children(&self, node: u32) -> Children<'_> {
        Children {
            nodes: &self.nodes,
            next: self.nodes[node as usize] >> 8,
        }
    }

    #[inline]
    pub fn letter(&self, node: u32) -> u8 {
        (self.nodes[node as usize] & 31) as u8
    }

    #[inline]
    pub fn ends(&self, node: u32) -> bool {
        self.nodes[node as usize] & 64 != 0
    }

    #[inline]
    pub fn low(&self, node: u32) -> f32 {
        self.low[node as usize] as f32 * 0.1
    }

    /// The first of the entries of a node where words end.
    pub fn first_entry(&self, node: u32) -> u32 {
        let block = node as usize / 64;
        let inside: u32 = self.nodes[block * 64..node as usize]
            .iter()
            .map(|n| n >> 6 & 1)
            .sum();
        self.firsts[(self.before[block] + inside) as usize]
    }
}

pub struct Children<'a> {
    nodes: &'a [u32],
    next: u32,
}

impl Iterator for Children<'_> {
    type Item = (u32, u8);

    #[inline]
    fn next(&mut self) -> Option<(u32, u8)> {
        if self.next == 0 {
            return None;
        }
        let at = self.next;
        let node = self.nodes[at as usize];
        self.next = if node & 128 != 0 { 0 } else { at + 1 };
        Some((at, (node & 31) as u8))
    }
}

/// Which word follows which.
struct Pairs {
    firsts: Vec<u32>,
    starts: Vec<u32>,
    seconds: Vec<u32>,
}

impl Pairs {
    fn after(&self, word: u32) -> &[u32] {
        match self.firsts.binary_search(&word) {
            Ok(i) => &self.seconds[self.starts[i] as usize..self.starts[i + 1] as usize],
            Err(_) => &[],
        }
    }
}

pub struct Data {
    pub words: Trie,
    offsets: Vec<u32>,
    costs: Vec<u8>,
    text: Vec<u8>,
    pub tails: Trie,
    tail_entries: Vec<(u32, u8, u8, u8)>,
    tail_text: Vec<u8>,
    pairs: [Pairs; 2],
}

/// An ending and the kind of stem it follows.
pub struct Tail<'a> {
    pub text: &'a str,
    pub kind: u8,
    pub cost: f32,
    pub last: bool,
}

impl Data {
    pub fn load(bytes: &[u8]) -> Option<Self> {
        let int = |at: usize| Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?));
        if bytes.get(..4)? != b"FTY1" || int(4)? != 15 {
            return None;
        }
        let mut at = 8 + 15 * 4;
        let mut sections = Vec::new();
        for i in 0..15 {
            let length = int(8 + i * 4)? as usize;
            sections.push(bytes.get(at..at + length)?);
            at += length.next_multiple_of(4);
        }
        let ints = |i: usize| -> Vec<u32> {
            sections[i]
                .chunks_exact(4)
                .map(|c| u32::from_le_bytes(c.try_into().unwrap()))
                .collect()
        };
        let costs = sections[3].to_vec();
        let tail_entries: Vec<_> = sections[7]
            .chunks_exact(8)
            .map(|c| {
                let offset = u32::from_le_bytes(c[..4].try_into().unwrap());
                (offset, c[4], c[5], c[6])
            })
            .collect();
        std::str::from_utf8(sections[4]).ok()?;
        std::str::from_utf8(sections[8]).ok()?;
        Some(Self {
            words: Trie::new(ints(0), sections[1].to_vec(), |i| costs[i * 3 + 2] & 1 == 1),
            offsets: ints(2),
            text: sections[4].to_vec(),
            tails: Trie::new(ints(5), sections[6].to_vec(), |i| {
                tail_entries[i].2 & 1 == 1
            }),
            costs,
            tail_entries,
            tail_text: sections[8].to_vec(),
            pairs: [9, 12].map(|i| Pairs {
                firsts: ints(i),
                starts: ints(i + 1),
                seconds: ints(i + 2),
            }),
        })
    }

    pub fn word(&self, entry: u32) -> &str {
        let range =
            self.offsets[entry as usize] as usize..self.offsets[entry as usize + 1] as usize;
        std::str::from_utf8(&self.text[range]).unwrap_or("")
    }

    /// The costs of a word in Turkish and in English; 25.5 when it is not one.
    pub fn costs(&self, entry: u32) -> [f32; 2] {
        let at = entry as usize * 3;
        [self.costs[at] as f32 * 0.1, self.costs[at + 1] as f32 * 0.1]
    }

    pub fn is_last(&self, entry: u32) -> bool {
        self.costs[entry as usize * 3 + 2] & 1 == 1
    }

    /// Not to be suggested to someone who did not type it.
    pub fn is_blunt(&self, entry: u32) -> bool {
        self.costs[entry as usize * 3 + 2] & 2 == 2
    }

    pub fn tail(&self, entry: u32) -> Tail<'_> {
        let (offset, length, kind, cost) = self.tail_entries[entry as usize];
        let range = offset as usize..offset as usize + length as usize;
        Tail {
            text: std::str::from_utf8(&self.tail_text[range]).unwrap_or(""),
            kind: kind >> 1,
            cost: cost as f32 * 0.1,
            last: kind & 1 == 1,
        }
    }

    /// The word at the start of a sentence in [`Data::after`].
    pub fn sentence_start(&self) -> u32 {
        self.offsets.len() as u32 - 1
    }

    /// The words seen after a word in Turkish (0) or English (1), as
    /// `entry << 8 | cost`, sorted.
    pub fn after(&self, language: usize, word: u32) -> &[u32] {
        self.pairs[language].after(word)
    }

    pub fn pair_cost(&self, language: usize, first: u32, second: u32) -> Option<f32> {
        let after = self.after(language, first);
        let at = after.partition_point(|x| x >> 8 < second);
        let found = after.get(at).filter(|x| *x >> 8 == second)?;
        Some((found & 255) as f32 * 0.1)
    }

    /// The entry spelled exactly so.
    pub fn find(&self, word: &str) -> Option<u32> {
        let mut node = 0;
        for letter in fold(word) {
            node = self
                .words
                .children(node)
                .find(|(_, l)| *l == letter)
                .map(|(n, _)| n)?;
        }
        if !self.words.ends(node) {
            return None;
        }
        let mut entry = self.words.first_entry(node);
        loop {
            if self.word(entry) == word {
                return Some(entry);
            }
            if self.is_last(entry) {
                return None;
            }
            entry += 1;
        }
    }
}

/// The plain letter (0..26) a character is typed with on a small keyboard.
pub fn plain(c: char) -> Option<u8> {
    let c = match c {
        'a'..='z' => c,
        'A'..='Z' => c.to_ascii_lowercase(),
        'ı' | 'İ' | 'î' | 'Î' | 'í' | 'ì' | 'ï' => 'i',
        'ç' | 'Ç' => 'c',
        'ğ' | 'Ğ' => 'g',
        'ö' | 'Ö' | 'ó' | 'ò' | 'ô' | 'õ' => 'o',
        'ş' | 'Ş' => 's',
        'ü' | 'Ü' | 'û' | 'Û' | 'ú' | 'ù' => 'u',
        'â' | 'Â' | 'á' | 'à' | 'ä' | 'å' | 'ã' => 'a',
        'é' | 'è' | 'ê' | 'ë' | 'É' => 'e',
        'ñ' => 'n',
        _ => return None,
    };
    Some(c as u8 - b'a')
}

pub fn fold(word: &str) -> Vec<u8> {
    word.chars().filter_map(plain).collect()
}

pub fn lower(word: &str) -> String {
    let mut out = String::with_capacity(word.len());
    for c in word.chars() {
        match c {
            'I' => out.push('ı'),
            'İ' => out.push('i'),
            c => out.extend(c.to_lowercase()),
        }
    }
    out
}
