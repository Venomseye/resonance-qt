//! Lyrics model and parsers.
//!
//! Supported formats:
//! * LRC (line-synced), including multi-timestamp lines, `[offset:]`, and
//!   same-timestamp translation lines.
//! * Enhanced LRC (A2 extension) with `<mm:ss.xx>` word timestamps, inline
//!   `[mm:ss.xx]` word timestamps, voice prefixes (`v1:`, `M:`, `F:`, `D:`)
//!   and `[bg: ...]` background-vocal lines.
//! * TTML (including Apple Music style word timing, agents/duets, `x-bg`
//!   background vocals, `x-translation` / `x-roman` spans and
//!   `iTunesMetadata` translations).
//! * SRT subtitles.
//! * Plain text (unsynced).

mod lrc;
mod srt;
mod ttml;

use std::fmt;
use std::path::{Path, PathBuf};

pub use lrc::parse_lrc;
pub use srt::parse_srt;
pub use ttml::parse_ttml;

/// Fallback duration for the final line when nothing tells us when it ends.
const LAST_LINE_FALLBACK_MS: u64 = 5_000;
/// A line counts as active this long after its end (ms).
pub const ACTIVE_LINGER_MS: u64 = 250;
/// Bounds for how long an untimed last word is assumed to be sung (see
/// `finalize`).
const UNTIMED_LAST_WORD_MIN_MS: u64 = 600;
const UNTIMED_LAST_WORD_MAX_MS: u64 = 2_500;
/// A silent stretch at least this long before the first line, between two
/// lines, or after the last line is shown as an instrumental break.
pub const INSTRUMENTAL_MIN_GAP_MS: u64 = 4_000;
/// Blank timed lines shorter than this are line terminators, not breaks.
const INSTRUMENTAL_MIN_BLANK_MS: u64 = 1_500;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LyricsFormat {
    Ttml,
    Lrc,
    EnhancedLrc,
    Srt,
    Plain,
}

impl LyricsFormat {
    /// Sidecar file extensions in lookup priority order (richest first).
    pub const SIDECAR_EXTENSIONS: &'static [&'static str] = &["ttml", "elrc", "lrc", "srt", "txt"];

    pub fn from_extension(ext: &str) -> Option<Self> {
        match ext.to_ascii_lowercase().as_str() {
            "ttml" | "xml" => Some(Self::Ttml),
            "elrc" => Some(Self::EnhancedLrc),
            "lrc" => Some(Self::Lrc),
            "srt" => Some(Self::Srt),
            "txt" => Some(Self::Plain),
            _ => None,
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        match name.to_ascii_lowercase().as_str() {
            "ttml" => Some(Self::Ttml),
            "elrc" | "enhanced_lrc" | "enhanced-lrc" => Some(Self::EnhancedLrc),
            "lrc" => Some(Self::Lrc),
            "srt" => Some(Self::Srt),
            "plain" | "txt" | "text" => Some(Self::Plain),
            _ => None,
        }
    }

    /// Guess the format from the content itself.
    pub fn detect(content: &str) -> Self {
        let trimmed = content.trim_start_matches('\u{feff}').trim_start();
        if trimmed.starts_with("<?xml") || trimmed.starts_with("<tt") || trimmed.contains("<tt ") {
            return Self::Ttml;
        }
        if srt::looks_like_srt(trimmed) {
            return Self::Srt;
        }
        if lrc::looks_like_lrc(trimmed) {
            return if lrc::has_word_timing(trimmed) {
                Self::EnhancedLrc
            } else {
                Self::Lrc
            };
        }
        Self::Plain
    }
}

impl fmt::Display for LyricsFormat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Ttml => "TTML",
            Self::Lrc => "LRC",
            Self::EnhancedLrc => "Enhanced LRC",
            Self::Srt => "SRT",
            Self::Plain => "Plain text",
        })
    }
}

#[derive(Debug, thiserror::Error)]
pub enum LyricsError {
    #[error("invalid TTML: {0}")]
    Ttml(String),
    #[error("lyrics are empty")]
    Empty,
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
}

/// A single timed syllable/word. `text` keeps its trailing whitespace so a
/// line can be rebuilt by concatenating words.
#[derive(Debug, Clone, PartialEq)]
pub struct Word {
    pub start: u64,
    pub end: u64,
    pub text: String,
}

