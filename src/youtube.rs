//! YouTube Music navigation and playback metadata. Stream URLs are temporary.
//! Keep transfer state and bounded reconnects on the decoder worker (delivery.rs).

use std::sync::Mutex;
use nabytune::i18n;
use std::time::Duration;

use anyhow::{anyhow, bail, Context as _, Result};
use serde_json::{json, Value};

/// Boundary between opaque local library keys and identifiers sent over the network.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VideoId<'a>(&'a str);

impl<'a> VideoId<'a> {
    pub fn parse(raw: &'a str) -> Option<Self> {
        (raw.len() == 11 && raw.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))).then_some(Self(raw))
    }

    pub fn get(self) -> &'a str { self.0 }
}

/// A playback decision is distinct from a server timeout or a damaged file.
#[derive(Debug)]
pub struct PlaybackDenied(pub(crate) nabytune::loading::NetworkFault);

fn check_playability(player: &Value) -> Result<()> {
    use nabytune::loading::NetworkFault::*;
    let fault = match player["playabilityStatus"]["status"].as_str() {
        Some("OK") => return Ok(()),
        Some("LOGIN_REQUIRED") => LoginRequired,
        Some("AGE_CHECK_REQUIRED") => AgeCheck,
        Some("CONTENT_CHECK_REQUIRED") => ContentCheck,
        Some("RESTRICTED") => Restricted,
        Some("UNPLAYABLE") => Unavailable,
        _ => bail!("YouTube player unavailable"),
    };
    Err(PlaybackDenied(fault).into())
}

impl std::fmt::Display for PlaybackDenied {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("YouTube did not grant playback for this track")
    }
}
impl std::error::Error for PlaybackDenied {}

fn require_id(id: &str) -> Result<()> {
    anyhow::ensure!(VideoId::parse(id).is_some(), "This song has no YouTube Music ID");
    Ok(())
}

const VISIONOS_UA: &str =
    "Mozilla/5.0 (Macintosh; Intel Mac OS X 15_7_3) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/26.0 Safari/605.1.15";
const WEB_REMIX_VERSION: &str = "1.20251020.01.00";

/// A client YouTube's player is asked as: its name, number and version, the user agent its
/// streams are then fetched with, and what else its context carries.
pub struct PlayerClient {
    name: &'static str,
    id: &'static str,
    version: &'static str,
    user_agent: &'static str,
    context: fn() -> Value,
}

/// The clients a song's stream is asked from, in turn; each must hand out plain stream URLs
/// (no signature to work out) that play to the end. (ANDROID_VR answers, but its streams are
/// refused past the first megabyte without a proof-of-origin token.)
const PLAYER_CLIENTS: [PlayerClient; 1] = [
    PlayerClient {
        name: "VISIONOS",
        id: "101",
        version: "1.02",
        user_agent: VISIONOS_UA,
        context: || json!({ "deviceMake": "Apple", "deviceModel": "RealityDevice17,1", "osName": "visionOS", "osVersion": "26.5.23O471" }),
    },
];
const CHUNK: u64 = 1024 * 1024;

/// One song from a YouTube Music search.
#[derive(Clone, Debug)]
pub struct SearchItem {
    pub video_id: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub duration: String,
    /// The artwork URL; its `=wN-hN` suffix picks the size.
    pub thumbnail: Option<String>,
}

/// An artwork URL at `size` px square (googleusercontent's size suffix).
pub fn sized(url: &str, size: u32) -> String {
    match url.rfind("=w") {
        Some(at) => format!("{}=w{size}-h{size}-l90-rj", &url[..at]),
        None => url.to_string(),
    }
}

fn runs(v: &Value) -> String {
    v["runs"].as_array().map(|r| r.iter().filter_map(|x| x["text"].as_str()).collect()).unwrap_or_default()
}

/// Every `musicResponsiveListItemRenderer` in a response, in order.
fn list_items<'a>(v: &'a Value, out: &mut Vec<&'a Value>) {
    match v {
        Value::Object(map) => {
            if let Some(item) = map.get("musicResponsiveListItemRenderer") {
                out.push(item);
                return;
            }
            map.values().for_each(|x| list_items(x, out));
        }
        Value::Array(items) => items.iter().for_each(|x| list_items(x, out)),
        _ => {}
    }
}

/// A playlist, album or mix on a Home shelf.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Card {
    pub title: String,
    pub subtitle: String,
    pub thumbnail: Option<String>,
    /// What opening it means: a page to list (`browse_id`), or one song (`video_id`).
    pub browse_id: Option<String>,
    pub video_id: Option<String>,
}

#[derive(Clone, Debug)]
pub enum ShelfItem {
    Song(SearchItem),
    Card(Card),
}

#[derive(Clone, Debug)]
pub struct Shelf {
    pub title: String,
    pub items: Vec<ShelfItem>,
}

fn last_thumbnail(v: &Value) -> Option<String> {
    v["thumbnails"].as_array().and_then(|t| t.last()).and_then(|t| t["url"].as_str()).map(str::to_string)
}

/// A song row (`musicResponsiveListItemRenderer`): search results, quick picks, playlist
/// and album tracks. `card` fills in what an album's own rows leave out.
fn song(item: &Value, card: Option<&Card>) -> Option<SearchItem> {
    let video_id = item["playlistItemData"]["videoId"]
        .as_str()
        .or_else(|| item["navigationEndpoint"]["watchEndpoint"]["videoId"].as_str())
        .or_else(|| {
            item["overlay"]["musicItemThumbnailOverlayRenderer"]["content"]["musicPlayButtonRenderer"]["playNavigationEndpoint"]
                ["watchEndpoint"]["videoId"]
                .as_str()
        })?
        .to_string();
    VideoId::parse(&video_id)?;
    let column = |i: usize| runs(&item["flexColumns"][i]["musicResponsiveListItemFlexColumnRenderer"]["text"]);
    let title = column(0);
    if title.is_empty() {
        return None;
    }
    // "Artist • Album • 3:33"; an album's rows put the length in a fixed column instead.
    let is_clock = |p: &String| p.contains(':') && p.chars().all(|c| c.is_ascii_digit() || c == ':');
    let parts: Vec<String> = column(1).split(" • ").filter(|p| !p.is_empty()).map(str::to_string).collect();
    let duration = parts
        .last()
        .filter(|p| is_clock(p))
        .cloned()
        .or_else(|| Some(runs(&item["fixedColumns"][0]["musicResponsiveListItemFixedColumnRenderer"]["text"])).filter(is_clock));
    let named: Vec<&String> = parts
        .iter()
        .filter(|p| !is_clock(p))
        .enumerate()
        .filter_map(|(i, p)| (!(i == 0 && parts.len() > 1 && matches!(p.as_str(), "Song" | "Video" | "Lagu" | "Single" | "Трек" | "Песня" | "Пісня" | "Видео" | "Відео" | "Сингл"))).then_some(p))
        .collect();
    let artist = named
        .first()
        .map(|s| s.to_string())
        .or_else(|| card.map(|c| card_artist(&c.subtitle)))
        .unwrap_or_default();
    Some(SearchItem {
        video_id,
        title,
        artist,
        album: named.get(1).map(|s| s.to_string()).unwrap_or_default(),
        duration: duration.unwrap_or_default(),
        thumbnail: last_thumbnail(&item["thumbnail"]["musicThumbnailRenderer"]["thumbnail"])
            .or_else(|| card.and_then(|c| c.thumbnail.clone())),
    })
}

/// The artist out of a card's subtitle ("Single • Nabila Maharani & Tri Suaka • 2026"):
/// without the kind of release and the year.
fn card_artist(subtitle: &str) -> String {
    const KINDS: &[&str] = &["Single", "Album", "EP", "Playlist", "Song", "Lagu", "Video",
        "Сингл", "Альбом", "Плейлист", "Плейліст", "Трек", "Песня", "Пісня", "Видео", "Відео"];
    subtitle
        .split(" • ")
        .filter(|part| !KINDS.contains(part) && !(part.len() == 4 && part.chars().all(|c| c.is_ascii_digit())))
        .collect::<Vec<_>>()
        .join(" • ")
}

/// One item of a shelf: a song row, or a card (`musicTwoRowItemRenderer`).
fn shelf_item(item: &Value) -> Option<ShelfItem> {
    if let Some(row) = item.get("musicResponsiveListItemRenderer") {
        return song(row, None).map(ShelfItem::Song);
    }
    let card = item.get("musicTwoRowItemRenderer")?;
    let nav = &card["navigationEndpoint"];
    let browse_id = nav["browseEndpoint"]["browseId"]
        .as_str()
        .map(str::to_string)
        // A mix opens as a watch playlist; its page is the same id behind "VL".
        .or_else(|| nav["watchPlaylistEndpoint"]["playlistId"].as_str().map(|id| format!("VL{id}")));
    let video_id = nav["watchEndpoint"]["videoId"].as_str().and_then(VideoId::parse).map(|id| id.get().to_string());
    if browse_id.is_none() && video_id.is_none() {
        return None;
    }
    // Artists' pages aren't lists of songs to play here, and podcasts (shows, episodes,
    // "Episodes for later") don't play in NabyTune.
    if browse_id.as_deref().is_some_and(|id| ["UC", "MPSP", "MPED", "VLSE"].iter().any(|p| id.starts_with(p))) {
        return None;
    }
    Some(ShelfItem::Card(Card {
        title: runs(&card["title"]),
        subtitle: runs(&card["subtitle"]),
        thumbnail: last_thumbnail(&card["thumbnailRenderer"]["musicThumbnailRenderer"]["thumbnail"]),
        browse_id,
        video_id,
    }))
}

/// A song's thumbs on YouTube Music.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Rating {
    Like,
    Dislike,
    Indifferent,
}

impl Rating {
    /// As the library keeps a rating waiting to be sent.
    pub fn key(self) -> &'static str {
        match self {
            Rating::Like => "like",
            Rating::Dislike => "dislike",
            Rating::Indifferent => "unlike",
        }
    }
    pub fn from_key(key: &str) -> Option<Self> {
        [Rating::Like, Rating::Dislike, Rating::Indifferent].into_iter().find(|r| r.key() == key)
    }
}

