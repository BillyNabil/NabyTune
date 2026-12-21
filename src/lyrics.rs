//! Collect and compare candidates for the recording being played.
//! A partial response never outvotes a better match just by arriving first.

#[path = "lyric_match.rs"]
pub(crate) mod matching;
pub(crate) use matching::same_artist;

use std::time::Duration;

use anyhow::Result;
use base64::Engine as _;
use serde_json::Value;

#[derive(Clone, Debug)]
pub struct Line {
    pub at: Duration,
    /// Empty for an instrumental gap.
    pub text: String,
    /// Each word's own timing, where the source has it (LyricsPlus); empty for whole lines.
    pub words: Vec<Word>,
    pub english: Option<String>,
}

impl Line {
    pub fn new(at: Duration, text: String) -> Self {
        Self {
            at,
            text,
            words: Vec::new(),
            english: None,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Word {
    pub text: String,
    pub at: Duration,
    pub end: Duration,
    /// A space follows it. Japanese and Chinese run on without one.
    pub gap: bool,
}

/// Whether lyrics carry real timings for a song `secs` long. Sources answer with fakes:
/// every line at 0:00 (Apple Music's unsynced text, through LyricsPlus), or plain text
/// stamped one second apart (an LRCLIB upload), which would race through the song's first
/// half-minute.
pub fn timed(lines: &[Line], secs: u64) -> bool {
    let sung: Vec<Duration> = lines.iter().filter(|l| !l.text.is_empty()).map(|l| l.at).collect();
    if sung.windows(2).any(|pair| pair[0] > pair[1])
        || sung
            .last()
            .is_some_and(|at| at.as_secs() > 86_400 || (secs > 0 && at.as_secs() > secs.saturating_add(2)))
    {
        return false;
    }
    let mut distinct = sung.clone();
    distinct.dedup();
    if sung.len() < 2 || distinct.len() * 2 < sung.len() || sung.last().is_none_or(|t| *t <= Duration::from_secs(1)) {
        return false;
    }
    // Stamped at an even step: a counter, not timings.
    let steps: Vec<Duration> = distinct.windows(2).map(|w| w[1] - w[0]).collect();
    if steps.len() >= 8
        && steps[0] <= Duration::from_millis(1500)
        && steps.iter().all(|s| s.abs_diff(steps[0]) <= Duration::from_millis(20))
    {
        return false;
    }
    // Lines that all fit in a sliver of the song.
    let span = (*distinct.last().unwrap() - distinct[0]).as_secs_f64();
    !(secs >= 60 && sung.len() >= 8 && span < secs as f64 * 0.3)
}

/// Lyrics as found: their lines, whether they're timed, who had them, and how long the
/// recording they were timed to is (when the source says).
#[derive(Clone, Debug)]
pub struct Found {
    pub lines: Vec<Line>,
    pub synced: bool,
    pub source: &'static str,
    pub length: Option<Duration>,
}

/// Lines and the length of the recording they're timed to, as a source answers.
type Timed = (Vec<Line>, Option<Duration>);

/// A length in seconds (LRCLIB's 215.0, KuGou's 215), when there is one.
fn seconds(v: &Value) -> Option<Duration> {
    v.as_f64().filter(|s| *s > 0.0).and_then(|v| Duration::try_from_secs_f64(v).ok())
}

/// "3:21.570" (LyricsPlus's totalDuration) as a length.
fn clock_length(text: &str) -> Option<Duration> {
    let (m, s) = text.split_once(':')?;
    Duration::try_from_secs_f64(m.trim().parse::<f64>().ok()? * 60.0 + s.trim().parse::<f64>().ok()?).ok()
}

const AGENT: &str = "NabyTune (https://github.com/BillyNabil/NabyTune)";
/// LyricsPlus's mirrors, all asked at once (the first good answer wins).
const LYRICSPLUS_MIRRORS: [&str; 6] = [
    "https://lyricsplus.prjktla.my.id",
    "https://lyricsplus.atomix.one",
    "https://lyricsplus.binimum.org",
    "https://lyricsplus.prjktla.workers.dev",
    "https://lyricsplus-seven.vercel.app",
    "https://lyrics-plus-backend.vercel.app",
];

/// "(feat. …)", "(Official Video)", "[…]" and the like, which lyric databases' titles don't carry.
pub(crate) fn clean(s: &str) -> String {
    let mut out = String::new();
    let mut depth = 0;
    for c in s.chars() {
        match c {
            '(' | '[' | '（' | '【' => depth += 1,
            ')' | ']' | '）' | '】' => depth = (depth - 1).max(0),
            _ if depth == 0 => out.push(c),
            _ => {}
        }
    }
    let out = out
        .split(" | ")
        .next()
        .unwrap_or("")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if out.is_empty() {
        s.trim().to_string()
    } else {
        out
    }
}

/// LRC's positive offset advances the display. Apply it once to both the
/// line and the word clocks, even when the tag is at the bottom of the file.
fn offset_ms(lrc: &str) -> i64 {
    lrc.lines()
        .find_map(|raw| {
            let (name, value) = raw
                .trim()
                .trim_start_matches('\u{feff}')
                .strip_prefix('[')?
                .strip_suffix(']')?
                .split_once(':')?;
            if !name.trim().eq_ignore_ascii_case("offset") {
                return None;
            }
            value.trim().parse::<i64>().ok().filter(|v| v.unsigned_abs() <= 3_600_000)
        })
        .unwrap_or(0)
}

fn stamp_ms(stamp: &str) -> Option<i64> {
    let (m, s) = stamp.trim().split_once(':')?;
    let m = m.trim().parse::<u32>().ok()?;
    let s = s.trim().replace([',', ':'], ".").parse::<f64>().ok()?;
    (m < 1440 && (0.0..60.0).contains(&s)).then(|| i64::from(m) * 60_000 + (s * 1000.).round() as i64)
}

fn shifted(ms: i64) -> Duration {
    Duration::from_millis(ms.max(0) as u64)
}

fn lrc_line(body: &str, stamp: i64, first: i64, offset: i64) -> Line {
    let at = shifted(stamp - offset);
    let mut raw = body.trim().split('<');
    let prefix = raw.next().unwrap_or_default();
    let mut text = prefix.to_owned();
    let mut parts = Vec::new();
    for field in raw {
        if let Some((start, word)) = field.split_once('>').and_then(|(s, w)| Some((stamp_ms(s)?, w))) {
            if parts.is_empty() && !prefix.trim().is_empty() {
                parts.push((at, prefix));
            }
            parts.push((shifted(start + stamp - first - offset), word));
            text.push_str(word);
        } else {
            text.push('<');
            text.push_str(field);
        }
    }
    let mut line = Line::new(at, text.trim().to_owned());
    if !parts.is_empty() && parts.windows(2).all(|pair| pair[0].0 <= pair[1].0) {
        let syllables: Vec<_> = parts
            .iter()
            .enumerate()
            .filter(|(_, (_, word))| !word.trim().is_empty())
            .map(|(i, (wat, word))| crate::lyrics_sources::Syllable {
                text: word.trim().to_owned(),
                at: *wat,
                end: parts.get(i + 1).map_or(*wat, |p| p.0),
                gap: word.ends_with(char::is_whitespace) || parts.get(i + 1).is_some_and(|p| p.1.starts_with(char::is_whitespace)),
            })
            .collect();
        line.words = crate::lyrics_sources::words_from(&syllables);
    }
    line
}

/// Read standard and enhanced LRC in one pass so a plain line within a
/// word-timed song isn't lost. Multiple stamps repeat their words too.
pub fn parse_lrc(lrc: &str) -> Vec<Line> {
    let offset = offset_ms(lrc);
    let mut lines = Vec::new();
    for raw in lrc.lines() {
        let mut rest = raw.trim().trim_start_matches('\u{feff}');
        let mut stamps = Vec::new();
        while let Some((stamp, body)) = rest.strip_prefix('[').and_then(|s| s.split_once(']')) {
            if let Some(ms) = stamp_ms(stamp) {
                stamps.push(ms);
            } else if !stamps.is_empty() {
                break;
            }
            rest = body.trim_start();
        }
        if let Some(first) = stamps.first().copied() {
            if stamps.len() > 128 || lines.len() + stamps.len() > 10_000 || rest.len() > 16_384 {
                return vec![];
            }
            for stamp in stamps {
                lines.push(lrc_line(rest, stamp, first, offset));
            }
        }
    }
    lines.sort_by_key(|l| l.at);
    lines.dedup_by(|b, a| a.text.is_empty() && b.text.is_empty());
    for i in 0..lines.len() {
        let next = lines.get(i + 1).map(|l| l.at);
        if let Some(w) = lines[i].words.last_mut().filter(|w| w.end <= w.at) {
            w.end = next.filter(|d| *d > w.at).unwrap_or(w.at + Duration::from_millis(800));
        }
    }
    lines
}

pub fn from_lrc(path: &std::path::Path) -> Option<Found> {
    use std::io::Read;
    let ext = path.extension()?.to_str()?;
    if !["lrc", "ttml"].iter().any(|fmt| ext.eq_ignore_ascii_case(fmt)) {
        return None;
    }
    const MAX: u64 = 1024 * 1024;
    let mut bytes = Vec::new();
    std::fs::File::open(path).ok()?.take(MAX + 1).read_to_end(&mut bytes).ok()?;
    if bytes.len() as u64 > MAX {
        return None;
    }
    let text = if bytes.starts_with(&[0xff, 0xfe]) || bytes.starts_with(&[0xfe, 0xff]) {
        if bytes.len() % 2 != 0 {
            return None;
        }
        let u: Vec<_> = bytes[2..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|b| {
                if bytes[0] == 0xff {
                    u16::from_le_bytes([b[0], b[1]])
                } else {
                    u16::from_be_bytes([b[0], b[1]])
                }
            })
            .collect();
        String::from_utf16(&u).ok()?
    } else {
        String::from_utf8(bytes).ok()?
    };
    let mut lines = if ext.eq_ignore_ascii_case("ttml") {
        crate::lyrics_sources::parse_ttml(&text)
    } else {
        parse_lrc(&text)
    };
    if !lines.iter().any(|l| !l.text.is_empty()) || lines.len() > 10000 {
        return None;
    }
    let synced = timed(&lines, 0) || (lines.len() == 1 && lines[0].at > Duration::ZERO);
    if synced {
        lines = one_per_time(lines);
        validate_words(&mut lines, 0);
    }
    Some(Found {
        lines,
        source: if ext.eq_ignore_ascii_case("ttml") { "TTML" } else { "LRC" },
        length: None,
        synced,
    })
}

// Each provider runs as one task in a bounded pool. A response without lyrics
// (including 404) is distinct from every request failing or timing out.
thread_local! { static ANSWERED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) }; }

pub(crate) fn response_received() {
    ANSWERED.set(true);
}

type Job = Box<dyn FnOnce() + Send + 'static>;
fn providers() -> &'static std::sync::mpsc::SyncSender<Job> {
    static POOL: std::sync::OnceLock<std::sync::mpsc::SyncSender<Job>> = std::sync::OnceLock::new();
    POOL.get_or_init(|| {
        let (tx, rx) = std::sync::mpsc::sync_channel::<Job>(24);
        let rx = std::sync::Arc::new(std::sync::Mutex::new(rx));
        for n in 0..6 {
            let reader = rx.clone();
            let _ = std::thread::Builder::new().name(format!("lyrics-{n}")).spawn(move || loop {
                let job = reader.lock().unwrap_or_else(|e| e.into_inner()).recv();
                let Ok(job) = job else { break };
                let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(job));
            });
        }
        tx
    })
}

