//! Play queue with shuffle, repeat, "play next" and reordering.
//!
//! `tracks` holds the queue in its natural (unshuffled) order. `order` is the
//! play order: a permutation of indices into `tracks`. With shuffle off,
//! `order` is the identity. Turning shuffle on keeps the current track and
//! everything already played in place and only shuffles what is upcoming;
//! turning it off resumes natural order from the current track.

use std::collections::HashSet;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::library::Track;
use crate::shuffle::{self, ShuffleMode};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RepeatMode {
    #[default]
    Off,
    All,
    One,
}

impl RepeatMode {
    pub fn cycle(self) -> Self {
        match self {
            Self::Off => Self::All,
            Self::All => Self::One,
            Self::One => Self::Off,
        }
    }
}

/// How many recently played tracks to keep out of the start of a new
/// shuffle cycle.
const RECENT_WINDOW: usize = 5;

pub struct Queue {
    tracks: Vec<Arc<Track>>,
    order: Vec<usize>,
    pos: Option<usize>,
    shuffle: bool,
    mode: ShuffleMode,
    repeat: RepeatMode,
    rng: fastrand::Rng,
    play_after: HashSet<usize>,
}

impl Default for Queue {
    fn default() -> Self {
        Self::new()
    }
}

impl Queue {
    pub fn new() -> Self {
        Self::with_rng(fastrand::Rng::new())
    }

    pub fn with_rng(rng: fastrand::Rng) -> Self {
        Self {
            tracks: Vec::new(),
            order: Vec::new(),
            pos: None,
            shuffle: false,
            mode: ShuffleMode::default(),
            repeat: RepeatMode::Off,
            rng,
            play_after: HashSet::new(),
        }
    }

    pub fn len(&self) -> usize {
        self.order.len()
    }

    pub fn is_empty(&self) -> bool {
        self.order.is_empty()
    }

    pub fn shuffle(&self) -> bool {
        self.shuffle
    }

    pub fn shuffle_mode(&self) -> ShuffleMode {
        self.mode
    }

    pub fn repeat(&self) -> RepeatMode {
        self.repeat
    }

    pub fn set_repeat(&mut self, r: RepeatMode) {
        self.repeat = r;
    }

    /// Position of the current track in play order.
    pub fn position(&self) -> Option<usize> {
        self.pos
    }

    pub fn current(&self) -> Option<&Arc<Track>> {
        self.pos.map(|p| &self.tracks[self.order[p]])
    }

    /// Tracks in play order.
    pub fn iter(&self) -> impl Iterator<Item = &Arc<Track>> {
        self.order.iter().map(|&i| &self.tracks[i])
    }

    pub fn get(&self, order_pos: usize) -> Option<&Arc<Track>> {
        self.order.get(order_pos).map(|&i| &self.tracks[i])
    }

    /// Replace the queue. `start` is an index into `tracks`.
    pub fn set_tracks(&mut self, tracks: Vec<Arc<Track>>, start: Option<usize>) {
        self.tracks = tracks;
        self.order = (0..self.tracks.len()).collect();
        self.play_after.clear();
        let start = start.filter(|&s| s < self.tracks.len());
        if self.shuffle {
            match start {
                Some(s) => {
                    let rest: Vec<usize> = (0..self.tracks.len()).filter(|&i| i != s).collect();
                    let mut order = vec![s];
                    order.extend(shuffle::shuffle_subset(
                        &self.tracks,
                        rest,
                        Some(s),
                        self.mode,
                        &mut self.rng,
                    ));
                    self.order = order;
                    self.pos = Some(0);
                }
                None => {
                    self.order = shuffle::shuffle_order(&self.tracks, self.mode, &mut self.rng);
                    self.pos = (!self.order.is_empty()).then_some(0);
                }
            }
        } else {
            self.pos = start.or((!self.order.is_empty()).then_some(0));
        }
    }

    /// Bring back a saved queue exactly as it was listed. The shuffle flag is
    /// kept, but nothing is reshuffled.
    pub fn restore(&mut self, tracks: Vec<Arc<Track>>, pos: usize) {
        self.tracks = tracks;
        self.order = (0..self.tracks.len()).collect();
        self.play_after.clear();
        self.pos = (!self.order.is_empty()).then(|| pos.min(self.order.len() - 1));
    }