/// An artist's page: who, and what of theirs there is.
#[derive(Clone, Debug, Default)]
pub struct ArtistPage {
    pub name: String,
    /// "1.2M subscribers", or what YouTube Music says instead.
    pub subtitle: String,
    pub thumbnail: Option<String>,
    /// Their most played songs.
    pub songs: Vec<SearchItem>,
    /// Albums, singles, "Fans might also like"...: (title, cards).
    pub shelves: Vec<(String, Vec<Card>)>,
    /// The playlist id of the artist's radio (the header's "Mix" button, "RDEM…"), for
    /// `YouTube::radio_start`.
    pub radio: Option<String>,
    /// The playlist id of the header's "Shuffle" button ("RDAO…"): their own songs, shuffled,
    /// endless like a radio.
    pub shuffle: Option<String>,
}

/// One of the chips over a radio's queue ("All", "Popular", "Discover", "Deep cuts", a mood,
/// a decade, a genre...): another flavour of the same radio.
#[derive(Clone, Debug, PartialEq)]
pub struct RadioChip {
    pub label: String,
    /// What to hand `YouTube::radio_start` to switch to it.
    pub playlist_id: String,
    pub params: Option<String>,
    /// Whether this is the flavour the radio plays now ("All" on a fresh radio).
    pub selected: bool,
}

/// A batch of a radio: its songs, the chips to steer it, and how to ask for more.
#[derive(Clone, Debug, Default)]
pub struct RadioPage {
    pub tracks: Vec<SearchItem>,
    /// Empty when the response offers none: on a continuation, and on a radio started from a
    /// chip (YouTube Music keeps the chip row it already shows then).
    pub chips: Vec<RadioChip>,
    /// The token for `YouTube::radio_more`; None when the radio has nothing more to give.
    pub continuation: Option<String>,
    /// The radio's playlist id, as YouTube Music answered it.
    pub playlist_id: String,
}

/// One queue row of a `next` response (`playlistPanelVideoRenderer`, bare or inside the
/// wrapper a song with a music video counterpart comes in).
fn panel_track(item: &Value) -> Option<SearchItem> {
    let p = if item["playlistPanelVideoRenderer"].is_object() {
        &item["playlistPanelVideoRenderer"]
    } else {
        &item["playlistPanelVideoWrapperRenderer"]["primaryRenderer"]["playlistPanelVideoRenderer"]
    };
    let id = VideoId::parse(p["videoId"].as_str()?)?.get();
    // "Artist • Album • Year" for a song; "Artist • 885M views • 6.4M likes" for a video.
    let byline = runs(&p["longBylineText"]);
    let parts: Vec<&str> = byline.split(" • ").collect();
    let counted = |s: &&&str| [" views", " likes", " plays"].iter().any(|w| s.ends_with(w));
    Some(SearchItem {
        video_id: id.to_string(),
        title: runs(&p["title"]),
        artist: parts.first().map(|s| s.to_string()).unwrap_or_default(),
        album: parts
            .get(1)
            .filter(|a| !a.chars().all(|c| c.is_ascii_digit()) && !counted(a))
            .map(|s| s.to_string())
            .unwrap_or_default(),
        duration: runs(&p["lengthText"]),
        thumbnail: last_thumbnail(&p["thumbnail"]),
    })
}

/// A chip of the queue's chip cloud, when it switches the radio (the header's "Save" chip
/// doesn't).
fn radio_chip(chip: &Value) -> Option<RadioChip> {
    let nav = &chip["navigationEndpoint"];
    let watch = [
        &nav["queueUpdateCommand"]["fetchContentsCommand"]["watchEndpoint"],
        &nav["watchEndpoint"],
        &nav["watchPlaylistEndpoint"],
    ]
    .into_iter()
    .find(|w| w["playlistId"].is_string())?;
    let label = runs(&chip["text"]);
    if label.is_empty() {
        return None;
    }
    Some(RadioChip {
        label,
        playlist_id: watch["playlistId"].as_str()?.to_string(),
        params: watch["params"].as_str().map(str::to_string),
        selected: chip["isSelected"].as_bool().unwrap_or(false),
    })
}

/// A `next` response as a radio batch: the first answer (`musicQueueRenderer`) or a
/// continuation (`continuationContents.playlistPanelContinuation`).
fn radio_page(next: &Value, playlist_id: &str) -> RadioPage {
    let queue = &next["contents"]["singleColumnMusicWatchNextResultsRenderer"]["tabbedRenderer"]["watchNextTabbedResultsRenderer"]["tabs"][0]
        ["tabRenderer"]["content"]["musicQueueRenderer"];
    let panel = if next["continuationContents"]["playlistPanelContinuation"].is_object() {
        &next["continuationContents"]["playlistPanelContinuation"]
    } else {
        &queue["content"]["playlistPanelRenderer"]
    };
    let mut tracks: Vec<SearchItem> = Vec::new();
    for item in panel["contents"].as_array().map(Vec::as_slice).unwrap_or_default() {
        if let Some(track) = panel_track(item) {
            if !tracks.iter().any(|t| t.video_id == track.video_id) {
                tracks.push(track);
            }
        }
    }
    // The chip cloud sits under the queue's header (`subHeaderChipCloud`); look through the
    // whole queue in case it moves.
    let mut found = Vec::new();
    find_all(queue, "chipCloudChipRenderer", &mut found);
    let chips = found.into_iter().filter_map(radio_chip).collect();
    let continuation = panel["continuations"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default()
        .iter()
        .filter_map(Value::as_object)
        .flat_map(|c| c.values())
        .find_map(|c| c["continuation"].as_str())
        .map(str::to_string);
    RadioPage {
        tracks,
        chips,
        continuation,
        playlist_id: panel["playlistId"].as_str().unwrap_or(playlist_id).to_string(),
    }
}

/// A watch button's playlist id, from its `watchEndpoint` or `watchPlaylistEndpoint`.
fn button_playlist(button: &Value) -> Option<String> {
    let nav = &button["buttonRenderer"]["navigationEndpoint"];
    nav["watchEndpoint"]["playlistId"]
        .as_str()
        .or_else(|| nav["watchPlaylistEndpoint"]["playlistId"].as_str())
        .map(str::to_string)
}

/// An album's or playlist's header.
#[derive(Clone, Debug, Default)]
pub struct Header {
    pub title: String,
    /// "Album • 2024", or the playlist's owner and size.
    pub subtitle: String,
    /// The artist, for an album.
    pub byline: String,
    pub thumbnail: Option<String>,
}

/// A card of any kind, artists included (Home's shelves leave artists out; an artist's page
/// keeps them, for "Fans might also like").
fn any_card(card: &Value) -> Option<Card> {
    let nav = &card["navigationEndpoint"];
    let browse_id = nav["browseEndpoint"]["browseId"]
        .as_str()
        .map(str::to_string)
        .or_else(|| nav["watchPlaylistEndpoint"]["playlistId"].as_str().map(|id| format!("VL{id}")));
    let video_id = nav["watchEndpoint"]["videoId"].as_str().and_then(VideoId::parse).map(|id| id.get().to_string());
    if browse_id.is_none() && video_id.is_none() {
        return None;
    }
    if browse_id.as_deref().is_some_and(|id| ["MPSP", "MPED", "VLSE"].iter().any(|p| id.starts_with(p))) {
        return None;
    }
    Some(Card {
        title: runs(&card["title"]),
        subtitle: runs(&card["subtitle"]),
        thumbnail: last_thumbnail(&card["thumbnailRenderer"]["musicThumbnailRenderer"]["thumbnail"]),
        browse_id,
        video_id,
    })
}

/// Whether a card opens an artist's page.
pub fn is_artist(card: &Card) -> bool {
    card.browse_id.as_deref().is_some_and(|id| id.starts_with("UC"))
}

/// One audio stream of one track.
#[derive(Clone)]
pub struct Stream {
    pub video_id: String,
    pub url: String,
    pub content_length: u64,
    // A refreshed URL must still refer to the exact same encoded representation.
    pub rendition: Option<(u64, String)>,
    /// Relative lifetime supplied by the player. A long pause may outlive this URL.
    pub expires_at: Option<std::time::Instant>,
    pub bitrate: Option<u64>,
    pub length: Duration,
    /// How much louder than YouTube's reference the track is; NabyTune turns it down by as much.
    pub loudness_db: f32,
    /// What the stream is fetched as: the client that was given it.
    pub user_agent: &'static str,
}

pub struct YouTube {
    visitor: Mutex<Option<String>>,
    /// The signed-in session's cookies (account.rs), when there is one.
    account: Mutex<Option<nabytune::profile::Profile>>,
}

/// The signed-in account, as YouTube Music's menu names it.
#[derive(Clone, Debug)]
pub struct Account {
    pub name: String,
    pub handle: String,
    pub photo: Option<String>,
}

/// Where a page's list of songs is: a playlist's shelf when it has one (an editable playlist's
/// page also suggests songs, below it, that aren't in it); else the whole page (an album).
fn song_list(page: &Value) -> &Value {
    let mut shelves = Vec::new();
    find_all(page, "musicPlaylistShelfRenderer", &mut shelves);
    shelves.first().copied().unwrap_or(page)
}

/// The token for a list's next page: a `continuationItemRenderer` closing the list (as
/// YouTube Music sends it now), or `nextContinuationData` (as it used to).
fn next_page_token(list: &Value) -> Option<String> {
    let mut found = Vec::new();
    find_all(list, "continuationItemRenderer", &mut found);
    if let Some(token) = found.iter().find_map(|c| c["continuationEndpoint"]["continuationCommand"]["token"].as_str()) {
        return Some(token.to_string());
    }
    found.clear();
    find_all(list, "nextContinuationData", &mut found);
    found.iter().find_map(|c| c["continuation"].as_str()).map(str::to_string)
}

/// A saved mix's playlist id, from its browse id ("VLRD…" → "RD…"): mixes are radios, with
/// no page of their own to list.
pub(crate) fn mix_id(browse_id: &str) -> Option<&str> {
    let id = browse_id.strip_prefix("VL").unwrap_or(browse_id);
    id.starts_with("RD").then_some(id)
}

/// At most this many pages of Home are fetched (a few shelves each).
const HOME_PAGES: usize = 6;

/// At most this many pages of a list are fetched (about a hundred songs each).
const MAX_LIST_PAGES: usize = 60;

/// Every object under `key` anywhere in `v`, in order.
fn find_all<'a>(v: &'a Value, key: &str, out: &mut Vec<&'a Value>) {
    match v {
        Value::Object(map) => {
            for (k, child) in map {
                if k == key {
                    out.push(child);
                } else {
                    find_all(child, key, out);
                }
            }
        }
        Value::Array(items) => items.iter().for_each(|child| find_all(child, key, out)),
        _ => {}
    }
}