impl Word {
    /// Sung fraction of this word at `pos` (0.0 ..= 1.0).
    pub fn progress(&self, pos: u64) -> f64 {
        if pos <= self.start {
            0.0
        } else if pos >= self.end || self.end <= self.start {
            1.0
        } else {
            (pos - self.start) as f64 / (self.end - self.start) as f64
        }
    }
}

/// Which side of the view a line belongs to (duets).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Alignment {
    #[default]
    Start,
    End,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Line {
    /// Start time in milliseconds.
    pub start: u64,
    /// End time in milliseconds (always >= start after `finalize`).
    pub end: u64,
    pub text: String,
    /// Word-level timing; empty for line-synced lyrics.
    pub words: Vec<Word>,
    /// Background vocals (TTML `x-bg`, eLRC `[bg:]`).
    pub background: Vec<Word>,
    pub translation: Option<String>,
    pub romanization: Option<String>,
    /// Singer / agent id (TTML `ttm:agent`, eLRC `v1:` …).
    pub agent: Option<String>,
    pub alignment: Alignment,
}

impl Line {
    pub fn new(start: u64, text: impl Into<String>) -> Self {
        Self {
            start,
            end: start,
            text: text.into(),
            ..Default::default()
        }
    }

    pub fn has_word_timing(&self) -> bool {
        !self.words.is_empty()
    }

    /// Instrumental break / empty timed line.
    pub fn is_instrumental(&self) -> bool {
        self.text.trim().is_empty() && self.words.is_empty() && self.background.is_empty()
    }

