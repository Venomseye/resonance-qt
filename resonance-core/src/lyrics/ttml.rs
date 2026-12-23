//! TTML parser (W3C TTML2 + Apple Music conventions).

use std::collections::HashMap;

use quick_xml::Reader;
use quick_xml::events::{BytesStart, Event};

use super::{Line, Lyrics, LyricsError, LyricsFormat, LyricsMeta, Word};

#[derive(Clone, Copy)]
struct Rates {
    frame: f64,
    tick: f64,
}

/// Parse TTML time expressions:
/// clock time (`hh:mm:ss.fff`, `hh:mm:ss:ff`, Apple's `m:ss.fff`),
/// offset time (`12.3s`, `450ms`, `1.5m`, `1h`, `30f`, `100t`) and bare seconds.
fn parse_time(s: &str, r: Rates) -> Option<u64> {
    let s = s.trim();
    if s.is_empty() {
        return None;
    }
    let to_ms = |secs: f64| -> Option<u64> {
        if secs.is_finite() && secs >= 0.0 {
            Some((secs * 1000.0).round() as u64)
        } else {
            None
        }
    };
    if s.contains(':') {
        let parts: Vec<&str> = s.split(':').collect();
        let f = |x: &str| x.parse::<f64>().ok();
        return match parts.as_slice() {
            [m, sec] => to_ms(f(m)? * 60.0 + f(sec)?),
            [h, m, sec] => to_ms(f(h)? * 3600.0 + f(m)? * 60.0 + f(sec)?),
            [h, m, sec, frames] => to_ms(f(h)? * 3600.0 + f(m)? * 60.0 + f(sec)? + f(frames)? / r.frame),
            _ => None,
        };
    }
    let (num, mult) = if let Some(n) = s.strip_suffix("ms") {
        (n, 0.001)
    } else if let Some(n) = s.strip_suffix('h') {
        (n, 3600.0)
    } else if let Some(n) = s.strip_suffix('m') {
        (n, 60.0)
    } else if let Some(n) = s.strip_suffix('s') {
        (n, 1.0)
    } else if let Some(n) = s.strip_suffix('f') {
        (n, 1.0 / r.frame)
    } else if let Some(n) = s.strip_suffix('t') {
        (n, 1.0 / r.tick)
    } else {
        (s, 1.0)
    };
    to_ms(num.trim().parse::<f64>().ok()? * mult)
}

fn attr(e: &BytesStart, local: &str) -> Option<String> {
    e.attributes()
        .flatten()
        .find(|a| a.key.local_name().as_ref() == local)
        .and_then(|a| {
            a.normalized_value(quick_xml::XmlVersion::default())
                .ok()
                .map(|v| v.into_owned())
        })
}

fn collapse_ws(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut prev_ws = false;
    for c in s.chars() {
        if c.is_whitespace() {
            if !prev_ws {
                out.push(' ');
            }
            prev_ws = true;
        } else {
            out.push(c);
            prev_ws = false;
        }
    }
    out
}

enum Collect {
    Translation,
    Roman,
    HeadTranslation(String),
    HeadTransliteration(String),
    Songwriter,
}

enum Node {
    Other,
    P,
    Bg,
    PlainSpan,
    Word {
        start: Option<u64>,
        end: Option<u64>,
        text: String,
    },
    Collect(Collect, String),
}

#[derive(Default)]
struct LineBuilder {
    begin: Option<u64>,
    end: Option<u64>,
    agent: Option<String>,
    key: Option<String>,
    text: String,
    words: Vec<Word>,
    bg: Vec<Word>,
    translation: Option<String>,
    roman: Option<String>,
}