fn lyrics_tab(page: &Value) -> Option<&str> {
    let mut ids = Vec::new();
    find_all(page, "browseId", &mut ids);
    ids.into_iter()
        .filter_map(Value::as_str)
        .find(|id| id.starts_with("MPLYt") && id.len() > 5 && id.len() <= 1024)
}

fn lyrics_on_page(page: &Value, secs: u64) -> Option<crate::lyrics::Found> {
    use crate::lyrics::{candidate, Line};
    let mut groups = Vec::new();
    find_all(page, "timedLyricsData", &mut groups);
    for rows in groups.into_iter().filter_map(Value::as_array) {
        let mut lines = Vec::new();
        let mut complete = true;
        for row in rows.iter().take(10001) {
            let Some(text) = row["lyricLine"].as_str() else { continue };
            let ms = &row["cueRange"]["startTimeMilliseconds"];
            let stamp = ms.as_u64().or_else(|| ms.as_str()?.parse().ok()).filter(|n| *n <= 86_400_000);
            if stamp.is_none() && !text.trim().is_empty() {
                complete = false;
            }
            lines.push(Line::new(Duration::from_millis(stamp.unwrap_or(0)), text.trim().to_owned()));
        }
        if !complete {
            for line in &mut lines {
                line.at = Duration::ZERO;
            }
        }
        if let Some(hit) = candidate("YouTube Music", lines, None, secs) {
            return Some(hit);
        }
    }
    let mut shelves = Vec::new();
    find_all(page, "musicDescriptionShelfRenderer", &mut shelves);
    // A new banner or a source credit can precede the actual text.
    shelves
        .into_iter()
        .filter_map(|shelf| {
            let desc = &shelf["description"];
            let body = desc["simpleText"].as_str().map(str::to_owned).unwrap_or_else(|| runs(desc));
            let lines = body
                .lines()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .take(10001)
                .map(|s| Line::new(Duration::ZERO, s.to_owned()))
                .collect();
            candidate("YouTube Music", lines, None, secs)
        })
        .max_by_key(|hit| hit.lines.len())
}

#[test]
fn lyrics_ignore_unrelated_metadata_and_accept_both_tab_layouts() {
    let next = json!({"text":"MPLYtfake","tabs":[{"browseId":"VLnotlyrics"},{"endpoint":{"browseId":"MPLYtactual"}}]});
    assert_eq!(lyrics_tab(&next), Some("MPLYtactual"));
    let plain = json!({"sections":[{"other":true},{"musicDescriptionShelfRenderer":{"description":{"simpleText":"One\nTwo\nThree"}}}]});
    let hit = lyrics_on_page(&plain, 60).unwrap();
    assert!(!hit.synced);
    assert_eq!(hit.lines.len(), 3);
    let mut page = json!({"lyricsData":{"timedLyricsData":[{"lyricLine":"One","cueRange":{"startTimeMilliseconds":"5000"}},
        {"lyricLine":"Two","cueRange":{"startTimeMilliseconds":35000}}]}});
    let hit = lyrics_on_page(&page, 60).unwrap();
    assert!(hit.synced);
    assert_eq!(hit.lines[1].at, Duration::from_secs(35));
    page["lyricsData"]["timedLyricsData"][1]["cueRange"] = Value::Null;
    let hit = lyrics_on_page(&page, 60).unwrap();
    assert!(!hit.synced);
    assert_eq!(hit.lines[0].text, "One");
}

fn suggestion_queries(response: &Value, input: &str) -> Vec<String> {
    let mut rows = Vec::new();
    find_all(response, "searchSuggestionRenderer", &mut rows);
    let mut seen = std::collections::HashSet::from([input.trim().to_lowercase()]);
    rows.into_iter()
        .filter_map(|row| {
            let label = &row["navigationEndpoint"]["searchEndpoint"]["query"];
            let query = label.as_str().map(str::to_owned).unwrap_or_else(|| runs(&row["suggestion"]));
            let query = query.split_whitespace().collect::<Vec<_>>().join(" ");
            (!query.is_empty() && seen.insert(query.to_lowercase())).then_some(query)
        })
        .take(6)
        .collect()
}

fn quick_results(tracks: &Value, artists: &Value) -> (Vec<SearchItem>, Vec<Card>) {
    let mut rows = vec![];
    list_items(tracks, &mut rows);
    let mut seen = std::collections::HashSet::new();
    let songs = rows
        .into_iter()
        .filter_map(|row| song(row, None))
        .filter(|track| seen.insert(track.video_id.clone()))
        .take(5)
        .collect();
    seen.clear();
    let artists = search_cards_from(artists, "UC")
        .into_iter()
        .filter(|c| seen.insert(c.title.to_lowercase()))
        .take(2)
        .collect();
    (songs, artists)
}

fn account_header(menu: &Value) -> &Value {
    let mut headers = Vec::new();
    find_all(menu, "activeAccountHeaderRenderer", &mut headers);
    headers.first().copied().unwrap_or(&Value::Null)
}

fn account_text(value: &Value) -> String {
    value["simpleText"].as_str().map(str::to_owned).unwrap_or_else(|| runs(value)).trim().to_owned()
}

impl YouTube {
    pub fn new() -> Self {
        Self { visitor: Mutex::new(None), account: Mutex::new(None) }
    }

    fn suggestion_request(&self, query: &str, language: &str) -> reqwest::blocking::RequestBuilder {
        self.client()
            .post("https://music.youtube.com/youtubei/v1/music/get_search_suggestions?prettyPrint=false")
            .header("origin", "https://music.youtube.com")
            .json(&json!({
                "context": { "client": { "clientName": "WEB_REMIX", "clientVersion": WEB_REMIX_VERSION, "hl": language } },
                "input": query,
            }))
    }

    /// Anonymous, debounced quick results. Typing does not use an account cookie.
    pub fn quick_search(&self, query: &str) -> Result<(Vec<SearchItem>, Vec<Card>)> {
        let page = |params: &str| -> Result<Value> {
            Ok(self.client().post("https://music.youtube.com/youtubei/v1/search?prettyPrint=false")
                .header("origin","https://music.youtube.com")
                .timeout(Duration::from_secs(4))
                .json(&json!({"context":{"client":{"clientName":"WEB_REMIX","clientVersion":WEB_REMIX_VERSION,"hl":"en"}}, "query":query, "params":params}))
                .send()?.error_for_status()?.json()?)
        };
        let (tracks, artists) = std::thread::scope(|s| {
            let artists = s.spawn(|| page("EgWKAQIgAWoKEAkQBRAKEAMQBA%3D%3D"));
            (page("EgWKAQIIAWoKEAkQBRAKEAMQBA%3D%3D"), artists.join().ok().and_then(Result::ok))
        });
        if tracks.is_err() && artists.is_none() {
            bail!("Could not reach the catalog");
        }
        Ok(quick_results(&tracks.unwrap_or_default(), &artists.unwrap_or_default()))
    }

    pub fn search_suggestions(&self, query: &str, language: &str) -> Result<Vec<String>> {
        let response = self.suggestion_request(query, language)
            .timeout(Duration::from_secs(4))
            .send()?.error_for_status()?.json()?;
        Ok(suggestion_queries(&response, query))
    }

    /// A visitor ID, asked for once: any WEB_REMIX response carries one.
    fn visitor_data(&self) -> Result<String> {
        if let Some(v) = self.visitor.lock().unwrap().clone() {
            return Ok(v);
        }
        let response: Value = self.suggestion_request("", "en")
            .timeout(nabytune::loading::timeout(Duration::from_secs(12)))
            .send()?
            .error_for_status()?
            .json()?;
        let visitor = response["responseContext"]["visitorData"]
            .as_str()
            .ok_or_else(|| anyhow!("no visitorData in YouTube's answer"))?
            .to_string();
        *self.visitor.lock().unwrap() = Some(visitor.clone());
        Ok(visitor)
    }

    /// VISIONOS's player response for `video_id`, and its AAC stream (itag 140, else 139).
    /// A song's audio stream. YouTube's player answers differently by client: a video one
    /// client is told is "not available" another can often play, so each is tried in turn.
    pub fn resolve(&self, video_id: &str) -> Result<Stream> {
        require_id(video_id)?;
        let visitor = self.visitor_data()?;
        let mut failed = Vec::new();
        // NABYTUNE_PROTO_PLAYER=<client name>: only that client, to try one on its own.
        let only = std::env::var("NABYTUNE_PROTO_PLAYER").ok();
        for client in PLAYER_CLIENTS.iter().filter(|c| only.as_deref().is_none_or(|n| n == c.name)) {
            match self.resolve_as(client, video_id, &visitor) {
                Ok(stream) => return Ok(stream),
                Err(e) => {
                    let code = e.downcast_ref::<reqwest::Error>().and_then(|e| e.status()).map(|s| s.as_u16());
                    crate::audio::log(format!("player lookup failed status={code:?} reason={:?}", playback_fault(&e)));
                    if access_denied(&e) { return Err(e); }
                    failed.push(e);
                }
            }
        }
        // The first client's answer says it best ("This video is not available", ...).
        Err(failed.into_iter().next().unwrap_or_else(|| anyhow!("no player client")))
    }

    // Library credentials stay on the library route. The official browser player
    // owns its own session and any age or content confirmation required there.
    fn player_request(&self, client: &PlayerClient, video_id: &str, visitor: &str) -> reqwest::blocking::RequestBuilder {
        let mut context = json!({ "clientName": client.name, "clientVersion": client.version, "hl": "en", "visitorData": visitor });
        if let (Some(target), Some(extra)) = (context.as_object_mut(), (client.context)().as_object().cloned()) {
            target.extend(extra);
        }
        self.client()
            .post("https://www.youtube.com/youtubei/v1/player?prettyPrint=false")
            .header("user-agent", client.user_agent)
            .header("x-youtube-client-name", client.id)
            .header("x-youtube-client-version", client.version)
            .header("x-goog-visitor-id", visitor)
            .json(&json!({ "context": { "client": context }, "videoId": video_id }))
            .timeout(nabytune::loading::timeout(Duration::from_secs(12)))
    }

