//! The word-synced lyric sources BitChord asks first (its `data/lyrics` providers), and the
//! formats they answer in: Apple's TTML (lrc.red, BiniLyrics, BetterLyrics), QQ Music's
//! karaoke lines (BetterLyrics Portato) and enhanced LRC (Unison).
//!
//! Each returns its lines and, when it says, the length of the recording they're timed to.
//! None of them needs a key.

use std::time::Duration;

use serde_json::Value;

use crate::lyrics::{parse_lrc, Line, Word};

const AGENT: &str = "NabyTune (https://github.com/BillyNabil/NabyTune)";
/// Each request's cap, as BitChord's lyrics client has it.
const TIMEOUT: Duration = Duration::from_secs(6);

pub type Timed = (Vec<Line>, Option<Duration>);

fn get(http: &reqwest::blocking::Client, url: &str, query: &[(&str, String)]) -> Option<String> {
    let response = http
        .get(url)
        .query(query)
        .header("user-agent", AGENT)
        .header("accept", "application/json")
        .timeout(TIMEOUT)
        .send()
        .ok()?;
    if response.status().is_success() || response.status().as_u16() == 404 {
        crate::lyrics::response_received();
    }
    if !response.status().is_success() {
        return None;
    }
    crate::lyrics::read_response(response)
}

fn get_json(http: &reqwest::blocking::Client, url: &str, query: &[(&str, String)]) -> Option<Value> {
    serde_json::from_str(&get(http, url, query)?).ok()
}

// ---- Formats ------------------------------------------------------------------------------

/// A TTML or LRC time: "27.395", "1:05.20", "1:02:03.4", "12.5s", "500ms".
fn clock(text: &str) -> Option<Duration> {
    let t = text.trim();
    if let Some(ms) = t.strip_suffix("ms") {
        return ms
            .trim()
            .parse::<f64>()
            .ok()
            .and_then(|v| Duration::try_from_secs_f64(v / 1000.0).ok())
            .filter(|v| v.as_secs() < 86400);
    }
    let t = t.strip_suffix('s').unwrap_or(t);
    let mut secs = 0.0;
    for part in t.split(':') {
        secs = secs * 60.0 + part.trim().parse::<f64>().ok()?;
    }
    Duration::try_from_secs_f64(secs).ok().filter(|v| v.as_secs() < 86400)
}

/// A syllable as sources time it: its text, when it's sung, and whether a space follows.
#[derive(Clone, Debug)]
pub(crate) struct Syllable {
    pub text: String,
    pub at: Duration,
    pub end: Duration,
    pub gap: bool,
}

/// Han, kana and Thai syllables stand alone: those scripts run on without spaces, and each
/// syllable lights on its own.
fn unspaced(text: &str) -> bool {
    text.chars().any(|c| (c as u32) >= 0x2E80 || ('\u{0E00}'..='\u{0E7F}').contains(&c))
}

/// Syllables into words: a syllable with no space after it joins the next one.
pub(crate) fn words_from(syllables: &[Syllable]) -> Vec<Word> {
    let mut words: Vec<Word> = Vec::new();
    let mut open = false;
    for s in syllables {
        let lone = unspaced(&s.text);
        match words.last_mut() {
            Some(word) if open && !lone => {
                word.text.push_str(s.text.trim_end());
                word.end = s.end;
                word.gap = s.gap;
            }
            _ => words.push(Word {
                text: s.text.trim().to_string(),
                at: s.at,
                end: s.end,
                gap: s.gap,
            }),
        }
        open = !s.gap && !lone;
    }
    words.retain(|w| !w.text.is_empty());
    words
}