fn get_json(http: &reqwest::blocking::Client, url: &str, query: &[(&str, String)], timeout: Duration) -> Result<Value> {
    let response = http.get(url).query(query).header("user-agent", AGENT).timeout(timeout).send()?;
    if response.status().is_success() || response.status().as_u16() == 404 {
        response_received();
    }
    if response.status().as_u16() == 404 {
        return Ok(Value::Null);
    }
    let text = read_response(response.error_for_status()?).ok_or_else(|| anyhow::anyhow!("Invalid or oversized lyric response"))?;
    Ok(serde_json::from_str(&text)?)
}

pub(crate) fn read_response(response: reqwest::blocking::Response) -> Option<String> {
    use std::io::Read;
    const CAP: u64 = 2 * 1024 * 1024;
    if response.content_length().is_some_and(|len| len > CAP) {
        return None;
    }
    let mut bytes = Vec::new();
    response.take(CAP + 1).read_to_end(&mut bytes).ok()?;
    if bytes.len() as u64 > CAP {
        return None;
    }
    Some(String::from_utf8(bytes).ok()?.trim_start_matches('\u{feff}').to_owned())
}

fn library_hits(hits: &Value, title: &str, artist: &str, secs: u64) -> Option<Timed> {
    let tracks = hits.as_array().map(Vec::as_slice).unwrap_or_else(|| std::slice::from_ref(hits));
    let mut best = None;
    let mut best_score = i32::MIN;
    for h in tracks.iter().take(30) {
        if h["instrumental"].as_bool() == Some(true) {
            continue;
        }
        let (Some(name), Some(by)) = (h["trackName"].as_str().or_else(|| h["name"].as_str()), h["artistName"].as_str()) else {
            continue;
        };
        if !matching::same_title(title, name) || !same_artist(artist, by) {
            continue;
        }
        let length = seconds(&h["duration"]);
        if !matching::length_ok(secs, length) {
            continue;
        }
        let mut lines = h["syncedLyrics"].as_str().map(parse_lrc).unwrap_or_default();
        let synced = timed(&lines, secs);
        if !synced {
            if let Some(plain) = h["plainLyrics"].as_str().filter(|s| !s.trim().is_empty()) {
                lines = plain
                    .lines()
                    .map(str::trim)
                    .filter(|l| !l.is_empty())
                    .take(10001)
                    .map(|l| Line::new(Duration::ZERO, l.to_string()))
                    .collect();
            }
        }
        if lines.is_empty() || lines.len() > 10_000 {
            continue;
        }
        let error = length.filter(|_| secs > 0).map_or(0., |d| (d.as_secs_f64() - secs as f64).abs());
        let primary = same_artist(&matching::primary_artist(artist), &matching::primary_artist(by));
        let score = i32::from(synced) * 1000
            + i32::from(primary) * 70
            + i32::from(name.eq_ignore_ascii_case(title)) * 10
            + lines.len().min(24) as i32
            - (error * 15.) as i32;
        if score > best_score {
            best = Some((lines, length));
            best_score = score;
        }
    }
    best
}