    fn resolve_as(&self, client: &PlayerClient, video_id: &str, visitor: &str) -> Result<Stream> {
        let requested = std::time::Instant::now();
        let player: Value = self.player_request(client, video_id, visitor)
            .send()?
            .error_for_status()?
            .json()?;

        check_playability(&player)?;
        let formats = player["streamingData"]["adaptiveFormats"].as_array().context("no adaptiveFormats")?;
        let format = [140, 139]
            .iter()
            .find_map(|itag| formats.iter().find(|f| f["itag"] == *itag && f["url"].is_string()))
            .context("no AAC audio stream with a plain URL")?;
        let content_length = format["contentLength"].as_str().and_then(|s| s.parse().ok()).context("no contentLength")?;
        anyhow::ensure!(content_length > 0 && content_length <= i64::MAX as u64, "invalid stream length");
        let length = stream_duration(format, &player);
        Ok(Stream {
            video_id: video_id.to_owned(),
            url: format["url"].as_str().unwrap().to_string(),
            content_length,
            expires_at: stream_expiry(&player, requested),
            rendition: format["itag"].as_u64().zip(format["lastModified"].as_str().filter(|v| !v.is_empty()).map(str::to_owned)),
            bitrate: format["averageBitrate"].as_u64().or_else(|| format["bitrate"].as_u64()).filter(|n| *n > 0),
            length,
            loudness_db: player["playerConfig"]["audioConfig"]["loudnessDb"].as_f64().unwrap_or(0.0) as f32,
            user_agent: client.user_agent,
        })
    }

    /// Songs matching `query`, as YouTube Music's search lists them (the "Songs" filter).
    pub fn search(&self, query: &str) -> Result<Vec<SearchItem>> {
        let response: Value = self
            .client()
            .post("https://music.youtube.com/youtubei/v1/search?prettyPrint=false")
            .header("origin", "https://music.youtube.com")
            .json(&json!({
                "context": { "client": { "clientName": "WEB_REMIX", "clientVersion": WEB_REMIX_VERSION, "hl": "en" } },
                "query": query,
                "params": "EgWKAQIIAWoKEAkQBRAKEAMQBA%3D%3D",
            }))
            .timeout(nabytune::loading::timeout(Duration::from_secs(20)))
            .send()?
            .error_for_status()?
            .json()?;
        if let Some(v) = response["responseContext"]["visitorData"].as_str() {
            self.visitor.lock().unwrap().get_or_insert_with(|| v.to_string());
        }
        let mut items = Vec::new();
        list_items(&response, &mut items);
        Ok(items.into_iter().filter_map(|item| song(item, None)).collect())
    }

    /// Search Music's browseable rows and two-column cards. Keep artists,
    /// albums and playlists distinct from playable results.
    pub fn search_cards(&self, query: &str, prefix: &str) -> Result<Vec<Card>> {
        let params = match prefix {
            "UC" => "EgWKAQIgAWoKEAkQBRAKEAMQBA%3D%3D",
            "MPRE" => "EgWKAQIYAWoKEAkQBRAKEAMQBA%3D%3D",
            "VL" => "EgWKAQIoAWoKEAkQBRAKEAMQBA%3D%3D",
            "" => "",
            _ => return Ok(vec![]),
        };
        let page = self.music("search", if params.is_empty() { json!({"query":query}) } else { json!({"query": query, "params": params}) })?;
        Ok(search_cards_from(&page, prefix))
    }

    /// The HTTP client, for other services (lossless addons) to share its connections.
    pub fn client(&self) -> reqwest::blocking::Client {
        nabytune::network::http()
    }

    pub fn reset_connection(&self) {
        *self.visitor.lock().unwrap() = None;
    }

    /// Discard stale response context together with an expired media link. Delivery
    /// owns the single refresh budget, checks the rendition and honors cancellation.
    pub fn refresh_stream(&self, video_id: &str) -> Result<Stream> {
        self.reset_connection();
        self.resolve(video_id)
    }

    /// Signs requests with this session from now on (None: as a visitor again).
    pub fn set_account(&self, cookie: Option<nabytune::profile::Profile>) {
        *self.account.lock().unwrap() = cookie;
    }

    /// Pins the session for an operation queued by the UI, even if the account later changes.
    pub fn account_snapshot(&self) -> Self {
        Self {
            visitor: Mutex::new(self.visitor.lock().unwrap().clone()),
            account: Mutex::new(self.account.lock().unwrap().clone()),
        }
    }

    pub fn signed_in(&self) -> bool {
        self.account.lock().unwrap().is_some()
    }

    /// A WEB_REMIX call to `endpoint`, signed as the account when one is signed in.
    fn music(&self, endpoint: &str, body: Value) -> Result<Value> {
        self.music_with_timeout(endpoint, body, None)
    }

    fn music_with_timeout(&self, endpoint: &str, body: Value, limit: Option<Duration>) -> Result<Value> {
        let profile = self.account.lock().unwrap().clone();
        if let Some(active) = &profile {
            active.verify(|| {
                let menu = self.music_request("account/account_menu", json!({}), limit, Some(active))?;
                Ok(account_text(&account_header(&menu)["channelHandle"]))
            }).map_err(|_| crate::account::SignInIssue::MissingSession)?;
        }
        self.music_request(endpoint, body, limit, profile.as_ref())
    }

    fn music_request(&self, endpoint: &str, body: Value, limit: Option<Duration>, profile: Option<&nabytune::profile::Profile>) -> Result<Value> {
        let mut request = json!({
            "context": { "client": { "clientName": "WEB_REMIX", "clientVersion": WEB_REMIX_VERSION, "hl": i18n::language(), "gl": "ID" } },
        });
        if let (Some(target), Some(extra)) = (request.as_object_mut(), body.as_object()) {
            target.extend(extra.clone());
        }
        let mut post = self
            .client()
            .post(format!("https://music.youtube.com/youtubei/v1/{endpoint}?prettyPrint=false"))
            .header("origin", "https://music.youtube.com")
            .header("x-origin", "https://music.youtube.com")
            .header("referer", "https://music.youtube.com/");
        if let Some(profile) = profile {
            let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
            let cookie = &profile.cookie;
            post = post.header("cookie", cookie.as_str()).header("x-goog-authuser", &profile.index);
            if !profile.page.is_empty() {
                post = post.header("x-goog-pageid", &profile.page);
                request["context"]["user"]["onBehalfOfUser"] = json!(profile.page);
            }
            if let Some(auth) = crate::account::authorization(cookie, now) {
                post = post.header("authorization", auth);
            }
        }
        if let Some(budget) = limit {
            post = post.timeout(budget);
        }
        let response = post.json(&request).send()?;
        if matches!(response.status().as_u16(), 401 | 403) && self.signed_in() {
            bail!("YouTube Music turned the sign-in away: sign in again in Settings");
        }
        let response = response.error_for_status()?;
        if limit.is_some() {
            let text = crate::lyrics::read_response(response).context("Invalid lyrics page")?;
            return Ok(serde_json::from_str(&text)?);
        }
        Ok(response.json()?)
    }

    fn browse(&self, body: Value) -> Result<Value> {
        self.music("browse", body)
    }

    /// A browse answer as it comes, for the examples that look into YouTube Music's pages.
    #[allow(dead_code)]
    pub fn browse_raw(&self, body: Value) -> Result<Value> {
        self.browse(body)
    }

    /// Who is signed in: their name, handle and photo.
    pub fn account_info(&self) -> Result<Account> {
        let profile = self.account.lock().unwrap().clone();
        let menu = self.music_request("account/account_menu", json!({}), None, profile.as_ref())?;
        let header = account_header(&menu);
        if let Some(active) = profile {
            active.verify(|| Ok(account_text(&header["channelHandle"]))).map_err(|_| crate::account::SignInIssue::MissingSession)?;
        }
        let name = account_text(&header["accountName"]);
        anyhow::ensure!(!name.is_empty(), "YouTube Music didn't name the account");
        Ok(Account { name, handle: account_text(&header["channelHandle"]), photo: last_thumbnail(&header["accountPhoto"]) })
    }

    /// The account's playlists (its own and saved ones), as cards; "Liked music" first.
    pub fn account_playlists(&self) -> Result<Vec<Card>> {
        let page = self.browse(json!({ "browseId": "FEmusic_liked_playlists" }))?;
        let mut found = Vec::new();
        find_all(&page, "musicTwoRowItemRenderer", &mut found);
        let mut cards: Vec<Card> = found
            .into_iter()
            .filter_map(|card| match shelf_item(&json!({ "musicTwoRowItemRenderer": card })) {
                Some(ShelfItem::Card(c)) if c.browse_id.is_some() => Some(c),
                _ => None,
            })
            .collect();
        // "Liked music" is VLLM; keep it at the front, once.
        cards.retain(|c| c.browse_id.as_deref() != Some("VLLM"));
        cards.insert(0, Card { title: "Liked music".into(), subtitle: "Auto playlist".into(), thumbnail: None, browse_id: Some("VLLM".into()), video_id: None });
        Ok(cards)
    }

    /// Adds a song to one of the account's playlists (`playlist_id` with or without "VL").
    pub fn add_to_playlist(&self, playlist_id: &str, video_id: &str) -> Result<()> {
        require_id(video_id)?;
        let id = playlist_id.trim_start_matches("VL");
        let done = self.music(
            "browse/edit_playlist",
            json!({ "playlistId": id, "actions": [{ "action": "ACTION_ADD_VIDEO", "addedVideoId": video_id, "dedupeOption": "DEDUPE_OPTION_SKIP" }] }),
        )?;
        anyhow::ensure!(done["status"].as_str() == Some("STATUS_SUCCEEDED"), "YouTube Music didn't add the song");
        Ok(())
    }

    /// YouTube Music's Home (the account's, when signed in), every shelf of it, then the
    /// newest albums as one more shelf. Home comes a few shelves at a time: the first page,
    /// then more after a continuation token each, as YouTube Music's own page loads them on
    /// scrolling down.
    pub fn home(&self) -> Result<Vec<Shelf>> {
        self.home_sections(None, false)
    }