    pub fn background_text(&self) -> String {
        self.background
            .iter()
            .map(|w| w.text.as_str())
            .collect::<String>()
            .trim()
            .to_string()
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct LyricsMeta {
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub author: Option<String>,
    pub songwriters: Vec<String>,
    /// Offset that was already applied to all timestamps (ms).
    pub offset_ms: i64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Lyrics {
    pub format: LyricsFormat,
    /// `false` for plain-text lyrics: `start`/`end` are meaningless.
    pub synced: bool,
    pub lines: Vec<Line>,
    pub meta: LyricsMeta,
}

impl Lyrics {
    pub fn plain(text: &str) -> Self {
        let lines = text
            .trim_start_matches('\u{feff}')
            .lines()
            .map(|l| Line::new(0, l.trim_end()))
            .collect::<Vec<_>>();
        Self {
            format: LyricsFormat::Plain,
            synced: false,
            lines,
            meta: LyricsMeta::default(),
        }
    }

    pub fn has_word_timing(&self) -> bool {
        self.lines.iter().any(Line::has_word_timing)
    }

    /// Index of the line that should be highlighted at `pos` ms.
    pub fn active_line(&self, pos: u64) -> Option<usize> {
        if !self.synced || self.lines.is_empty() {
            return None;
        }
        let idx = self.lines.partition_point(|l| l.start <= pos);
        if idx == 0 { None } else { Some(idx - 1) }
    }

    /// Indices of lines sung at `pos` (overlapping lines, such as backing
    /// vocals or duets, are all returned). A line stays "active" for a short
    /// moment after it ends so it doesn't dim the instant its last word ends,
    /// but never once a line that begins at or after its end has started:
    /// then the hand-over is immediate. Plain LRC lines end exactly where the
    /// next one starts, so without this rule every change would show two
    /// current lines for the whole linger time.
    pub fn active_lines(&self, pos: u64) -> Vec<usize> {
        if !self.synced {
            return Vec::new();
        }
        let started = self.lines.partition_point(|l| l.start <= pos);
        // Lines are sorted by start, so the latest started line has the
        // latest start of all the lines before it.
        let latest_start = started.checked_sub(1).map(|i| self.lines[i].start);
        let handed_over = |i: usize| started > i + 1 && latest_start.is_some_and(|s| s >= self.lines[i].end);
        // One that began long ago can still be running, so scan back until
        // lines can no longer overlap `pos`.
        let mut out: Vec<usize> = (0..started)
            .rev()
            .take_while(|&i| i + 12 >= started || self.lines[i].end + ACTIVE_LINGER_MS >= pos)
            .filter(|&i| pos <= self.lines[i].end + ACTIVE_LINGER_MS && !handed_over(i))
            .collect();
        out.reverse();
        out
    }

    /// Shift every timestamp by `delta_ms` (positive = later). Clamps at 0.
    pub fn shift(&mut self, delta_ms: i64) {
        let s = |t: &mut u64| *t = (*t as i64 + delta_ms).max(0) as u64;
        for line in &mut self.lines {
            s(&mut line.start);
            s(&mut line.end);
            for w in line.words.iter_mut().chain(line.background.iter_mut()) {
                s(&mut w.start);
                s(&mut w.end);
            }
        }
    }

    /// Sort lines, fill in missing end times, assign duet alignment.
    pub(crate) fn finalize(&mut self) {
        if !self.synced {
            return;
        }
        self.lines.sort_by_key(|l| l.start);
        let n = self.lines.len();
        for i in 0..n {
            let next_start = self.lines.get(i + 1).map(|l| l.start);
            let line = &mut self.lines[i];
            // Fill missing word end times. Inner words end where the next
            // word starts. The last word's end is unknown when the file
            // doesn't mark it (common in Enhanced LRC); stretching it to the
            // next line would hide instrumental breaks, so assume it is sung
            // for about twice the line's typical word length.
            for words in [&mut line.words, &mut line.background] {
                let len = words.len();
                for j in 0..len.saturating_sub(1) {
                    if words[j].end <= words[j].start {
                        words[j].end = words[j + 1].start.max(words[j].start);
                    }
                }
                if let Some(last) = words.last()
                    && last.end <= last.start
                {
                    let mut durations: Vec<u64> = words[..len - 1]
                        .iter()
                        .map(|w| w.end - w.start)
                        .filter(|&d| d > 0)
                        .collect();
                    durations.sort_unstable();
                    let cap = durations.get(durations.len() / 2).map_or(2_000, |m| {
                        (2 * m).clamp(UNTIMED_LAST_WORD_MIN_MS, UNTIMED_LAST_WORD_MAX_MS)
                    });
                    let start = last.start;
                    let end = next_start.map_or(start + cap, |n| n.min(start + cap)).max(start);
                    words[len - 1].end = end;
                }
            }
            let word_end = line.words.iter().chain(line.background.iter()).map(|w| w.end).max();
            if line.end <= line.start {
                line.end = match (word_end, next_start) {
                    (Some(w), _) => w,
                    (None, Some(n)) => n,
                    (None, None) => line.start + LAST_LINE_FALLBACK_MS,
                };
            }
            if line.end < line.start {
                line.end = line.start;
            }
            if line.text.is_empty() && !line.words.is_empty() {
                line.text = line.words.iter().map(|w| w.text.as_str()).collect::<String>();
            }
            line.text = line.text.trim_end().to_string();
        }
        self.assign_alignment();
    }

    /// Add instrumental-break lines (empty text) for a long intro, long gaps
    /// between lines, and a long outro (`track_ms` = song length), and drop
    /// blank lines too short to be a real break. No-op for unsynced lyrics.
    pub fn insert_instrumentals(&mut self, track_ms: Option<u64>) {
        if !self.synced || self.lines.is_empty() {
            return;
        }
        self.lines
            .retain(|l| !l.is_instrumental() || l.end.saturating_sub(l.start) >= INSTRUMENTAL_MIN_BLANK_MS);
        let mut out: Vec<Line> = Vec::with_capacity(self.lines.len() + 4);
        let gap_line = |start: u64, end: u64| Line {
            start,
            end,
            ..Default::default()
        };
        if let Some(first) = self.lines.first()
            && !first.is_instrumental()
            && first.start >= INSTRUMENTAL_MIN_GAP_MS
        {
            out.push(gap_line(0, first.start));
        }
        for (i, line) in self.lines.iter().enumerate() {
            out.push(line.clone());
            let Some(next) = self.lines.get(i + 1) else { break };
            if !line.is_instrumental()
                && !next.is_instrumental()
                && next.start.saturating_sub(line.end) >= INSTRUMENTAL_MIN_GAP_MS
            {
                out.push(gap_line(line.end, next.start));
            }
        }
        if let (Some(track), Some(last)) = (track_ms, self.lines.last())
            && !last.is_instrumental()
            && track.saturating_sub(last.end) >= INSTRUMENTAL_MIN_GAP_MS
        {
            out.push(gap_line(last.end, track));
        }
        self.lines = out;
    }

    fn assign_alignment(&mut self) {
        let mut agents: Vec<String> = Vec::new();
        for line in &self.lines {
            if let Some(a) = &line.agent
                && !agents.contains(a)
            {
                agents.push(a.clone());
            }
        }
        // Untagged lines next to tagged ones (e.g. only "v2:" marked) belong
        // to the main singer.
        let has_untagged = self.lines.iter().any(|l| l.agent.is_none() && !l.is_instrumental());
        if has_untagged && !agents.is_empty() && !agents.iter().any(|a| a == "v1") {
            agents.insert(0, "v1".into());
            for line in &mut self.lines {
                if line.agent.is_none() {
                    line.agent = Some("v1".into());
                }
            }
        }
        if agents.len() < 2 {
            return;
        }
        for line in &mut self.lines {
            line.alignment = match &line.agent {
                Some(a) if is_group_agent(a) => Alignment::Start,
                Some(a) => {
                    let idx = agents.iter().position(|x| x == a).unwrap_or(0);
                    if idx % 2 == 1 { Alignment::End } else { Alignment::Start }
                }
                None => Alignment::Start,
            };
        }
    }
}

/// Apple uses `v1000`/`v2000` for "both singers"; eLRC uses `D`.
fn is_group_agent(agent: &str) -> bool {
    matches!(agent, "D" | "v1000" | "v2000")
}

/// Parse lyrics, auto-detecting the format unless `hint` is given.
pub fn parse(content: &str, hint: Option<LyricsFormat>) -> Result<Lyrics, LyricsError> {
    let content = content.trim_start_matches('\u{feff}');
    if content.trim().is_empty() {
        return Err(LyricsError::Empty);
    }
    let detected = LyricsFormat::detect(content);
    // Trust content over a hint for LRC/eLRC distinction; trust the hint for
    // structurally different formats unless it obviously mismatches.
    let format = match hint {
        Some(LyricsFormat::Lrc | LyricsFormat::EnhancedLrc)
            if matches!(detected, LyricsFormat::Lrc | LyricsFormat::EnhancedLrc) =>
        {
            detected
        }
        Some(LyricsFormat::Plain) | None => detected,
        Some(h) => h,
    };
    let lyrics = match format {
        LyricsFormat::Ttml => parse_ttml(content)?,
        LyricsFormat::Lrc | LyricsFormat::EnhancedLrc => parse_lrc(content),
        LyricsFormat::Srt => parse_srt(content),
        LyricsFormat::Plain => Lyrics::plain(content),
    };
    if lyrics
        .lines
        .iter()
        .all(|l| l.text.trim().is_empty() && l.words.is_empty())
    {
        return Err(LyricsError::Empty);
    }
    Ok(lyrics)
}

/// Candidate sidecar lyric files for an audio file, in priority order:
/// `song.ttml`, `song.elrc`, `song.lrc`, `song.srt`, `song.txt`, then the
/// same names inside a `lyrics/` or `Lyrics/` sub-folder.
pub fn sidecar_candidates(audio: &Path) -> Vec<PathBuf> {
    let Some(stem) = audio.file_stem() else {
        return Vec::new();
    };
    let dir = audio.parent().unwrap_or(Path::new("."));
    let mut out = Vec::new();
    for base in [dir.to_path_buf(), dir.join("lyrics"), dir.join("Lyrics")] {
        for ext in LyricsFormat::SIDECAR_EXTENSIONS {
            let mut name = stem.to_os_string();
            name.push(".");
            name.push(ext);
            out.push(base.join(name));
        }
    }
    out
}

/// Lyrics files are UTF-8, or UTF-16 with a byte-order mark (common for
/// Japanese and Korean files saved on Windows).
fn decode_text(bytes: &[u8]) -> std::borrow::Cow<'_, str> {
    let (rest, read): (&[u8], fn([u8; 2]) -> u16) = match bytes {
        [0xFF, 0xFE, rest @ ..] => (rest, u16::from_le_bytes),
        [0xFE, 0xFF, rest @ ..] => (rest, u16::from_be_bytes),
        _ => return String::from_utf8_lossy(bytes),
    };
    let units: Vec<u16> = rest.chunks_exact(2).map(|c| read([c[0], c[1]])).collect();
    String::from_utf16_lossy(&units).into()
}

#[cfg(test)]
mod decode_tests {
    use super::decode_text;

    #[test]
    fn reads_utf8_and_utf16() {
        let text = "[00:01.00]こんにちは 안녕";
        let le: Vec<u8> = [0xFF, 0xFE].into_iter().chain(text.encode_utf16().flat_map(u16::to_le_bytes)).collect();
        let be: Vec<u8> = [0xFE, 0xFF].into_iter().chain(text.encode_utf16().flat_map(u16::to_be_bytes)).collect();
        assert_eq!(decode_text(text.as_bytes()), text);
        assert_eq!(decode_text(&le), text);
        assert_eq!(decode_text(&be), text);
    }
}

/// Load the first sidecar lyrics file that exists and parses.
pub fn load_sidecar(audio: &Path) -> Option<(Lyrics, PathBuf)> {
    for path in sidecar_candidates(audio) {
        if !path.is_file() {
            continue;
        }
        let Ok(bytes) = std::fs::read(&path) else { continue };
        let text = decode_text(&bytes);
        let hint = path
            .extension()
            .and_then(|e| e.to_str())
            .and_then(LyricsFormat::from_extension);
        if let Ok(l) = parse(&text, hint) {
            return Some((l, path));
        }
    }
    None
}

/// Format milliseconds as `m:ss`.
pub fn format_time(ms: u64) -> String {
    let secs = ms / 1000;
    if secs >= 3600 {
        format!("{}:{:02}:{:02}", secs / 3600, (secs / 60) % 60, secs % 60)
    } else {
        format!("{}:{:02}", secs / 60, secs % 60)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_formats() {
        assert_eq!(LyricsFormat::detect("[00:01.00]hi"), LyricsFormat::Lrc);
        assert_eq!(
            LyricsFormat::detect("[00:01.00]<00:01.00>hi <00:02.00>"),
            LyricsFormat::EnhancedLrc
        );
        assert_eq!(
            LyricsFormat::detect("<?xml version=\"1.0\"?><tt></tt>"),
            LyricsFormat::Ttml
        );
        assert_eq!(
            LyricsFormat::detect("1\n00:00:01,000 --> 00:00:02,000\nhi\n"),
            LyricsFormat::Srt
        );
        assert_eq!(LyricsFormat::detect("just words\nmore words"), LyricsFormat::Plain);
    }

    #[test]
    fn active_line_lookup() {
        let l = parse("[00:01.00]a\n[00:03.00]b\n[00:05.00]c", None).unwrap();
        assert_eq!(l.active_line(0), None);
        assert_eq!(l.active_line(1000), Some(0));
        assert_eq!(l.active_line(2999), Some(0));
        assert_eq!(l.active_line(3000), Some(1));
        assert_eq!(l.active_line(99_000), Some(2));
    }

    #[test]
    fn overlapping_lines_are_all_active() {
        let mut l = parse("[00:01.00]a\n[00:05.00]b\n[00:09.00]c", None).unwrap();
        // Make "b" long enough to overlap "c" (a backing line sung over it).
        l.lines[1].end = 12_000;
        assert_eq!(l.active_lines(0), Vec::<usize>::new());
        assert_eq!(l.active_lines(2_000), vec![0]);
        assert_eq!(l.active_lines(10_000), vec![1, 2]);
        assert_eq!(l.active_lines(12_100), vec![1, 2], "lingers briefly after its end");
        // A line that ended long ago is no longer active; the gap stays empty.
        l.lines[2].end = 9_500;
        assert_eq!(l.active_lines(13_000), Vec::<usize>::new());
        assert!(parse("just\ntext", None).unwrap().active_lines(5).is_empty());
    }

    #[test]
    fn abutting_lines_hand_over_without_a_shared_moment() {
        // Plain LRC: every line ends exactly where the next one starts.
        let l = parse("[00:01.00]a\n[00:04.00]b\n[00:07.00]c", None).unwrap();
        assert_eq!(l.lines[0].end, 4_000);
        assert_eq!(l.active_lines(3_999), vec![0]);
        assert_eq!(l.active_lines(4_000), vec![1], "no overlap at the change");
        assert_eq!(l.active_lines(4_100), vec![1]);
        assert_eq!(l.active_lines(6_999), vec![1]);
        assert_eq!(l.active_lines(7_000), vec![2]);
    }

    #[test]
    fn a_line_still_lingers_into_a_real_gap() {
        // Word-timed: "a" ends at 2.6 s, "b" starts at 4 s.
        let l = parse("[00:01.00]<00:01.00>a<00:02.60>\n[00:04.00]<00:04.00>b<00:05.00>", None).unwrap();
        assert_eq!(l.active_lines(2_600), vec![0]);
        assert_eq!(l.active_lines(2_800), vec![0], "lingers briefly after its end");
        assert_eq!(l.active_lines(3_000), Vec::<usize>::new(), "then the gap is empty");
        assert_eq!(l.active_lines(4_000), vec![1]);
    }

    #[test]
    fn a_short_gap_does_not_overlap_the_next_line() {
        // "a" ends at 2.6 s and "b" starts 100 ms later, well inside the linger.
        let l = parse("[00:01.00]<00:01.00>a<00:02.60>\n[00:02.70]<00:02.70>b<00:04.00>", None).unwrap();
        assert_eq!(l.active_lines(2_650), vec![0]);
        assert_eq!(l.active_lines(2_700), vec![1]);
        assert_eq!(l.active_lines(2_800), vec![1]);
    }

    #[test]
    fn plain_lyrics_have_no_active_line() {
        let l = parse("hello\nworld", None).unwrap();
        assert!(!l.synced);
        assert_eq!(l.lines.len(), 2);
        assert_eq!(l.active_line(5000), None);
    }

    #[test]
    fn empty_is_error() {
        assert!(matches!(parse("  \n ", None), Err(LyricsError::Empty)));
        assert!(matches!(
            parse("[ar:Someone]\n[ti:Song]", None),
            Err(LyricsError::Empty)
        ));
    }

    #[test]
    fn instrumental_breaks_for_intro_gaps_and_outro() {
        // Intro 7 s, a 6 s gap after "b", outro 10 s.
        let mut l = parse(
            "[00:07.00]<00:07.00>a <00:08.00>b<00:09.00>\n[00:15.00]<00:15.00>c<00:16.00>",
            None,
        )
        .unwrap();
        l.insert_instrumentals(Some(26_000));
        let spans: Vec<_> = l.lines.iter().map(|x| (x.start, x.end, x.is_instrumental())).collect();
        assert_eq!(
            spans,
            vec![
                (0, 7_000, true),
                (7_000, 9_000, false),
                (9_000, 15_000, true),
                (15_000, 16_000, false),
                (16_000, 26_000, true)
            ]
        );
        assert_eq!(l.active_line(3_000), Some(0), "intro is active before the first line");
    }

    #[test]
    fn short_gaps_and_blank_terminators_are_not_breaks() {
        let mut l = parse("[00:02.00]a\n[00:04.00]\n[00:04.50]b\n[00:06.00]\n[00:09.00]c", None).unwrap();
        l.insert_instrumentals(None);
        let texts: Vec<_> = l.lines.iter().map(|x| (x.start, x.text.as_str())).collect();
        // 2 s intro: too short. Blank at 4.0 lasts 0.5 s: dropped. Blank at 6.0 lasts 3 s: kept.
        assert_eq!(texts, vec![(2_000, "a"), (4_500, "b"), (6_000, ""), (9_000, "c")]);
        // Unsynced lyrics are left alone.
        let mut p = parse("one\ntwo", None).unwrap();
        p.insert_instrumentals(Some(100_000));
        assert_eq!(p.lines.len(), 2);
    }

    #[test]
    fn word_progress() {
        let w = Word {
            start: 1000,
            end: 2000,
            text: "x".into(),
        };
        assert_eq!(w.progress(500), 0.0);
        assert_eq!(w.progress(1500), 0.5);
        assert_eq!(w.progress(2500), 1.0);
    }

    #[test]
    fn sidecar_lookup_prefers_ttml() {
        let dir = tempfile::tempdir().unwrap();
        let audio = dir.path().join("song.flac");
        std::fs::write(&audio, b"").unwrap();
        std::fs::write(dir.path().join("song.lrc"), "[00:01.00]lrc").unwrap();
        std::fs::write(
            dir.path().join("song.ttml"),
            r#"<tt xmlns="http://www.w3.org/ns/ttml"><body><div><p begin="1s" end="2s">ttml</p></div></body></tt>"#,
        )
        .unwrap();
        let (l, p) = load_sidecar(&audio).unwrap();
        assert_eq!(l.format, LyricsFormat::Ttml);
        assert!(p.ends_with("song.ttml"));
    }

    #[test]
    fn time_formatting() {
        assert_eq!(format_time(0), "0:00");
        assert_eq!(format_time(65_432), "1:05");
        assert_eq!(format_time(3_725_000), "1:02:05");
    }
}
