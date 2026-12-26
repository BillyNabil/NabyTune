//! NabyTune, natively: GPUI CE + gpui-motion for the UI, a Rust engine for the sound.
//!
//! The layout follows NabyTune's WebView design (web/app/src/shell: TitleBar,
//! DockPlayer, desktop.css): a title bar with tabs and search on the window's
//! Mica, the page on a translucent layer, an acrylic dock with real backdrop
//! blur, and a side panel for lyrics and the queue. It searches YouTube Music
//! and plays for real (youtube.rs → decoder.rs → audio.rs).

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod account;
use nabytune::profile;
mod addon;
mod ambient;
mod appearance;
mod audio;
mod blend;
mod decoder;
mod delivery;
mod readahead;
mod desktop_lyrics;
#[cfg_attr(not(windows), path = "floating_window_linux.rs")]
mod floating_window;
mod fluid;
mod eq;
use nabytune::i18n;
#[cfg(not(windows))]
mod instance;
mod integrations;
mod listen_along;
mod library;
mod library_page;
mod local;
mod local_files;
mod lyrics;
mod lyrics_sources;
mod main_window;
mod media;
#[cfg(not(windows))]
mod blur;
#[cfg(not(windows))]
mod mica;
mod mini;
mod discord;
mod onboarding;
mod pages;
mod radio;
mod queue;
mod romaji;
mod search_box;
mod search;
mod browse;
mod discovery;
mod chrome;
mod controls;
mod lyrics_view;
mod lyric_layout;
mod lyric_tools;
mod lyric_sync;
mod player;
use nabytune::{loading, transport, writer};
mod prefetch;
mod streaming;
mod stage;
mod settings;
mod settings_page;
mod together;
mod share;
mod shelf;
#[cfg(windows)]
mod smooth_move;
mod window_frame;
mod snapshot;
mod stats;
mod stats_page;
mod track_menu;
#[cfg_attr(not(windows), path = "tray_linux.rs")]
mod tray;
mod updater;
mod updates;
mod sleeve;
mod youtube;

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use appearance::{accent, accent_wash, on_accent, Material};
use gpui::{
    actions, deferred, div, img, prelude::*, px, relative, rgb, rgba, AnyElement, App, Context, Entity, FocusHandle,
    Focusable, FontWeight, KeyBinding, ObjectFit, Pixels, RenderImage, SharedString, StyledImage, Subscription, Window,
    WindowControlArea,
};
use gpui_ce_motion::{Easing, GestureState, GestureTargets, Motion, MotionState, Spring, Target, Transition};
use i18n::{songs, t, tf};
use image::RgbaImage;
use chrome::{action, artwork, brand_mark, clock_seconds, icon, short_error, volume_glyph};
use window_frame::FrameArea;
use search_box::{Dismissed, SearchBox, Submitted};

// ---- NabyTune's desktop tokens (web/app/src/styles/desktop.css, dark) ---------------------
mod fonts;
use fonts::{display_font, icon_font, text_font};
/// The page's layer over the backdrop: rgb(58 58 58 / 0.3).
const LAYER: u32 = 0x3a3a_3a4d;
/// Hairlines: white at 6%.
const STROKE: u32 = 0xffff_ff0f;
const SUBTLE: u32 = 0xffff_ff0d;
const SUBTLE_STRONG: u32 = 0xffff_ff14;
/// The dock: rgb(44 44 44 / 0.6) over a 28 px backdrop blur.
const DOCK: u32 = 0x2c2c_2c99;
/// Panels: rgb(40 40 40 / 0.8) over a 30 px backdrop blur.
const GLASS: u32 = 0x2828_28cc;
const SECONDARY: u32 = 0xffff_ffbe;
const TERTIARY: u32 = 0xffff_ff99;
/// Acrylic's dark tint, over the compositor's blur.
#[cfg(not(windows))]
const ACRYLIC_TINT: u32 = 0x2020_20b3;
/// The window's ground with the Solid material: Windows 11's dark app background.
const SOLID: u32 = 0x202020;
const PANEL: f32 = 340.0;
const SEEK: f32 = 440.0;
/// The dock's volume slider.
const VOLUME: f32 = 92.0;
actions!(
    nabytune,
    [
        CloseWindow,
        FocusSearch,
        RefreshHome,
        NextControl,
        PrevControl,
        TogglePlay,
        CloseFullScreen,
        SeekBack,
        SeekForward,
        VolumeUp,
        VolumeDown,
        NextTrack,
        PreviousTrack,
        ToggleMute,
        LikeSong,
        ToggleFullScreen,
        OpenSettings,
        GoBack,
        MiniPlayer,
        LyricsEarlier,
        LyricsLater,
        ToggleShuffle,
        CycleRepeat,
        DesktopLyrics
    ]
);

/// Where the one-key shortcuts work: anywhere in the app but a text field.
const PLAYER_KEYS: &str = "NabyTune && !SearchBox";

/// The keyboard shortcuts, as Settings lists them: (keys, what they do).
const SHORTCUTS: [(&str, &str); 20] = [
    ("Tab / Shift + Tab", "Move between controls"),
    ("F5", "Refresh Home"),
    ("Space", "Play or pause"),
    ("← / →", "Back or ahead 5 seconds"),
    ("↑ / ↓", "Volume up or down"),
    ("Ctrl + → / ←", "Next or previous song"),
    ("M", "Mute"),
    ("L", "Like the song"),
    ("S", "Shuffle"),
    ("R", "Repeat"),
    ("F", "Full screen"),
    ("Esc", "Leave full screen"),
    ("[ / ]", "Lyrics earlier or later"),
    ("Ctrl + M", "Mini player"),
    ("Ctrl + D", "Lyrics on the desktop"),
    ("Ctrl + F", "Search"),
    ("Ctrl + P", "Play or pause"),
    ("Ctrl + ,", "Settings"),
    ("Alt + ←", "Back"),
    ("Mouse back", "Back"),
];

/// How a lyric column is set: the side panel's, or the full-screen player's.
#[derive(Clone, Copy, PartialEq)]
struct LyricStyle {
    text: f32,
    line_height: f32,
    gap: f32,
    pad: f32,
    /// Where the sung line sits, as a fraction of the view's height.
    anchor: f32,
    /// Blur per line of distance from the sung line, and its ceiling (px).
    blur_step: f32,
    blur_max: f32,
}

const PANEL_LYRICS: LyricStyle =
    LyricStyle { text: 22.0, line_height: 30.0, gap: 16.0, pad: 24.0, anchor: 0.33, blur_step: 0.9, blur_max: 3.0 };
/// Lines further than this from the sung one are off screen: they skip the blur pass.
const BLUR_REACH: usize = 7;
const BLUR_TWEEN: Duration = Duration::from_millis(260);

/// One value per lyric line (its blur, its scale), eased from where it was towards where
/// it's going.
#[derive(Clone, Copy)]
struct Tween {
    from: f32,
    to: f32,
    since: Instant,
}

impl Tween {
    fn at(value: f32) -> Self {
        Self { from: value, to: value, since: Instant::now() - BLUR_TWEEN }
    }
    fn value(&self) -> f32 {
        let t = (self.since.elapsed().as_secs_f32() / BLUR_TWEEN.as_secs_f32()).clamp(0.0, 1.0);
        let eased = 1.0 - (1.0 - t).powi(3);
        self.from + (self.to - self.from) * eased
    }
    fn settled(&self) -> bool {
        self.since.elapsed() >= BLUR_TWEEN
    }
    /// Aims at `to`, starting from the current value so a change mid-way doesn't jump.
    fn aim(&mut self, to: f32) {
        if (to - self.to).abs() > 0.01 {
            *self = Self { from: self.value(), to, since: Instant::now() };
        }
    }
}

/// How synced lyrics look and move; picked from the "Aa" menu and saved.
#[derive(Clone, Copy, PartialEq)]
enum Look {
    /// Left-aligned, the far lines out of focus: Apple Music's way.
    Focus,
    /// The sung line lights word by word, spread across its time.
    Karaoke,
    /// Centred, the sung line a size up.
    Center,
    /// One big line at a time, the next one waiting underneath.
    Single,
    /// Smaller, lighter, no blur: lyrics that keep to the background.
    Minimal,
    /// The sung line in the accent.
    Neon,
}

impl Look {
    const ALL: [Look; 6] = [Look::Focus, Look::Karaoke, Look::Center, Look::Single, Look::Minimal, Look::Neon];

    fn name(self) -> &'static str {
        t(match self {
            Look::Focus => "Focus",
            Look::Karaoke => "Karaoke",
            Look::Center => "Center",
            Look::Single => "One line",
            Look::Minimal => "Minimal",
            Look::Neon => "Neon",
        })
    }
    fn hint(self) -> &'static str {
        t(match self {
            Look::Focus => "Far lines fade away",
            Look::Karaoke => "Words light up one by one",
            Look::Center => "Centered, current line grows",
            Look::Single => "One big line, rising in turn",
            Look::Minimal => "Small and quiet",
            Look::Neon => "Current line glows lime",
        })
    }
    fn key(self) -> &'static str {
        match self {
            Look::Focus => "focus",
            Look::Karaoke => "karaoke",
            Look::Center => "center",
            Look::Single => "single",
            Look::Minimal => "minimal",
            Look::Neon => "neon",
        }
    }
    fn from_key(key: &str) -> Option<Look> {
        Look::ALL.into_iter().find(|l| l.key() == key)
    }
    /// The looks with several lines on screen, where the far ones can go out of focus.
    fn blurs(self) -> bool {
        !matches!(self, Look::Single | Look::Minimal)
    }
}

/// How the full-screen player arranges the song; picked from its layout menu and saved.
#[derive(Clone, Copy, PartialEq)]
enum StageLayout {
    Side,
    Center,
    Bleed,
    Lyrics,
    Card,
    Vinyl,
    Panorama,
    Cinema,
}