    /// A manual shelf refresh can stop as soon as its carousel arrives.
    pub fn home_sections(&self, target: Option<&str>, keep_existing: bool) -> Result<Vec<Shelf>> {
        let first = self.browse(json!({ "browseId": "FEmusic_home" }))?;
        let mut token = next_page_token(&first);
        let mut pages = vec![first];
        let mut seen = std::collections::HashSet::new();
        while let Some(t) = token.take() {
            if let Some(title) = target {
                let mut renderers = Vec::new();
                find_all(pages.last().unwrap(), "musicCarouselShelfRenderer", &mut renderers);
                if renderers.iter().any(|s| runs(&s["header"]["musicCarouselShelfBasicHeaderRenderer"]["title"]) == title) { break; }
            }
            if pages.len() >= HOME_PAGES || !seen.insert(t.clone()) {
                break;
            }
            let page = match self.browse(json!({ "continuation": t })) {
                Ok(page) => page,
                Err(e) if keep_existing => return Err(e),
                Err(_) => break,
            };
            token = next_page_token(&page);
            pages.push(page);
        }
        let mut shelves: Vec<Shelf> = Vec::new();
        for page in &pages {
            let mut carousels = Vec::new();
            find_all(page, "musicCarouselShelfRenderer", &mut carousels);
            for shelf in carousels {
                let title = runs(&shelf["header"]["musicCarouselShelfBasicHeaderRenderer"]["title"]);
                // Podcast shelves ("Shows for you", "Podcasts", episodes): not playable here.
                let lower = title.to_lowercase();
                if title.is_empty() || ["podcast", "shows", "episode", "подкаст", "эпизод", "епізод", "шоу"].iter().any(|w| lower.contains(w)) {
                    continue;
                }
                let Some(contents) = shelf["contents"].as_array() else { continue };
                let items: Vec<ShelfItem> = contents.iter().filter_map(shelf_item).collect();
                // A shelf that comes twice (the same title) is kept once.
                if !items.is_empty() && !shelves.iter().any(|s| s.title == title) {
                    shelves.push(Shelf { title, items });
                }
            }
        }
        if target.is_some() {
            return Ok(shelves);
        }
        anyhow::ensure!(!shelves.is_empty(), "No playable home shelves");
        // The newest albums, from YouTube Music's own "new releases" page. Optional: Home stands without it.
        if let Ok(releases) = self.browse(json!({ "browseId": "FEmusic_new_releases_albums" })) {
            let items: Vec<ShelfItem> = releases["contents"]["singleColumnBrowseResultsRenderer"]["tabs"][0]["tabRenderer"]["content"]
                ["sectionListRenderer"]["contents"][0]["gridRenderer"]["items"]
                .as_array()
                .map(|items| items.iter().take(16).filter_map(shelf_item).collect())
                .unwrap_or_default();
            // Home may have its own "New releases" by now: one is plenty.
            if !items.is_empty() && !shelves.iter().any(|s| s.title == "New releases") {
                shelves.push(Shelf { title: "New releases".into(), items });
            }
        }
        anyhow::ensure!(!shelves.is_empty(), "YouTube Music's Home came back empty");
        Ok(shelves)
    }

    /// A list's first page and every page after it: YouTube Music sends a playlist about a
    /// hundred songs at a time, the rest after a continuation token each.
    fn list_pages(&self, first: Value) -> Vec<Value> {
        self.all_list_pages(first).0
    }

    /// The pages as `list_pages` reads them, and whether every one of them came (none was
    /// missing, and the list wasn't cut short at `MAX_LIST_PAGES`).
    fn all_list_pages(&self, first: Value) -> (Vec<Value>, bool) {
        let mut token = next_page_token(song_list(&first));
        let mut pages = vec![first];
        let mut seen = std::collections::HashSet::new();
        while let Some(t) = token.take() {
            if pages.len() >= MAX_LIST_PAGES || !seen.insert(t.clone()) {
                return (pages, false);
            }
            // A page that doesn't come keeps what came before: better most of a playlist than none.
            let Ok(page) = self.browse(json!({ "continuation": t })) else { return (pages, false) };
            token = next_page_token(&page);
            pages.push(page);
        }
        (pages, true)
    }

    /// The songs on a list's pages, the first page's from its song list only.
    fn songs_of(pages: &[Value], card: Option<&Card>) -> Vec<SearchItem> {
        let mut items = Vec::new();
        for (i, page) in pages.iter().enumerate() {
            list_items(if i == 0 { song_list(page) } else { page }, &mut items);
        }
        // A song in a playlist twice is listed once.
        let mut seen = std::collections::HashSet::new();
        items.into_iter().filter_map(|item| song(item, card)).filter(|t| seen.insert(t.video_id.clone())).collect()
    }

    /// The songs of a playlist or an album page, every page of them. Album tracks carry no
    /// artwork or artist of their own; the card's stand in.
    #[allow(dead_code)] // CLI example for browsing playlists.
    pub fn tracks(&self, browse_id: &str, card: &Card) -> Result<Vec<SearchItem>> {
        if let Some(mix) = mix_id(browse_id) {
            return self.mix(mix, &card.title);
        }
        let page = self.browse(json!({ "browseId": browse_id }))?;
        let tracks = Self::songs_of(&self.list_pages(page), Some(card));
        anyhow::ensure!(!tracks.is_empty(), "no songs in \"{}\"", card.title);
        Ok(tracks)
    }

    /// Likes, dislikes or clears a song's rating on the account.
    pub fn rate(&self, video_id: &str, rating: Rating) -> Result<()> {
        require_id(video_id)?;
        let endpoint = match rating {
            Rating::Like => "like/like",
            Rating::Dislike => "like/dislike",
            Rating::Indifferent => "like/removelike",
        };
        self.music(endpoint, json!({ "target": { "videoId": video_id } }))?;
        Ok(())
    }

    /// The account's liked songs, all of them, and whether every page of them came (so a
    /// song missing from them really isn't liked).
    pub fn liked_songs(&self) -> Result<(Vec<SearchItem>, bool)> {
        let card = Card { title: "Liked music".into(), subtitle: String::new(), thumbnail: None, browse_id: Some("VLLM".into()), video_id: None };
        let page = self.browse(json!({ "browseId": "VLLM" }))?;
        let (pages, complete) = self.all_list_pages(page);
        let songs = Self::songs_of(&pages, Some(&card));
        let complete = complete && likes_are_complete(&pages, songs.len());
        anyhow::ensure!(!songs.is_empty() || complete, "Could not verify the liked songs list");
        Ok((songs, complete))
    }

    /// Where a song's artist and album pages are: (artist, album) browse ids, as its row on
    /// YouTube Music links them.
    pub fn song_links(&self, video_id: &str) -> Result<(Option<String>, Option<String>)> {
        require_id(video_id)?;
        let next = self.music("next", json!({ "videoId": video_id, "isAudioOnly": true }))?;
        let mut panels = Vec::new();
        find_all(&next, "playlistPanelVideoRenderer", &mut panels);
        let mut found = (None, None);
        if let Some(p) = panels.into_iter().find(|p| p["videoId"].as_str() == Some(video_id)) {
            for run in p["longBylineText"]["runs"].as_array().map(Vec::as_slice).unwrap_or_default() {
                let browse = &run["navigationEndpoint"]["browseEndpoint"];
                let Some(id) = browse["browseId"].as_str() else { continue };
                let kind = browse["browseEndpointContextSupportConfigs"]["browseEndpointContextMusicConfig"]["pageType"].as_str().unwrap_or("");
                if kind.ends_with("ARTIST") || id.starts_with("UC") {
                    found.0.get_or_insert_with(|| id.to_string());
                } else if kind.ends_with("ALBUM") || id.starts_with("MPRE") {
                    found.1.get_or_insert_with(|| id.to_string());
                }
            }
        }
        Ok(found)
    }

    /// The artist best matching `name`, from YouTube Music's artist search.
    pub fn find_artist(&self, name: &str) -> Result<Option<String>> {
        let page = self.music("search", json!({ "query": name, "params": "EgWKAQIgAWoKEAkQBRAKEAMQBA%3D%3D" }))?;
        let mut items = Vec::new();
        list_items(&page, &mut items);
        let artists: Vec<(String, String)> = items
            .iter()
            .filter_map(|item| {
                let id = item["navigationEndpoint"]["browseEndpoint"]["browseId"].as_str()?;
                Some((runs(&item["flexColumns"][0]["musicResponsiveListItemFlexColumnRenderer"]["text"]), id.to_string()))
            })
            .collect();
        let wanted = name.to_lowercase();
        Ok(artists.iter().find(|(n, _)| n.to_lowercase() == wanted).or(artists.first()).map(|(_, id)| id.clone()))
    }

    /// The album best matching `name` by `artist`, from YouTube Music's album search.
    pub fn find_album(&self, name: &str, artist: &str) -> Result<Option<String>> {
        let page = self.music("search", json!({ "query": format!("{name} {artist}"), "params": "EgWKAQIYAWoKEAkQBRAKEAMQBA%3D%3D" }))?;
        let mut items = Vec::new();
        list_items(&page, &mut items);
        let albums: Vec<(String, String)> = items
            .iter()
            .filter_map(|item| {
                let id = item["navigationEndpoint"]["browseEndpoint"]["browseId"].as_str()?;
                Some((runs(&item["flexColumns"][0]["musicResponsiveListItemFlexColumnRenderer"]["text"]), id.to_string()))
            })
            .collect();
        let wanted = name.to_lowercase();
        Ok(albums.iter().find(|(n, _)| n.to_lowercase() == wanted).or(albums.first()).map(|(_, id)| id.clone()))
    }

