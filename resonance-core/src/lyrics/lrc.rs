//! LRC and Enhanced LRC parser.

use super::{Line, Lyrics, LyricsFormat, LyricsMeta, Word};

/// Parse `mm:ss`, `mm:ss.x{1,3}`, `mm:ss:cc` (legacy) or `h:mm:ss.fff`.
pub(crate) fn parse_timestamp(s: &str) -> Option<u64> {
    let s = s.trim();
    if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit() || b == b':' || b == b'.') {
        return None;
    }
    let parts: Vec<&str> = s.split(':').collect();
    let (h, m, sec_part, legacy_cs) = match parts.as_slice() {
        [m, s] => (0, *m, *s, None),
        [a, b, c] if !c.contains('.') => (0, *a, *b, Some(*c)),
        [h, m, s] => (num(h)?, *m, *s, None),
        _ => return None,
    };
    let m = num(m)?;
    let (secs, frac_ms) = match sec_part.split_once('.') {
        Some((s, f)) => (num(s)?, frac_to_ms(f)?),
        None => (num(sec_part)?, 0),
    };
    let frac_ms = match legacy_cs {
        Some(cs) => frac_to_ms(cs)?,
        None => frac_ms,
    };
    if secs >= 60 && (h > 0 || parts.len() > 2) {
        return None;
    }
    Some(((h * 60 + m) * 60 + secs) * 1000 + frac_ms)
}

fn num(s: &str) -> Option<u64> {
    if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    s.parse().ok()
}

/// ".5" → 500, ".25" → 250, ".123" → 123, ".1234" → 123.
fn frac_to_ms(f: &str) -> Option<u64> {
    if f.is_empty() {
        return Some(0);
    }
    if !f.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let digits: String = f.chars().take(3).collect();
    let v: u64 = digits.parse().ok()?;
    Some(match digits.len() {
        1 => v * 100,
        2 => v * 10,
        _ => v,
    })
}

/// A `[key:value]` metadata tag (key alphabetic or `#`).
fn parse_tag(inner: &str) -> Option<(String, String)> {
    let (k, v) = inner.split_once(':')?;
    let k = k.trim();
    if k.is_empty() || !(k == "#" || k.chars().all(|c| c.is_ascii_alphabetic())) {
        return None;
    }
    Some((k.to_ascii_lowercase(), v.trim().to_string()))
}

pub(crate) fn looks_like_lrc(content: &str) -> bool {
    let mut saw_tag = false;
    let mut saw_other = false;
    for line in content.lines().map(str::trim).filter(|l| !l.is_empty()).take(80) {
        if let Some(rest) = line.strip_prefix('[')
            && let Some(end) = rest.find(']')
        {
            let inner = &rest[..end];
            if parse_timestamp(inner).is_some() {
                return true;
            }
            if parse_tag(inner).is_some() {
                saw_tag = true;
                continue;
            }
        }
        saw_other = true;
    }
    saw_tag && !saw_other
}

pub(crate) fn has_word_timing(content: &str) -> bool {
    parse_lrc(content).has_word_timing()
}

/// Strip a leading voice marker: `v1:`, `v12:`, `M:`, `F:`, `D:`.
fn take_voice(body: &str) -> (Option<String>, &str) {
    let t = body.trim_start();
    if let Some((head, rest)) = t.split_once(':') {
        let is_v = head.len() >= 2 && head.starts_with('v') && head[1..].bytes().all(|b| b.is_ascii_digit());
        let is_mfd = matches!(head, "M" | "F" | "D");
        if is_v || is_mfd {
            return (Some(head.to_string()), rest.trim_start());
        }
    }
    (None, body)
}

/// Find the next inline `<ts>` or `[ts]` marker at or after `from`.
/// Returns (marker_start, marker_end_exclusive, time).
fn next_marker(s: &str, from: usize) -> Option<(usize, usize, u64)> {
    let bytes = s.as_bytes();
    let mut i = from;
    while i < bytes.len() {
        let close = match bytes[i] {
            b'<' => b'>',
            b'[' => b']',
            _ => {
                i += 1;
                continue;
            }
        };
        if let Some(rel) = s[i + 1..].bytes().position(|b| b == close) {
            let inner = &s[i + 1..i + 1 + rel];
            if let Some(t) = parse_timestamp(inner) {
                return Some((i, i + 2 + rel, t));
            }
        }
        i += 1;
    }
    None
}