impl StageLayout {
    const ALL: [StageLayout; 8] = [
        Self::Side,
        Self::Center,
        Self::Bleed,
        Self::Lyrics,
        Self::Card,
        Self::Vinyl,
        Self::Panorama,
        Self::Cinema,
    ];
    fn name(self) -> &'static str {
        t(match self {
            StageLayout::Side => "Side by side",
            StageLayout::Center => "Center",
            StageLayout::Bleed => "Full cover",
            StageLayout::Lyrics => "Lyrics only",
            StageLayout::Card => "Card",
            Self::Vinyl => "Vinyl",
            Self::Panorama => "Panorama",
            Self::Cinema => "Cinema",
        })
    }
    fn key(self) -> &'static str {
        match self {
            StageLayout::Side => "side",
            StageLayout::Center => "center",
            StageLayout::Bleed => "bleed",
            StageLayout::Lyrics => "lyrics",
            StageLayout::Card => "card",
            Self::Vinyl => "vinyl",
            Self::Panorama => "panorama",
            Self::Cinema => "cinema",
        }
    }
    fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|l| l.key() == key)
    }
}

/// What the full-screen player stands on.
#[derive(Clone, Copy, PartialEq)]
enum StageBackdrop {
    Ambient,
    SoftCover,
    Cover,
    Dark,
    Fluid,
}

impl StageBackdrop {
    const ALL: [Self; 5] = [Self::Ambient, Self::SoftCover, Self::Cover, Self::Dark, Self::Fluid];
    fn name(self) -> &'static str {
        t(match self {
            Self::Ambient => "Ambient",
            Self::SoftCover => "Blurred cover",
            Self::Cover => "Cover",
            Self::Dark => "Dark",
            Self::Fluid => "Fluid",
        })
    }
    fn key(self) -> &'static str {
        match self {
            Self::Ambient => "ambient",
            Self::SoftCover => "soft",
            Self::Cover => "cover",
            Self::Dark => "dark",
            Self::Fluid => "fluid",
        }
    }
    fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|l| l.key() == key)
    }
}

/// A song's big cover, made ready: for the dock and the full-screen player, and the
/// backgrounds and accent colour drawn from it.
#[derive(Clone)]
struct BigCover {
    cover: Arc<RenderImage>,
    cover_large: Arc<RenderImage>,
    glow: Arc<RenderImage>,
    art: StageArt,
    colour: Option<u32>,
}

impl BigCover {
    fn from(image: &RgbaImage) -> Self {
        Self {
            cover: ambient::cover(image, 224),
            cover_large: ambient::cover(image, STAGE_ART),
            glow: ambient::ambient(image, 0.85),
            art: StageArt { soft: ambient::soft(image), colors: ambient::palette(image) },
            colour: ambient::accent_from(image),
        }
    }
}

/// How many big covers are kept: the last songs and the next one (each ~4 MB).
const BIG_COVERS: usize = 4;

/// Backgrounds made from the current cover: lightly blurred, and its two main colours.
#[derive(Clone)]
struct StageArt {
    soft: Arc<RenderImage>,
    colors: [u32; 2],
}

/// The rail and the side panel share a single popover.
#[derive(Clone, Copy, PartialEq)]
enum PlayerMenu {
    Lyrics,
    Panel,
    Language,
    View,
    Volume,
}
const STAGE_COVER: f32 = 440.0;
/// The full-screen cover's pixel size: enough for the largest layout.
const STAGE_ART: u32 = 720;

#[derive(Clone)]
struct Track {
    video_id: String,
    title: SharedString,
    artist: SharedString,
    detail: SharedString,
    duration: SharedString,
    thumbnail: Option<String>,
    /// Artwork bundled with the prototype (covers/), when there is any.
    local: Option<Arc<RgbaImage>>,
}

impl From<&library::Saved> for Track {
    fn from(s: &library::Saved) -> Self {
        Self {
            video_id: s.video_id.clone(),
            title: s.title.clone().into(),
            artist: s.artist.clone().into(),
            detail: s.detail.clone().into(),
            duration: s.duration.clone().into(),
            thumbnail: s.thumbnail.clone(),
            local: None,
        }
    }
}

impl From<&Track> for library::Saved {
    fn from(t: &Track) -> Self {
        Self {
            video_id: t.video_id.clone(),
            title: t.title.to_string(),
            artist: t.artist.to_string(),
            detail: t.detail.to_string(),
            duration: t.duration.to_string(),
            thumbnail: t.thumbnail.clone(),
        }
    }
}

/// Where the "add to playlist" menu is open: for which song, at which point in the window.
struct PlaylistMenu {
    track: Track,
    at: gpui::Point<Pixels>,
}

impl From<youtube::SearchItem> for Track {
    fn from(s: youtube::SearchItem) -> Self {
        let detail = if s.album.is_empty() { s.artist.clone() } else { format!("{} • {}", s.artist, s.album) };
        Self {
            video_id: s.video_id,
            title: s.title.into(),
            artist: s.artist.into(),
            detail: detail.into(),
            duration: s.duration.into(),
            thumbnail: s.thumbnail,
            local: None,
        }
    }
}

/// A track's small artwork: for rows, and (blurred) for the backdrop.
struct Art {
    small: Arc<RenderImage>,
}

/// Artwork kept in memory at most, in bytes of pixels: past it, the longest-kept goes first
/// (a few hundred thumbnails and a hundred or so cards, more than any page shows at once).
const ART_BUDGET: usize = 64 << 20;

/// Cards show at 168 px: their covers are fetched a little larger and kept at 256 px, sharp up
/// to 150% display scaling (twice the size, as before, cost twice the memory for every cover
/// on a Home of twenty shelves).
const CARD_FETCH: u32 = 264;
const CARD_KEEP: u32 = 256;

/// Probe and prime audio on a worker. Artwork is requested independently.
fn fetch_loaded(youtube: &Arc<youtube::YouTube>, request: &LoadRequest) -> anyhow::Result<Loaded> {
    loading::set_logger(audio::log);
    loading::run(request.progress.clone(), || fetch_in_budget(youtube, request))
}

fn fetch_in_budget(youtube: &Arc<youtube::YouTube>, request: &LoadRequest) -> anyhow::Result<Loaded> {
    let cancelled = || request.progress.cancelled();
    let length = |seconds: Option<f64>| seconds.and_then(|s| Duration::try_from_secs_f64(s).ok()).unwrap_or_default();
    anyhow::ensure!(!cancelled(), "load cancelled");
    if let Some(path) = local_files::path_of(&request.video_id) {
        request.progress.at(loading::DECODE);
        let input = audio::Input::prepare(request.cancel.clone(), move || {
            let file = std::fs::File::open(&path).map_err(|e| e.to_string())?;
            decoder::AudioSource::open(Box::new(file))
        }).map_err(anyhow::Error::msg)?;
        return Ok(Loaded {
            progress: request.progress.clone(),
            length: input.duration.unwrap_or_else(|| length(request.seconds)),
            quality: tf("{} · on this PC", &[&input.quality]).into(),
            input,
            volume: 1.0,
            lossless_from: None,
        });
    }
    anyhow::ensure!(youtube::VideoId::parse(&request.video_id).is_some(), "invalid song ID");
    let http = youtube.client();
    for addon in &request.addons {
        anyhow::ensure!(!cancelled(), "load cancelled");
        request.progress.at(loading::ADDON);
        let found = (|| -> anyhow::Result<Option<Loaded>> {
            let Some(hit) = addon::find(&http, addon, &request.title, &request.artist, request.seconds, request.tier)? else { return Ok(None) };
            anyhow::ensure!(!cancelled(), "load cancelled");
            let stream = addon.stream(&http, &hit.id, request.tier)?;
            request.progress.at(loading::AUDIO);
            let bytes = decoder::Bytes::new(addon::download_cancellable(&http, &stream, &request.cancel)?);
            request.progress.at(loading::DECODE);
            let input = audio::Input::prepare(request.cancel.clone(), move || decoder::AudioSource::new(bytes.clone())).map_err(anyhow::Error::msg)?;
            Ok(Some(Loaded {
                progress: request.progress.clone(),
                length: input.duration.unwrap_or_else(|| length(hit.duration.or(request.seconds))),
                quality: input.quality.clone().into(),
                input,
                volume: 1.0,
                lossless_from: Some(addon.name.clone()),
            }))
        })();
        if let Ok(Some(loaded)) = found {
            return Ok(loaded);
        }
    }
    anyhow::ensure!(!cancelled(), "load cancelled");
    request.progress.at(loading::SOURCE);
    let (stream, alternate) = match youtube.resolve(&request.video_id) {
        Ok(stream) => (stream, false),
        Err(e) if e.is::<youtube::PlaybackDenied>() => {
            request.progress.set_network_fault(Some(loading::NetworkFault::Denied));
            return Err(e);
        }
        Err(e) if !cancelled() && e.is::<reqwest::Error>() => {
            // Searching for another upload cannot fix an API timeout or rate limit.
            if let Some(http) = e.downcast_ref::<reqwest::Error>() {
                let issue = match http.status().map(|s| s.as_u16()) {
                    Some(401 | 403) => loading::NetworkFault::Denied,
                    Some(429) => loading::NetworkFault::Limited,
                    _ if http.is_timeout() => loading::NetworkFault::Timeout,
                    _ => loading::NetworkFault::Interrupted,
                };
                request.progress.set_network_fault(Some(issue));
            }
            return Err(e);
        }
        Err(e) if !cancelled() => match stand_in(youtube, request) {
            Some(stream) => (stream, true),
            None => return Err(e),
        },
        Err(e) => return Err(e),
    };
    anyhow::ensure!(!cancelled(), "load cancelled");
    request.progress.at(loading::AUDIO);
    let volume = 10f32.powf(-stream.loudness_db.max(0.0) / 20.0);
    let quality = if alternate { tf("{} · another upload", &[&stream.quality()]) } else { stream.quality() };
    let length = if stream.length.is_zero() { length(request.seconds) } else { stream.length };
    let cancel = request.cancel.clone();
    // Signed URLs can expire during a pause. On a decoder restart resolve
    // exactly the stream that was playing, including a chosen alternate upload.
    let id = stream.video_id.clone();
    let first = std::sync::Mutex::new(Some(stream));
    let provider = youtube.clone();
    let progress = request.progress.clone();
    let input = audio::Input::prepare(cancel.clone(), move || {
        use std::sync::atomic::Ordering;
        if cancel.load(Ordering::Acquire) {
            return Err("load cancelled".into());
        }
        let original = first.lock().unwrap_or_else(|e| e.into_inner()).take();
        let stream = match original {
            Some(stream) => stream,
            None if matches!(progress.network_fault(), Some(loading::NetworkFault::Denied | loading::NetworkFault::Limited)) => {
                return Err("audio is unavailable".into());
            }
            None => provider.resolve(&id).map_err(|e| {
                if e.is::<youtube::PlaybackDenied>() || e.downcast_ref::<reqwest::Error>()
                    .and_then(|e| e.status()).is_some_and(|s| matches!(s.as_u16(), 401 | 403 | 410)) {
                    progress.set_network_fault(Some(loading::NetworkFault::Denied));
                }
                "could not renew audio stream"
            })?,
        };
        streaming::open(&http, &stream, &cancel, &provider, &progress)
    }).map_err(anyhow::Error::msg)?;
    Ok(Loaded { progress: request.progress.clone(), length: input.duration.unwrap_or(length), input, volume, quality: quality.into(), lossless_from: None })
}