    /// An artist's page: top songs, then their albums, singles and the like.
    pub fn artist(&self, browse_id: &str) -> Result<ArtistPage> {
        let page = self.browse(json!({ "browseId": browse_id }))?;
        let header = ["musicImmersiveHeaderRenderer", "musicVisualHeaderRenderer", "musicHeaderRenderer"]
            .iter()
            .map(|k| &page["header"][*k])
            .find(|h| h.is_object())
            .cloned()
            .unwrap_or(Value::Null);
        let mut out = ArtistPage {
            name: runs(&header["title"]),
            subtitle: runs(&header["subscriptionButton"]["subscribeButtonRenderer"]["longSubscriberCountText"])
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" "),
            thumbnail: last_thumbnail(&header["thumbnail"]["musicThumbnailRenderer"]["thumbnail"]),
            ..Default::default()
        };
        if out.subtitle.is_empty() {
            out.subtitle = runs(&header["subscriptionButton"]["subscribeButtonRenderer"]["subscriberCountText"]);
        }
        // "Mix" (startRadioButton, RDEM…) and "Shuffle" (playButton, RDAO…); failing those,
        // any watch link in the header with the same kind of id.
        out.radio = button_playlist(&header["startRadioButton"]);
        out.shuffle = button_playlist(&header["playButton"]).filter(|id| id.starts_with("RD"));
        if out.radio.is_none() || out.shuffle.is_none() {
            let mut ids = Vec::new();
            find_all(&header, "playlistId", &mut ids);
            let ids: Vec<&str> = ids.into_iter().filter_map(Value::as_str).collect();
            if out.radio.is_none() {
                out.radio = ids.iter().find(|id| id.starts_with("RDEM")).map(|id| id.to_string());
            }
            if out.shuffle.is_none() {
                out.shuffle = ids.iter().find(|id| id.starts_with("RDAO")).map(|id| id.to_string());
            }
        }
        let sections = page["contents"]["singleColumnBrowseResultsRenderer"]["tabs"][0]["tabRenderer"]["content"]["sectionListRenderer"]["contents"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        for section in &sections {
            if let Some(shelf) = section.get("musicShelfRenderer") {
                let mut items = Vec::new();
                list_items(shelf, &mut items);
                out.songs.extend(items.into_iter().filter_map(|item| song(item, None)));
            } else if let Some(shelf) = section.get("musicCarouselShelfRenderer") {
                let title = runs(&shelf["header"]["musicCarouselShelfBasicHeaderRenderer"]["title"]);
                let lower = title.to_lowercase();
                // Videos play as songs elsewhere; podcasts and episodes don't play here.
                if lower.is_empty() || ["video", "podcast", "episode"].iter().any(|w| lower.contains(w)) {
                    continue;
                }
                let cards: Vec<Card> = shelf["contents"]
                    .as_array()
                    .map(|items| items.iter().filter_map(|i| i.get("musicTwoRowItemRenderer")).filter_map(any_card).collect())
                    .unwrap_or_default();
                if !cards.is_empty() {
                    out.shelves.push((title, cards));
                }
            }
        }
        anyhow::ensure!(!out.name.is_empty() || !out.songs.is_empty(), "YouTube Music has no page for this artist");
        Ok(out)
    }

    /// An album's or playlist's header and songs.
    pub fn collection(&self, browse_id: &str, card: &Card) -> Result<(Header, Vec<SearchItem>)> {
        // A saved mix has no page to list: it's a radio, played from its start.
        if let Some(mix) = mix_id(browse_id) {
            let tracks = self.mix(mix, &card.title)?;
            let header = Header { title: card.title.clone(), subtitle: card.subtitle.clone(), byline: String::new(), thumbnail: card.thumbnail.clone() };
            return Ok((header, tracks));
        }
        let page = self.browse(json!({ "browseId": browse_id }))?;
        let mut headers = Vec::new();
        for key in ["musicResponsiveHeaderRenderer", "musicDetailHeaderRenderer", "musicEditablePlaylistDetailHeaderRenderer"] {
            find_all(&page, key, &mut headers);
            if !headers.is_empty() {
                break;
            }
        }
        let h = headers.first().copied().cloned().unwrap_or(Value::Null);
        // An editable playlist's header wraps the plain one.
        let h = if h["header"]["musicResponsiveHeaderRenderer"].is_object() { h["header"]["musicResponsiveHeaderRenderer"].clone() } else { h };
        let thumbnail = last_thumbnail(&h["thumbnail"]["musicThumbnailRenderer"]["thumbnail"])
            .or_else(|| last_thumbnail(&h["thumbnail"]["croppedSquareThumbnailRenderer"]["thumbnail"]))
            .or_else(|| card.thumbnail.clone());
        let header = Header {
            title: Some(runs(&h["title"])).filter(|t| !t.is_empty()).unwrap_or_else(|| card.title.clone()),
            subtitle: Some(runs(&h["subtitle"])).filter(|t| !t.is_empty()).unwrap_or_else(|| card.subtitle.clone()),
            byline: runs(&h["straplineTextOne"]),
            thumbnail,
        };
        let filled = Card { thumbnail: header.thumbnail.clone(), subtitle: if header.byline.is_empty() { card.subtitle.clone() } else { header.byline.clone() }, ..card.clone() };
        let tracks = Self::songs_of(&self.list_pages(page), Some(&filled));
        anyhow::ensure!(!tracks.is_empty(), "no songs in \"{}\"", header.title);
        Ok((header, tracks))
    }

    /// A mix's songs (a saved "Mix" or radio, `RD…`): its first batch or two as YouTube
    /// Music's player would queue them.
    fn mix(&self, playlist_id: &str, title: &str) -> Result<Vec<SearchItem>> {
        let first = self.radio_start(None, playlist_id, None)?;
        let mut tracks = first.tracks;
        if let Some(token) = first.continuation.filter(|_| tracks.len() < 80) {
            if let Ok(more) = self.radio_more(playlist_id, &token) {
                tracks.extend(more.tracks);
            }
        }
        let mut seen = std::collections::HashSet::new();
        tracks.retain(|t| seen.insert(t.video_id.clone()));
        anyhow::ensure!(!tracks.is_empty(), "no songs in \"{title}\"");
        Ok(tracks)
    }

    /// One song by its id (from a shared link): as YouTube Music's player lists it, first in
    /// its own radio.
    pub fn song(&self, video_id: &str) -> Result<SearchItem> {
        let page = self.radio_start(Some(video_id), &format!("RDAMVM{video_id}"), None)?;
        page.tracks.into_iter().find(|t| t.video_id == video_id).ok_or_else(|| anyhow::anyhow!("YouTube Music doesn't know that song"))
    }

    /// Songs like this one: YouTube Music's radio for it (what plays after it on autoplay),
    /// without the song itself.
    pub fn radio(&self, video_id: &str) -> Result<Vec<SearchItem>> {
        let page = self.radio_start(Some(video_id), &format!("RDAMVM{video_id}"), None)?;
        Ok(page.tracks.into_iter().filter(|t| t.video_id != video_id).collect())
    }

    /// The first batch of a radio (about 50 songs; about 25 for a chip's flavour), with its
    /// chips and continuation. `playlist_id` is a song's radio ("RDAMVM" + its id, with
    /// `video_id` the song, which then comes first), an artist's (`ArtistPage::radio` or
    /// `shuffle`, no `video_id` needed), or a chip's `playlist_id` and `params`.
    pub fn radio_start(&self, video_id: Option<&str>, playlist_id: &str, params: Option<&str>) -> Result<RadioPage> {
        if let Some(id) = video_id { require_id(id)?; }
        anyhow::ensure!(!playlist_id.contains("file:"), "Local radio is unavailable");
        let mut body = json!({ "playlistId": playlist_id, "isAudioOnly": true, "enablePersistentPlaylistPanel": true });
        if let Some(id) = video_id {
            body["videoId"] = json!(id);
        }
        if let Some(params) = params {
            body["params"] = json!(params);
        }
        let next = self.music("next", body)?;
        Ok(radio_page(&next, playlist_id))
    }

    /// The radio's next batch, from the last batch's `continuation`. Batches overlap a lot:
    /// YouTube Music's own player drops what its queue already holds, and so must the caller
    /// (`radio_refill` does). No chips here.
    pub fn radio_more(&self, playlist_id: &str, continuation: &str) -> Result<RadioPage> {
        let next = self.music(
            "next",
            json!({ "playlistId": playlist_id, "continuation": continuation, "isAudioOnly": true, "enablePersistentPlaylistPanel": true }),
        )?;
        Ok(radio_page(&next, playlist_id))
    }

    /// At least `want` songs for a radio that aren't in `seen` (the queue so far, oldest
    /// first), when YouTube Music has them. Follows the continuation for up to three batches;
    /// a radio's continuations circle the same hundred-odd songs, so when they run dry it
    /// starts over from the newest song (`seen`'s last, or the newest new one), in the same
    /// flavour when `chip` names one ("Discover"...).
    ///
    /// The answer holds only new songs. Its `playlist_id` and `continuation` are where to go
    /// on from (a new radio's after a restart); its `chips` are empty unless the radio
    /// restarted, and then they're the new seed's, with the one now playing selected.
    pub fn radio_refill(
        &self,
        playlist_id: &str,
        continuation: Option<&str>,
        chip: Option<&str>,
        seen: &[String],
        want: usize,
    ) -> Result<RadioPage> {
        let fresh = |tracks: Vec<SearchItem>, out: &mut Vec<SearchItem>| {
            for t in tracks {
                if !seen.contains(&t.video_id) && !out.iter().any(|o| o.video_id == t.video_id) {
                    out.push(t);
                }
            }
        };
        let mut out = RadioPage { playlist_id: playlist_id.to_string(), continuation: continuation.map(str::to_string), ..Default::default() };
        let mut tries = 0;
        while out.tracks.len() < want && tries < 3 {
            let Some(token) = out.continuation.clone() else { break };
            tries += 1;
            let before = out.tracks.len();
            let batch = self.radio_more(&out.playlist_id, &token)?;
            out.continuation = batch.continuation;
            fresh(batch.tracks, &mut out.tracks);
            // Two new songs or fewer in a batch of ~50: the radio has gone round.
            if out.tracks.len() - before <= 2 {
                break;
            }
        }
        if out.tracks.len() >= want {
            return Ok(out);
        }
        let Some(seed) = out.tracks.last().map(|t| t.video_id.clone()).or_else(|| seen.last().cloned()) else {
            return Ok(out);
        };
        let mut page = self.radio_start(Some(seed.as_str()), &format!("RDAMVM{seed}"), None)?;
        let wanted = chip.map(str::to_lowercase).filter(|c| c != "all");
        if let Some(found) = wanted.and_then(|w| page.chips.iter().find(|c| c.label.to_lowercase() == w && !c.selected).cloned()) {
            let flavoured = self.radio_start(None, &found.playlist_id, found.params.as_deref())?;
            let chips = page.chips.iter().map(|c| RadioChip { selected: c.label == found.label, ..c.clone() }).collect();
            page = RadioPage { chips, ..flavoured };
        }
        fresh(page.tracks, &mut out.tracks);
        out.playlist_id = page.playlist_id;
        out.continuation = page.continuation;
        out.chips = page.chips;
        Ok(out)
    }

