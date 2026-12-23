//! SRT / WebVTT subtitle parser (cue text becomes a lyric line).

use super::{Line, Lyrics, LyricsFormat, LyricsMeta};

/// `hh:mm:ss,mmm`, `hh:mm:ss.mmm` or `mm:ss.mmm`.
fn parse_time(s: &str) -> Option<u64> {
    let s = s.trim().replace(',', ".");
    let parts: Vec<&str> = s.split(':').collect();
    let (h, m, sec) = match parts.as_slice() {
        [h, m, s] => (h.parse::<u64>().ok()?, m.parse::<u64>().ok()?, *s),
        [m, s] => (0, m.parse::<u64>().ok()?, *s),
        _ => return None,
    };
    let (s, ms) = match sec.split_once('.') {
        Some((s, f)) => {
            let f: String = f.chars().take(3).collect();
            let scale = 10u64.pow(3 - f.len() as u32);
            (s.parse::<u64>().ok()?, f.parse::<u64>().ok()? * scale)
        }
        None => (sec.parse::<u64>().ok()?, 0),
    };
    Some(((h * 60 + m) * 60 + s) * 1000 + ms)
}

fn parse_cue_times(line: &str) -> Option<(u64, u64)> {
    let (a, b) = line.split_once("-->")?;
    // WebVTT may append cue settings after the end time.
    let b = b.split_whitespace().next()?;
    Some((parse_time(a)?, parse_time(b)?))
}

pub(crate) fn looks_like_srt(content: &str) -> bool {
    content.starts_with("WEBVTT") || content.lines().take(20).any(|l| parse_cue_times(l).is_some())
}

fn strip_tags(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut depth = 0;
    for c in s.chars() {
        match c {
            '<' => depth += 1,
            '>' if depth > 0 => depth -= 1,
            _ if depth == 0 => out.push(c),
            _ => {}
        }
    }
    out
}

pub fn parse_srt(content: &str) -> Lyrics {
    let mut lines = Vec::new();
    let mut current: Option<(u64, u64, Vec<String>)> = None;
    let flush = |cur: &mut Option<(u64, u64, Vec<String>)>, out: &mut Vec<Line>| {
        if let Some((s, e, text)) = cur.take() {
            let mut l = Line::new(s, strip_tags(&text.join(" ")).trim().to_string());
            l.end = e;
            out.push(l);
        }
    };
    for raw in content.lines() {
        let line = raw.trim();
        if let Some((s, e)) = parse_cue_times(line) {
            flush(&mut current, &mut lines);
            current = Some((s, e, Vec::new()));
        } else if line.is_empty() {
            flush(&mut current, &mut lines);
        } else if let Some((_, _, text)) = current.as_mut() {
            text.push(line.to_string());
        }
        // Lines outside a cue (indices, WEBVTT header, NOTE blocks) are ignored.
    }
    flush(&mut current, &mut lines);
    let mut l = Lyrics {
        format: LyricsFormat::Srt,
        synced: true,
        lines,
        meta: LyricsMeta::default(),
    };
    l.finalize();
    l
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_srt() {
        let l = parse_srt(
            "1\n00:00:01,500 --> 00:00:03,000\n<i>Hello</i>\nthere\n\n2\n00:00:04,000 --> 00:00:05,000\nBye\n",
        );
        assert_eq!(l.lines.len(), 2);
        assert_eq!(l.lines[0].start, 1500);
        assert_eq!(l.lines[0].end, 3000);
        assert_eq!(l.lines[0].text, "Hello there");
    }

    #[test]
    fn parses_vtt() {
        let l = parse_srt("WEBVTT\n\n00:01.000 --> 00:02.000 align:start\nHi\n");
        assert_eq!(l.lines.len(), 1);
        assert_eq!(l.lines[0].start, 1000);
    }
}