fn lrclib(http: &reqwest::blocking::Client, title: &str, artist: &str, secs: u64) -> Option<Timed> {
    let deadline = std::time::Instant::now() + Duration::from_secs(8);
    let mut fields = vec![("track_name", title.to_owned()), ("artist_name", artist.to_owned())];
    if (1..=3600).contains(&secs) {
        fields.push(("duration", secs.to_string()));
    }
    let mut queries = vec![
        ("get", fields),
        (
            "search",
            vec![("track_name", title.to_owned()), ("artist_name", matching::primary_artist(artist))],
        ),
    ];
    let short = title.split_once(" - ").map_or(title, |p| p.0).trim();
    queries.push(("search", vec![("q", format!("{short} {}", matching::primary_artist(artist)))]));
    if short != title || matching::primary_artist(artist) != artist {
        queries.push(("search", vec![("track_name", short.to_string())]));
    }
    let mut fallback = None;
    for (method, q) in queries {
        let wait = deadline.saturating_duration_since(std::time::Instant::now());
        if wait.is_zero() {
            break;
        }
        let Ok(hits) = get_json(
            http,
            &format!("https://lrclib.net/api/{method}"),
            &q,
            wait.min(Duration::from_secs(3)),
        ) else {
            continue;
        };
        if let Some(hit) = library_hits(&hits, title, artist, secs) {
            if timed(&hit.0, secs) {
                return Some(hit);
            }
            if fallback.is_none() {
                fallback = Some(hit);
            }
        }
    }
    fallback
}

/// Syllables ("I've ", "been ", or "jus", "ti", "fy ") into words: a syllable ending in a
/// space closes its word. Japanese and Chinese have no spaces to go by, so each of their
/// syllables stays its own unit and lights on its own. Times in milliseconds.
fn words_of(syllables: &[Value]) -> Vec<Word> {
    let ms = |v: f64| Duration::try_from_secs_f64(v / 1000.0).unwrap_or_default();
    let mut words: Vec<Word> = Vec::new();
    let mut open = false;
    for s in syllables {
        let (Some(text), Some(time)) = (s["text"].as_str(), s["time"].as_f64()) else {
            continue;
        };
        let end = ms(time + s["duration"].as_f64().unwrap_or(0.0));
        let gap = text.ends_with(char::is_whitespace);
        let unspaced = text.chars().any(|c| (c as u32) >= 0x2E80);
        match words.last_mut() {
            Some(word) if open && !unspaced => {
                word.text.push_str(text.trim_end());
                word.end = end;
                word.gap = gap;
            }
            _ => words.push(Word {
                text: text.trim().to_string(),
                at: ms(time),
                end,
                gap,
            }),
        }
        open = !gap && !unspaced;
    }
    words.retain(|w| !w.text.is_empty());
    words
}