// Substrings such as "One" in "Someone" or "The" in another band's
// name are not enough evidence to replace an unavailable recording.
fn same_song(title: &str, artist: &str, candidate: &str, by: &str) -> bool {
    let fold = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase();
    !title.trim().is_empty() && !artist.trim().is_empty() && fold(title) == fold(candidate) && fold(artist) == fold(by)
}

#[test]
fn alternate_upload_needs_the_full_title_and_artist() {
    assert!(same_song("One", "The Group", " one ", "THE  GROUP"));
    assert!(!same_song("One", "The Group", "Someone", "The Group"));
    assert!(!same_song("One", "The Group", "One", "The Others"));
    assert!(!same_song("One", "The Group", "One (Live)", "The Group"));
    assert!(!same_song("One", "", "One", ""));
}

/// Only consider another upload with the same title and artist.
fn stand_in(youtube: &youtube::YouTube, request: &LoadRequest) -> Option<youtube::Stream> {
    request.progress.at(loading::ALTERNATE);
    let results = youtube.search(&format!("{} {}", request.title, request.artist)).ok()?;
    for item in results.iter().filter(|i| i.video_id != request.video_id).take(6) {
        let close = match (request.seconds, clock_seconds(&item.duration)) {
            (Some(a), Some(b)) => (a - b).abs() <= 5.0,
            _ => true,
        };
        if !close || !same_song(&request.title, &request.artist, &item.title, &item.artist) {
            continue;
        }
        if request.progress.cancelled() {
            return None;
        }
        if let Ok(stream) = youtube.resolve(&item.video_id) {
            return Some(stream);
        }
    }
    None
}

/// What fetching a track takes.
#[derive(Clone)]
struct LoadRequest {
    video_id: String,
    title: String,
    artist: String,
    seconds: Option<f64>,
    cancel: Arc<std::sync::atomic::AtomicBool>,
    progress: Arc<loading::Progress>,
    addons: Vec<addon::Addon>,
    tier: addon::Tier,
}

/// A track ready to hand to the engine.
struct Loaded {
    progress: Arc<loading::Progress>,
    input: audio::Input,
    length: Duration,
    volume: f32,
    quality: SharedString,
    lossless_from: Option<String>,
}

enum Lyrics {
    Idle,
    Loading,
    Missing,
    Ready(Rc<[lyrics::Line]>),
}

/// What sits under each lyric line when asked for: the line in Latin letters.
#[derive(Default)]
struct LyricExtras {
    romaji: Option<Vec<Option<String>>>,
    romaji_pending: bool,
    english: Option<Vec<Option<String>>>,
    /// Why it isn't there (a failure).
    note: Option<SharedString>,
}

/// The lyric view's moving parts: one opacity per line, the column's scroll,
/// and the measured layout the scroll aims with.
struct LyricMotion {
    lines: Vec<MotionState>,
    blur: Vec<Tween>,
    scale: Vec<Tween>,
    /// The single-line look's entrance, restarted for each new line.
    single: MotionState,
    single_line: Option<usize>,
    scroll: MotionState,
    /// Each line's top and height, relative to the first line.
    layout: Rc<RefCell<lyric_layout::Layout>>,
    viewport: Rc<Cell<f32>>,
}

impl LyricMotion {
    fn new(count: usize) -> Self {
        Self {
            lines: (0..count).map(|_| MotionState::default()).collect(),
            blur: vec![Tween::at(0.0); count],
            scale: vec![Tween::at(1.0); count],
            single: MotionState::default(),
            single_line: None,
            scroll: MotionState::default(),
            layout: Rc::new(RefCell::new(lyric_layout::Layout::default())),
            viewport: Rc::new(Cell::new(0.0)),
        }
    }
}

/// Which list a song row belongs to: what plays when it's clicked.
#[derive(Clone, Copy, PartialEq)]
enum Source {
    Seeds,
    Results,
    Shelf(usize),
    /// "Recommended for you" on Home.
    Recommended,
    /// Library › Recently played.
    Recent,
    /// One of the listener's playlists.
    Playlist(usize),
    /// The artist page's top songs.
    Artist,
    /// The open album or playlist.
    Collection,
    /// Library › On this PC.
    Local,
}

impl Source {
    fn key(self) -> String {
        match self {
            Source::Seeds => "seeds".into(),
            Source::Results => "results".into(),
            Source::Shelf(n) => format!("shelf{n}"),
            Source::Recommended => "recommended".into(),
            Source::Recent => "recent".into(),
            Source::Playlist(n) => format!("playlist{n}"),
            Source::Artist => "artist".into(),
            Source::Collection => "collection".into(),
            Source::Local => "local".into(),
        }
    }
}

/// YouTube Music's Home, as loaded.
enum Feed {
    Loading,
    Failed(String),
    Ready(Vec<FeedShelf>),
}

struct FeedShelf {
    title: SharedString,
    songs: Vec<Track>,
    cards: Vec<youtube::Card>,
}

/// Dynamic mixes can rotate their artwork without changing their playlist ID.
/// Separate keys also isolate a delayed image from a previous refresh.
fn card_key(card: &youtube::Card) -> String {
    let id = card.browse_id.as_deref().or(card.video_id.as_deref()).unwrap_or(&card.title);
    format!("card:{id}:{}", card.thumbnail.as_deref().unwrap_or_default())
}

#[derive(Clone, Copy, PartialEq)]
enum Tab {
    Home,
    Search,
    Library,
    Settings,
    /// An artist's page (pages.rs).
    Artist,
    /// An album's or playlist's page.
    Collection,
    /// What the listener played (stats_page.rs).
    Stats,
}

/// Settings › Playback › Sleep timer: pause after some minutes, or when the song ends.
/// Not kept across restarts.
#[derive(Clone, Copy, PartialEq)]
enum Sleep {
    Off,
    Minutes(u64),
    EndOfSong,
}

#[derive(Clone, Copy, PartialEq)]
enum Panel {
    None,
    Lyrics,
    UpNext,
    /// Listen along and Blend (together.rs).
    Together,
}

#[derive(Clone, Copy, PartialEq)]
enum Repeat {
    Off,
    All,
    One,
}

/// A list on screen and the motion its rows rise in with.
struct Listing {
    tracks: Vec<Track>,
    motion: Vec<MotionState>,
}

impl Listing {
    fn new(tracks: Vec<Track>) -> Self {
        Self { motion: tracks.iter().map(|_| MotionState::default()).collect(), tracks }
    }
}

struct NabyTune {
    root: FocusHandle,
    search: Entity<SearchBox>,
    _search: Vec<Subscription>,
    /// Those that belong to the window it shows in.
    _window: Vec<Subscription>,
    /// What the tray menu was last told.
    tray_playing: bool,

    /// Windows' media controls and keys.
    media: Option<media::Media>,

    // ---- Pages
    tab: Tab,
    home: Listing,
    feed: Feed,
    feed_motion: Vec<MotionState>,
    discovery: discovery::Discovery,
    local_presence: bool,
    local_lyrics: bool,
    likes_error: bool,
    likes_revision: u64,
    scan_revision: u64,
    reduced_motion: bool,
    high_contrast: bool,
    settings_group: usize,
    settings_filter: Entity<SearchBox>,
    proxy: settings_page::ProxyForm,
    settings_query: String,
    /// A short note in the dock (a link copied…), and when it came.
    note: Option<(SharedString, Instant)>,
    results: Vec<Track>,
    query: SharedString,
    search_state: search::SearchState,
    searching: bool,
    search_error: Option<String>,
    art: HashMap<String, Art>,
    /// The artwork's keys, the longest-kept first, and the bytes it all takes.
    art_order: std::collections::VecDeque<String>,
    art_bytes: usize,
    art_pending: HashSet<String>,
    art_failed: HashMap<String, Instant>,
    /// When the images nothing uses any more were last let go of.
    images_swept: Instant,

