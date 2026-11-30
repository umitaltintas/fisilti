//! Pure clustering of window embeddings into speakers, and of labelled
//! windows into speaker turns. No model, no I/O: unit-testable on synthetic
//! vectors.

/// Average-linkage agglomerative clustering on cosine similarity of
/// L2-normalized vectors, cut where the average similarity between two
/// clusters falls below `min_similarity`. Returns a label per vector,
/// numbered 0.. in order of first appearance.
///
/// Nearest-neighbour-chain algorithm: O(n²) time and memory, exact for
/// average linkage (which is reducible).
pub fn ahc_average(vectors: &[Vec<f32>], min_similarity: f32) -> Vec<usize> {
    let n = vectors.len();
    if n == 0 {
        return Vec::new();
    }
    if n == 1 {
        return vec![0];
    }
    let mut sim = vec![0f32; n * n];
    for i in 0..n {
        for j in i + 1..n {
            let s = dot(&vectors[i], &vectors[j]);
            sim[i * n + j] = s;
            sim[j * n + i] = s;
        }
    }

    let mut active = vec![true; n];
    let mut size = vec![1usize; n];
    let mut alive = n;
    let mut chain: Vec<usize> = Vec::with_capacity(n);
    // (row a, row b, similarity) of each merge, rows being the surviving
    // representative indices at merge time.
    let mut merges: Vec<(usize, usize, f32)> = Vec::with_capacity(n - 1);

    while alive > 1 {
        if chain.is_empty() {
            chain.push(active.iter().position(|&a| a).expect("alive > 1"));
        }
        let a = *chain.last().expect("non-empty");
        let prev = if chain.len() >= 2 {
            Some(chain[chain.len() - 2])
        } else {
            None
        };
        // Most similar active neighbour of `a`; ties go to the previous
        // chain element so the chain terminates.
        let mut best = usize::MAX;
        let mut best_sim = f32::NEG_INFINITY;
        for k in 0..n {
            if k == a || !active[k] {
                continue;
            }
            let s = sim[a * n + k];
            if s > best_sim || (s == best_sim && Some(k) == prev) {
                best_sim = s;
                best = k;
            }
        }
        if Some(best) == prev {
            chain.pop();
            chain.pop();
            let (keep, gone) = (a.min(best), a.max(best));
            merges.push((keep, gone, best_sim));
            let (nk, ng) = (size[keep] as f32, size[gone] as f32);
            for k in 0..n {
                if !active[k] || k == keep || k == gone {
                    continue;
                }
                let s = (sim[keep * n + k] * nk + sim[gone * n + k] * ng) / (nk + ng);
                sim[keep * n + k] = s;
                sim[k * n + keep] = s;
            }
            size[keep] += size[gone];
            active[gone] = false;
            alive -= 1;
        } else {
            chain.push(best);
        }
    }

    // Replay the merges above the cut, most similar first, with union-find.
    // Merge rows are representative leaves, so this reproduces the tree cut.
    merges.sort_by(|x, y| y.2.total_cmp(&x.2));
    let mut parent: Vec<usize> = (0..n).collect();
    fn find(p: &mut [usize], mut x: usize) -> usize {
        while p[x] != x {
            p[x] = p[p[x]];
            x = p[x];
        }
        x
    }
    for (a, b, s) in merges {
        if s < min_similarity {
            break;
        }
        let (ra, rb) = (find(&mut parent, a), find(&mut parent, b));
        if ra != rb {
            parent[rb] = ra;
        }
    }
    let mut ids: Vec<usize> = Vec::new();
    (0..n)
        .map(|i| {
            let r = find(&mut parent, i);
            match ids.iter().position(|&x| x == r) {
                Some(p) => p,
                None => {
                    ids.push(r);
                    ids.len() - 1
                }
            }
        })
        .collect()
}