    pub fn set_shuffle(&mut self, on: bool) {
        if on == self.shuffle {
            return;
        }
        self.shuffle = on;
        if on {
            self.reshuffle_upcoming();
        } else {
            let cur = self.pos.map(|p| self.order[p]);
            self.order = (0..self.tracks.len()).collect();
            self.pos = cur;
        }
    }

    pub fn set_shuffle_mode(&mut self, mode: ShuffleMode) {
        if mode == self.mode {
            return;
        }
        self.mode = mode;
        if self.shuffle {
            self.reshuffle_upcoming();
        }
    }

    /// Shuffle everything after the current position.
    fn reshuffle_upcoming(&mut self) {
        // Shuffling breaks up any Play After sequence, so forget it.
        self.play_after.clear();
        let split = self.pos.map(|p| p + 1).unwrap_or(0);
        let upcoming = self.order.split_off(split);
        let prev = self.order.last().copied();
        let shuffled = shuffle::shuffle_subset(&self.tracks, upcoming, prev, self.mode, &mut self.rng);
        self.order.extend(shuffled);
    }

    /// Track that `advance(true)` would move to, without changing state.
    /// Returns `None` at a shuffle-cycle boundary (the new cycle is only
    /// decided when we get there).
    pub fn peek_next(&self) -> Option<&Arc<Track>> {
        let p = self.pos?;
        if self.repeat == RepeatMode::One {
            return self.current();
        }
        if p + 1 < self.order.len() {
            self.get(p + 1)
        } else if self.repeat == RepeatMode::All && !self.shuffle {
            self.get(0)
        } else {
            None
        }
    }

    /// Move to the next track. `auto` is true when the previous track ended
    /// by itself (repeat-one then replays it); user "next" always advances.
    pub fn advance(&mut self, auto: bool) -> Option<Arc<Track>> {
        if self.order.is_empty() {
            return None;
        }
        if auto && self.repeat == RepeatMode::One {
            return self.current().cloned();
        }
        let next = match self.pos {
            None => 0,
            Some(p) if p + 1 < self.order.len() => p + 1,
            Some(_) => {
                // End of queue: stop unless repeating (repeat-one + manual
                // "next" wraps like repeat-all).
                if self.repeat == RepeatMode::Off {
                    return None;
                }
                self.start_new_cycle();
                self.play_after.clear();
                0
            }
        };
        self.pos = Some(next);
        self.prune_play_after();
        self.current().cloned()
    }

    fn start_new_cycle(&mut self) {
        if !self.shuffle {
            return;
        }
        let tail = RECENT_WINDOW.min(self.order.len() / 2);
        let recent: Vec<usize> = self.order[self.order.len() - tail..].to_vec();
        let last = self.order.last().copied();
        let all: Vec<usize> = (0..self.tracks.len()).collect();
        let mut order = shuffle::shuffle_subset(&self.tracks, all, last, self.mode, &mut self.rng);
        shuffle::avoid_recent(&mut order, &recent, RECENT_WINDOW, &mut self.rng);
        self.order = order;
    }

    /// Move to the previous track (wraps with repeat-all).
    pub fn previous(&mut self) -> Option<Arc<Track>> {
        let p = self.pos?;
        let prev = if p > 0 {
            p - 1
        } else if self.repeat == RepeatMode::All {
            self.order.len() - 1
        } else {
            0
        };
        self.pos = Some(prev);
        self.prune_play_after();
        self.current().cloned()
    }

    /// Jump to a position in play order.
    pub fn jump(&mut self, order_pos: usize) -> Option<Arc<Track>> {
        if order_pos >= self.order.len() {
            return None;
        }
        self.pos = Some(order_pos);
        self.prune_play_after();
        self.current().cloned()
    }

    /// Insert tracks after the current track and any earlier Play After
    /// additions, without changing the order of the rest of the queue.
    pub fn play_after(&mut self, new: Vec<Arc<Track>>) {
        if new.is_empty() {
            return;
        }
        self.prune_play_after();
        let last_play_after = self
            .order
            .iter()
            .enumerate()
            .rfind(|&(p, &idx)| self.play_after.contains(&idx) && self.pos.is_none_or(|current| p >= current))
            .map(|(p, _)| p);
        let order_at = last_play_after
            .map(|p| p + 1)
            .or_else(|| self.pos.map(|p| p + 1))
            .unwrap_or(0);
        // Natural-order insertion point: after the entry the new tracks follow,
        // so turning shuffle off keeps them there.
        let at = match order_at.checked_sub(1) {
            Some(prev) => self.order[prev] + 1,
            None => 0,
        };
        let count = new.len();
        self.shift_play_after_for_insert(at, count);
        for idx in self.order.iter_mut() {
            if *idx >= at {
                *idx += count;
            }
        }
        self.tracks.splice(at..at, new);
        self.order.splice(order_at..order_at, at..at + count);
        self.play_after.extend(at..at + count);
        if self.pos.is_none() {
            self.pos = Some(0);
        }
    }