/// LyricsPlus: lines with syllable timings; the line starts at its first syllable. Every
/// mirror is asked at once and the first to answer with lines wins.
fn lyricsplus(http: &reqwest::blocking::Client, title: &str, artist: &str, secs: u64) -> Option<Timed> {
    // Limit mirror fan-out, including on a slow network.
    let deadline = std::time::Instant::now() + Duration::from_secs(7);
    for host in LYRICSPLUS_MIRRORS {
        let wait = deadline.saturating_duration_since(std::time::Instant::now());
        if wait.is_zero() {
            break;
        }
        let response = get_json(
            http,
            &format!("{host}/v2/lyrics/get"),
            &[
                ("title", title.to_owned()),
                ("artist", artist.to_owned()),
                ("duration", secs.to_string()),
            ],
            wait.min(Duration::from_secs(3)),
        );
        if let Some(answer) = response.ok().and_then(|body| {
            if !metadata_matches(&body["metadata"], title, artist) {
                return None;
            }
            lyricsplus_lines(&body)
        }) {
            return Some(answer);
        }
    }
    None
}

pub(crate) fn metadata_matches(value: &Value, title: &str, artist: &str) -> bool {
    let label = |keys: &[&str]| {
        keys.iter()
            .find_map(|key| value[*key].as_str().map(str::trim).filter(|s| !s.is_empty()))
    };
    label(&["title", "track", "trackName", "songName", "song"]).is_none_or(|s| matching::same_title(s, title))
        && label(&["artist", "artistName", "singer"]).is_none_or(|s| same_artist(s, artist))
}

fn lyricsplus_lines(body: &Value) -> Option<Timed> {
    let mut lines: Vec<Line> = body["lyrics"]
        .as_array()?
        .iter()
        .filter_map(|l| {
            let time = l["time"].as_f64()?;
            let syllables: String = l["syllabus"]
                .as_array()
                .map(|s| s.iter().filter_map(|x| x["text"].as_str()).collect())
                .unwrap_or_default();
            let text = if syllables.trim().is_empty() {
                l["text"].as_str().unwrap_or("").to_string()
            } else {
                syllables
            };
            let start = l["syllabus"][0]["time"].as_f64().map_or(time, |s| s.min(time));
            let words = l["syllabus"].as_array().map(|s| words_of(s)).unwrap_or_default();
            Some(Line {
                at: Duration::try_from_secs_f64(start.max(0.0) / 1000.0).ok()?,
                text: text.split_whitespace().collect::<Vec<_>>().join(" "),
                words,
                english: None,
            })
        })
        .collect();
    lines.sort_by_key(|l| l.at);
    lines
        .iter()
        .any(|l| !l.text.is_empty())
        .then(|| (lines, body["metadata"]["totalDuration"].as_str().and_then(clock_length)))
}

/// KuGou opens and closes its files with credit lines ("作词: …") stamped like lyrics.
fn strip_kugou_credits(lrc: &str) -> String {
    let stamped: Vec<&str> = lrc
        .lines()
        .filter(|l| l.len() > 10 && l.starts_with('[') && l.as_bytes().get(3) == Some(&b':'))
        .collect();
    let credit = |l: &str| l.split_once(']').is_some_and(|(_, rest)| rest.contains(':') || rest.contains('：'));
    // Each end is searched only within its own half, so a short file's closing credits
    // aren't taken for opening ones (which would drop every line in between).
    let head = stamped
        .iter()
        .take(30.min(stamped.len() / 2))
        .rposition(|l| credit(l))
        .map_or(0, |i| i + 1);
    let body = &stamped[head.min(stamped.len())..];
    let tail = body
        .iter()
        .rev()
        .take(30.min(body.len() / 2))
        .position(|l| credit(l))
        .map_or(0, |i| i + 1);
    body[..body.len() - tail.min(body.len())].join("\n")
}