pub fn parse_ttml(content: &str) -> Result<Lyrics, LyricsError> {
    let mut reader = Reader::from_str(content);
    reader.config_mut().trim_text(false);

    let mut rates = Rates { frame: 30.0, tick: 1.0 };
    let mut stack: Vec<Node> = Vec::new();
    let mut div_agents: Vec<Option<String>> = Vec::new();
    let mut line: Option<LineBuilder> = None;
    let mut lines: Vec<LineBuilder> = Vec::new();
    let mut translations: HashMap<String, String> = HashMap::new();
    let mut transliterations: HashMap<String, String> = HashMap::new();
    let mut meta = LyricsMeta::default();
    let mut timing_none = false;
    let mut in_translit = 0usize;
    let mut saw_tt = false;

    loop {
        let ev = reader.read_event().map_err(|e| LyricsError::Ttml(e.to_string()))?;
        match ev {
            Event::Eof => break,
            Event::Start(ref e) | Event::Empty(ref e) => {
                let empty = matches!(ev, Event::Empty(_));
                let name = e.local_name();
                let node = match name.as_ref() {
                    "tt" => {
                        saw_tt = true;
                        if let Some(fr) = attr(e, "frameRate").and_then(|v| v.parse::<f64>().ok())
                            && fr > 0.0
                        {
                            let mult = attr(e, "frameRateMultiplier")
                                .and_then(|m| {
                                    let mut it = m.split_whitespace();
                                    let a = it.next()?.parse::<f64>().ok()?;
                                    let b = it.next()?.parse::<f64>().ok()?;
                                    (b > 0.0).then_some(a / b)
                                })
                                .unwrap_or(1.0);
                            rates.frame = fr * mult;
                        }
                        if let Some(tr) = attr(e, "tickRate").and_then(|v| v.parse::<f64>().ok())
                            && tr > 0.0
                        {
                            rates.tick = tr;
                        }
                        if attr(e, "timing").is_some_and(|t| t.eq_ignore_ascii_case("none")) {
                            timing_none = true;
                        }
                        Node::Other
                    }
                    "div" => {
                        div_agents.push(attr(e, "agent"));
                        if empty {
                            div_agents.pop();
                        }
                        Node::Other
                    }
                    "p" => {
                        let inherited = div_agents.iter().rev().flatten().next().cloned();
                        line = Some(LineBuilder {
                            begin: attr(e, "begin").and_then(|v| parse_time(&v, rates)),
                            end: attr(e, "end").and_then(|v| parse_time(&v, rates)),
                            agent: attr(e, "agent").or(inherited),
                            key: attr(e, "key"),
                            ..Default::default()
                        });
                        if empty {
                            if let Some(l) = line.take() {
                                lines.push(l);
                            }
                            continue;
                        }
                        Node::P
                    }
                    "span" if line.is_some() => {
                        let role = attr(e, "role").unwrap_or_default();
                        match role.as_str() {
                            "x-bg" => Node::Bg,
                            "x-translation" => Node::Collect(Collect::Translation, String::new()),
                            "x-roman" | "x-romanization" | "x-transliteration" => {
                                Node::Collect(Collect::Roman, String::new())
                            }
                            _ => {
                                let start = attr(e, "begin").and_then(|v| parse_time(&v, rates));
                                let end = attr(e, "end").and_then(|v| parse_time(&v, rates));
                                if start.is_some() {
                                    Node::Word {
                                        start,
                                        end,
                                        text: String::new(),
                                    }
                                } else {
                                    Node::PlainSpan
                                }
                            }
                        }
                    }
                    "br" => {
                        route_text(&mut stack, &mut line, " ");
                        Node::Other
                    }
                    "transliterations" | "transliteration" => {
                        in_translit += 1;
                        Node::Other
                    }
                    "text" => match attr(e, "for") {
                        Some(key) if in_translit > 0 => Node::Collect(Collect::HeadTransliteration(key), String::new()),
                        Some(key) => Node::Collect(Collect::HeadTranslation(key), String::new()),
                        None => Node::Other,
                    },
                    "songwriter" => Node::Collect(Collect::Songwriter, String::new()),
                    _ => Node::Other,
                };
                if empty {
                    if matches!(name.as_ref(), "transliterations" | "transliteration") {
                        in_translit = in_translit.saturating_sub(1);
                    }
                    // Empty word spans are still valid (timed silence) — drop them.
                    continue;
                }
                stack.push(node);
            }
            Event::Text(t) => {
                let s = t.xml10_content();
                route_text(&mut stack, &mut line, &s);
            }
            Event::CData(t) => {
                let s = t.xml10_content();
                route_text(&mut stack, &mut line, &s);
            }
            Event::GeneralRef(r) => {
                let s = match r.resolve_char_ref() {
                    Ok(Some(c)) => c.to_string(),
                    _ => match r.xml10_content().as_ref() {
                        "amp" => "&".into(),
                        "lt" => "<".into(),
                        "gt" => ">".into(),
                        "quot" => "\"".into(),
                        "apos" => "'".into(),
                        "nbsp" => "\u{a0}".into(),
                        _ => String::new(),
                    },
                };
                route_text(&mut stack, &mut line, &s);
            }
            Event::End(e) => {
                let name = e.local_name();
                match name.as_ref() {
                    "div" => {
                        div_agents.pop();
                    }
                    "transliterations" | "transliteration" => {
                        in_translit = in_translit.saturating_sub(1);
                    }
                    _ => {}
                }
                let Some(node) = stack.pop() else { continue };
                let in_bg = stack.iter().any(|n| matches!(n, Node::Bg));
                match node {
                    Node::P => {
                        if let Some(l) = line.take() {
                            lines.push(l);
                        }
                    }
                    Node::Word { start, end, text } => {
                        if let Some(l) = line.as_mut() {
                            let text = collapse_ws(&text);
                            if !text.trim().is_empty() {
                                let w = Word {
                                    start: start.unwrap_or(0),
                                    end: end.unwrap_or(0),
                                    text,
                                };
                                if in_bg { l.bg.push(w) } else { l.words.push(w) }
                            }
                        }
                    }
                    Node::Collect(kind, text) => {
                        let text = collapse_ws(&text).trim().to_string();
                        if text.is_empty() {
                            continue;
                        }
                        match kind {
                            Collect::Translation => {
                                if let Some(l) = line.as_mut() {
                                    l.translation = Some(text);
                                }
                            }
                            Collect::Roman => {
                                if let Some(l) = line.as_mut() {
                                    l.roman = Some(text);
                                }
                            }
                            Collect::HeadTranslation(k) => {
                                translations.insert(k, text);
                            }
                            Collect::HeadTransliteration(k) => {
                                transliterations.insert(k, text);
                            }
                            Collect::Songwriter => meta.songwriters.push(text),
                        }
                    }
                    Node::Bg | Node::PlainSpan | Node::Other => {}
                }
            }
            _ => {}
        }
    }

    if !saw_tt {
        return Err(LyricsError::Ttml("missing <tt> root element".into()));
    }

    let mut any_timing = false;
    let mut out = Vec::with_capacity(lines.len());
    for b in lines {
        let word_start = b.words.iter().chain(b.bg.iter()).map(|w| w.start).min();
        let start = b.begin.or(word_start);
        any_timing |= start.is_some();
        let text = if b.words.is_empty() {
            collapse_ws(&b.text).trim().to_string()
        } else {
            b.words
                .iter()
                .map(|w| w.text.as_str())
                .collect::<String>()
                .trim()
                .to_string()
        };
        if text.is_empty() && b.bg.is_empty() && b.words.is_empty() {
            continue;
        }
        let translation = b
            .translation
            .or_else(|| b.key.as_ref().and_then(|k| translations.get(k).cloned()));
        let romanization = b
            .roman
            .or_else(|| b.key.as_ref().and_then(|k| transliterations.get(k).cloned()));
        out.push(Line {
            start: start.unwrap_or(0),
            end: b.end.unwrap_or(0),
            text,
            words: b.words,
            background: b.bg,
            translation,
            romanization,
            agent: b.agent,
            alignment: Default::default(),
        });
    }

    let synced = any_timing && !timing_none;
    if !synced {
        for l in &mut out {
            l.words.clear();
            l.background.clear();
        }
    }
    let mut lyrics = Lyrics {
        format: LyricsFormat::Ttml,
        synced,
        lines: out,
        meta,
    };
    lyrics.finalize();
    Ok(lyrics)
}