    // ---- What plays
    queue: Vec<Track>,
    queue_undo: Option<queue::Removed>,
    queue_scroll: gpui::UniformListScrollHandle,
    index: Option<usize>,
    cover: Option<Arc<RenderImage>>,
    /// The full-screen player's cover, at its own size.
    cover_large: Option<Arc<RenderImage>>,
    ambient: Option<Arc<RenderImage>>,
    previous_ambient: Option<Arc<RenderImage>>,
    youtube: Arc<youtube::YouTube>,
    audio: audio::Audio,
    /// Counts loads, so a slow answer for a track already skipped is dropped.
    generation: u64,
    playback: player::Playback,
    playback_error: Option<String>,
    loading: bool,
    error: Option<String>,
    playing: bool,
    length: Duration,
    shuffle: bool,
    repeat: Repeat,
    muted: bool,

    // ---- The full-screen player
    full_screen: bool,
    stage_layout: StageLayout,
    stage_backdrop: StageBackdrop,
    fluid: fluid::Flow,
    stage_art: Option<StageArt>,
    /// Closing, since when: the player slides down and fades before it's gone. The clock
    /// starts with the first frame drawn closing (`stage_close_drawn`), so a slow frame
    /// can't eat the start of the slide.
    stage_closing: Option<Instant>,
    stage_close_drawn: bool,
    stage_motion: MotionState,
    stage_cover_motion: MotionState,
    stage_seek: Rc<Cell<(f32, f32)>>,
    stage_gestures: [GestureState; 3],

    /// Lines away from the sung one go out of focus (on by default; costs GPU while lyrics move).
    blur_lyrics: bool,
    /// Who had the lyrics, and whether they're timed (YouTube Music's own text isn't).
    lyrics_source: SharedString,
    lyrics_synced: bool,
    /// Every version of this song's lyrics found, best first; the listener can pick another
    /// when the first is off.
    lyric_options: Vec<lyrics::Found>,
    lyric_revision: u64,
    lyric_style: lyric_tools::Preferences,
    lyric_tools: lyric_sync::Tools,
    extras: LyricExtras,
    /// Romaji already worked out, per song and lyric source.
    extras_cache: HashMap<String, Vec<Option<String>>>,
    lyric_language: lyrics_view::LyricLanguage,
    look: Look,
    player_menu: Option<PlayerMenu>,
    dismissed_menu: Option<(PlayerMenu, Instant)>,

    // ---- The side panel
    panel: Panel,
    panel_motion: MotionState,
    lyrics: Lyrics,
    lyric_motion: LyricMotion,
    /// The tick repaints when the sung line changes, or every 250 ms for the seek line.
    last_line: Option<usize>,
    last_paint: Instant,

    // ---- YouTube Music account
    account: Option<youtube::Account>,
    /// The sign-in window is open until the helper returns (including when cancelling).
    sign_in_cancel: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    account_revision: u64,
    account_error: Option<String>,
    /// The account's playlists, "Liked music" first.
    account_playlists: Vec<youtube::Card>,
    /// Hearts and dislikes go to YouTube Music, and its likes come here (Settings › Account).
    sync_likes: bool,
    /// Ratings are on their way to YouTube Music.
    ratings_sending: bool,
    /// Sync now's progress: likes sent, of how many.
    like_progress: Option<(usize, usize)>,
    /// The saved session is behind a keyring that hasn't opened.
    #[cfg(not(windows))]
    account_locked: bool,
    /// Saved secrets stay out of the system keyring.
    #[cfg(not(windows))]
    secrets_in_files: bool,
    /// The account's likes were read this session (so what's left unsynced is known).
    likes_read: bool,

    // ---- Together (together.rs)
    /// The listen-along session, hosted here or joined.
    together: Option<together::Session>,
    together_error: Option<SharedString>,
    confirm_invite: Option<(String, Instant)>,
    /// Where a friend's session code is typed, and a friend's Blend code.
    join_field: Entity<SearchBox>,
    blend_field: Entity<SearchBox>,
    /// Settings' relay address.
    relay_field: Entity<SearchBox>,
    /// A Blend started here, waiting for the friend; one being worked out; the last made.
    blend_wait: Option<together::BlendWait>,
    blend_busy: bool,
    blend_preview: Option<together::Preview>,
    blend_revision: u64,
    blend_error: Option<SharedString>,
    blend_made: Option<together::BlendMade>,

    // ---- Pages opened from others
    artist_view: Option<pages::ArtistView>,
    collection_view: Option<pages::CollectionView>,
    /// The pages before this one, for the way back.
    back_stack: Vec<pages::History>,
    page_revision: u64,
    /// The right-click menu of a song.
    track_menu: Option<track_menu::TrackMenu>,
    track_menu_closed: Instant,

    // ---- Integrations
    discord: Option<discord::Discord>,
    /// Show what plays on Discord.
    discord_on: bool,
    tray: Option<tray::Tray>,
    /// The mini player's window, while it's open.
    mini: Option<mini::MiniHandle>,
    /// How the mini player writes the sung line: as written, with romaji, or romaji alone.
    mini_lyric_language: lyrics_view::LyricLanguage,
    /// The lyrics floating on the desktop, while they're up, and whether clicks go through them.
    desk_lyrics: Option<desktop_lyrics::DesktopLyricsHandle>,
    desk_locked: bool,
    /// The window's own handle (Win32), to show it again from the tray.
    hwnd: isize,
    /// The close button hides NabyTune to the tray instead of quitting.
    close_to_tray: bool,
    /// When the session (queue and position) was last written.
    session_saved: Instant,
    /// The equalizer: on, and its five gains.
    eq_on: bool,
    eq_gains: [f32; 5],
    eq_bars: Rc<RefCell<Vec<(f32, f32)>>>,
    /// The lyric timing nudge for the playing song, in ms (positive: lyrics later).
    lyric_offset: i64,

    // ---- Library
    library: library::Library,
    /// Songs like the ones played lately, for Home.
    recommended: Vec<Track>,
    /// The playlist open in Library, if one is.
    open_playlist: Option<usize>,
    /// Renaming the open playlist: the name field.
    name_field: Entity<SearchBox>,
    renaming: bool,
    playlist_menu: Option<PlaylistMenu>,
    playlist_menu_closed: Instant,
    /// A playlist whose Delete was clicked once: the next click deletes it.
    delete_armed: Option<usize>,
    /// When the queue's last song starts, songs like it are queued after it.
    autoplay: bool,
    /// The radio playing, if one is: it keeps the queue topped up.
    radio: Option<radio::RadioState>,
    /// The song being listened to, counted for Stats; and the Stats page.
    listening: Option<stats_page::Listening>,
    stats: stats_page::StatsView,
    /// The listener's music folders, the songs found in them, and whether they're being read.
    local_folders: Vec<PathBuf>,
    local_tracks: Vec<local_files::LocalTrack>,
    local_keys: Vec<String>,
    local_failed: usize,
    local_scanning: bool,
    local_show_all: bool,
    /// What's known about a newer NabyTune.
    update: updates::Update,
    retry_update: Option<Instant>,
    update_failures: u32,
    lyrics_bytes: u64,
    cache_busy: bool,
    gapless: bool,
    library_motion: Vec<MotionState>,

    // ---- Lossless addons
    /// The addresses added, in order of preference.
    addon_urls: Vec<String>,
    /// Their manifests, once read (by address).
    addons: Vec<addon::Addon>,
    /// Why an address didn't answer as an addon (by address).
    addon_errors: HashMap<String, String>,
    lossless: bool,
    tier: addon::Tier,
    addon_field: Entity<SearchBox>,
    adding_addon: bool,
    /// What the playing song plays as, and from which addon.
    quality: SharedString,
    lossless_from: Option<String>,

    // ---- Settings
    /// "system" (Windows' accent) or "#rrggbb".
    accent_choice: String,
    material: Material,
    /// The current cover's glow behind the whole window.
    show_ambient: bool,
    /// YouTube's loudness normalisation: loud masters turned down to a common level.
    normalize: bool,
    /// The listener's volume, 0 to 1, on top of normalisation.
    volume: f32,
    volume_bar: Rc<Cell<(f32, f32)>>,
    stage_volume_bar: Rc<Cell<(f32, f32)>>,
    /// Where Settings' colour strip sits, for clicks along it.
    hue_bar: Rc<Cell<(f32, f32)>>,
    light_bar: Rc<Cell<(f32, f32)>>,
    /// The playing track's normalising gain, to apply or undo when the switch flips.
    track_gain: f32,
    sleep: Sleep,
    /// When the timed sleep pauses playback.
    sleep_at: Option<Instant>,
    /// The lyric source to show first when a song has it ("" for the best one).
    preferred_source: String,
    settings_motion: Vec<MotionState>,

    /// Big covers made ready, by song, newest last: the next song's is fetched while one
    /// plays, so skipping shows a sharp cover at once.
    big_covers: Vec<(String, BigCover)>,
    /// The cover shown is the big one (or the song's own file): until then the row's small
    /// artwork stands in, softened rather than shown pixelated.
    cover_sharp: bool,

    /// The next song, fetched while this one plays (by song).
    prefetched: Option<(String, Loaded)>,
    prefetching: Option<String>,
    /// Shuffle's pick for the song after this one, made when this one starts.
    shuffle_next: Option<usize>,
    /// The next start crossfades from what plays (an automatic change, near a song's end).
    fade_next: bool,
    /// Seconds songs overlap by when one runs into the next (0: off).
    crossfade: u32,
    /// The generation a crossfade was started from, so it starts once.
    crossfaded: u64,
    /// Where to pick up the song restored from the last session, once it loads.
    resume_at: Option<Duration>,

    /// Quick setup's step, while it shows (first run).
    setup_step: Option<usize>,
    setup_motion: MotionState,