fn kugou(http: &reqwest::blocking::Client, title: &str, artist: &str, secs: u64) -> Option<Timed> {
    let t = Duration::from_secs(8);
    let keyword = format!("{title} - {artist}");
    let songs = get_json(
        http,
        "https://mobileservice.kugou.com/api/v3/search/song",
        &[
            ("version", "9108".into()),
            ("plat", "0".into()),
            ("pagesize", "8".into()),
            ("showtype", "0".into()),
            ("keyword", keyword.clone()),
        ],
        t,
    )
    .ok()?;
    let mut hashes: Vec<(u64, String)> = songs["data"]["info"]
        .as_array()
        .map(|info| {
            info.iter()
                .filter_map(|s| {
                    let duration = s["duration"].as_u64()?;
                    let hash = s["hash"].as_str()?;
                    let off = duration.abs_diff(secs);
                    // The right song, not just the right title: the artist has to match too.
                    let singer = s["singername"].as_str().unwrap_or("");
                    (matching::length_ok(secs, Some(Duration::from_secs(duration)))
                        && same_artist(singer, artist)
                        && s["songname"].as_str().is_none_or(|t| matching::same_title(t, title)))
                    .then(|| (off, hash.to_string()))
                })
                .collect()
        })
        .unwrap_or_default();
    hashes.sort();
    let search = |query: &[(&str, String)]| -> Option<(String, String, Option<Duration>)> {
        let found = get_json(http, "https://lyrics.kugou.com/search", query, t).ok()?;
        found["candidates"].as_array()?.iter().take(12).find_map(|c| {
            if !metadata_matches(c, title, artist) || c["singer"].as_str().is_none() {
                return None;
            }
            let length = c["duration"]
                .as_f64()
                .filter(|ms| *ms > 0.)
                .and_then(|ms| Duration::try_from_secs_f64(ms / 1000.).ok());
            if !matching::length_ok(secs, length) {
                return None;
            }
            Some((c["id"].as_str()?.to_string(), c["accesskey"].as_str()?.to_string(), length))
        })
    };
    let base = || vec![("ver", "1".to_string()), ("man", "yes".to_string()), ("client", "pc".to_string())];
    let candidate = hashes
        .iter()
        .take(2)
        .find_map(|(_, hash)| search(&[base(), vec![("hash", hash.clone())]].concat()))
        .or_else(|| {
            search(
                &[
                    base(),
                    vec![("keyword", keyword.clone()), ("duration", secs.saturating_mul(1000).to_string())],
                ]
                .concat(),
            )
        })?;
    let download = get_json(
        http,
        "https://lyrics.kugou.com/download",
        &[
            ("fmt", "lrc".into()),
            ("charset", "utf8".into()),
            ("client", "pc".into()),
            ("ver", "1".into()),
            ("id", candidate.0),
            ("accesskey", candidate.1),
        ],
        t,
    )
    .ok()?;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(download["content"].as_str()?)
        .ok()?;
    let lrc = strip_kugou_credits(&String::from_utf8_lossy(&bytes));
    let lines = parse_lrc(&lrc);
    // "纯音乐，请欣赏": KuGou's notice for an instrumental, not lyrics.
    if lines
        .iter()
        .all(|l| l.text.is_empty() || (l.text.contains("纯音乐") && l.text.contains("欣赏")))
    {
        return None;
    }
    Some((lines, candidate.2))
}

/// Compare providers that finish inside a bounded window. Once we have a
/// credible timed version, allow another source a short chance to improve it.
#[allow(dead_code)] // CLI examples only need the best results.
pub fn fetch(http: &reqwest::blocking::Client, title: &str, artist: &str, length: Duration) -> Vec<Found> {
    fetch_status(http, title, artist, length).0
}

pub fn fetch_status(http: &reqwest::blocking::Client, title: &str, artist: &str, length: Duration) -> (Vec<Found>, bool) {
    let (title, artist) = matching::query(title, artist);
    if title.is_empty() || artist.is_empty() || artist.eq_ignore_ascii_case("Unknown artist") {
        return (Vec::new(), false);
    }
    let secs = length.as_secs();
    type Ask = fn(&reqwest::blocking::Client, &str, &str, u64) -> Option<Timed>;
    const ASK: [(&str, Ask); 8] = [
        ("LRCLIB", lrclib),
        ("lrc.red", crate::lyrics_sources::lrc_red),
        ("BiniLyrics", crate::lyrics_sources::bini_lyrics),
        ("BetterLyrics", |h, t, a, s| crate::lyrics_sources::better_lyrics(h, t, a, s, false)),
        ("BetterLyrics Portato", |h, t, a, s| {
            crate::lyrics_sources::better_lyrics(h, t, a, s, true)
        }),
        ("LyricsPlus", lyricsplus),
        ("Unison", crate::lyrics_sources::unison),
        ("KuGou", kugou),
    ];
    let (tx, rx) = std::sync::mpsc::channel();
    // Drop queued jobs when the caller finishes collecting candidates.
    let active = std::sync::Arc::new(());
    let mut answered = false;
    for (i, (_, ask)) in ASK.iter().enumerate() {
        let (tx, http, title, artist, ask) = (tx.clone(), http.clone(), title.clone(), artist.clone(), *ask);
        let ticket = std::sync::Arc::downgrade(&active);
        let _ = providers().try_send(Box::new(move || {
            if ticket.strong_count() == 0 {
                return;
            }
            ANSWERED.set(false);
            let found = ask(&http, &title, &artist, secs);
            let _ = tx.send((i, found, ANSWERED.get()));
        }));
    }
    drop(tx);
    let mut answers = vec![None; ASK.len()];
    let mut deadline = std::time::Instant::now() + Duration::from_secs(10);
    while let Ok((i, hit, reached)) = rx.recv_timeout(deadline.saturating_duration_since(std::time::Instant::now())) {
        answered |= reached;
        let Some(found) = hit.and_then(|(lines, len)| candidate(ASK[i].0, lines, len, secs)) else {
            continue;
        };
        if found.synced && found.lines.len() >= 6 && (found.length.is_some() || i == 0) {
            deadline = deadline.min(std::time::Instant::now() + Duration::from_millis(1500));
        }
        answers[i] = Some(found);
    }
    let mut found: Vec<_> = answers.into_iter().flatten().collect();
    matching::rank(&mut found, secs);
    (found, !answered)
}

/// A partial or misaligned word stream must never replace a complete line.
/// Keep the line timing and fall back to line highlighting for just that row.
fn validate_words(lines: &mut [Line], secs: u64) {
    let allowance = Duration::from_secs(2);
    for index in 0..lines.len() {
        let next = lines.get(index + 1).map(|line| line.at);
        let line = &mut lines[index];
        if line.words.is_empty() {
            continue;
        }
        let complete = line.text.chars().filter(|c| !c.is_whitespace()).eq(line
            .words
            .iter()
            .flat_map(|w| w.text.chars())
            .filter(|c| !c.is_whitespace()));
        let invalid = !complete
            || line.words.windows(2).any(|p| p[0].at > p[1].at)
            || line.words.iter().any(|w| {
                w.end < w.at
                    || w.at.saturating_add(allowance) < line.at
                    || w.end.as_secs() > 86400
                    || next.is_some_and(|boundary| w.at > boundary.saturating_add(allowance))
                    || (secs > 0 && w.at.as_secs() > secs.saturating_add(2))
            });
        if invalid {
            line.words.clear();
        }
    }
}