/// Parse a line body that may contain word timestamps.
/// Returns (plain_text, words).
fn parse_body(body: &str, line_start: u64) -> (String, Vec<Word>) {
    let mut words: Vec<Word> = Vec::new();
    let mut plain = String::new();
    let mut cursor = 0;
    let mut pending: Option<u64> = None; // start time of the segment being read
    let mut any_marker = false;

    loop {
        let m = next_marker(body, cursor);
        let seg_end = m.map(|(s, _, _)| s).unwrap_or(body.len());
        let seg = &body[cursor..seg_end];
        plain.push_str(seg);
        if !seg.is_empty() {
            let start = pending.unwrap_or(line_start);
            if !seg.trim().is_empty() {
                words.push(Word {
                    start,
                    end: 0,
                    text: seg.to_string(),
                });
            } else if let Some(last) = words.last_mut() {
                last.text.push_str(seg);
            }
        }
        match m {
            Some((_, end, t)) => {
                any_marker = true;
                // A marker ends the previous word.
                if let Some(last) = words.last_mut()
                    && last.end == 0
                {
                    last.end = t;
                }
                pending = Some(t);
                cursor = end;
            }
            None => break,
        }
    }
    if !any_marker {
        return (body.trim().to_string(), Vec::new());
    }
    // Move leading whitespace of each word onto the previous word.
    for i in 1..words.len() {
        let lead = words[i].text.len() - words[i].text.trim_start().len();
        if lead > 0 {
            let ws: String = words[i].text[..lead].to_string();
            words[i].text.drain(..lead);
            words[i - 1].text.push_str(&ws);
        }
    }
    if let Some(first) = words.first_mut() {
        first.text = first.text.trim_start().to_string();
    }
    (plain.trim().to_string(), words)
}

pub fn parse_lrc(content: &str) -> Lyrics {
    let mut meta = LyricsMeta::default();
    let mut offset: i64 = 0;
    let mut lines: Vec<Line> = Vec::new();

    for raw in content.lines() {
        let mut rest = raw.trim();
        if rest.is_empty() {
            continue;
        }

        // Background vocals: [bg: ...] attaches to the previous line.
        if let Some(bg) = rest.strip_prefix("[bg:").and_then(|r| r.strip_suffix(']')) {
            if let Some(prev) = lines.last_mut() {
                let (text, mut words) = parse_body(bg, prev.start);
                if words.is_empty() && !text.is_empty() {
                    words.push(Word {
                        start: prev.start,
                        end: 0,
                        text,
                    });
                }
                prev.background.extend(words);
            }
            continue;
        }

        let mut times = Vec::new();
        let mut is_tag_line = false;
        while let Some(after) = rest.strip_prefix('[') {
            let Some(end) = after.find(']') else { break };
            let inner = &after[..end];
            if let Some(t) = parse_timestamp(inner) {
                times.push(t);
                rest = after[end + 1..].trim_start();
            } else if times.is_empty()
                && let Some((k, v)) = parse_tag(inner)
            {
                is_tag_line = true;
                match k.as_str() {
                    "ar" => meta.artist = Some(v),
                    "ti" => meta.title = Some(v),
                    "al" => meta.album = Some(v),
                    "by" | "au" => meta.author = Some(v),
                    "offset" => offset = v.trim_start_matches('+').parse().unwrap_or(0),
                    _ => {}
                }
                rest = after[end + 1..].trim_start();
            } else {
                break;
            }
        }
        if times.is_empty() {
            let _ = is_tag_line;
            continue;
        }

        let (agent, body) = take_voice(rest);
        let first = times[0];
        let (text, words) = parse_body(body, first);
        for &t in &times {
            let delta = t as i64 - first as i64;
            let mut line = Line::new(t, text.clone());
            line.agent = agent.clone();
            line.words = words
                .iter()
                .map(|w| Word {
                    start: (w.start as i64 + delta).max(0) as u64,
                    end: if w.end == 0 {
                        0
                    } else {
                        (w.end as i64 + delta).max(0) as u64
                    },
                    text: w.text.clone(),
                })
                .collect();
            lines.push(line);
        }
    }

    lines.sort_by_key(|l| l.start);
    let lines = merge_translations(lines);
    let has_words = lines.iter().any(Line::has_word_timing);
    let mut lyrics = Lyrics {
        format: if has_words {
            LyricsFormat::EnhancedLrc
        } else {
            LyricsFormat::Lrc
        },
        synced: true,
        lines,
        meta,
    };
    lyrics.finalize();
    if offset != 0 {
        // Positive [offset:] means lyrics should appear sooner.
        lyrics.shift(-offset);
        lyrics.meta.offset_ms = offset;
    }
    lyrics
}