    // ---- Motion
    dock_motion: MotionState,
    seek_bar: Rc<Cell<(f32, f32)>>,
    spring: Spring,
    cover_motion: MotionState,
    ambient_motion: MotionState,
    play_gesture: GestureState,
    prev_gesture: GestureState,
    next_gesture: GestureState,
    /// Each sideways row's scroll, by the row's name.
    shelves: HashMap<SharedString, shelf::Shelf>,
    /// The last press dragged a row: it doesn't open the card it began on.
    shelf_dragged: bool,
}

impl NabyTune {
    fn new(seeds: Vec<Track>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        // The UI's language first, so every word drawn from here on is in it.
        i18n::set_language(&settings::get("language").unwrap_or_else(|| "en".into()));
        controls::set_scale(settings::get("text_scale").and_then(|v| v.parse().ok()).unwrap_or(100));
        let youtube = Arc::new(youtube::YouTube::new());
        let owner = cx.weak_entity();
        let search = cx.new(|cx| SearchBox::new(owner, youtube.clone(), window, cx));
        let name_field = cx.new(|cx| SearchBox::field("Playlist name", 300.0, cx));
        let addon_field = cx.new(|cx| SearchBox::field("Addon address (https://…)", 340.0, cx));
        let join_field = cx.new(|cx| SearchBox::field("Friend's session code", 200.0, cx));
        let blend_field = cx.new(|cx| SearchBox::field("Friend's Blend code", 200.0, cx));
        let relay_field = cx.new(|cx| {
            let mut field = SearchBox::field("https://ntfy.sh", 220.0, cx);
            field.set_text(&settings::get("listen_relay").unwrap_or_default());
            field
        });
        let settings_filter = cx.new(|cx| SearchBox::field("Search settings", 276.0, cx));
        let lyric_tools = lyric_sync::Tools::new(cx);
        let subscription = vec![
            cx.observe(&settings_filter, |app: &mut Self, field, cx| {
                let query = field.read(cx).text().trim().to_lowercase();
                if app.settings_query != query {
                    app.settings_query = query;
                    app.settings_group = 0;
                    app.settings_motion.clear();
                    cx.notify();
                }
            }),
            cx.subscribe(&search, |this, _, Submitted(query), cx| this.run_search(query.clone(), cx)),
            // The playlist name field: Enter renames, Escape gives up.
            cx.subscribe(&name_field, |this, _, Submitted(name), cx| {
                if let Some(p) = this.open_playlist.and_then(|i| this.library.playlists.get_mut(i)) {
                    p.name = name.trim().to_string();
                    this.library.save();
                }
                this.renaming = false;
                cx.notify();
            }),
            cx.subscribe(&addon_field, |this, _, Submitted(url), cx| this.add_addon(url.clone(), cx)),
            cx.subscribe(&join_field, |this, _, Submitted(code), cx| this.join_session(&code.clone(), cx)),
            cx.subscribe(&blend_field, |this, _, Submitted(code), cx| this.join_blend(&code.clone(), cx)),
            // Settings' relay: an address of an ntfy server, or nothing for ntfy.sh.
            cx.subscribe(&relay_field, |this, _, Submitted(url), cx| {
                let url = if url.trim().is_empty() {
                    String::new()
                } else if let Some(valid) = listen_along::relay_url(url) {
                    valid
                } else {
                    this.note(t("Use an HTTPS relay address without credentials or query parameters."), cx);
                    return;
                };
                this.confirm_invite = None;
                this.discard_blend_preview();
                settings::set("listen_relay", &url);
                this.note(if url.is_empty() { t("Listen along goes through ntfy.sh again").to_string() } else { tf("Listen along goes through {} from the next session", &[&url]) }, cx);
            }),
        ];

        // Four repaints a second move the seek line, a line change repaints at once while
        // lyrics show; the same tick notices a track's end.
        cx.spawn(async move |this, cx| loop {
            let Ok(wait) = this.update(cx, |app, _| {
                if app.fluid_running() && controls::is_visible(app.hwnd) {
                    40
                } else if app.playing
                    && app.lyrics_synced
                    && matches!(app.lyrics, Lyrics::Ready(_))
                    && (app.desk_lyrics.is_some() || app.mini.is_some() || (controls::is_visible(app.hwnd) && app.lyrics_on_screen()))
                {
                    if !app.reduced_motion && (app.desk_lyrics.is_some() || app.look == Look::Karaoke) {
                        40
                    } else {
                        80
                    }
                } else if !app.playing && !app.loading && app.together.is_none() && app.blend_wait.is_none() {
                    400
                } else {
                    250
                }
            }) else {
                break;
            };
            cx.background_executor().timer(Duration::from_millis(wait)).await;
            let alive = this.update(cx, |app, cx| {
                // Media keys and Windows' media flyout.
                for event in app.media.as_ref().map(|m| m.events()).unwrap_or_default() {
                    app.media_event(event, cx);
                }
                app.engine_tick(cx);
                app.tick_integrations(cx);
                app.together_tick(cx);
                // The sleep timer ran out: pause, and the timer is done.
                if app.sleep_at.is_some_and(|at| Instant::now() >= at) {
                    app.playback.invalidate_autoplay();
                    app.sleep = Sleep::Off;
                    app.sleep_at = None;
                    if app.playing {
                        app.toggle(cx);
                    }
                    cx.notify();
                }
                if (app.playing || app.loading) && (controls::is_visible(app.hwnd) || app.mini.is_some() || app.desk_lyrics.is_some()) {
                    let line = if app.lyrics_on_screen() || app.mini.is_some() || app.desk_lyrics.is_some() { app.sung_line() } else { None };
                    // Karaoke lights words between line changes: it needs every tick. So do
                    // the desktop lyrics, which light theirs the same way.
                    let karaoke = (app.lyrics_on_screen() && app.look == Look::Karaoke) || app.desk_lyrics.is_some();
                    if karaoke || app.fluid_running() || line != app.last_line || app.last_paint.elapsed() >= Duration::from_millis(240) {
                        app.last_line = line;
                        app.last_paint = Instant::now();
                        cx.notify();
                    }
                }
            });
            if alive.is_err() {
                break;
            }
        })
        .detach();

        let mut art = HashMap::new();
        for track in &seeds {
            if let Some(local) = &track.local {
                art.insert(track.video_id.clone(), Art { small: ambient::cover(local, 120) });
            }
        }
        let root = cx.focus_handle();
        root.focus(window, cx);
        #[cfg(windows)]
        let session = account::load();
        // Behind the keyring, it comes once that opens (`unlock_account`).
        #[cfg(not(windows))]
        let session = if account::locked() { None } else { account::load() };
        let scope = session.as_ref().map_or("", |p| p.key.as_str());
        let mut app = Self {
            root,
            search,
            _search: subscription,
            _window: Vec::new(),
            tray_playing: false,
            media: None,
            tab: Tab::Home,
            home: Listing::new(seeds),
            feed: Feed::Loading,
            feed_motion: Vec::new(),
            discovery: discovery::Discovery::default(),
            local_presence: settings::get("local_presence").as_deref() == Some("1"),
            local_lyrics: settings::get("local_lyrics").as_deref() == Some("1"),
            high_contrast: settings::get("high_contrast").as_deref() == Some("1"),
            settings_group: 0,
            settings_filter,
            proxy: settings_page::ProxyForm::new(cx),
            settings_query: String::new(),
            reduced_motion: settings::get("reduce_motion").as_deref() == Some("1"),
            likes_error: false,
            likes_revision: 0,
            scan_revision: 0,
            note: None,
            results: Vec::new(),
            query: SharedString::default(),
            search_state: search::SearchState::default(),
            searching: false,
            search_error: None,
            art_bytes: art.values().map(|a: &Art| ambient::bytes_of(&a.small)).sum(),
            art_order: art.keys().cloned().collect(),
            images_swept: Instant::now(),
            art,
            art_pending: HashSet::new(),
            art_failed: HashMap::new(),
            queue: Vec::new(),
            queue_undo: None,
            queue_scroll: gpui::UniformListScrollHandle::new(),
            index: None,
            cover: None,
            cover_large: None,
            ambient: None,
            previous_ambient: None,
            youtube,
            audio: audio::Audio::new(),
            generation: 0,
            playback: player::Playback::default(),
            playback_error: None,
            loading: false,
            error: None,
            playing: false,
            length: Duration::ZERO,
            shuffle: false,
            repeat: Repeat::Off,
            muted: std::env::var_os("NABYTUNE_PROTO_MUTE").is_some(),
            full_screen: false,
            stage_layout: settings::get("stage_layout").and_then(|k| StageLayout::from_key(&k)).unwrap_or(StageLayout::Side),
            stage_backdrop: settings::get("stage_backdrop").and_then(|k| StageBackdrop::from_key(&k)).unwrap_or(StageBackdrop::Ambient),
            fluid: fluid::Flow::default(),
            stage_art: None,
            stage_closing: None,
            stage_close_drawn: false,
            stage_motion: MotionState::default(),
            stage_cover_motion: MotionState::default(),
            stage_seek: Rc::new(Cell::new((0.0, STAGE_COVER))),
            stage_gestures: [GestureState::default(), GestureState::default(), GestureState::default()],
            blur_lyrics: settings::get("blur_lyrics").is_none_or(|v| v != "0"),
            lyrics_source: SharedString::default(),
            lyrics_synced: true,
            lyric_options: Vec::new(),
            lyric_revision: 0,
            lyric_style: lyric_tools::Preferences::load(),
            lyric_tools,
            extras: LyricExtras::default(),
            extras_cache: HashMap::new(),
            lyric_language: lyrics_view::LyricLanguage::load(),
            look: settings::get("lyric_look").and_then(|k| Look::from_key(&k)).unwrap_or(Look::Focus),
            player_menu: None,
            dismissed_menu: None,
            panel: Panel::None,
            panel_motion: MotionState::default(),
            lyrics: Lyrics::Idle,
            lyric_motion: LyricMotion::new(0),
            last_line: None,
            last_paint: Instant::now(),
            addon_urls: (0..16).filter_map(|i| settings::get(&format!("addon.{i}"))).filter(|u| !u.is_empty()).collect(),
            addons: Vec::new(),
            addon_errors: HashMap::new(),
            lossless: settings::get("lossless").is_none_or(|v| v != "0"),
            tier: addon::Tier::from_key(&settings::get("lossless_tier").unwrap_or_default()),
            addon_field,
            adding_addon: false,
            quality: SharedString::default(),
            lossless_from: None,
            account: None,
            sign_in_cancel: None,
            account_revision: 0,
            account_error: None,
            account_playlists: Vec::new(),
            sync_likes: settings::get("sync_likes").is_none_or(|v| v != "0"),
            ratings_sending: false,
            like_progress: None,
            likes_read: false,
            together: None,
            together_error: None,
            confirm_invite: None,
            join_field,
            blend_field,
            relay_field,
            blend_wait: None,
            blend_busy: false,
            blend_preview: None,
            blend_revision: 0,
            blend_error: None,
            blend_made: None,
            artist_view: None,
            collection_view: None,
            back_stack: Vec::new(),
            page_revision: 0,
            track_menu: None,
            track_menu_closed: Instant::now(),
            discord: None,
            discord_on: settings::get("discord").is_none_or(|v| v != "0"),
            tray: None,
            mini: None,
            mini_lyric_language: lyrics_view::LyricLanguage::load_mini(),
            desk_lyrics: None,
            desk_locked: settings::get("desk_lyrics_locked").is_some_and(|v| v == "1"),
            hwnd: 0,
            #[cfg(not(windows))]
            account_locked: false,
            #[cfg(not(windows))]
            secrets_in_files: settings::get("secrets_in_files").is_some_and(|v| v == "1"),
            close_to_tray: settings::get("close_to_tray").map_or(cfg!(not(windows)), |v| v == "1"),
            session_saved: Instant::now(),
            eq_on: settings::get("eq").is_some_and(|v| v == "1"),
            eq_gains: settings::get("eq_gains").and_then(|v| eq::parse(&v)).unwrap_or([0.0; 5]),
            eq_bars: Rc::new(RefCell::new(Vec::new())),
            lyric_offset: 0,
            library: library::Library::load(scope),
            recommended: Vec::new(),
            open_playlist: None,
            name_field,
            renaming: false,
            playlist_menu: None,
            playlist_menu_closed: Instant::now(),
            delete_armed: None,
            autoplay: settings::get("autoplay").is_none_or(|v| v != "0"),
            radio: None,
            listening: None,
            stats: stats_page::StatsView::default(),
            local_folders: local::saved_folders(),
            local_tracks: Vec::new(),
            local_keys: Vec::new(),
            local_failed: 0,
            local_scanning: false,
            local_show_all: false,
            update: updates::Update::Idle,
            retry_update: None,
            update_failures: 0,
            lyrics_bytes: 0,
            cache_busy: false,
            gapless: settings::get("gapless").as_deref() == Some("1"),
            library_motion: Vec::new(),
            // "cover" was once a choice of its own; it's a switch beside the pick now.
            accent_choice: settings::get("accent").filter(|k| k != "cover").unwrap_or_else(|| format!("#{:06x}", appearance::DEFAULT)),
            material: settings::get("material").and_then(|k| Material::from_key(&k)).unwrap_or(Material::Mica),
            show_ambient: settings::get("ambient").is_none_or(|v| v != "0"),
            normalize: settings::get("normalize").is_none_or(|v| v != "0"),
            track_gain: 1.0,
            volume: settings::get("volume").and_then(|v| v.parse().ok()).map_or(1.0, |v: f32| v.clamp(0.0, 1.0)),
            volume_bar: Rc::new(Cell::new((0.0, VOLUME))),
            stage_volume_bar: Rc::new(Cell::new((0.0, VOLUME))),
            hue_bar: Rc::new(Cell::new((0.0, 1.0))),
            light_bar: Rc::new(Cell::new((0.0, 1.0))),
            sleep: Sleep::Off,
            sleep_at: None,
            preferred_source: settings::get("lyrics_preferred").unwrap_or_default(),
            settings_motion: Vec::new(),
            big_covers: Vec::new(),
            cover_sharp: false,
            prefetched: None,
            prefetching: None,
            shuffle_next: None,
            fade_next: false,
            crossfade: settings::get("crossfade").and_then(|v| v.parse().ok()).unwrap_or(0).min(12),
            crossfaded: 0,
            resume_at: None,
            setup_step: NabyTune::setup_pending().then_some(0),
            setup_motion: MotionState::default(),
            dock_motion: MotionState::default(),
            seek_bar: Rc::new(Cell::new((0.0, SEEK))),
            spring: Spring::visual(Duration::from_millis(420), 0.22).expect("valid spring"),
            cover_motion: MotionState::default(),
            ambient_motion: MotionState::default(),
            play_gesture: GestureState::default(),
            prev_gesture: GestureState::default(),
            next_gesture: GestureState::default(),
            shelves: HashMap::new(),
            shelf_dragged: false,
        };
        appearance::set_accent(&app.accent_choice);
        appearance::set_follow_cover(match settings::get("accent_cover") {
            Some(v) => v == "1",
            None => settings::get("accent").is_some_and(|k| k == "cover"),
        });
        app._window = app.window_subscriptions(window, cx);
        app.material.apply(window);
        #[cfg(windows)]
        smooth_move::smooth_moves(window);
        // Listen again: what was played lately, once there is some.
        if !app.library.history.is_empty() {
            let recent: Vec<Track> = app.library.history.iter().take(8).map(Track::from).collect();
            for track in &recent {
                app.fetch_art(track, cx);
            }
            app.home = Listing::new(recent);
        }
        app.refresh_lyrics_cache(false, cx);
        app.connect_addons(cx);
        // A session kept from last time: Home, library and requests as that account.
        if let Some(cookie) = session {
            app.youtube.set_account(Some(cookie));
            app.load_account(cx);
        }
        // A Blend started last time, still waiting for the friend's answer.
        app.resume_blend();
        app.load_feed(cx);
        app.media = media::Media::new(window);
        app.set_up_window(window, cx);
        app.restore_session(cx);
        app.update_tray();
        #[cfg(not(windows))]
        app.unlock_account(cx);
        app
    }