pub(crate) fn candidate(source: &'static str, mut lines: Vec<Line>, length: Option<Duration>, secs: u64) -> Option<Found> {
    if !matching::length_ok(secs, length) || lines.is_empty() || lines.len() > 10_000 || !lines.iter().any(|l| !l.text.trim().is_empty()) {
        return None;
    }
    if lines.iter().any(|l| l.at.as_secs() > 86400 || l.text.len() > 16384) {
        return None;
    }
    lines.sort_by_key(|line| line.at);
    let synced = timed(&lines, secs);
    if synced {
        lines = one_per_time(lines);
        validate_words(&mut lines, secs);
    } else {
        // Only keep an untimed alternative when the provider checked the
        // recording, since there is no usable timeline for cross-checking.
        if !matches!(source, "LRCLIB" | "lrc.red" | "KuGou" | "YouTube Music") {
            return None;
        }
        lines.retain(|l| !l.text.trim().is_empty());
        for l in &mut lines {
            l.at = Duration::ZERO;
            l.words.clear();
        }
    }
    Some(Found {
        source,
        lines,
        synced,
        length,
    })
}

/// Japanese, Chinese or Korean letters in it.
fn east_asian(text: &str) -> bool {
    text.chars().any(|c| (c as u32) >= 0x2E80)
}

/// Lyric files often carry a second line at the same time stamp: the line's romaji, or a
/// translation. Shown as lines of their own, the companion would take the highlight from the
/// sung line. One line per time stamp: the one in the song's own script.
fn one_per_time(lines: Vec<Line>) -> Vec<Line> {
    let mut out: Vec<Line> = Vec::with_capacity(lines.len());
    for line in lines {
        match out.last_mut() {
            Some(kept) if line.at == kept.at && line.text.is_empty() => {}
            Some(kept) if line.at == kept.at && kept.text.is_empty() => *kept = line,
            Some(kept) if !kept.text.is_empty() && !line.text.is_empty() && line.at.abs_diff(kept.at) <= Duration::from_millis(30) => {
                if east_asian(&line.text) && !east_asian(&kept.text) {
                    *kept = line;
                }
            }
            _ => out.push(line),
        }
    }
    out
}

// ---- Kept on disk ------------------------------------------------------------------------

/// Every source a cached version can name (cached versions come back with these).
pub(crate) const SOURCES: [&str; 9] = [
    "lrc.red",
    "BiniLyrics",
    "BetterLyrics",
    "BetterLyrics Portato",
    "LyricsPlus",
    "Unison",
    "LRCLIB",
    "KuGou",
    "YouTube Music",
];

/// How long found lyrics are kept before they're asked for again.
const KEEP: std::time::Duration = std::time::Duration::from_secs(30 * 24 * 3600);

/// Different local files and corrected credits never share an online result.
/// Only an opaque cache key, never the local filename, reaches the disk cache.
pub fn lookup_key(id: &str, title: &str, artist: &str, secs: u64) -> String {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut hash = DefaultHasher::new();
    (id, title, artist, secs).hash(&mut hash);
    format!("credit-{:016x}", hash.finish())
}

static CACHE_IO: std::sync::Mutex<()> = std::sync::Mutex::new(());
pub fn sweep_cache(clear: bool) -> (u64, bool) {
    let Some(path) = cache_file("index") else { return (0, false) };
    let Some(dir) = path.parent() else { return (0, false) };
    let files = match std::fs::read_dir(dir) {
        Ok(files) => files,
        Err(e) => return (0, e.kind() == std::io::ErrorKind::NotFound),
    };
    let (mut bytes, mut ok) = (0u64, true);
    for item in files.flatten() {
        if !item.file_type().is_ok_and(|t| t.is_file()) {
            continue;
        }
        let path = item.path();
        if path.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        let Some(key) = path.file_stem().and_then(|s| s.to_str()) else { continue };
        if cache_file(key).as_ref() != Some(&path) {
            continue;
        }
        let _guard = CACHE_IO.lock().unwrap_or_else(|e| e.into_inner());
        let Ok(meta) = item.metadata() else { continue };
        let stale = meta.modified().ok().and_then(|m| m.elapsed().ok()).is_some_and(|age| age > KEEP);
        if clear || stale {
            // Only delete a file whose embedded key matches this cache entry.
            if meta.len() <= 8 * 1024 * 1024
                && std::fs::read_to_string(&path).ok().and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok()).is_some_and(
                    |v| v["format"].as_u64() == Some(6) && v["video_id"].as_str() == Some(key) && v["versions"].is_array(),
                )
                && std::fs::remove_file(&path).is_ok()
            {
                continue;
            }
            ok = false;
        }
        bytes = bytes.saturating_add(meta.len());
    }
    (bytes, ok)
}

fn cache_file(video_id: &str) -> Option<std::path::PathBuf> {
    let safe: String = video_id
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .collect();
    (!safe.is_empty())
        .then(|| {
            Some(
                std::path::PathBuf::from(std::env::var_os("LOCALAPPDATA")?)
                    .join("NabyTune")
                    .join("lyrics")
                    .join(format!("{safe}.json")),
            )
        })
        .flatten()
}

fn ms(d: Duration) -> u64 {
    d.as_millis() as u64
}