    /// The playlist id of an artist's radio ("RDEM…"), from their page.
    #[allow(dead_code)] // examples/radio.rs; the artist page carries its radio already
    pub fn artist_radio(&self, browse_id: &str) -> Result<Option<String>> {
        Ok(self.artist(browse_id)?.radio)
    }

    /// Every version of a track's lyrics there is, best first: synced from the lyric
    /// providers, then YouTube Music's own text. All asked at once.
    pub fn lyrics_status(&self, video_id: &str, title: &str, artist: &str, length: Duration) -> (Vec<crate::lyrics::Found>, bool) {
        let ((mut found, failed), plain) = std::thread::scope(|s| {
            let plain = s.spawn(|| self.song_lyrics(video_id, length.as_secs()));
            (
                crate::lyrics::fetch_status(&self.client(), title, artist, length),
                plain.join().ok().and_then(Result::ok),
            )
        });
        let unreachable = failed && plain.is_none();
        found.extend(plain.flatten());
        crate::lyrics::matching::rank(&mut found, length.as_secs());
        (found, unreachable)
    }

    /// Browse just the song's lyrics tab. A slow page must not hold up all
    /// timed candidates for two full application-wide HTTP timeouts.
    fn song_lyrics(&self, video_id: &str, secs: u64) -> Result<Option<crate::lyrics::Found>> {
        require_id(video_id)?;
        let start = std::time::Instant::now();
        let response = self
            .client()
            .post("https://music.youtube.com/youtubei/v1/next?prettyPrint=false")
            .header("origin", "https://music.youtube.com")
            .timeout(Duration::from_millis(2600))
            .json(&json!({
                "context":{"client":{"clientName":"WEB_REMIX","clientVersion":WEB_REMIX_VERSION,"hl":"en","gl":"ID"}},
                "videoId":video_id
            }))
            .send()?
            .error_for_status()?;
        let body = crate::lyrics::read_response(response).context("Invalid song page")?;
        let next: Value = serde_json::from_str(&body)?;
        let Some(id) = lyrics_tab(&next) else { return Ok(None) };
        let budget = Duration::from_secs(5)
            .saturating_sub(start.elapsed())
            .max(Duration::from_millis(100));
        let page = self.music_with_timeout("browse", json!({"browseId":id}), Some(budget))?;
        Ok(lyrics_on_page(&page, secs))
    }

    /// An image, decoded.
    /// A song's cover, as large as there is: an album's at 800 px, or for a music video its
    /// HD thumbnail (YouTube lists the 480 px one; 1280 px or 640 px ones usually exist).
    pub fn cover_image(&self, url: &str) -> Result<image::RgbaImage> {
        if let Some(id) = url.split("/vi/").nth(1).or_else(|| url.split("/vi_webp/").nth(1)).and_then(|rest| rest.split('/').next()) {
            for name in ["maxresdefault", "sddefault", "hqdefault"] {
                // A missing size answers 404, or a 120 px grey placeholder.
                if let Ok(img) = self.image(&format!("https://i.ytimg.com/vi/{id}/{name}.jpg")) {
                    if img.width() > 200 {
                        return Ok(img);
                    }
                }
            }
        }
        self.image(&sized(url, 800))
    }

    pub fn image(&self, url: &str) -> Result<image::RgbaImage> {
        let bytes = self.client().get(url).send()?.error_for_status()?.bytes()?;
        Ok(image::load_from_memory(&bytes)?.to_rgba8())
    }

    /// For the command-line examples. Playback uses the progressive reader.
    #[allow(dead_code)]
    pub fn download(&self, stream: &Stream) -> Result<Vec<u8>> {
        stream.download(&self.client(), &std::sync::atomic::AtomicBool::new(false))
    }
}

fn stream_expiry(player: &Value, requested: std::time::Instant) -> Option<std::time::Instant> {
    let value = &player["streamingData"]["expiresInSeconds"];
    let seconds = value.as_u64().or_else(|| value.as_str()?.parse().ok())?;
    requested.checked_add(Duration::from_secs(seconds))
}

// The video duration is rounded to seconds and may include a longer video
// track. Prefer the actual audio rendition's timing when available.
fn stream_duration(format: &Value, player: &Value) -> Duration {
    let number = |v: &Value| v.as_u64().or_else(|| v.as_str()?.parse().ok()).filter(|&n| n != 0);
    number(&format["approxDurationMs"]).map(Duration::from_millis)
        .or_else(|| number(&player["videoDetails"]["lengthSeconds"]).map(Duration::from_secs))
        .unwrap_or_default()
}

impl Stream {
    pub fn quality(&self) -> String {
        match self.bitrate {
            Some(n) => format!("AAC {} kbps", n.saturating_add(500) / 1000),
            None => "AAC".into(),
        }
    }

    /// A precise inclusive range. Accept YouTube's query protocol (often HTTP
    /// 200) and standard HTTP ranges. Never concatenate a duplicate or short
    /// response as though it came from another offset. Strip signed URLs from errors.
    pub fn range(&self, http: &reqwest::blocking::Client, start: u64, end: u64, cancel: &std::sync::atomic::AtomicBool) -> Result<Vec<u8>> {
        anyhow::ensure!(start <= end && end < self.content_length && end - start < CHUNK, "invalid byte range");
        let count = end - start + 1;
        let request = |query: bool| -> Result<Vec<u8>> {
            let range = format!("{start}-{end}");
            let request = if query {
                let separator = if self.url.contains('?') { '&' } else { '?' };
                http.get(format!("{}{separator}range={range}", self.url))
            } else {
                http.get(&self.url).header("range", format!("bytes={range}"))
            };
            let response = request.header("user-agent", self.user_agent).timeout(nabytune::loading::timeout(Duration::from_secs(12)))
                .send().and_then(|r| r.error_for_status()).map_err(reqwest::Error::without_url)?;
            if let Some(header) = response.headers().get("content-range") {
                let expected = format!("bytes {range}/{}", self.content_length);
                anyhow::ensure!(header.to_str().ok() == Some(expected.as_str()), "unexpected byte range");
            } else {
                anyhow::ensure!(query || start == 0, "range request ignored");
            }
            read_audio(response, count, cancel)
        };
        check_cancelled(cancel)?;
        request(true).or_else(|e| {
            // A different range syntax cannot fix a rejected or rate-limited request.
            if access_denied(&e) {
                return Err(e);
            }
            check_cancelled(cancel)?;
            request(false)
        })
    }

    /// A bounded fallback for containers that cannot be probed progressively.
    pub fn download(&self, http: &reqwest::blocking::Client, cancel: &std::sync::atomic::AtomicBool) -> Result<Vec<u8>> {
        anyhow::ensure!((1..=32 * CHUNK).contains(&self.content_length), "stream too large for buffered fallback");
        let mut bytes = Vec::new();
        while (bytes.len() as u64) < self.content_length {
            let start = bytes.len() as u64;
            let end = (start + CHUNK).min(self.content_length) - 1;
            match self.range(http, start, end, cancel) {
                Ok(chunk) => bytes.extend_from_slice(&chunk),
                Err(e) if start == 0 && !access_denied(&e) => {
                    // A server ignoring Range may still provide the whole object.
                    check_cancelled(cancel)?;
                    let response = http.get(&self.url).header("user-agent", self.user_agent)
                        .timeout(nabytune::loading::timeout(Duration::from_secs(20)))
                        .send().and_then(|r| r.error_for_status()).map_err(reqwest::Error::without_url)?;
                    return read_audio(response, self.content_length, cancel);
                }
                Err(e) => return Err(e),
            }
        }
        Ok(bytes)
    }
}

/// Preserve the reason at every lookup, including alternate search, decoder
/// restarts and a metadata refresh. Only this category may cross into the UI.
pub(crate) fn playback_fault(error: &anyhow::Error) -> Option<nabytune::loading::NetworkFault> {
    use nabytune::loading::NetworkFault;
    if let Some(reason) = error.downcast_ref::<PlaybackDenied>() {
        return Some(reason.0);
    }
    let http = error.downcast_ref::<reqwest::Error>()?;
    Some(match http.status().map(|s| s.as_u16()) {
        Some(code) => NetworkFault::from_status(code),
        _ if http.is_timeout() => NetworkFault::Timeout,
        _ => NetworkFault::Interrupted,
    })
}

fn access_denied(error: &anyhow::Error) -> bool {
    playback_fault(error).is_some_and(nabytune::loading::NetworkFault::stops_playback)
}

fn check_cancelled(cancel: &std::sync::atomic::AtomicBool) -> Result<()> {
    anyhow::ensure!(!nabytune::loading::stopped() && !cancel.load(std::sync::atomic::Ordering::Acquire), "playback cancelled");
    Ok(())
}

fn read_audio(mut response: reqwest::blocking::Response, count: u64, cancel: &std::sync::atomic::AtomicBool) -> Result<Vec<u8>> {
    use std::io::Read;
    anyhow::ensure!(response.content_length().is_none_or(|n| n == count), "incorrect audio length");
    let mut bytes = Vec::new();
    let mut block = [0_u8; 16 * 1024];
    loop {
        check_cancelled(cancel)?;
        let n = response.read(&mut block)?;
        if n == 0 {
            break;
        }
        anyhow::ensure!((bytes.len() + n) as u64 <= count, "oversized audio response");
        bytes.extend_from_slice(&block[..n]);
    }
    anyhow::ensure!(bytes.len() as u64 == count, "incomplete audio response");
    Ok(bytes)
}

#[cfg(test)]
mod playability_tests {
    use super::*;
    use nabytune::loading::{NetworkFault::*, SOURCE};

    #[test]
    fn native_player_never_transfers_library_credentials_or_confirms_on_behalf_of_a_listener() {
        let yt = YouTube::new();
        for profile in [None, Some(nabytune::profile::Profile::parse("fixture=private-value").unwrap())] {
            yt.set_account(profile);
            let request = yt.player_request(&PLAYER_CLIENTS[0], "abcdefghijk", "visitor").build().unwrap();
            for header in ["cookie", "authorization", "x-goog-authuser", "x-goog-pageid"] {
                assert!(!request.headers().contains_key(header));
            }
            let body = request.body().unwrap().as_bytes().unwrap();
            let json: Value = serde_json::from_slice(body).unwrap();
            assert_eq!(json["videoId"], "abcdefghijk");
            assert!(!json.to_string().contains("private-value"));
            assert!(json.get("contentCheckOk").is_none() && json.get("racyCheckOk").is_none());
        }
    }