    /// What listens to the page's fields and needs their window. Asked again for each window.
    fn window_subscriptions(&self, window: &mut Window, cx: &mut Context<Self>) -> Vec<Subscription> {
        let (search, lyric_tools, name_field) = (self.search.clone(), &self.lyric_tools, self.name_field.clone());
        vec![
            cx.subscribe_in(&search, window, |app, _, hit: &search_box::Suggestion, window, cx| {
                app.root.focus(window, cx);
                app.accept_suggestion(hit.clone(), cx);
            }),
            cx.subscribe_in(&lyric_tools.title, window, |app, _, _: &Submitted, window, cx| {
                app.lyric_tools.artist.focus_handle(cx).focus(window, cx)
            }),
            cx.subscribe_in(&lyric_tools.artist, window, |app, _, _: &Submitted, window, cx| {
                app.submit_lyric_search(false, window, cx)
            }),
            cx.subscribe_in(&lyric_tools.title, window, |app, _, _: &Dismissed, window, cx| {
                app.dismiss_lyric_sheet(window, cx)
            }),
            cx.subscribe_in(&lyric_tools.artist, window, |app, _, _: &Dismissed, window, cx| {
                app.dismiss_lyric_sheet(window, cx)
            }),
            // Escape in an empty box hands the keyboard back to the app (Ctrl+P and the rest).
            cx.subscribe_in(&search, window, |this, _, _: &Dismissed, window, cx| this.root.focus(window, cx)),
            cx.subscribe_in(&name_field, window, |this, _, _: &Dismissed, window, cx| {
                this.renaming = false;
                this.root.focus(window, cx);
                cx.notify();
            }),
        ]
    }

    /// Takes a new window, after the last one was closed to the tray (main_window.rs).
    #[cfg(not(windows))]
    pub(crate) fn attach(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self._window = self.window_subscriptions(window, cx);
        self.search.update(cx, |search, cx| search.watch_blur(window, cx));
        self.root.focus(window, cx);
        self.material.apply(window);
        self.watch_close(window, cx);
        cx.notify();
    }
}

thread_local! {
    static FRAMES: Cell<(u32, Option<Instant>)> = const { Cell::new((0, None)) };
}

/// NABYTUNE_PROTO_FPS=1: logs renders per second to %TEMP%\nabytune-proto.log.
fn count_frame() {
    if std::env::var_os("NABYTUNE_PROTO_FPS").is_none() {
        return;
    }
    FRAMES.with(|f| {
        let (n, since) = f.get();
        let since = since.unwrap_or_else(Instant::now);
        if since.elapsed() >= Duration::from_secs(1) {
            audio::log(format!("{} renders/s", n + 1));
            f.set((0, Some(Instant::now())));
        } else {
            f.set((n + 1, Some(since)));
        }
    });
}