/// Never cache service failures as a song without lyrics.
pub fn cached(video_id: &str, seconds: u64) -> Option<Vec<Found>> {
    let path = cache_file(video_id)?;
    let age = std::fs::metadata(&path).ok()?.modified().ok()?.elapsed().unwrap_or_default();
    if age > KEEP {
        return None;
    }
    if std::fs::metadata(&path).ok()?.len() > 8 * 1024 * 1024 {
        return None;
    }
    let v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&path).ok()?).ok()?;
    // Older entries were chosen before checking recording identity.
    if v["format"].as_u64() != Some(6) || v["video_id"].as_str() != Some(video_id) {
        return None;
    }
    let at = |v: &serde_json::Value, k: &str| Duration::from_millis(v[k].as_u64().unwrap_or(0));
    let versions = v["versions"].as_array()?;
    if versions.is_empty() || versions.len() > 12 || (age.as_secs() > 86_400 && versions.iter().all(|f| f["synced"] != true)) {
        return None;
    }
    versions
        .iter()
        .map(|f| {
            let source = SOURCES.iter().find(|s| Some(**s) == f["source"].as_str()).copied()?;
            let lines = f["lines"]
                .as_array()?
                .iter()
                .map(|l| Line {
                    at: at(l, "at"),
                    text: l["text"].as_str().unwrap_or("").to_string(),
                    english: l["english"].as_str().map(str::to_owned),
                    words: l["words"]
                        .as_array()
                        .map(|w| {
                            w.iter()
                                .map(|w| Word {
                                    text: w["text"].as_str().unwrap_or("").to_string(),
                                    at: at(w, "at"),
                                    end: at(w, "end"),
                                    gap: w["gap"].as_bool().unwrap_or(false),
                                })
                                .collect()
                        })
                        .unwrap_or_default(),
                })
                .collect();
            let length = f["length_ms"].as_u64().map(Duration::from_millis);
            let restored = candidate(source, lines, length, seconds)?;
            (restored.synced == f["synced"].as_bool()?).then_some(restored)
        })
        .collect()
}