pub(crate) fn dot(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

/// L2-normalized mean of the vectors with `labels[i] == k`, per label
/// `0..k_count`. A label with no members gets an empty vector.
pub fn centroids(vectors: &[Vec<f32>], labels: &[usize], k_count: usize) -> Vec<Vec<f32>> {
    let dim = vectors.first().map(|v| v.len()).unwrap_or(0);
    let mut sums = vec![vec![0f32; dim]; k_count];
    let mut counts = vec![0usize; k_count];
    for (v, &l) in vectors.iter().zip(labels) {
        if l >= k_count {
            continue;
        }
        counts[l] += 1;
        for (s, x) in sums[l].iter_mut().zip(v) {
            *s += x;
        }
    }
    sums.into_iter()
        .zip(counts)
        .map(|(mut s, c)| {
            if c == 0 {
                return Vec::new();
            }
            super::embedder::normalize(&mut s);
            s
        })
        .collect()
}

/// Index and similarity of the centroid most similar to `v` (empty
/// centroids are skipped).
pub fn nearest(v: &[f32], cents: &[Vec<f32>]) -> Option<(usize, f32)> {
    cents
        .iter()
        .enumerate()
        .filter(|(_, c)| !c.is_empty())
        .map(|(i, c)| (i, dot(v, c)))
        .max_by(|a, b| a.1.total_cmp(&b.1))
}

/// Renumber labels 0.. in order of first appearance; returns the count.
pub fn renumber(labels: &mut [usize]) -> usize {
    let mut ids: Vec<usize> = Vec::new();
    for l in labels.iter_mut() {
        *l = match ids.iter().position(|&x| x == *l) {
            Some(p) => p,
            None => {
                ids.push(*l);
                ids.len() - 1
            }
        };
    }
    ids.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unit(v: &[f32]) -> Vec<f32> {
        let mut v = v.to_vec();
        super::super::embedder::normalize(&mut v);
        v
    }

    #[test]
    fn separates_well_apart_groups_and_keeps_order_of_appearance() {
        let v = vec![
            unit(&[1.0, 0.1, 0.0]),
            unit(&[0.0, 1.0, 0.1]),
            unit(&[0.9, 0.0, 0.1]),
            unit(&[0.1, 0.9, 0.0]),
            unit(&[0.0, 0.1, 1.0]),
        ];
        assert_eq!(ahc_average(&v, 0.5), vec![0, 1, 0, 1, 2]);
    }

    #[test]
    fn a_low_cut_merges_everything() {
        let v = vec![unit(&[1.0, 0.0]), unit(&[0.0, 1.0]), unit(&[1.0, 1.0])];
        assert_eq!(ahc_average(&v, -1.0), vec![0, 0, 0]);
        assert_eq!(ahc_average(&v, 0.99), vec![0, 1, 2]);
    }

    #[test]
    fn matches_brute_force_average_linkage() {
        // Pseudo-random vectors; compare against the naive O(n³) algorithm.
        let mut seed = 7u64;
        let mut rnd = || {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            ((seed >> 33) as f32 / (1u64 << 31) as f32) - 0.5
        };
        let v: Vec<Vec<f32>> = (0..40)
            .map(|i| {
                let base = [(i % 3) as f32, ((i + 1) % 3) as f32, 0.3, 0.0];
                unit(&base.map(|b| b + rnd() * 0.8))
            })
            .collect();
        for cut in [0.2f32, 0.5, 0.8] {
            let mut clusters: Vec<Vec<usize>> = (0..v.len()).map(|i| vec![i]).collect();
            loop {
                let mut best = (0, 0, f32::NEG_INFINITY);
                for a in 0..clusters.len() {
                    for b in a + 1..clusters.len() {
                        let mut s = 0.0;
                        for &i in &clusters[a] {
                            for &j in &clusters[b] {
                                s += dot(&v[i], &v[j]);
                            }
                        }
                        s /= (clusters[a].len() * clusters[b].len()) as f32;
                        if s > best.2 {
                            best = (a, b, s);
                        }
                    }
                }
                if best.2 < cut || clusters.len() < 2 {
                    break;
                }
                let b = clusters.remove(best.1);
                clusters[best.0].extend(b);
            }
            let mut expected = vec![0; v.len()];
            for (k, c) in clusters.iter().enumerate() {
                for &i in c {
                    expected[i] = k;
                }
            }
            renumber(&mut expected);
            assert_eq!(ahc_average(&v, cut), expected, "cut {cut}");
        }
    }
}