impl Render for NabyTune {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        count_frame();
        // Images nothing uses any more leave the GPU's atlas (GPUI keeps every image it drew).
        if self.images_swept.elapsed() > Duration::from_secs(5) {
            self.images_swept = Instant::now();
            for image in ambient::unused_images() {
                cx.drop_image(image, Some(window));
            }
        }
        // The stage has an opaque background. Keep the underlying page alive
        // during its transitions only, not on every Fluid or karaoke frame.
        let stage = self.stage(window, cx);
        let covered = stage.as_ref().is_some_and(|(_, covers)| *covers);
        // ---- Ambient backdrop: the new cover's glow fades in over the last one.
        let fade = Transition::Tween(Duration::from_millis(if self.reduced_motion { 1 } else { 900 }), Easing::EaseInOut);
        let ambient_frame = self.ambient_motion.frame(
            Motion::new(Target::default().opacity(1.0)).initial(Target::default().opacity(0.0)).transition(fade),
            window,
            cx,
        );
        let layer = |image: Arc<RenderImage>| img(image).object_fit(ObjectFit::Cover).size_full();
        let mut backdrop = div().absolute().inset_0().overflow_hidden();
        // Solid: no see-through material, so the window paints its own dark ground.
        if self.material == Material::Solid || self.high_contrast {
            backdrop = backdrop.bg(rgb(SOLID));
        }
        #[cfg(not(windows))]
        if !self.high_contrast {
            backdrop = match self.material {
                // Until the wallpaper is read (or where there is none), its plain ground.
                Material::Mica | Material::MicaAlt => {
                    backdrop.bg(rgb(SOLID)).children(mica::image(self.material == Material::MicaAlt).map(layer))
                }
                // The compositor blurs; the tint keeps white text readable over anything.
                Material::Acrylic => backdrop.bg(rgba(ACRYLIC_TINT)),
                Material::Solid => backdrop,
            };
        }
        if !covered && self.show_ambient && !self.high_contrast {
            // Over a see-through material the glow is a tint, not a wall: drawn opaque it
            // would hide Mica, Mica Alt and Acrylic alike.
            let mut glow = div().absolute().inset_0().when(self.material != Material::Solid, |d| d.opacity(0.55));
            if let Some(previous) = self.previous_ambient.clone() {
                glow = glow.child(div().absolute().inset_0().child(layer(previous)));
            }
            if let Some(current) = self.ambient.clone() {
                glow = glow.child(div().absolute().inset_0().child(ambient_frame.apply(layer(current))));
            }
            backdrop = backdrop.child(glow);
        }