/// Consecutive lines sharing a timestamp: the second becomes the
/// translation of the first (common bilingual LRC convention).
fn merge_translations(lines: Vec<Line>) -> Vec<Line> {
    let mut out: Vec<Line> = Vec::with_capacity(lines.len());
    for line in lines {
        if let Some(prev) = out.last_mut()
            && prev.start == line.start
            && prev.agent == line.agent
            && prev.translation.is_none()
            && line.words.is_empty()
            && !line.text.is_empty()
            && !prev.text.is_empty()
        {
            if prev.text != line.text {
                prev.translation = Some(line.text);
            }
            continue;
        }
        out.push(line);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lyrics::Alignment;

    #[test]
    fn timestamps() {
        assert_eq!(parse_timestamp("00:12.34"), Some(12_340));
        assert_eq!(parse_timestamp("01:02.5"), Some(62_500));
        assert_eq!(parse_timestamp("01:02.123"), Some(62_123));
        assert_eq!(parse_timestamp("01:02"), Some(62_000));
        assert_eq!(parse_timestamp("01:02:50"), Some(62_500));
        assert_eq!(parse_timestamp("1:01:02.000"), Some(3_662_000));
        assert_eq!(parse_timestamp("125:00.00"), Some(7_500_000));
        assert_eq!(parse_timestamp("ar:foo"), None);
        assert_eq!(parse_timestamp(""), None);
    }

    #[test]
    fn basic_lrc() {
        let l = parse_lrc("[ti:Song]\n[ar:Artist]\n[00:01.00]Hello\n[00:03.50]World\n");
        assert_eq!(l.format, LyricsFormat::Lrc);
        assert_eq!(l.meta.title.as_deref(), Some("Song"));
        assert_eq!(l.meta.artist.as_deref(), Some("Artist"));
        assert_eq!(l.lines.len(), 2);
        assert_eq!(l.lines[0].start, 1000);
        assert_eq!(l.lines[0].end, 3500);
        assert_eq!(l.lines[1].text, "World");
        assert_eq!(l.lines[1].end, 3500 + 5000);
    }

    #[test]
    fn multiple_timestamps_and_sorting() {
        let l = parse_lrc("[00:10.00][00:30.00]Chorus\n[00:20.00]Verse\n");
        let t: Vec<_> = l.lines.iter().map(|l| (l.start, l.text.as_str())).collect();
        assert_eq!(t, vec![(10_000, "Chorus"), (20_000, "Verse"), (30_000, "Chorus")]);
    }

    #[test]
    fn offset_is_applied() {
        let l = parse_lrc("[offset:+500]\n[00:02.00]a\n");
        assert_eq!(l.lines[0].start, 1500);
        let l = parse_lrc("[offset:-500]\n[00:02.00]a\n");
        assert_eq!(l.lines[0].start, 2500);
    }

    #[test]
    fn translations_from_duplicate_timestamps() {
        let l = parse_lrc("[00:01.00]こんにちは\n[00:01.00]Hello\n[00:02.00]next\n");
        assert_eq!(l.lines.len(), 2);
        assert_eq!(l.lines[0].translation.as_deref(), Some("Hello"));
    }

    #[test]
    fn enhanced_angle_brackets() {
        let l = parse_lrc("[00:01.00]<00:01.00>Hello <00:01.50>big <00:02.00>world<00:03.00>\n[00:04.00]x");
        assert_eq!(l.format, LyricsFormat::EnhancedLrc);
        let w = &l.lines[0].words;
        assert_eq!(w.len(), 3);
        assert_eq!((w[0].start, w[0].end, w[0].text.as_str()), (1000, 1500, "Hello "));
        assert_eq!((w[1].start, w[1].end, w[1].text.as_str()), (1500, 2000, "big "));
        assert_eq!((w[2].start, w[2].end, w[2].text.as_str()), (2000, 3000, "world"));
        assert_eq!(l.lines[0].text, "Hello big world");
        assert_eq!(l.lines[0].end, 3000);
    }

    #[test]
    fn enhanced_inline_square_brackets_and_leading_space() {
        let l = parse_lrc("[00:01.00]Hel[00:01.20]lo[00:01.40] world[00:02.00]");
        let w = &l.lines[0].words;
        let texts: Vec<_> = w.iter().map(|w| w.text.as_str()).collect();
        assert_eq!(texts, vec!["Hel", "lo ", "world"]);
        assert_eq!(w[0].start, 1000);
        assert_eq!(w[2].end, 2000);
    }

    #[test]
    fn enhanced_untimed_last_word_is_capped() {
        // "a" lasts 1 s, so "b" (no end mark) is assumed sung for 2 s, not
        // stretched to the next line 3 s later.
        let l = parse_lrc("[00:01.00]<00:01.00>a <00:02.00>b\n[00:05.00]<00:05.00>c");
        assert_eq!(l.lines[0].words[1].end, 4000);
        assert_eq!(l.lines[0].end, 4000);
        // Never past the next line.
        let l = parse_lrc("[00:01.00]<00:01.00>a <00:02.00>b\n[00:03.00]<00:03.00>c");
        assert_eq!(l.lines[0].words[1].end, 3000);
        // An explicit end mark is kept as-is.
        let l = parse_lrc("[00:01.00]<00:01.00>a <00:02.00>b<00:04.50>\n[00:09.00]c");
        assert_eq!(l.lines[0].words[1].end, 4500);
    }

    #[test]
    fn voices_and_duet_alignment() {
        let l = parse_lrc("[00:01.00]v1: <00:01.00>one\n[00:02.00]v2: <00:02.00>two\n[00:03.00]D: both");
        assert_eq!(l.lines[0].agent.as_deref(), Some("v1"));
        assert_eq!(l.lines[1].agent.as_deref(), Some("v2"));
        assert_eq!(l.lines[0].alignment, Alignment::Start);
        assert_eq!(l.lines[1].alignment, Alignment::End);
        assert_eq!(l.lines[2].alignment, Alignment::Start);
        assert_eq!(l.lines[2].text, "both");
    }

    #[test]
    fn only_second_voice_tagged_still_makes_a_duet() {
        let l = parse_lrc("[00:01.00]main singer\n[00:02.00]v2: other singer\n");
        assert_eq!(l.lines[0].alignment, Alignment::Start);
        assert_eq!(l.lines[1].alignment, Alignment::End);
    }

    #[test]
    fn background_vocals() {
        let l = parse_lrc("[00:01.00]<00:01.00>main<00:02.00>\n[bg:<00:01.50>ooh <00:02.50>ah<00:03.00>]\n");
        assert_eq!(l.lines.len(), 1);
        assert_eq!(l.lines[0].background.len(), 2);
        assert_eq!(l.lines[0].background_text(), "ooh ah");
        assert_eq!(l.lines[0].end, 3000);
    }

    #[test]
    fn instrumental_lines_kept() {
        let l = parse_lrc("[00:01.00]a\n[00:05.00]\n[00:09.00]b");
        assert_eq!(l.lines.len(), 3);
        assert!(l.lines[1].is_instrumental());
    }

    #[test]
    fn ignores_garbage() {
        let l = parse_lrc("random header\n[00:01.00]ok\n[not a tag\n");
        assert_eq!(l.lines.len(), 1);
    }
}