/// Keeps what was found for a song, for next time it plays.
pub fn keep(video_id: &str, found: &[Found]) {
    if found.iter().all(|f| f.lines.is_empty()) {
        return;
    }
    let Some(path) = cache_file(video_id) else { return };
    let versions: Vec<serde_json::Value> = found
        .iter()
        .map(|f| {
            serde_json::json!({
                "source": f.source,
                "synced": f.synced,
                "length_ms": f.length.map(ms),
                "lines": f.lines.iter().map(|l| serde_json::json!({
                    "at": ms(l.at),
                    "text": l.text,
                    "english": l.english,
                    "words": l.words.iter().map(|w| serde_json::json!({ "text": w.text, "at": ms(w.at), "end": ms(w.end), "gap": w.gap })).collect::<Vec<_>>(),
                })).collect::<Vec<_>>(),
            })
        })
        .collect();
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let tmp = path.with_extension(format!(
        "{}.{}.tmp",
        std::process::id(),
        NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    let bytes = serde_json::json!({"format":6,"video_id":video_id,"versions":versions}).to_string();
    if bytes.len() > 8 * 1024 * 1024 {
        return;
    }
    let _guard = CACHE_IO.lock().unwrap_or_else(|e| e.into_inner());
    if std::fs::write(&tmp, bytes).is_err() || std::fs::rename(&tmp, path).is_err() {
        let _ = std::fs::remove_file(tmp);
    }
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enhanced_and_plain_lrc_stay_together_with_offset() {
        let lines =
            parse_lrc("\u{feff}[00:01.00]<00:01.00>A <00:02.00>test\n[00:04.50]Plain\n[00:06.00][00:10.00]<00:06.00>Again\n[offset:+500]");
        assert_eq!(lines.len(), 4);
        assert_eq!(lines[0].at, Duration::from_millis(500));
        assert_eq!(lines[0].words[1].at, Duration::from_millis(1500));
        assert_eq!(lines[0].words[1].end, Duration::from_secs(4));
        assert_eq!(lines[1].text, "Plain");
        assert_eq!(lines[3].words[0].at, Duration::from_millis(9500));
        assert_eq!(parse_lrc("[OFFSET:-500]\n[00:01,20]x")[0].at, Duration::from_millis(1700));
    }

    #[test]
    fn provider_fallback_keeps_text_but_skips_a_different_recording() {
        let hits = serde_json::json!([
            {"trackName":"Glow","artistName":"The Crowd","duration":185,"syncedLyrics":"[00:01.00]other\n[02:45.00]recording"},
            {"trackName":"Glow (Acoustic)","artistName":"The Lamp","duration":185,"syncedLyrics":"[00:01.00]wrong\n[02:45.00]take"},
            {"trackName":"Glow","artistName":"The Lamp","duration":185,"plainLyrics":"First\nSecond"},
            {"trackName":"Glow","artistName":"The Lamp","duration":189,"syncedLyrics":"[00:10.00]First\n[02:47.00]Second"}
        ]);
        let result = library_hits(&hits, "Glow", "The Lamp", 185).unwrap();
        assert_eq!(result.0[0].text, "First");
        assert!(timed(&result.0, 185));
        let plain = library_hits(&hits[2], "Glow", "The Lamp", 0).unwrap();
        assert!(!candidate("LRCLIB", plain.0, plain.1, 0).unwrap().synced);
        assert!(library_hits(&hits[1], "Glow", "The Lamp", 185).is_none());
        assert!(!timed(&parse_lrc("[00:01.00]x\n[05:00.00]z"), 183));
    }

    #[test]
    fn malformed_stamps_do_not_crash_the_player() {
        let input = "[0:NaN]x\n[1:-3]y\n[18446744073709551615:10]z\n[00:03.25]ok";
        assert_eq!(parse_lrc(input).len(), 1);
        assert_eq!(clock_length("-1:02"), None);
    }

    #[test]
    fn parses_stamps_tags_and_gaps() {
        let lines = parse_lrc("[ar:Someone]\n[00:01.50]Hello\n[00:03.00][00:10.25]Again\n[00:05.00]\n[00:06.00]\n[00:07.00]World");
        let got: Vec<(u128, &str)> = lines.iter().map(|l| (l.at.as_millis(), l.text.as_str())).collect();
        assert_eq!(
            got,
            vec![(1500, "Hello"), (3000, "Again"), (5000, ""), (7000, "World"), (10250, "Again")]
        );
    }

    #[test]
    fn rejects_untimed_lyrics() {
        let at = |s: u64, t: &str| Line::new(Duration::from_secs(s), t.into());
        assert!(!timed(&[at(0, "Hmm"), at(0, "Stay here"), at(0, "Hold me now")], 200));
        assert!(timed(&[at(0, ""), at(12, "Hello"), at(15, "Again"), at(19, "World")], 0));
        assert!(!timed(&[at(0, "Only one")], 200));
    }

    #[test]
    fn malformed_words_only_fall_back_on_the_affected_lines() {
        let mut lines = parse_lrc(
            "[00:01]<00:01>Missing <00:02>words
[00:04]<00:04>Too <00:21>late
[00:08]<00:08>All <00:09>here",
        );
        lines[0].words.pop();
        let hit = candidate("LRCLIB", lines, None, 30).unwrap();
        assert!(hit.synced);
        assert_eq!(hit.lines[0].text, "Missing words");
        assert!(hit.lines[0].words.is_empty() && hit.lines[1].words.is_empty());
        assert_eq!(hit.lines[2].words.len(), 2);
    }

    #[test]
    fn rejects_counter_stamps() {
        // Plain text stamped 0:00, 0:01, 0:02…, as one LRCLIB upload of a four-minute song is.
        let counted: Vec<Line> = (0..34).map(|s| Line::new(Duration::from_secs(s), format!("line {s}"))).collect();
        assert!(!timed(&counted, 244));
        // Real timings: uneven, across the song.
        let real: Vec<Line> = [13.2, 17.9, 21.4, 26.0, 30.5, 36.1, 41.8, 92.2, 120.4, 180.0, 215.3]
            .iter()
            .map(|s| Line::new(Duration::from_secs_f64(*s), "sung".into()))
            .collect();
        assert!(timed(&real, 244));
    }

    #[test]
    fn joins_syllables_into_words() {
        let syllables: Value = serde_json::json!([
            { "text": "I've ", "time": 30189, "duration": 207 },
            { "text": "jus", "time": 30396, "duration": 100 },
            { "text": "ti", "time": 30496, "duration": 100 },
            { "text": "fied", "time": 30596, "duration": 200 },
        ]);
        let words = words_of(syllables.as_array().unwrap());
        let got: Vec<(&str, u128, u128)> = words
            .iter()
            .map(|w| (w.text.as_str(), w.at.as_millis(), w.end.as_millis()))
            .collect();
        assert_eq!(got, vec![("I've", 30189, 30396), ("justified", 30396, 30796)]);
    }

    #[test]
    fn keeps_one_line_per_time_stamp() {
        let lines = parse_lrc(
            "[01:13.14]その瞳がその言葉が\n[01:13.14]Sono hitomi ga sono kotoba ga\n[01:15.52]Uso demo sore wa kanzen na ai\n[01:15.52]嘘でもそれは完全なアイ\n[01:18.47]はいはいあの子は特別です",
        );
        let got: Vec<String> = one_per_time(lines).into_iter().map(|l| l.text).collect();
        assert_eq!(
            got,
            vec!["その瞳がその言葉が", "嘘でもそれは完全なアイ", "はいはいあの子は特別です"]
        );
    }

    #[test]
    fn keeps_japanese_syllables_apart() {
        let syllables: Value = serde_json::json!([
            { "text": "夢", "time": 1000, "duration": 300 },
            { "text": "な", "time": 1300, "duration": 200 },
            { "text": "ら ", "time": 1500, "duration": 200 },
            { "text": "ば", "time": 1700, "duration": 400 },
        ]);
        let words = words_of(syllables.as_array().unwrap());
        let got: Vec<(&str, bool)> = words.iter().map(|w| (w.text.as_str(), w.gap)).collect();
        assert_eq!(got, vec![("夢", false), ("な", false), ("ら", true), ("ば", false)]);
    }

    #[test]
    fn reads_lyric_lengths() {
        assert_eq!(clock_length("3:21.570"), Some(Duration::from_millis(201_570)));
    }

    #[test]
    fn cleans_titles() {
        assert_eq!(clean("Stay Alive (From \"Re:Zero\")"), "Stay Alive");
        assert_eq!(clean("エミリア（CV:高橋李依）"), "エミリア");
        assert_eq!(clean("Song [Official Video] | Extra"), "Song");
    }

    #[test]
    fn matches_artists() {
        assert!(same_artist("Kenshi Yonezu", "Kenshi Yonezu"));
        assert!(same_artist("米津玄師", "米津玄師、Kenshi Yonezu"));
        assert!(same_artist("Ade Govinda, Gloria Jessica", "Gloria Jessica"));
        assert!(!same_artist("José González", "Rie Takahashi"));
        assert!(!same_artist("", "Hindia"));
    }

    #[test]
    fn strips_kugou_credits() {
        let lrc = "[00:00.00]Title - Artist\n[00:01.00]作词：Someone\n[00:02.00]作曲：Someone\n[00:10.00]First line\n[00:20.00]Second line\n[03:00.00]制作人：Someone";
        assert_eq!(strip_kugou_credits(lrc), "[00:10.00]First line\n[00:20.00]Second line");
    }
}
