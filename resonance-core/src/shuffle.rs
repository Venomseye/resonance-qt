//! Shuffle algorithms.
//!
//! * [`ShuffleMode::Random`]: unbiased Fisher–Yates.
//! * [`ShuffleMode::Balanced`]: "spread" shuffle. Tracks are grouped by
//!   artist; each group's tracks are placed at evenly spaced positions with a
//!   random offset and jitter, then merged by position. Within an artist the
//!   same is done per album, so albums are spread out too. A final repair pass
//!   breaks up any remaining back-to-back runs of the same artist where
//!   possible. This is what most people mean by a shuffle that "feels random".
//!
//! Both modes can avoid replaying recently played tracks at the start of a
//! new cycle (see [`avoid_recent`]).

use std::collections::HashMap;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::library::Track;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShuffleMode {
    Random,
    #[default]
    Balanced,
}

/// Return a permutation of `0..tracks.len()`.
pub fn shuffle_order(tracks: &[Arc<Track>], mode: ShuffleMode, rng: &mut fastrand::Rng) -> Vec<usize> {
    let mut idx: Vec<usize> = (0..tracks.len()).collect();
    match mode {
        ShuffleMode::Random => rng.shuffle(&mut idx),
        ShuffleMode::Balanced => {
            idx = balanced(tracks, idx, rng);
            repair_adjacent(tracks, &mut idx, None);
        }
    }
    idx
}

/// Shuffle `items` (indices into `tracks`) so that it follows `prev`
/// (the track played just before) without clustering.
pub fn shuffle_subset(
    tracks: &[Arc<Track>],
    items: Vec<usize>,
    prev: Option<usize>,
    mode: ShuffleMode,
    rng: &mut fastrand::Rng,
) -> Vec<usize> {
    let mut items = items;
    match mode {
        ShuffleMode::Random => rng.shuffle(&mut items),
        ShuffleMode::Balanced => {
            items = balanced(tracks, items, rng);
            repair_adjacent(tracks, &mut items, prev);
        }
    }
    items
}

fn artist_key(t: &Track) -> String {
    t.group_artist().trim().to_lowercase()
}

fn album_key(t: &Track) -> String {
    t.album.trim().to_lowercase()
}

/// Spread `items` grouped by `key` evenly over [0, 1).
fn spread<K: std::hash::Hash + Eq>(
    items: Vec<usize>,
    key: impl Fn(usize) -> K,
    inner: impl Fn(Vec<usize>, &mut fastrand::Rng) -> Vec<usize>,
    rng: &mut fastrand::Rng,
) -> Vec<usize> {
    let mut groups: HashMap<K, Vec<usize>> = HashMap::new();
    let mut order: Vec<K> = Vec::new();
    for i in items {
        let k = key(i);
        if !groups.contains_key(&k) {
            order.push(key(i));
        }
        groups.entry(k).or_default().push(i);
    }
    let mut placed: Vec<(f64, f64, usize)> = Vec::new();
    for k in order {
        let group = inner(groups.remove(&k).unwrap_or_default(), rng);
        let n = group.len() as f64;
        let step = 1.0 / n;
        let offset = rng.f64() * step;
        for (i, item) in group.into_iter().enumerate() {
            // Jitter up to ±10% of the spacing keeps it from looking mechanical.
            let jitter = (rng.f64() - 0.5) * 0.2 * step;
            let pos = offset + i as f64 * step + jitter;
            placed.push((pos, rng.f64(), item));
        }
    }
    placed.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
    placed.into_iter().map(|(_, _, i)| i).collect()
}

fn balanced(tracks: &[Arc<Track>], items: Vec<usize>, rng: &mut fastrand::Rng) -> Vec<usize> {
    spread(
        items,
        |i| artist_key(&tracks[i]),
        |group, rng| {
            spread(
                group,
                |i| album_key(&tracks[i]),
                |mut g, rng| {
                    rng.shuffle(&mut g);
                    g
                },
                rng,
            )
        },
        rng,
    )
}

/// Swap items so that no two neighbours share an artist, where possible.
/// `prev` is the track that precedes `items[0]` (if any).
fn repair_adjacent(tracks: &[Arc<Track>], items: &mut Vec<usize>, prev: Option<usize>) {
    let keys: HashMap<usize, String> = items
        .iter()
        .chain(prev.iter())
        .map(|&i| (i, artist_key(&tracks[i])))
        .collect();
    let artist = |i: usize| keys[&i].as_str();
    let n = items.len();
    let mut i = 0;
    let mut guard = 0;
    while i < n && guard < 4 * n {
        guard += 1;
        let before = if i == 0 {
            prev.map(artist)
        } else {
            Some(artist(items[i - 1]))
        };
        let moved = artist(items[i]);
        if before != Some(moved) {
            i += 1;
            continue;
        }
        // 1) Swap with a later track that fits here without creating a
        //    clash at either position.
        let swap = (i + 1..n).find(|&j| {
            let a = artist(items[j]);
            a != moved
                && (j == i + 1 || items.get(i + 1).is_none_or(|&x| artist(x) != a))
                && (j - 1 == i || artist(items[j - 1]) != moved)
                && items.get(j + 1).is_none_or(|&x| artist(x) != moved)
        });
        if let Some(j) = swap {
            items.swap(i, j);
            i += 1;
            continue;
        }
        // 2) Otherwise move the clashing track later, between two tracks by
        //    other artists, and re-check position i.
        let v = items.remove(i);
        let slot = (i + 1..=items.len())
            .find(|&k| artist(items[k - 1]) != moved && items.get(k).is_none_or(|&x| artist(x) != moved));
        match slot {
            Some(k) => items.insert(k, v),
            None => {
                items.insert(i, v);
                i += 1;
            }
        }
    }
}

