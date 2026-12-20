//! Evidence for choosing a recording. Provider order is only a tie breaker.
use super::{Found, Line};
use std::collections::{HashMap, HashSet};
use std::time::Duration;
use unicode_normalization::{char::is_combining_mark, UnicodeNormalization};

fn fold(text: &str) -> String {
    let mut out = String::new();
    let mut latin = false;
    for c in text.nfkd().flat_map(char::to_lowercase) {
        if is_combining_mark(c) {
            if !latin {
                out.push(c);
            }
            continue;
        }
        latin = c.is_ascii_alphabetic();
        if c.is_alphanumeric() {
            out.push(c);
        } else if !matches!(c, '\'' | '’') {
            out.push(' ');
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn credit(artist: &str) -> &str {
    let name = artist.trim();
    for suffix in [" - Topic", "VEVO", " Official"] {
        if let Some((base, end)) = name.split_at_checked(name.len().saturating_sub(suffix.len())) {
            if end.eq_ignore_ascii_case(suffix) && !base.trim().is_empty() {
                return base.trim();
            }
        }
    }
    name
}

pub(super) fn primary_artist(artist: &str) -> String {
    let artist = credit(artist);
    let end = [",", "、", " & ", " / ", " feat.", " ft.", " featuring ", " x ", " with "]
        .into_iter()
        .filter_map(|sep| artist.to_ascii_lowercase().find(sep))
        .min()
        .unwrap_or(artist.len());
    artist[..end].trim().to_owned()
}

fn artist_parts(artist: &str) -> Vec<String> {
    let mut parts = credit(artist).to_lowercase().replace([',', '、', '&', ';', '，', '・'], "\n");
    for sep in [
        " and ",
        " with ",
        " x ",
        " feat. ",
        " feat ",
        " featuring ",
        " ft. ",
        " ft ",
        " / ",
        " vs. ",
    ] {
        parts = parts.replace(sep, "\n");
    }
    parts.lines().map(fold).filter(|s| !s.is_empty()).collect()
}

pub(crate) fn same_artist(left: &str, right: &str) -> bool {
    let (a, b) = (fold(credit(left)), fold(credit(right)));
    if a.is_empty() || b.is_empty() {
        return false;
    }
    if a == b || a.replace(' ', "") == b.replace(' ', "") {
        return true;
    }
    let others = artist_parts(right);
    artist_parts(left).iter().any(|part| others.contains(part))
}

fn video_label(s: &str) -> bool {
    let s = fold(s);
    matches!(
        s.as_str(),
        "hd" | "4k"
            | "mv"
            | "m v"
            | "music video"
            | "official"
            | "audio"
            | "lyrics"
            | "lyric"
            | "lyric video"
            | "lyrics video"
            | "visualizer"
            | "official mv"
            | "official m v"
            | "official audio"
            | "official music video"
            | "official video"
            | "official lyrics"
            | "official lyric video"
            | "official lyrics video"
            | "official visualizer"
            | "provided to youtube"
    ) || ["feat ", "ft ", "featuring ", "from "].iter().any(|part| s.starts_with(part))
}

/// Preserve qualifiers like "live" and "acoustic", even in parentheses.
pub(super) fn query(title: &str, artist: &str) -> (String, String) {
    let mut artist = credit(artist).to_owned();
    let mut title = title.split(" | ").next().unwrap_or(title).trim();
    for separator in [" - ", " – ", " — "] {
        if let Some((prefix, body)) = title.split_once(separator) {
            if same_artist(prefix, &artist) || matches!(fold(&artist).as_str(), "" | "unknown artist" | "various artists") {
                artist = prefix.trim().to_owned();
                title = body.trim();
                break;
            }
        }
    }
    let mut out = String::new();
    let mut group = String::new();
    let mut depth = 0usize;
    for ch in title.chars() {
        if matches!(ch, '(' | '[' | '（' | '【') {
            depth += 1;
        }
        if depth == 0 {
            out.push(ch);
            continue;
        }
        group.push(ch);
        if matches!(ch, ')' | ']' | '）' | '】') {
            depth -= 1;
            if depth == 0 {
                if !video_label(&group) {
                    out.push_str(&group);
                }
                group.clear();
            }
        }
    }
    out.push_str(&group);
    if let Some((base, label)) = out.rsplit_once(" - ") {
        if video_label(label) {
            out = base.to_string();
        }
    }
    let out = out.split_whitespace().collect::<Vec<_>>().join(" ");
    (if out.is_empty() { title.to_owned() } else { out }, artist)
}

fn versions(title: &str) -> Vec<&'static str> {
    const VERSIONS: &[&str] = &[
        "live",
        "remix",
        "mix",
        "acoustic",
        "unplugged",
        "instrumental",
        "karaoke",
        "cappella",
        "acapella",
        "demo",
        "edit",
        "cover",
        "sped",
        "slowed",
        "reverb",
        "nightcore",
        "lofi",
        "orchestral",
        "extended",
        "spedup",
    ];
    let s = fold(title).replace("remixed", "remix");
    VERSIONS
        .iter()
        .copied()
        .filter(|name| s.split_whitespace().any(|part| part == *name))
        .collect()
}

pub(crate) fn same_title(left: &str, right: &str) -> bool {
    if versions(left) != versions(right) {
        return false;
    }
    let compact = |s: &str| fold(s).replace(' ', "");
    let a = compact(left);
    let b = compact(right);
    if a.is_empty() || b.is_empty() {
        return false;
    }
    if a == b {
        return true;
    }
    // Recover transliterations such as "好きでいて - Suki de Ite" and recording
    // details written after a dash. Never drop a genuine subtitle arbitrarily.
    let core = |s: &str| {
        let s = super::clean(s);
        let name = if let Some((name, extra)) = s.split_once(" - ") {
            if !versions(extra).is_empty()
                || video_label(extra)
                || super::east_asian(name) != super::east_asian(extra)
                || fold(extra).contains("remaster")
            {
                name
            } else {
                s.as_str()
            }
        } else {
            s.as_str()
        };
        compact(name)
    };
    let (a, b) = (core(left), core(right));
    !a.is_empty() && a == b
}

pub(crate) fn length_ok(secs: u64, length: Option<Duration>) -> bool {
    if secs == 0 {
        return true;
    }
    length.is_none_or(|l| (secs as f64 - l.as_secs_f64()).abs() <= (secs as f64 * 0.04).clamp(3., 9.))
}

fn tokens(lines: &[Line]) -> HashSet<String> {
    let mut tokens = HashSet::new();
    for line in lines.iter().take(500) {
        let text = fold(&line.text);
        for word in text.split_whitespace().take(64) {
            if super::east_asian(word) {
                let mut letters = word.chars().take(128);
                if let Some(mut prev) = letters.next() {
                    for next in letters {
                        tokens.insert(format!("{prev}{next}"));
                        prev = next;
                    }
                }
            } else if word.chars().count() >= 3 {
                tokens.insert(word.to_owned());
            }
        }
    }
    tokens
}

fn similarity(a: &HashSet<String>, b: &HashSet<String>) -> Option<usize> {
    let n = a.len().min(b.len());
    (n >= 10).then(|| a.intersection(b).count() * 100 / n)
}

// Only independent, unambiguous lines make useful time anchors. Refrains
// repeat and would otherwise match a different verse or even a different cut.
type Anchors = HashMap<String, Option<Duration>>;
fn anchors(hit: &Found) -> Anchors {
    let mut map = Anchors::new();
    if hit.synced {
        for line in hit.lines.iter().take(600) {
            let key = fold(&line.text).replace(' ', "");
            if key.chars().count() >= 5 {
                map.entry(key).and_modify(|old| *old = None).or_insert(Some(line.at));
            }
        }
    }
    map
}
fn clock_vote(a: &Anchors, b: &Anchors) -> i32 {
    let (mut shared, mut near, mut far) = (0, 0, 0);
    for (k, at) in a {
        if let (Some(x), Some(Some(y))) = (at, b.get(k)) {
            let delta = x.abs_diff(*y);
            shared += 1;
            near += i32::from(delta <= Duration::from_millis(1100));
            far += i32::from(delta >= Duration::from_millis(2800));
        }
    }
    if shared < 4 {
        0
    } else if near * 3 >= shared * 2 {
        44
    } else if far * 3 >= shared * 2 {
        -35
    } else {
        0
    }
}

fn east_asian_script(lines: &[Line]) -> bool {
    let (mut wide, mut total) = (0, 0);
    for ch in lines
        .iter()
        .flat_map(|line| line.text.chars())
        .filter(|c| c.is_alphabetic())
        .take(768)
    {
        total += 1;
        wide += usize::from(matches!(ch as u32,0x3040..=0x30ff|0x3400..=0x9fff|0xac00..=0xd7af));
    }
    total > 0 && wide * 3 >= total
}

pub(crate) fn rank(items: &mut Vec<Found>, secs: u64) {
    let signatures: Vec<_> = items.iter().map(|r| tokens(&r.lines)).collect();
    let clocks: Vec<_> = items.iter().map(anchors).collect();
    let scripts: Vec<_> = items.iter().map(|hit| east_asian_script(&hit.lines)).collect();
    let official = items.iter().position(|r| r.source == "YouTube Music");
    let score = |i: usize, r: &Found| {
        let mut value = if r.synced { 1000 } else { 0 };
        if r.source == "YouTube Music" {
            value += 160;
        }
        if matches!(r.source, "LRCLIB" | "lrc.red" | "KuGou") {
            value += 28;
        }
        if secs > 0 {
            if let Some(length) = r.length {
                let error = length.abs_diff(Duration::from_secs(secs)).as_secs_f32();
                value += 60 - (error * 14.) as i32;
            }
            let end = r.lines.iter().rev().find(|l| !l.text.is_empty()).map_or(0, |l| l.at.as_secs());
            value += ((end as f32 / secs as f32).min(1.) * 55.) as i32;
            if r.synced && secs >= 60 && end < secs / 2 {
                value -= 110;
            }
        }
        if r.synced {
            let votes = clocks
                .iter()
                .enumerate()
                .filter(|(n, _)| *n != i)
                .map(|(_, other)| clock_vote(&clocks[i], other))
                .sum::<i32>();
            value += votes.clamp(-115, 145);
        }
        let count = r.lines.iter().filter(|l| !l.text.is_empty()).count();
        let precise = r.lines.iter().filter(|l| l.words.len() >= 2).count();
        value += count.min(32) as i32;
        if precise * 2 >= count && count > 0 {
            value += 42;
        }
        let votes = signatures
            .iter()
            .enumerate()
            .filter(|(j, other)| *j != i && similarity(&signatures[i], other).is_some_and(|n| n >= 60))
            .count();
        value += votes.min(3) as i32 * 26;
        if let Some(reference) = official.filter(|n| *n != i) {
            if let Some(agreement) = similarity(&signatures[i], &signatures[reference]) {
                // A romanized Japanese or Korean transcription shares few
                // tokens with the original. No overlap is not evidence of the
                // wrong recording when the scripts themselves differ.
                if scripts[i] != scripts[reference] {
                    return Some(value);
                }
                if agreement < 17 {
                    return None;
                }
                value += agreement as i32 * 2;
                if signatures[i].len() * 2 < signatures[reference].len() {
                    value -= 150;
                }
            }
        }
        Some(value)
    };
    let mut scored: Vec<_> = std::mem::take(items)
        .into_iter()
        .enumerate()
        .filter_map(|(i, r)| Some((score(i, &r)?, r)))
        .collect();
    scored.sort_by_key(|(s, _)| std::cmp::Reverse(*s));
    items.extend(scored.into_iter().map(|(_, r)| r));
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn requires_a_real_credit_not_a_shared_word() {
        assert!(same_artist("Beyoncé - Topic", "Beyonce"));
        assert!(same_artist("Shiki-TMNS & PiNKII", "PiNKII"));
        assert!(same_artist("A.R. Rahman", "AR Rahman"));
        assert!(!same_artist("The Weeknd", "The Beatles"));
        assert!(!same_artist("Lana Del Rey", "Lana"));
        assert!(!same_artist("IU", "MIU"));
    }
    #[test]
    fn preserves_the_recording_version() {
        let (song, artist) = query("ILLIT - Magnetic (Live) [Official Video]", "ILLIT - Topic");
        assert_eq!((song.as_str(), artist.as_str()), ("Magnetic (Live)", "ILLIT"));
        assert!(!same_title(&song, "Magnetic"));
        assert!(!same_title("Magnetic (Sped Up)", "Magnetic (Acoustic)"));
        assert!(!same_title("Song - Part Two", "Song"));
        assert!(same_title("好きでいて - Suki de Ite", "好きでいて"));
        assert!(same_title("Hold Me (feat. Kei)", "Hold Me"));
        assert!(!length_ok(180, Some(Duration::from_secs(191))));
        assert!(length_ok(0, Some(Duration::from_secs(191))));
    }
    #[test]
    fn clock_outlier_and_repeated_choruses_do_not_win() {
        let make = |source, lag: u64| Found {
            source,
            length: None,
            synced: true,
            lines: (0_u64..12)
                .map(|i| {
                    Line::new(
                        Duration::from_secs(5 + i * 7 + lag),
                        if i % 3 == 0 { "Refrain".into() } else { format!("Line number {i}") },
                    )
                })
                .collect(),
        };
        let mut hits = vec![make("LRCLIB", 6), make("BetterLyrics", 0), make("KuGou", 0)];
        assert_eq!(anchors(&hits[0]).get("refrain"), Some(&None));
        rank(&mut hits, 100);
        assert_eq!(hits.last().unwrap().source, "LRCLIB");
    }
    #[test]
    fn romanization_is_not_a_lyric_mismatch() {
        let mut hits = vec![
            Found {
                source: "YouTube Music",
                synced: false,
                length: None,
                lines: vec![Line::new(Duration::ZERO, "あいうえおかきくけこさしすせそたちつてと".into())],
            },
            Found {
                source: "LRCLIB",
                synced: true,
                length: None,
                lines: vec![Line::new(
                    Duration::ZERO,
                    "first second third fourth fifth sixth seventh eighth ninth tenth eleventh".into(),
                )],
            },
        ];
        rank(&mut hits, 90);
        assert_eq!(hits.len(), 2);
    }
    #[test]
    fn official_text_overrules_unrelated_word_timestamps() {
        fn result(source: &'static str, s: &str, synced: bool) -> Found {
            let lines = s
                .split_whitespace()
                .enumerate()
                .map(|(i, word)| Line::new(Duration::from_secs(i as u64 * 5), word.to_owned()))
                .collect();
            Found {
                source,
                lines,
                synced,
                length: None,
            }
        }
        let real = "lakes lanterns kites copper clocks blankets meadows glass sand clear blue purple stairs papers pencils";
        let mut hits = vec![
            result(
                "BetterLyrics",
                "dog cat bird mouse rabbit cow horse fish fox lamb kangaroo elephant shark",
                true,
            ),
            result("YouTube Music", real, false),
            result("LRCLIB", real, true),
        ];
        rank(&mut hits, 90);
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].source, "LRCLIB");
        assert_eq!(hits[1].source, "YouTube Music");
    }
}