    fn prune_play_after(&mut self) {
        let Some(pos) = self.pos else {
            return;
        };
        for idx in self.order.iter().take(pos) {
            self.play_after.remove(idx);
        }
    }

    fn shift_play_after_for_insert(&mut self, at: usize, count: usize) {
        self.play_after = self
            .play_after
            .iter()
            .map(|&idx| if idx >= at { idx + count } else { idx })
            .collect();
    }

    /// Insert tracks to play right after the current one.
    pub fn play_next(&mut self, new: Vec<Arc<Track>>) {
        if new.is_empty() {
            return;
        }
        // Natural-order insertion point: after the current track.
        let at = self.pos.map(|p| self.order[p] + 1).unwrap_or(self.tracks.len());
        let count = new.len();
        self.shift_play_after_for_insert(at, count);
        for idx in self.order.iter_mut() {
            if *idx >= at {
                *idx += count;
            }
        }
        self.tracks.splice(at..at, new);
        let order_at = self.pos.map(|p| p + 1).unwrap_or(0);
        self.order.splice(order_at..order_at, at..at + count);
        if self.pos.is_none() {
            self.pos = Some(0);
        }
    }

    /// Append tracks to the end of the queue.
    pub fn append(&mut self, new: Vec<Arc<Track>>) {
        let start = self.tracks.len();
        let count = new.len();
        self.tracks.extend(new);
        self.order.extend(start..start + count);
        if self.pos.is_none() && !self.order.is_empty() {
            self.pos = Some(0);
        }
    }

    /// Remove the track at `order_pos`. Returns true if it was the current
    /// track (the caller should then play the new current track, if any).
    pub fn remove(&mut self, order_pos: usize) -> bool {
        if order_pos >= self.order.len() {
            return false;
        }
        let idx = self.order.remove(order_pos);
        self.tracks.remove(idx);
        self.play_after.remove(&idx);
        self.play_after = self
            .play_after
            .iter()
            .map(|&i| if i > idx { i - 1 } else { i })
            .collect();
        for i in self.order.iter_mut() {
            if *i > idx {
                *i -= 1;
            }
        }
        let was_current = self.pos == Some(order_pos);
        self.pos = match self.pos {
            _ if self.order.is_empty() => None,
            Some(p) if order_pos < p => Some(p - 1),
            Some(p) if p >= self.order.len() => Some(self.order.len() - 1),
            other => other,
        };
        was_current
    }

    /// Move an entry in play order (and in natural order when not shuffled,
    /// so the change survives toggling shuffle).
    pub fn move_item(&mut self, from: usize, to: usize) {
        let n = self.order.len();
        if from >= n || to >= n || from == to {
            return;
        }
        if !self.shuffle {
            let t = self.tracks.remove(from);
            self.tracks.insert(to, t);
            self.play_after = self
                .play_after
                .iter()
                .map(|&idx| {
                    if idx == from {
                        to
                    } else if from < to && idx > from && idx <= to {
                        idx - 1
                    } else if from > to && idx >= to && idx < from {
                        idx + 1
                    } else {
                        idx
                    }
                })
                .collect();
        } else {
            let v = self.order.remove(from);
            self.order.insert(to, v);
        }
        if let Some(p) = self.pos {
            self.pos = Some(if p == from {
                to
            } else if from < p && to >= p {
                p - 1
            } else if from > p && to <= p {
                p + 1
            } else {
                p
            });
        }
    }