        let page = (!covered).then(|| match self.tab {
            Tab::Home => self.home_page(cx),
            Tab::Search => self.search_page(window, cx),
            Tab::Library => self.library_page(window, cx),
            Tab::Stats => self.stats_page(window, cx),
            Tab::Settings => self.settings_page(window, cx),
            Tab::Artist => self.artist_page(window, cx),
            Tab::Collection => self.collection_page(cx),
        });
        let setup = self.setup_overlay(window, cx);
        // The playlist menu, by the mouse, kept inside the window.
        let menu = self.playlist_menu_card(cx).map(|card| {
            let at = self.playlist_menu.as_ref().map(|m| m.at).unwrap_or_default();
            let viewport = window.viewport_size();
            let online = self.account_playlists.iter().filter(|c| c.browse_id.as_deref() != Some("VLLM")).count();
            let rows = self.library.playlists.len() as f32 + 1.0 + online as f32 + if online > 0 { 1.0 } else { 0.0 };
            let height = (44.0 + rows * 37.0).min(440.0);
            let x = (f32::from(at.x) - 250.0).clamp(8.0, f32::from(viewport.width) - 268.0);
            let y = if f32::from(at.y) + 8.0 + height > f32::from(viewport.height) - 8.0 { f32::from(at.y) - height - 8.0 } else { f32::from(at.y) + 8.0 };
            deferred(div().absolute().left(px(x)).top(px(y.max(8.0))).child(card)).with_priority(2)
        });
        let track_menu = self.track_menu_overlay(window, cx);
        let panel = self.side_panel(window, cx);
        let titlebar = (!covered).then(|| self.titlebar(window, cx));
        // No dock until something plays: an empty player bar is clutter. It rises in with the
        // first song.
        let dock = (!covered && self.index.is_some()).then(|| {
            let rise = self.dock_motion.frame(
                Motion::new(Target::default().y(0.0).opacity(1.0)).initial(if self.reduced_motion { Target::default().y(0.0).opacity(1.0) } else { Target::default().y(28.0).opacity(0.0) }).transition(Transition::Spring(self.spring)),
                window,
                cx,
            );
            let dock = self.dock(window, cx);
            rise.apply(div().child(dock))
        });
        div()
            .id("nabytune")
            .key_context("NabyTune")
            .tab_group()
            .when(self.lyric_tools.view == lyric_sync::Sheet::Timing, |d| {
                d.on_key_down(cx.listener(Self::timing_key))
            })
            .on_action(cx.listener(|_, _: &NextControl, window, cx| window.focus_next(cx)))
            .on_action(cx.listener(|_, _: &PrevControl, window, cx| window.focus_prev(cx)))
            .track_focus(&self.root)
            .on_action(cx.listener(|this, _: &RefreshHome, _, cx| {
                if this.tab == Tab::Home && !this.stage_open() && this.setup_step.is_none() {
                    this.refresh_home(cx);
                }
            }))
            .on_action(cx.listener(|this, _: &FocusSearch, window, cx| this.search.focus_handle(cx).focus(window, cx)))
            .on_action(cx.listener(|this, _: &TogglePlay, _, cx| this.toggle(cx)))
            .on_action(cx.listener(|this, _: &CloseFullScreen, window, cx| {
                if this.lyric_tools.view != lyric_sync::Sheet::Closed {
                    this.dismiss_lyric_sheet(window, cx);
                    return;
                }
                if this.player_menu.take().is_none() {
                    this.set_full_screen(false);
                }
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &SeekBack, _, cx| {
                this.seek_to(this.now().saturating_sub(Duration::from_secs(5)));
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &SeekForward, _, cx| {
                this.seek_to(this.now() + Duration::from_secs(5));
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &VolumeUp, _, cx| {
                this.set_volume(this.volume + 0.05);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &VolumeDown, _, cx| {
                this.set_volume(this.volume - 0.05);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &NextTrack, _, cx| this.skip(1, cx)))
            .on_action(cx.listener(|this, _: &PreviousTrack, _, cx| this.skip(-1, cx)))
            .on_action(cx.listener(|this, _: &ToggleMute, _, cx| {
                this.muted = !this.muted;
                this.audio.mute(this.muted);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &LikeSong, _, cx| this.toggle_like_current(cx)))
            .on_action(cx.listener(|this, _: &ToggleFullScreen, _, cx| {
                if this.index.is_some() {
                    let open = !this.stage_open();
                    this.set_full_screen(open);
                    cx.notify();
                }
            }))
            .on_action(cx.listener(|this, _: &OpenSettings, _, cx| {
                this.set_full_screen(false);
                this.go_to(Tab::Settings);
                this.settings_motion.clear();
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &GoBack, _, cx| {
                if this.full_screen {
                    this.set_full_screen(false);
                } else {
                    this.go_back();
                }
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &MiniPlayer, _, cx| this.open_mini_player(cx)))
            .on_action(cx.listener(|this, _: &DesktopLyrics, _, cx| this.toggle_desktop_lyrics(cx)))
            .on_action(cx.listener(|this, _: &LyricsEarlier, _, cx| {
                this.nudge_lyrics(-100);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &LyricsLater, _, cx| {
                this.nudge_lyrics(100);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &ToggleShuffle, _, cx| {
                this.shuffle = !this.shuffle;
                this.queue_changed(cx);
            }))
            .on_action(cx.listener(|this, _: &CycleRepeat, _, cx| {
                this.repeat = match this.repeat {
                    Repeat::Off => Repeat::All,
                    Repeat::All => Repeat::One,
                    Repeat::One => Repeat::Off,
                };
                this.queue_changed(cx);
            }))
            // The mouse's back button: the page before, or out of full screen.
            .on_mouse_down(
                gpui::MouseButton::Navigate(gpui::NavigationDirection::Back),
                cx.listener(|this, _, _, cx| {
                    if this.full_screen {
                        this.set_full_screen(false);
                    } else {
                        this.go_back();
                    }
                    cx.notify();
                }),
            )
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .font_family(text_font())
            .text_color(rgb(0xffffff))
            .child(backdrop)
            .children(titlebar)
            .when(!covered && (self.library.recovery_needed || self.library.save_failed) && self.tab != Tab::Library,
                |d| d.child(div().id("library-problem").py_1().px_4().bg(rgb(0x573608)).text_center()
                    .cursor_pointer().child(t("Library changes are not being saved. Open Library to recover or export."))
                    .on_click(cx.listener(|app, _, _, cx| { app.go_to(Tab::Library); cx.notify(); }))))
            // The page's layer: translucent over the backdrop, its edges a hairline.
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .mx_2()
                    .relative()
                    .rounded(px(12.0))
                    .overflow_hidden()
                    .bg(rgba(LAYER))
                    .border_1()
                    .border_color(rgba(STROKE))
                    .children(page)
                    .children(panel),
            )
            .children(dock)
            .children(stage.map(|(element, _)| element))
            .when(self.stage_open(), |d| d.when_some(self.playback_error.clone(), |d, error| {
                d.child(div().absolute().top(px(52.0)).left_4().max_w(px(480.0)).rounded_lg().bg(rgb(0x25252b))
                    .flex().gap_2().items_center().py_2().px_3().text_size(controls::text(14.0))
                    .child(div().flex_1().child(error))
                    .when_some(self.official_playback(), |d, url| d.child(library_page::button("stage-youtube", "\u{E8A7}", "YouTube Music", false)
                        .on_click(move |_, _, cx| cx.open_url(&url))))
                    .when(self.retryable_error(), |d| d.child(library_page::button("stage-retry", "\u{E72C}", t("Try again"), false)
                        .on_click(cx.listener(|app, _, _, cx| {
                            if app.retryable_error() { app.toggle(cx); }
                        })))))
            }))
            .children(menu)
            .children(track_menu)
            .children(setup)
            .children(self.lyric_sheet(cx))
            .when(self.index.is_none() || self.stage_open() || self.setup_step.is_some(), |d| {
                d.children(self.current_note().map(|note| div().absolute().bottom_4().left_4().max_w(px(460.0))
                    .bg(rgb(0x25252b)).rounded_lg().py_2().px_4().text_size(px(14.0)).child(note)))
            })
            .map(|d| {
                #[cfg(not(windows))]
                let d = d.children(window_frame::resize_edges(window));
                d
            })
    }
}

/// Songs to start with, for development only: `NABYTUNE_PROTO_SEEDS` names a folder holding
/// `tracks.txt` (`cover|title|artist|videoId` per line) and the covers. Anything missing or
/// malformed is skipped: an installed NabyTune starts with none, and that's the normal case.
fn load_seeds() -> Vec<Track> {
    let Some(dir) = std::env::var_os("NABYTUNE_PROTO_SEEDS").map(PathBuf::from) else { return Vec::new() };
    let Ok(list) = std::fs::read_to_string(dir.join("tracks.txt")) else { return Vec::new() };
    list.lines()
        .map(|line| line.trim_start_matches('\u{feff}'))
        .filter(|line| !line.trim().is_empty())
        .filter_map(|line| {
            let parts: Vec<&str> = line.split('|').collect();
            if parts.len() != 4 {
                audio::log(format!("seeds: skipped a bad line: {line}"));
                return None;
            }
            let cover = image::open(dir.join(parts[0])).ok()?.to_rgba8();
            Some(Track {
                video_id: parts[3].trim().to_string(),
                title: parts[1].to_string().into(),
                artist: parts[2].to_string().into(),
                detail: parts[2].to_string().into(),
                duration: SharedString::default(),
                thumbnail: None,
                local: Some(Arc::new(cover)),
            })
        })
        .collect()
}

/// Where NabyTune writes what went wrong: `%LOCALAPPDATA%\NabyTune\errors.log`.
fn error_log() -> Option<PathBuf> {
    let dir = PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("NabyTune");
    std::fs::create_dir_all(&dir).ok()?;
    Some(dir.join("errors.log"))
}

fn log_error(what: &str) {
    use std::io::Write as _;
    if let Some(path) = error_log() {
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
            let at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
            let _ = writeln!(f, "[{at}] NabyTune {}: {what}", env!("CARGO_PKG_VERSION"));
        }
    }
}

#[cfg(not(windows))]
fn show_fatal(what: &str) {
    let log = error_log().map_or_else(String::new, |p| p.display().to_string());
    eprintln!("NabyTune encountered an unexpected error.\n\n{what}\n\nDetails are in {log}");
    let _ = std::process::Command::new("notify-send").args(["-u", "critical", "-a", "NabyTune", "NabyTune stopped", &format!("Details are in {log}")]).status();
}

/// Where Windows would keep NabyTune's files, for the code that asks: the listener's own data
/// under XDG_DATA_HOME, and what can be made again (lyrics, indexes, logs) under XDG_CACHE_HOME.
#[cfg(not(windows))]
fn set_folders() {
    let Some(home) = std::env::var_os("HOME").map(PathBuf::from) else { return };
    for (theirs, ours, or) in [("APPDATA", "XDG_DATA_HOME", ".local/share"), ("LOCALAPPDATA", "XDG_CACHE_HOME", ".cache")] {
        let dir = std::env::var_os(ours).map(PathBuf::from).filter(|p| p.is_absolute()).unwrap_or_else(|| home.join(or));
        std::env::set_var(theirs, dir);
    }
}

/// `--import-cookie`: signs in with a `Cookie` header read from standard input, for systems
/// without WebKitGTK. Never as an argument: those show in the process list.
#[cfg(not(windows))]
fn import_cookie() -> anyhow::Result<()> {
    let mut line = String::new();
    std::io::stdin().read_line(&mut line)?;
    let line = line.trim();
    let cookie = line.split_once(':').filter(|(k, _)| k.eq_ignore_ascii_case("cookie")).map_or(line, |(_, v)| v.trim());
    anyhow::ensure!(account::authorization(cookie, 0).is_some(), "that is not a signed-in music.youtube.com Cookie header (no SAPISID in it)");
    account::save(cookie)?;
    println!("Signed in. Start NabyTune.");
    Ok(())
}

/// Startup errors and fatal main-thread errors can both reach this dialog.
#[cfg(windows)]
fn show_fatal(what: &str) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK};
    let text: Vec<u16> =
        format!("NabyTune encountered an unexpected error.\n\n{what}\n\nDetails are in %LOCALAPPDATA%\\NabyTune\\errors.log.\0").encode_utf16().collect();
    let title: Vec<u16> = "NabyTune\0".encode_utf16().collect();
    unsafe {
        MessageBoxW(std::ptr::null_mut(), text.as_ptr(), title.as_ptr(), MB_ICONERROR | MB_OK);
    }
}

fn main() {
    // Before anything else runs: changing the environment is only safe with one thread.
    #[cfg(not(windows))]
    {
        set_folders();
        nabytune::secrets::keep_in_files(settings::get("secrets_in_files").is_some_and(|v| v == "1"));
        if std::env::args().nth(1).as_deref() == Some("--import-cookie") {
            if let Err(e) = import_cookie() {
                eprintln!("{e:#}");
                std::process::exit(1);
            }
            return;
        }
        if instance::already_running() {
            return;
        }
    }
    // A panic anywhere is written down; on the main thread (which ends the app) it's shown too,
    // rather than the window just vanishing.
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let what = format!("{info}");
        let trace = std::backtrace::Backtrace::force_capture();
        log_error(&format!("panic: {what}\n{trace}"));
        if std::thread::current().name() == Some("main") {
            show_fatal(&what);
        }
        default_hook(info);
    }));
    if let Err(e) = run() {
        let what = format!("{e:#}");
        log_error(&what);
        show_fatal(&what);
        std::process::exit(1);
    }
}

fn run() -> anyhow::Result<()> {
    // Full speed even minimised or behind a heavy app: a throttled player crackles.
    prefetch::keep_full_speed();
    #[cfg(windows)]
    // Installed: the same app id as the Start Menu shortcut, so the taskbar groups them and
    // Windows' media flyout names NabyTune. (Run from elsewhere, no shortcut names the id.)
    let installed = std::env::current_exe().ok().is_some_and(|exe| exe.to_string_lossy().to_lowercase().contains("\\programs\\nabytune\\"));
    #[cfg(windows)]
    if installed {
        unsafe {
        let id: Vec<u16> = "NabyTune.Player\0".encode_utf16().collect();
        windows_sys::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID(id.as_ptr());
        }
    }
    let seeds = load_seeds();

    gpui_platform::application().run(move |cx: &mut App| {
        #[cfg(not(windows))]
        if let Err(e) = cx.text_system().add_fonts(fonts::bundled()) {
            log_error(&format!("fonts: {e:#}"));
        }
        fonts::initialize(&cx.text_system().all_font_names());
        search_box::bind_keys(cx);
        cx.bind_keys([
            KeyBinding::new("tab", NextControl, Some("NabyTune")),
            KeyBinding::new("shift-tab", PrevControl, Some("NabyTune")),
            KeyBinding::new("f5", RefreshHome, Some(PLAYER_KEYS)),
            KeyBinding::new("ctrl-f", FocusSearch, None),
            KeyBinding::new("ctrl-p", TogglePlay, None),
            KeyBinding::new("escape", CloseFullScreen, Some("NabyTune")),
            // Single keys only while no text field has the keyboard.
            KeyBinding::new("space", TogglePlay, Some("NabyTune && !SearchBox && !Button")),
            KeyBinding::new("left", SeekBack, Some(PLAYER_KEYS)),
            KeyBinding::new("right", SeekForward, Some(PLAYER_KEYS)),
            KeyBinding::new("up", VolumeUp, Some(PLAYER_KEYS)),
            KeyBinding::new("down", VolumeDown, Some(PLAYER_KEYS)),
            KeyBinding::new("m", ToggleMute, Some(PLAYER_KEYS)),
            KeyBinding::new("l", LikeSong, Some(PLAYER_KEYS)),
            KeyBinding::new("s", ToggleShuffle, Some(PLAYER_KEYS)),
            KeyBinding::new("r", CycleRepeat, Some(PLAYER_KEYS)),
            KeyBinding::new("f", ToggleFullScreen, Some(PLAYER_KEYS)),
            KeyBinding::new("[", LyricsEarlier, Some(PLAYER_KEYS)),
            KeyBinding::new("]", LyricsLater, Some(PLAYER_KEYS)),
            KeyBinding::new("ctrl-right", NextTrack, Some(PLAYER_KEYS)),
            KeyBinding::new("ctrl-left", PreviousTrack, Some(PLAYER_KEYS)),
            KeyBinding::new("ctrl-m", MiniPlayer, None),
            KeyBinding::new("ctrl-d", DesktopLyrics, None),
            KeyBinding::new("ctrl-,", OpenSettings, None),
            KeyBinding::new("alt-left", GoBack, None),
        ]);
        // The last window closed (the main one, or the mini player with the main one hidden).
        #[cfg(not(windows))]
        {
            // GPUI would leave with the last window; window_frame::quit waits a moment.
            cx.set_quit_mode(gpui::QuitMode::Explicit);
            window_frame::end_on_signals();
        }
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() && !main_window::hidden() {
                settings::flush(true);
                writer::disk().flush();
                window_frame::quit(cx);
            }
        })
        .detach();
        let options = main_window::options(cx);
        let window = cx.open_window(
            options,
            |window, cx| cx.new(|cx| NabyTune::new(seeds, window, cx)),
        )
        .expect("open NabyTune window");
        if let Ok(app) = window.entity(cx) {
            main_window::opened(app, window.into());
        }
        cx.activate(true);
    });
    Ok(())
}