/// Deliver character data to the innermost element that wants it.
fn route_text(stack: &mut [Node], line: &mut Option<LineBuilder>, s: &str) {
    if s.is_empty() {
        return;
    }
    let ws_only = s.trim().is_empty();
    for node in stack.iter_mut().rev() {
        match node {
            Node::Word { text, .. } | Node::Collect(_, text) => {
                text.push_str(s);
                return;
            }
            Node::PlainSpan => continue,
            Node::Bg => {
                if let Some(l) = line.as_mut() {
                    if ws_only {
                        if let Some(w) = l.bg.last_mut()
                            && !w.text.ends_with(' ')
                        {
                            w.text.push(' ');
                        }
                    } else {
                        let start = l.begin.unwrap_or(0);
                        l.bg.push(Word {
                            start,
                            end: 0,
                            text: collapse_ws(s),
                        });
                    }
                }
                return;
            }
            Node::P => {
                if let Some(l) = line.as_mut() {
                    l.text.push_str(s);
                    if let Some(w) = l.words.last_mut() {
                        if ws_only {
                            if !w.text.ends_with(' ') {
                                w.text.push(' ');
                            }
                        } else {
                            // Untimed text between word spans (e.g. punctuation).
                            w.text.push_str(&collapse_ws(s));
                        }
                    }
                }
                return;
            }
            Node::Other => return,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lyrics::Alignment;

    const R: Rates = Rates {
        frame: 30.0,
        tick: 10_000_000.0,
    };

    #[test]
    fn time_expressions() {
        assert_eq!(parse_time("00:00:12.345", R), Some(12_345));
        assert_eq!(parse_time("1:02.5", R), Some(62_500));
        assert_eq!(parse_time("12.345", R), Some(12_345));
        assert_eq!(parse_time("12.3s", R), Some(12_300));
        assert_eq!(parse_time("450ms", R), Some(450));
        assert_eq!(parse_time("1.5m", R), Some(90_000));
        assert_eq!(parse_time("1h", R), Some(3_600_000));
        assert_eq!(parse_time("00:00:01:15", R), Some(1_500));
        assert_eq!(parse_time("30f", R), Some(1_000));
        assert_eq!(parse_time("10000000t", R), Some(1_000));
        assert_eq!(parse_time("abc", R), None);
    }

    #[test]
    fn line_timed() {
        let doc = r#"<?xml version="1.0" encoding="UTF-8"?>
<tt xmlns="http://www.w3.org/ns/ttml" xmlns:itunes="http://music.apple.com/lyric-ttml-internal" itunes:timing="Line">
  <body><div>
    <p begin="00:01.000" end="00:03.000">Hello &amp; welcome</p>
    <p begin="00:03.500" end="00:05.000">Second<br/>line</p>
  </div></body>
</tt>"#;
        let l = parse_ttml(doc).unwrap();
        assert!(l.synced);
        assert_eq!(l.lines.len(), 2);
        assert_eq!(l.lines[0].text, "Hello & welcome");
        assert_eq!(l.lines[0].start, 1000);
        assert_eq!(l.lines[0].end, 3000);
        assert_eq!(l.lines[1].text, "Second line");
        assert!(!l.has_word_timing());
    }

    #[test]
    fn word_timed_apple_style() {
        let doc = r#"<tt xmlns="http://www.w3.org/ns/ttml" xmlns:ttm="http://www.w3.org/ns/ttml#metadata" xmlns:itunes="http://music.apple.com/lyric-ttml-internal">
<head><metadata>
  <ttm:agent type="person" xml:id="v1"/><ttm:agent type="person" xml:id="v2"/>
  <iTunesMetadata xmlns="http://music.apple.com/lyric-ttml-internal">
    <translations><translation type="replacement" xml:lang="en">
      <text for="L1">Hello world</text>
    </translation></translations>
    <transliterations><transliteration xml:lang="ja-Latn"><text for="L1">konnichiwa sekai</text></transliteration></transliterations>
    <songwriters><songwriter>Jane Doe</songwriter></songwriters>
  </iTunesMetadata>
</metadata></head>
<body><div begin="1.0" end="9.0">
<p begin="1.000" end="3.000" itunes:key="L1" ttm:agent="v1"><span begin="1.000" end="1.400">こん</span><span begin="1.400" end="2.000">にちは</span> <span begin="2.000" end="3.000">世界</span><span ttm:role="x-bg"><span begin="2.2" end="2.6">(ooh</span> <span begin="2.6" end="3.2">ah)</span></span></p>
<p begin="4.000" end="6.000" ttm:agent="v2"><span begin="4.0" end="5.0">Second</span> <span begin="5.0" end="6.0">voice</span><span ttm:role="x-translation" xml:lang="fr">Deuxième voix</span></p>
</div></body></tt>"#;
        let l = parse_ttml(doc).unwrap();
        assert_eq!(l.lines.len(), 2);
        let first = &l.lines[0];
        let texts: Vec<_> = first.words.iter().map(|w| w.text.as_str()).collect();
        assert_eq!(texts, vec!["こん", "にちは ", "世界"]);
        assert_eq!(first.text, "こんにちは 世界");
        assert_eq!(first.translation.as_deref(), Some("Hello world"));
        assert_eq!(first.romanization.as_deref(), Some("konnichiwa sekai"));
        assert_eq!(first.background_text(), "(ooh ah)");
        assert_eq!(first.background[1].end, 3200);
        assert_eq!(first.alignment, Alignment::Start);
        let second = &l.lines[1];
        assert_eq!(second.text, "Second voice");
        assert_eq!(second.translation.as_deref(), Some("Deuxième voix"));
        assert_eq!(second.alignment, Alignment::End);
        assert_eq!(l.meta.songwriters, vec!["Jane Doe".to_string()]);
    }

    #[test]
    fn span_times_without_p_begin() {
        let doc = r#"<tt><body><div><p><span begin="5s" end="6s">a</span> <span begin="6s">b</span></p><p begin="8s">c</p></div></body></tt>"#;
        let l = parse_ttml(doc).unwrap();
        assert_eq!(l.lines[0].start, 5000);
        assert_eq!(l.lines[0].words[1].end, 8000);
        assert_eq!(l.lines[0].end, 8000);
    }

    #[test]
    fn untimed_ttml_is_unsynced() {
        let doc = r#"<tt><body><div><p>one</p><p>two</p></div></body></tt>"#;
        let l = parse_ttml(doc).unwrap();
        assert!(!l.synced);
        assert_eq!(l.lines.len(), 2);
    }

    #[test]
    fn rejects_non_ttml() {
        assert!(parse_ttml("<html><body/></html>").is_err());
        assert!(parse_ttml("<tt><body><p begin='1s'>x</body></tt>").is_err());
    }

    #[test]
    fn frame_rate_attribute() {
        let doc = r#"<tt xmlns:ttp="http://www.w3.org/ns/ttml#parameter" ttp:frameRate="25"><body><div><p begin="00:00:02:05">x</p></div></body></tt>"#;
        let l = parse_ttml(doc).unwrap();
        assert_eq!(l.lines[0].start, 2200);
    }
}