    pub fn clear(&mut self) {
        self.tracks.clear();
        self.order.clear();
        self.pos = None;
        self.play_after.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tracks(n: usize) -> Vec<Arc<Track>> {
        (0..n)
            .map(|i| {
                Arc::new(Track::new(
                    format!("/{i}"),
                    &format!("t{i}"),
                    &format!("artist{}", i % 3),
                    "x",
                ))
            })
            .collect()
    }

    fn titles(q: &Queue) -> Vec<String> {
        q.iter().map(|t| t.title.clone()).collect()
    }

    fn q() -> Queue {
        Queue::with_rng(fastrand::Rng::with_seed(7))
    }

    #[test]
    fn linear_playback_and_end() {
        let mut q = q();
        q.set_tracks(tracks(3), Some(0));
        assert_eq!(q.current().unwrap().title, "t0");
        assert_eq!(q.advance(true).unwrap().title, "t1");
        assert_eq!(q.advance(true).unwrap().title, "t2");
        assert!(q.advance(true).is_none());
        assert_eq!(q.previous().unwrap().title, "t1");
    }

    #[test]
    fn repeat_modes() {
        let mut q = q();
        q.set_tracks(tracks(2), Some(1));
        q.set_repeat(RepeatMode::All);
        assert_eq!(q.peek_next().unwrap().title, "t0");
        assert_eq!(q.advance(true).unwrap().title, "t0");
        assert_eq!(q.previous().unwrap().title, "t1");
        q.set_repeat(RepeatMode::One);
        assert_eq!(q.advance(true).unwrap().title, "t1");
        assert_eq!(q.peek_next().unwrap().title, "t1");
        // Manual next still advances under repeat-one.
        assert_eq!(q.advance(false).unwrap().title, "t0");
        assert_eq!(RepeatMode::Off.cycle().cycle().cycle(), RepeatMode::Off);
    }

    #[test]
    fn shuffle_keeps_current_and_restores_order() {
        let mut q = q();
        q.set_tracks(tracks(10), Some(4));
        q.advance(true);
        q.set_shuffle(true);
        assert_eq!(q.current().unwrap().title, "t5");
        assert_eq!(q.position(), Some(5));
        // Already-played part untouched.
        assert_eq!(&titles(&q)[..6], &["t0", "t1", "t2", "t3", "t4", "t5"]);
        let mut sorted = titles(&q);
        sorted.sort();
        assert_eq!(sorted.len(), 10);
        q.advance(true);
        let cur = q.current().unwrap().title.clone();
        q.set_shuffle(false);
        assert_eq!(q.current().unwrap().title, cur);
        assert_eq!(titles(&q), (0..10).map(|i| format!("t{i}")).collect::<Vec<_>>());
    }

    #[test]
    fn shuffle_with_start_plays_start_first() {
        let mut q = q();
        q.set_shuffle(true);
        q.set_tracks(tracks(8), Some(3));
        assert_eq!(q.current().unwrap().title, "t3");
        assert_eq!(q.position(), Some(0));
    }

    #[test]
    fn shuffle_repeat_all_new_cycle_avoids_recent() {
        let mut q = q();
        q.set_shuffle(true);
        q.set_repeat(RepeatMode::All);
        q.set_tracks(tracks(20), None);
        assert!(q.peek_next().is_some());
        for _ in 0..19 {
            q.advance(true);
        }
        assert_eq!(q.position(), Some(19));
        assert!(q.peek_next().is_none(), "cycle boundary is undecided");
        let recent: Vec<String> = titles(&q)[15..].to_vec();
        q.advance(true).unwrap();
        assert_eq!(q.position(), Some(0));
        assert_eq!(q.len(), 20);
        for t in &titles(&q)[..5] {
            assert!(!recent.contains(t), "{t} replayed too soon");
        }
    }

    #[test]
    fn play_next_and_append() {
        let mut q = q();
        q.set_tracks(tracks(3), Some(0));
        let extra = vec![Arc::new(Track::new("/x", "x", "a", "b"))];
        q.play_next(extra);
        assert_eq!(titles(&q), vec!["t0", "x", "t1", "t2"]);
        q.append(vec![Arc::new(Track::new("/y", "y", "a", "b"))]);
        assert_eq!(titles(&q), vec!["t0", "x", "t1", "t2", "y"]);
        assert_eq!(q.advance(true).unwrap().title, "x");
    }

    #[test]
    fn play_after_additions_stay_sequential_before_the_existing_queue() {
        let mut q = q();
        q.set_tracks(tracks(4), Some(0));
        q.play_after(vec![Arc::new(Track::new("/x", "x", "a", "b"))]);
        q.play_after(vec![
            Arc::new(Track::new("/y", "y", "a", "b")),
            Arc::new(Track::new("/z", "z", "a", "b")),
        ]);
        assert_eq!(titles(&q), vec!["t0", "x", "y", "z", "t1", "t2", "t3"]);
        assert_eq!(q.advance(true).unwrap().title, "x");
        assert_eq!(q.advance(true).unwrap().title, "y");
        assert_eq!(q.advance(true).unwrap().title, "z");
        assert_eq!(q.advance(true).unwrap().title, "t1");
    }

    #[test]
    fn play_after_preserves_the_existing_shuffled_order() {
        let mut q = q();
        q.set_tracks(tracks(8), Some(2));
        q.set_shuffle(true);
        let current = q.position().unwrap();
        let before = titles(&q);
        let current_title = before[current].clone();
        let mut expected = before[..=current].to_vec();
        expected.extend(["x".to_string(), "y".to_string()]);
        expected.extend_from_slice(&before[current + 1..]);

        q.play_after(vec![
            Arc::new(Track::new("/x", "x", "a", "b")),
            Arc::new(Track::new("/y", "y", "a", "b")),
        ]);

        assert_eq!(q.current().unwrap().title, current_title);
        assert_eq!(titles(&q), expected);
    }

    #[test]
    fn play_after_while_shuffled_survives_unshuffle() {
        let mut q = q();
        q.set_tracks(tracks(6), Some(2));
        q.set_shuffle(true);
        q.play_after(vec![Arc::new(Track::new("/x", "x", "a", "b"))]);
        q.set_shuffle(false);
        assert_eq!(q.current().unwrap().title, "t2");
        assert_eq!(q.peek_next().unwrap().title, "x");
    }

    #[test]
    fn play_after_sequence_ends_with_the_repeat_cycle() {
        let mut q = q();
        q.set_tracks(tracks(3), Some(2));
        q.set_repeat(RepeatMode::All);
        q.play_after(vec![Arc::new(Track::new("/x", "x", "a", "b"))]);
        q.advance(true);
        q.advance(true);
        q.play_after(vec![Arc::new(Track::new("/y", "y", "a", "b"))]);
        assert_eq!(titles(&q), vec!["t0", "y", "t1", "t2", "x"]);
    }

    #[test]
    fn play_after_sequence_ends_when_reshuffled() {
        let mut q = q();
        q.set_tracks(tracks(8), Some(0));
        q.play_after(vec![Arc::new(Track::new("/x", "x", "a", "b"))]);
        q.set_shuffle(true);
        q.play_after(vec![Arc::new(Track::new("/y", "y", "a", "b"))]);
        assert_eq!(q.get(q.position().unwrap() + 1).unwrap().title, "y");
    }

    #[test]
    fn play_next_while_shuffled_survives_unshuffle() {
        let mut q = q();
        q.set_tracks(tracks(6), Some(2));
        q.set_shuffle(true);
        q.play_next(vec![Arc::new(Track::new("/x", "x", "a", "b"))]);
        assert_eq!(q.get(q.position().unwrap() + 1).unwrap().title, "x");
        q.set_shuffle(false);
        assert_eq!(q.current().unwrap().title, "t2");
        assert_eq!(q.peek_next().unwrap().title, "x");
    }

    #[test]
    fn remove_adjusts_position() {
        let mut q = q();
        q.set_tracks(tracks(4), Some(2));
        assert!(!q.remove(0));
        assert_eq!(q.position(), Some(1));
        assert_eq!(q.current().unwrap().title, "t2");
        assert!(q.remove(1));
        assert_eq!(q.current().unwrap().title, "t3");
        assert!(q.remove(1));
        assert_eq!(q.current().unwrap().title, "t1");
        q.remove(0);
        assert!(q.current().is_none());
        assert!(q.is_empty());
    }

    #[test]
    fn move_item_tracks_current() {
        let mut q = q();
        q.set_tracks(tracks(4), Some(1));
        q.move_item(1, 3);
        assert_eq!(titles(&q), vec!["t0", "t2", "t3", "t1"]);
        assert_eq!(q.current().unwrap().title, "t1");
        q.move_item(0, 2);
        assert_eq!(titles(&q), vec!["t2", "t3", "t0", "t1"]);
        assert_eq!(q.position(), Some(3));
    }

    #[test]
    fn empty_queue_is_safe() {
        let mut q = q();
        assert!(q.advance(false).is_none());
        assert!(q.previous().is_none());
        assert!(q.jump(3).is_none());
        q.set_shuffle(true);
        q.set_shuffle(false);
        assert!(q.peek_next().is_none());
    }
}