/// A line's text from its words, spaced as they're sung.
fn text_of(words: &[Word]) -> String {
    let mut text = String::new();
    for w in words {
        text.push_str(&w.text);
        if w.gap {
            text.push(' ');
        }
    }
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A role attribute, by its local name (TTML's `ttm:role`).
fn role<'a>(node: roxmltree::Node<'a, 'a>) -> Option<&'a str> {
    node.attributes().find(|a| a.name() == "role").map(|a| a.value())
}

fn english_language(node: roxmltree::Node<'_, '_>) -> bool {
    node.attribute(("http://www.w3.org/XML/1998/namespace", "lang"))
        .and_then(|lang| lang.split('-').next())
        .is_some_and(|lang| lang.eq_ignore_ascii_case("en"))
}

fn translated_text(node: roxmltree::Node<'_, '_>) -> Option<String> {
    let text: String = node
        .descendants()
        .filter(|d| d.is_text() && !d.ancestors().any(|a| role(a) == Some("x-bg")))
        .filter_map(|d| d.text())
        .collect();
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    (!text.is_empty()).then_some(text)
}

/// Apple's TTML: each `<p>` a line, each timed `<span>` in it a syllable; spaces between
/// spans part words. English translations stay alongside the original line. A `<p>` with
/// no timed spans is a line-synced line.
pub fn parse_ttml(text: &str) -> Vec<Line> {
    let Ok(doc) = roxmltree::Document::parse_with_options(
        text,
        roxmltree::ParsingOptions {
            allow_dtd: false,
            ..Default::default()
        },
    ) else {
        return Vec::new();
    };
    fn collect<'a>(node: roxmltree::Node<'a, 'a>, out: &mut Vec<Syllable>) {
        for child in node.children() {
            if child.is_text() {
                // Whitespace between syllables ends the one before it.
                if child.text().is_some_and(|t| t.chars().any(char::is_whitespace)) {
                    if let Some(last) = out.last_mut() {
                        last.gap = true;
                    }
                }
                continue;
            }
            if !child.is_element() || child.tag_name().name() != "span" {
                continue;
            }
            if matches!(role(child), Some("x-translation" | "x-roman" | "x-bg")) {
                continue;
            }
            let timed = child.attribute("begin").is_some() && !child.children().any(|c| c.is_element() && c.attribute("begin").is_some());
            if timed {
                let text: String = child
                    .descendants()
                    .filter(|d| d.is_text() && !d.ancestors().any(|a| matches!(role(a), Some("x-translation" | "x-roman" | "x-bg"))))
                    .filter_map(|d| d.text())
                    .collect();
                let (Some(at), end) = (child.attribute("begin").and_then(clock), child.attribute("end").and_then(clock)) else {
                    continue;
                };
                let gap = text.ends_with(char::is_whitespace);
                out.push(Syllable {
                    text: text.trim_end().to_string(),
                    at,
                    end: end.unwrap_or_else(|| at.saturating_add(Duration::from_millis(300))),
                    gap,
                });
            } else {
                collect(child, out);
            }
        }
    }
    let in_head = |node: roxmltree::Node<'_, '_>| node.ancestors().any(|n| n.has_tag_name("head"));
    let translations: std::collections::HashMap<_, _> = doc
        .descendants()
        .filter(|node| node.is_element() && node.tag_name().name() == "translation" && english_language(*node) && in_head(*node))
        .flat_map(|node| node.children())
        .filter_map(|node| Some((node.attribute("for")?, translated_text(node)?)))
        .collect();
    let mut lines = Vec::new();
    for p in doc
        .descendants()
        .filter(|n| n.is_element() && n.tag_name().name() == "p" && !in_head(*n))
    {
        let english = p
            .descendants()
            .find_map(|node| {
                (role(node) == Some("x-translation")
                    && english_language(node)
                    && !node.ancestors().any(|parent| role(parent) == Some("x-bg")))
                .then(|| translated_text(node))
                .flatten()
            })
            .or_else(|| {
                p.attributes()
                    .find(|a| a.name() == "key")
                    .and_then(|a| translations.get(a.value()).cloned())
            });
        let begin = p.attribute("begin").and_then(clock);
        let mut syllables = Vec::new();
        collect(p, &mut syllables);
        // A mixed TTML line can have untimed words before or between
        // spans. Prefer its full text if the timed spans omit any of it.
        let full: String = p
            .descendants()
            .filter(|d| d.is_text() && !d.ancestors().any(|a| matches!(role(a), Some("x-translation" | "x-roman" | "x-bg"))))
            .filter_map(|d| d.text())
            .collect();
        let Some(at) = begin.into_iter().chain(syllables.first().map(|s| s.at)).min() else {
            continue;
        };
        let mut words = words_from(&syllables);
        let mut text = text_of(&words);
        if !text
            .chars()
            .filter(|ch| !ch.is_whitespace())
            .eq(full.chars().filter(|ch| !ch.is_whitespace()))
        {
            text = full.split_whitespace().collect::<Vec<_>>().join(" ");
            words.clear();
        }
        lines.push(Line { at, text, words, english });
    }
    lines.sort_by_key(|l| l.at);
    lines
}

/// QQ Music's karaoke lines (QRC): `[start,length]word(start,length)word(start,length)…`,
/// all in milliseconds.
pub fn parse_qrc(text: &str) -> Vec<Line> {
    let mut lines = Vec::new();
    for raw in text.lines() {
        let raw = raw.trim();
        let Some(rest) = raw.strip_prefix('[') else { continue };
        let Some((head, body)) = rest.split_once(']') else { continue };
        let Some((start, _)) = head.split_once(',') else { continue };
        let Ok(start) = start.trim().parse::<u64>() else { continue };
        let mut syllables = Vec::new();
        let mut text_so_far = String::new();
        let mut rest = body;
        while let Some(open) = rest.find('(') {
            let Some(close) = rest[open..].find(')').map(|c| open + c) else {
                break;
            };
            let stamp = &rest[open + 1..close];
            let mut nums = stamp.split(',').map(|n| n.trim().parse::<u64>());
            match (nums.next(), nums.next()) {
                (Some(Ok(at)), Some(Ok(len))) => {
                    text_so_far.push_str(&rest[..open]);
                    let word = std::mem::take(&mut text_so_far);
                    if !word.trim().is_empty() {
                        syllables.push(Syllable {
                            gap: word.ends_with(' '),
                            text: word.trim().to_string(),
                            at: Duration::from_millis(at),
                            end: Duration::from_millis(at.saturating_add(len)),
                        });
                    } else if let Some(last) = syllables.last_mut() {
                        last.gap = true;
                    }
                }
                // Brackets that are part of the words.
                _ => text_so_far.push_str(&rest[..=close]),
            }
            rest = &rest[close + 1..];
        }
        let words = words_from(&syllables);
        let text = text_of(&words);
        if text.is_empty() {
            continue;
        }
        lines.push(Line {
            at: Duration::from_millis(start),
            text,
            words,
            english: None,
        });
    }
    lines
}

/// Enhanced LRC: `[mm:ss.xx]<mm:ss.xx>word <mm:ss.xx>word …`. A word ends where the next
/// begins; a line's last word where the next line does (or 800 ms on, at the end).
pub fn parse_enhanced_lrc(text: &str) -> Vec<Line> {
    let lines = parse_lrc(text);
    if lines.iter().any(|l| !l.words.is_empty()) {
        lines
    } else {
        vec![]
    }
}

/// A provider's answer, whatever it's wrapped in: JSON objects are unwrapped (refusing one
/// that says it's an error) to the first of the keys sources put lyrics under, and the text
/// is then read as TTML, QQ karaoke, enhanced LRC or plain LRC, as it looks.
pub fn parse_any(raw: &str) -> Vec<Line> {
    fn unwrap(v: &Value) -> Option<String> {
        match v {
            Value::String(s) => match serde_json::from_str::<Value>(s) {
                Ok(inner @ (Value::Object(_) | Value::Array(_))) => unwrap(&inner),
                _ => Some(s.clone()),
            },
            Value::Array(items) => {
                let parts: Vec<String> = items.iter().filter_map(unwrap).collect();
                (!parts.is_empty()).then(|| parts.join("\n"))
            }
            Value::Object(map) => {
                if map.get("isError").and_then(Value::as_bool) == Some(true) || map.get("ok").and_then(Value::as_bool) == Some(false) {
                    return None;
                }
                if map
                    .get("error")
                    .is_some_and(|e| !(e.is_null() || e == &Value::Bool(false) || e.as_str() == Some("")))
                {
                    return None;
                }
                for key in [
                    "ttml",
                    "ttmlContent",
                    "lyrics",
                    "lrc",
                    "content",
                    "text",
                    "syncedLyrics",
                    "lines",
                    "lyric",
                    "data",
                    "result",
                    "response",
                ] {
                    if let Some(found) = map.get(key).and_then(unwrap) {
                        return Some(found);
                    }
                }
                None
            }
            _ => None,
        }
    }
    let text = raw.trim_start_matches('\u{feff}').trim();
    let text = match serde_json::from_str::<Value>(text) {
        Ok(v @ (Value::Object(_) | Value::Array(_))) => match unwrap(&v) {
            Some(t) => t,
            None => return Vec::new(),
        },
        _ => text.to_string(),
    };
    let text = text.replace("&lt;tt", "<tt");
    if text.contains("<tt") {
        return parse_ttml(&text);
    }
    let karaoke = text.lines().any(|l| {
        let l = l.trim();
        l.starts_with('[') && l.split_once(']').is_some_and(|(h, b)| h.contains(',') && b.contains('('))
    });
    if karaoke {
        return parse_qrc(&text);
    }
    if text.contains('<') && text.lines().any(|l| l.contains("]<")) {
        let lines = parse_enhanced_lrc(&text);
        if !lines.is_empty() {
            return lines;
        }
    }
    parse_lrc(&text)
}

// ---- Providers ----------------------------------------------------------------------------

/// lrc.red: Apple's word-timed TTML, found by search (title, artist, its ISRC and length).
pub fn lrc_red(http: &reqwest::blocking::Client, title: &str, artist: &str, secs: u64) -> Option<Timed> {
    let hits = get_json(http, "https://lrc.red/search.json", &[("q", format!("{title} {artist}"))])?;
    let mut best: Option<(f64, String, f64)> = None;
    for hit in hits["hits"].as_array()? {
        let (Some(t), Some(a), Some(isrc), Some(d)) = (
            hit["title"].as_str(),
            hit["artist"].as_str(),
            hit["isrc"].as_str(),
            hit["duration"].as_f64(),
        ) else {
            continue;
        };
        let isrc = isrc.to_uppercase();
        let valid =
            isrc.len() == 12 && isrc.chars().take(2).all(|c| c.is_ascii_uppercase()) && isrc.chars().skip(5).all(|c| c.is_ascii_digit());
        let off = if secs == 0 { 0.0 } else { (d - secs as f64).abs() };
        if !valid || off > 3.0 || !crate::lyrics::matching::same_title(t, title) || !crate::lyrics::same_artist(a, artist) {
            continue;
        }
        if best.as_ref().is_none_or(|(o, _, _)| off < *o) {
            best = Some((off, isrc, d));
        }
    }
    let (_, isrc, length) = best?;
    let ttml = get(http, &format!("https://lrc.red/s/{isrc}.ttml"), &[])?;
    let lines = parse_ttml(&ttml);
    (!lines.is_empty()).then(|| (lines, Duration::try_from_secs_f64(length).ok()))
}

/// BiniLyrics: its index of lrc.red's documents, by title, artist and length.
pub fn bini_lyrics(http: &reqwest::blocking::Client, title: &str, artist: &str, secs: u64) -> Option<Timed> {
    let found = get_json(
        http,
        "https://lyrics-api.binimum.org/",
        &[("track", title.into()), ("artist", artist.into()), ("duration", secs.to_string())],
    )?;
    let (url, length) = found["results"]
        .as_array()?
        .iter()
        .filter_map(|hit| {
            if !crate::lyrics::metadata_matches(hit, title, artist) {
                return None;
            }
            let length = hit["duration"]
                .as_f64()
                .filter(|d| *d > 0.0)
                .and_then(|d| Duration::try_from_secs_f64(d).ok());
            if !crate::lyrics::matching::length_ok(secs, length) {
                return None;
            }
            let url = reqwest::Url::parse(hit["lyricsUrl"].as_str()?).ok()?;
            if url.scheme() != "https"
                || !matches!(
                    url.host_str(),
                    Some("lrc.red" | "lyrics-api.binimum.org" | "lyrics.binimum.org" | "binimum.org")
                )
            {
                return None;
            }
            Some((url, length))
        })
        .min_by_key(|(_, len)| len.map_or(u64::MAX, |l| l.as_secs().abs_diff(secs)))?;
    let lines = parse_ttml(&get(http, url.as_str(), &[])?);
    (!lines.is_empty()).then_some((lines, length))
}

/// BetterLyrics: Apple's TTML inside JSON (`/getLyrics`), or QQ Music's karaoke lines
/// (`/qq/getLyrics`, "Portato").
pub fn better_lyrics(http: &reqwest::blocking::Client, title: &str, artist: &str, secs: u64, qq: bool) -> Option<Timed> {
    let url = if qq {
        "https://lyrics-api.boidu.dev/qq/getLyrics"
    } else {
        "https://lyrics-api.boidu.dev/getLyrics"
    };
    let raw = get(http, url, &[("s", title.into()), ("a", artist.into()), ("d", secs.to_string())])?;
    if let Ok(data) = serde_json::from_str::<Value>(&raw) {
        if !crate::lyrics::metadata_matches(&data["metadata"], title, artist) {
            return None;
        }
    }
    let lines = parse_any(&raw);
    (!lines.is_empty()).then_some((lines, None))
}

/// Unison: community-voted lyrics, TTML or (enhanced) LRC.
pub fn unison(http: &reqwest::blocking::Client, title: &str, artist: &str, secs: u64) -> Option<Timed> {
    let found = get_json(
        http,
        "https://unison.boidu.dev/lyrics",
        &[("song", title.into()), ("artist", artist.into()), ("duration", secs.to_string())],
    )?;
    if found["success"].as_bool() != Some(true) {
        return None;
    }
    let data = &found["data"];
    if !crate::lyrics::metadata_matches(data, title, artist) {
        return None;
    }
    let text = data["lyrics"].as_str()?;
    if data["syncType"].as_str() == Some("plain") {
        return None;
    }
    let lines = if data["format"].as_str() == Some("ttml") {
        parse_ttml(text)
    } else {
        let enhanced = parse_enhanced_lrc(text);
        if enhanced.is_empty() {
            parse_lrc(text)
        } else {
            enhanced
        }
    };
    (!lines.is_empty()).then_some((lines, None))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_english_translation_outside_the_sung_text() {
        let lines = parse_ttml(
            r#"<tt xmlns="http://www.w3.org/ns/ttml"
            xmlns:ttm="http://www.w3.org/ns/ttml#metadata"
            xmlns:itunes="http://music.apple.com/lyric-ttml-internal">
            <head><metadata><translations>
              <translation xml:lang="en-US"><text for="L2">Let’s go</text></translation>
              <translation xml:lang="id"><text for="L2">Ayo</text></translation>
            </translations></metadata></head>
            <body><div>
              <p begin="01.0"><span begin="01.0" end="02.0">夜<span ttm:role="x-translation" xml:lang="en">Night</span></span></p>
              <p begin="02.0" itunes:key="L2">行こう</p>
              <p begin="03.0">空<span ttm:role="x-translation" xml:lang="id">Langit</span></p>
            </div></body></tt>"#,
        );
        assert_eq!(lines.len(), 3);
        assert_eq!(lines[0].words[0].text, "夜");
        assert_eq!(lines[0].english.as_deref(), Some("Night"));
        assert_eq!(lines[1].text, "行こう");
        assert_eq!(lines[1].english.as_deref(), Some("Let’s go"));
        assert_eq!(lines[2].text, "空");
        assert!(lines[2].english.is_none());
    }

    #[test]
    fn mixed_ttml_retains_words_that_have_no_timestamps() {
        let ttml = r#"<tt><body><p begin="00:01.5">On the <span begin="00:02">train</span> home</p></body></tt>"#;
        let lines = parse_ttml(ttml);
        assert_eq!(lines[0].text, "On the train home");
        assert_eq!(lines[0].at, Duration::from_millis(1500));
        assert!(lines[0].words.is_empty());
    }

    #[test]
    fn reads_ttml_words_and_lines() {
        let ttml = r#"<tt xmlns="http://www.w3.org/ns/ttml" xmlns:ttm="http://www.w3.org/ns/ttml#metadata"><body><div>
            <p begin="27.395" end="30.0"><span begin="27.395" end="27.6">I've</span> <span begin="27.7" end="27.9">been</span> <span begin="28.0" end="28.2">try</span><span begin="28.2" end="28.5">ing</span><span ttm:role="x-translation">ignored</span></p>
            <p begin="1:05.20" end="1:07">A whole line</p>
        </div></body></tt>"#;
        let lines = parse_ttml(ttml);
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].text, "I've been trying");
        assert_eq!(lines[0].words.len(), 3);
        assert_eq!(lines[0].words[2].text, "trying");
        assert_eq!(lines[0].at, Duration::from_millis(27_395));
        assert_eq!(lines[1].text, "A whole line");
        assert_eq!(lines[1].at, Duration::from_millis(65_200));
        assert!(lines[1].words.is_empty());
    }

    #[test]
    fn reads_qq_karaoke_and_enhanced_lrc() {
        let qrc = "[1000,2000]夢(1000,300)な(1300,200)ら(1500,200)\n[3000,1500]Hello (3000,500)world(3500,500)";
        let lines = parse_qrc(qrc);
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].text, "夢なら");
        assert_eq!(lines[0].words.len(), 3);
        assert_eq!(lines[1].text, "Hello world");
        assert_eq!(lines[1].words[1].at, Duration::from_millis(3500));

        let lrc = "[00:12.00]<00:12.00>Hello <00:12.50>there\n[00:14.00]<00:14.00>Bye";
        let lines = parse_enhanced_lrc(lrc);
        assert_eq!(lines[0].text, "Hello there");
        assert_eq!(lines[0].words[1].end, Duration::from_secs(14));
        assert_eq!(
            parse_any(r#"{"ttml":"<tt><body><div><p begin=\"1\" end=\"2\">Hi</p></div></body></tt>"}"#)[0].text,
            "Hi"
        );
        assert!(parse_any(r#"{"error":"not found"}"#).is_empty());
    }

    #[test]
    fn matches_recordings() {
        use crate::lyrics::{matching::same_title, same_artist as shared_artist};
        assert!(same_title("Pretender (Official Video) - from X", "Pretender"));
        assert!(!same_title("Blinding Lights (Live)", "Blinding Lights"));
        assert!(shared_artist("Official HIGE DANdism", "Official Hige Dandism"));
        assert!(shared_artist("YOASOBI & Ayase", "YOASOBI"));
        assert!(!shared_artist("José González", "Rie Takahashi"));
    }
}