    #[test]
    fn expiry_uses_the_supplied_lifetime_only() {
        let start = std::time::Instant::now();
        for value in [json!("60"), json!(60)] {
            assert_eq!(stream_expiry(&json!({"streamingData":{"expiresInSeconds": value}}), start),
                Some(start + Duration::from_secs(60)));
        }
        assert!(stream_expiry(&json!({}), start).is_none());
        assert!(stream_expiry(&json!({"streamingData":{"expiresInSeconds": "-1"}}), start).is_none());
    }

    #[test]
    fn decisions_keep_the_reason_without_leaking_provider_text() {
        for (status, fault) in [
            ("LOGIN_REQUIRED", LoginRequired), ("AGE_CHECK_REQUIRED", AgeCheck),
            ("CONTENT_CHECK_REQUIRED", ContentCheck), ("RESTRICTED", Restricted), ("UNPLAYABLE", Unavailable),
        ] {
            let reply = json!({"playabilityStatus":{"status":status,"reason":"dummy@example.com https://example.com/?secret"}});
            let error = check_playability(&reply).unwrap_err().context("lookup");
            assert!(access_denied(&error));
            assert_eq!(playback_fault(&error), Some(fault));
            let report = fault.diagnostics(SOURCE);
            assert!(report.ends_with(&format!("stage=source | reason={status}")));
            assert!(!report.contains("example"));
            assert!(!error.to_string().contains("secret"));
        }
        assert!(check_playability(&json!({"playabilityStatus":{"status":"OK"}})).is_ok());
        for reply in [json!({}), json!({"playabilityStatus":{"status":"secret"}})] {
            let err = check_playability(&reply).unwrap_err();
            assert!(!err.to_string().contains("secret"));
            assert!(!access_denied(&err));
        }
    }
}

#[cfg(test)]
mod suggestion_tests {
    use super::*;

    #[test]
    fn keeps_distinct_query_suggestions_in_provider_order() {
        let row = |query: &str| json!({
            "searchSuggestionRenderer": {
                "navigationEndpoint": { "searchEndpoint": { "query": query } }
            }
        });
        let response = json!({ "contents": [
            row("Crazy"), row("crazy frog"), row("CRAZY FROG"), row("crazy rasta"),
            { "searchSuggestionRenderer": { "suggestion": { "runs": [{ "text": "crazy " }, { "text": "for you" }] } } },
            { "musicResponsiveListItemRenderer": { "title": "A song result" } },
            row(" "), row("crazy remix"), row("crazy live"), row("crazy karaoke"), row("crazy piano")
        ] });
        assert_eq!(
            suggestion_queries(&response, "crazy"),
            ["crazy frog", "crazy rasta", "crazy for you", "crazy remix", "crazy live", "crazy karaoke"],
        );
        assert!(suggestion_queries(&Value::Null, "crazy").is_empty());
    }
}

/// An absent renderer or a dropped row isn't proof of a removed like.
fn likes_are_complete(pages: &[Value], count: usize) -> bool {
    let mut rows = 0;
    for (i, page) in pages.iter().enumerate() {
        let mut lists = Vec::new();
        if i == 0 {
            find_all(page, "musicPlaylistShelfRenderer", &mut lists);
        } else {
            find_all(page, "musicPlaylistShelfContinuation", &mut lists);
            find_all(page, "appendContinuationItemsAction", &mut lists);
        }
        // A new list/row format or an incomplete continuation can still add
        // parsed songs, but is never authoritative for removing existing likes.
        let [list] = lists.as_slice() else { return false };
        let Some(contents) = list["contents"].as_array().or_else(|| list["continuationItems"].as_array()) else { return false };
        let more = i + 1 < pages.len();
        if next_page_token(list).is_some_and(|t| !t.is_empty()) != more { return false; }
        if !more && list.get("continuations").is_some_and(|v| v.as_array().is_none_or(|a| !a.is_empty())) {
            return false;
        }
        let before = rows;
        for (n, row) in contents.iter().enumerate() {
            if row["musicResponsiveListItemRenderer"].is_object() {
                rows += 1;
            } else if !(more && n + 1 == contents.len() && row["continuationItemRenderer"].is_object()) {
                return false;
            }
        }
        if rows == before { return false; }
    }
    rows == count && count > 0
}

#[cfg(test)]
mod safety_tests {
    use super::*;

    #[test]
    fn prefers_audio_milliseconds_to_rounded_video_length() {
        let video = json!({"videoDetails": {"lengthSeconds": "19"}});
        for value in [json!(18120), json!("18120")] {
            assert_eq!(stream_duration(&json!({"approxDurationMs": value}), &video), Duration::from_millis(18120));
        }
        for value in [json!(""), json!(0), json!(null), json!("-1")] {
            assert_eq!(stream_duration(&json!({"approxDurationMs": value}), &video), Duration::from_secs(19));
        }
        assert_eq!(stream_duration(&Value::Null, &Value::Null), Duration::ZERO);
    }

    #[test]
    fn ids_are_strict_before_network_calls() {
        for bad in ["", "file:C:/a.mp3", "file:a.flac", "aaaaaaaaaa/", "123", "https://youtu.be/abc"] {
            assert!(require_id(bad).is_err());
        }
        assert_eq!(VideoId::parse("Aa0-bb_cc22").unwrap().get(), "Aa0-bb_cc22");
    }

    #[test]
    fn unknown_response_cannot_clear_hearts() {
        assert!(!likes_are_complete(&[json!({})], 0));
        let page = json!({"musicPlaylistShelfRenderer":{"contents":[{"musicResponsiveListItemRenderer":{}}]}});
        assert!(!likes_are_complete(std::slice::from_ref(&page), 0));
        assert!(likes_are_complete(std::slice::from_ref(&page), 1));
        assert!(!likes_are_complete(&[page.clone(), json!({})], 1));
        let mut partial = page;
        let rows = partial["musicPlaylistShelfRenderer"]["contents"].as_array_mut().unwrap();
        rows.push(json!({"futureMusicRow":{}}));
        assert!(!likes_are_complete(std::slice::from_ref(&partial), 1));
        partial["musicPlaylistShelfRenderer"]["contents"][1] = json!({
            "continuationItemRenderer":{"continuationEndpoint":{"continuationCommand":{"token":"more"}}}
        });
        assert!(!likes_are_complete(std::slice::from_ref(&partial), 1));
        let next = json!({"appendContinuationItemsAction":{"continuationItems":[{"musicResponsiveListItemRenderer":{}}]}});
        assert!(likes_are_complete(&[partial.clone(), next.clone()], 2));
        assert!(!likes_are_complete(&[partial, next], 1));
    }
}

fn search_cards_from(page: &Value, prefix: &str) -> Vec<Card> {
    let mut items = Vec::new();
    list_items(page, &mut items);
    let mut cards = Vec::new();
    find_all(page, "musicTwoRowItemRenderer", &mut cards);
    let mut heroes = Vec::new();
    find_all(page, "musicCardShelfRenderer", &mut heroes);
    let heroes = heroes.into_iter().filter_map(|hero| {
        let title = &hero["title"];
        let id = title["runs"][0]["navigationEndpoint"]["browseEndpoint"]["browseId"]
            .as_str()
            .or_else(|| hero["onTap"]["browseEndpoint"]["browseId"].as_str())?;
        Some(Card {
            title: runs(title),
            subtitle: runs(&hero["subtitle"]),
            thumbnail: last_thumbnail(&hero["thumbnail"]["musicThumbnailRenderer"]["thumbnail"]),
            browse_id: Some(id.to_owned()),
            video_id: None,
        })
    });
    let mut seen = std::collections::HashSet::new();
    let rows = items.into_iter().filter_map(|item| {
        let id = item["navigationEndpoint"]["browseEndpoint"]["browseId"].as_str()?;
        let column = |i: usize| runs(&item["flexColumns"][i]["musicResponsiveListItemFlexColumnRenderer"]["text"]);
        Some(Card {
            title: column(0),
            subtitle: column(1),
            video_id: None,
            browse_id: Some(id.to_owned()),
            thumbnail: last_thumbnail(&item["thumbnail"]["musicThumbnailRenderer"]["thumbnail"]),
        })
    });
    heroes
        .chain(rows)
        .chain(cards.into_iter().filter_map(any_card))
        .filter(|c| {
            !c.title.is_empty()
                && c.browse_id.as_ref().is_some_and(|id| {
                    ["UC", "MPRE", "VL"].iter().any(|p| id.starts_with(p)) && id.starts_with(prefix) && seen.insert(id.clone())
                })
        })
        .take(40)
        .collect()
}

#[test]
fn quick_catalog_only_contains_playable_songs_and_artist_links() {
    let row = |id: &str| {
        json!({"musicResponsiveListItemRenderer":{
            "playlistItemData":{"videoId":id},
            "flexColumns":[{"musicResponsiveListItemFlexColumnRenderer":{"text":{"runs":[{"text":"Magnetic"}]}}},
                {"musicResponsiveListItemFlexColumnRenderer":{"text":{"runs":[{"text":"Song • ILLIT • Super Real Me • 2:41"}]}}}]
        }})
    };
    let artist = json!({"musicCardShelfRenderer":{"title":{"runs":[{"text":"ILLIT","navigationEndpoint":{"browseEndpoint":{"browseId":"UCexample"}}}]}}});
    let (songs, artists) = quick_results(&json!([row("a1_b2-c3d4e"), row("invalid"), row("a1_b2-c3d4e")]), &artist);
    assert_eq!(songs.len(), 1);
    assert_eq!(songs[0].artist, "ILLIT");
    assert_eq!(songs[0].duration, "2:41");
    assert_eq!(artists.len(), 1);
    assert_eq!(artists[0].title, "ILLIT");
}

#[test]
fn mixed_results_keep_only_distinct_music_pages() {
    let row = |id: &str| json!({"musicResponsiveListItemRenderer":{
        "navigationEndpoint":{"browseEndpoint":{"browseId":id}},
        "flexColumns":[{"musicResponsiveListItemFlexColumnRenderer":{"text":{"runs":[{"text":"An artist"}]}}}]
    }});
    let page = json!([row("UC123"),row("MPREabc"),row("UC123"),row("VLabc"),row("MPSPno")]);
    assert_eq!(search_cards_from(&page,"").len(), 3);
    assert_eq!(search_cards_from(&page,"MPRE").len(), 1);
}