/// Move any of the `recent` tracks out of the first `window` slots of
/// `order`, so a new shuffle cycle doesn't start with what was just heard.
pub fn avoid_recent(order: &mut [usize], recent: &[usize], window: usize, rng: &mut fastrand::Rng) {
    let n = order.len();
    if n < 2 || recent.is_empty() {
        return;
    }
    let window = window.min(n / 2).max(1);
    for i in 0..window {
        if !recent.contains(&order[i]) {
            continue;
        }
        let candidates: Vec<usize> = (window..n).filter(|&j| !recent.contains(&order[j])).collect();
        if candidates.is_empty() {
            return;
        }
        let j = candidates[rng.usize(..candidates.len())];
        order.swap(i, j);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lib(spec: &[(&str, &str, usize)]) -> Vec<Arc<Track>> {
        let mut v = Vec::new();
        for (artist, album, count) in spec {
            for i in 0..*count {
                v.push(Arc::new(Track::new(
                    format!("/{artist}/{album}/{i}"),
                    &format!("{i}"),
                    artist,
                    album,
                )));
            }
        }
        v
    }

    fn is_permutation(order: &[usize], n: usize) -> bool {
        let mut s = order.to_vec();
        s.sort_unstable();
        s == (0..n).collect::<Vec<_>>()
    }

    fn adjacent_same_artist(tracks: &[Arc<Track>], order: &[usize]) -> usize {
        order
            .windows(2)
            .filter(|w| tracks[w[0]].artist == tracks[w[1]].artist)
            .count()
    }

    #[test]
    fn both_modes_produce_permutations() {
        let t = lib(&[("A", "x", 7), ("B", "y", 3), ("C", "z", 1)]);
        for mode in [ShuffleMode::Random, ShuffleMode::Balanced] {
            for seed in 0..50 {
                let o = shuffle_order(&t, mode, &mut fastrand::Rng::with_seed(seed));
                assert!(is_permutation(&o, t.len()), "{mode:?} seed {seed}");
            }
        }
        assert!(shuffle_order(&[], ShuffleMode::Balanced, &mut fastrand::Rng::with_seed(1)).is_empty());
    }

    #[test]
    fn balanced_avoids_clusters_when_possible() {
        // 4 artists × 5 tracks: a perfect interleave exists.
        let t = lib(&[("A", "a", 5), ("B", "b", 5), ("C", "c", 5), ("D", "d", 5)]);
        for seed in 0..200 {
            let o = shuffle_order(&t, ShuffleMode::Balanced, &mut fastrand::Rng::with_seed(seed));
            assert_eq!(adjacent_same_artist(&t, &o), 0, "seed {seed}: {o:?}");
        }
    }

    #[test]
    fn balanced_beats_random_on_average() {
        let t = lib(&[("A", "a", 10), ("B", "b", 6), ("C", "c", 3), ("D", "d", 1)]);
        let (mut bal, mut rnd) = (0, 0);
        for seed in 0..300 {
            bal += adjacent_same_artist(
                &t,
                &shuffle_order(&t, ShuffleMode::Balanced, &mut fastrand::Rng::with_seed(seed)),
            );
            rnd += adjacent_same_artist(
                &t,
                &shuffle_order(&t, ShuffleMode::Random, &mut fastrand::Rng::with_seed(seed)),
            );
        }
        assert!(bal * 3 < rnd, "balanced {bal} vs random {rnd}");
    }

    #[test]
    fn balanced_spreads_albums_within_artist() {
        let t = lib(&[("A", "one", 4), ("A", "two", 4)]);
        let mut clashes = 0;
        for seed in 0..100 {
            let o = shuffle_order(&t, ShuffleMode::Balanced, &mut fastrand::Rng::with_seed(seed));
            clashes += o.windows(2).filter(|w| t[w[0]].album == t[w[1]].album).count();
        }
        // Perfect alternation would be 0; random would average ~3.5 per run.
        assert!(clashes < 100, "album clashes {clashes}");
    }

    #[test]
    fn random_mode_is_roughly_uniform() {
        // Each of 4 tracks should land first ~25% of the time.
        let t = lib(&[("A", "a", 1), ("B", "b", 1), ("C", "c", 1), ("D", "d", 1)]);
        let mut first = [0usize; 4];
        let mut rng = fastrand::Rng::with_seed(42);
        for _ in 0..8000 {
            first[shuffle_order(&t, ShuffleMode::Random, &mut rng)[0]] += 1;
        }
        for c in first {
            assert!((1700..2300).contains(&c), "{first:?}");
        }
    }

    #[test]
    fn subset_respects_previous_track() {
        let t = lib(&[("A", "a", 3), ("B", "b", 3)]);
        for seed in 0..100 {
            // previous track is artist A (index 0); first of rest must be B.
            let rest = vec![1, 2, 3, 4, 5];
            let o = shuffle_subset(
                &t,
                rest,
                Some(0),
                ShuffleMode::Balanced,
                &mut fastrand::Rng::with_seed(seed),
            );
            assert_eq!(t[o[0]].artist, "B", "seed {seed}");
        }
    }

    #[test]
    fn avoid_recent_moves_recent_tracks_out_of_window() {
        let mut rng = fastrand::Rng::with_seed(3);
        for _ in 0..100 {
            let mut order: Vec<usize> = (0..20).collect();
            rng.shuffle(&mut order);
            avoid_recent(&mut order, &[0, 1, 2], 5, &mut rng);
            assert!(order[..5].iter().all(|x| ![0, 1, 2].contains(x)), "{order:?}");
            assert!(is_permutation(&order, 20));
        }
    }
}
