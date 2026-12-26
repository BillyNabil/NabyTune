//! Stats: what the listener played, per week, month, year or all time (stats.rs counts it),
//! said plainly first ("You listened for 12 hours this month"), then the top songs and
//! artists, when the music plays, what's new, and a "Wrapped" card, in a choice of styles,
//! to save as a picture. Every listen is logged as it ends: the seconds really heard,
//! pauses and skipped parts left out. Songs and artists can be hidden from all of it, and
//! the history cleared.

#[path = "wrapped.rs"]
mod wrapped;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use gpui::{
    div, linear_color_stop, linear_gradient, prelude::*, px, rgb, rgba, AnyElement, Bounds, BoxShadow, Context, FontWeight,
    RenderImage, ScrollHandle, SharedString, Window,
};

use crate::appearance::{accent, accent_wash, on_accent};
use crate::i18n::{self, plural, t, tf};
use crate::stats::{self, ArtistStat, Hidden, Listen, Period, SongStat, Summary};
use crate::{
    artwork, brand_mark, local, settings, snapshot, NabyTune, Tab, Track, display_font, icon_font, SECONDARY, STROKE, SUBTLE, SUBTLE_STRONG,
    TERTIARY,
};

/// The song being listened to: the log's entry so far, when it was last counted, and the
/// seconds heard (with their fractions).
pub(crate) struct Listening {
    listen: Listen,
    generation: u64,
    baseline: Duration,
    heard: f32,
}

/// The Wrapped card's size: 4:5, as a post, the same in every style.
const CARD_W: f32 = 480.0;
const CARD_H: f32 = 600.0;
/// How many of each top list show until "Show top 10".
const SHORT_LIST: usize = 5;

// The cards' typefaces, all on every Windows 10 and 11.
const IMPACT: &str = "Impact";
const MONO: &str = "Consolas";
const TYPEWRITER: &str = "Courier New";
const SERIF: &str = "Georgia";

impl Listening {
    pub(crate) fn reset(&mut self, baseline: Duration) {
        self.heard = 0.0;
        self.baseline = baseline;
    }
}

/// How the Wrapped card looks. Each is its own layout, palette and type, not a recolour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WrappedStyle {
    Index,
    Vinyl,
    Ticket,
    Hours,
    Contact,
    Lineup,
    Postcard,
    Tracklist,

    Sleeve,
    Poster,
    Minimal,
    Receipt,
    Duet,
    Gallery,
    Cassette,
    InstantPrint,
    Numbers,
    Magazine,
}

impl WrappedStyle {
    pub const ALL: [WrappedStyle; 18] = [
        Self::Index,
        Self::Vinyl,
        Self::Ticket,
        Self::Hours,
        Self::Contact,
        Self::Lineup,
        Self::Postcard,
        Self::Tracklist,

        WrappedStyle::Sleeve,
        WrappedStyle::Poster,
        WrappedStyle::Minimal,
        WrappedStyle::Receipt,
        WrappedStyle::Duet,
        WrappedStyle::Gallery,
        WrappedStyle::Cassette,
        WrappedStyle::InstantPrint,
        WrappedStyle::Numbers,
        WrappedStyle::Magazine,
    ];

    /// Keep the existing preference keys when print designs change.
    pub fn key(self) -> &'static str {
        match self {
            Self::Index => "index",
            Self::Vinyl => "vinyl",
            Self::Ticket => "ticket",
            Self::Hours => "hours",
            Self::Contact => "contact",
            Self::Lineup => "lineup",
            Self::Postcard => "postcard",
            Self::Tracklist => "blueprint",
            WrappedStyle::Sleeve => "signature",
            WrappedStyle::Poster => "poster",
            WrappedStyle::Minimal => "minimal",
            WrappedStyle::Receipt => "receipt",
            WrappedStyle::Duet => "neon",
            WrappedStyle::Gallery => "aurora",
            WrappedStyle::Cassette => "cassette",
            WrappedStyle::InstantPrint => "polaroid",
            WrappedStyle::Numbers => "numbers",
            WrappedStyle::Magazine => "magazine",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.key() == key)
    }

    /// Its name, in English (shown through `t`).
    fn name(self) -> &'static str {
        match self {
            Self::Index => "Index",
            Self::Vinyl => "Vinyl",
            Self::Ticket => "Ticket",
            Self::Hours => "Hours",
            Self::Contact => "Contact",
            Self::Lineup => "Lineup",
            Self::Postcard => "Postcard",
            Self::Tracklist => "Tracklist",
            WrappedStyle::Sleeve => "Sleeve",
            WrappedStyle::Poster => "Poster",
            WrappedStyle::Minimal => "Minimal",
            WrappedStyle::Receipt => "Receipt",
            WrappedStyle::Duet => "Duet",
            WrappedStyle::Gallery => "Gallery",
            WrappedStyle::Cassette => "Cassette",
            WrappedStyle::InstantPrint => "Instant",
            WrappedStyle::Numbers => "Big numbers",
            WrappedStyle::Magazine => "Magazine",
        }
    }

    /// Whether it shows the top song's cover large (and so fetches a bigger one).
    fn big_cover(self) -> bool {
        matches!(self,
            Self::InstantPrint | Self::Magazine | Self::Index | Self::Vinyl | Self::Contact | Self::Postcard |
            Self::Sleeve | Self::Duet | Self::Gallery | Self::Poster | Self::Ticket | Self::Minimal
        )
    }
}

/// What was hidden last, to take back.
#[derive(Clone)]
enum Undo {
    Song { id: String, title: String },
    Artist(String),
}

/// What the summary on screen was worked out from.
#[derive(Clone, Copy, PartialEq)]
struct CacheKey {
    period: Period,
    back: u32,
    listens: usize,
    /// Five-minute steps of the clock (for "today" and the period's bounds).
    now: u64,
    /// The song playing: when it started, and ten-second steps of what's been heard.
    playing: Option<(u64, u32)>,
}

struct Cached {
    key: CacheKey,
    summary: Rc<Summary>,
    /// The first listen that counts, if any: there's nothing to page back to before it.
    earliest: Option<u64>,
    offset: i64,
}

/// The Stats page's state.
pub(crate) struct StatsView {
    pub period: Period,
    /// How many periods back (0: this one).
    pub back: u32,
    /// The whole log, once read.
    pub listens: Option<Vec<Listen>>,
    /// Songs and artists left out of everything here (stats_hidden.json).
    pub hidden: Hidden,
    loading: bool,
    revision: u64,
    pending: std::collections::VecDeque<Listen>,
    retry_at: Option<std::time::Instant>,
    hidden_error: bool,
    /// The Wrapped card's look (Settings' "wrapped_style").
    pub style: WrappedStyle,
    exporting: bool,
    /// Where the last picture went, or why it didn't.
    pub note: Option<SharedString>,
    /// The top lists show ten, not five.
    expanded: bool,
    /// The list of hidden songs and artists is open.
    show_hidden: bool,
    /// "Clear history" was pressed once: the choice and the warning show.
    clearing: bool,
    /// What was hidden last, for Undo.
    undo: Option<Undo>,
    /// What the last clear did, or why it didn't.
    data_note: Option<SharedString>,
    /// Scroll position on the Stats page.
    scroll: ScrollHandle,
    /// The summary on screen, worked out again only when what it shows changed.
    cache: Option<Cached>,
}

impl Default for StatsView {
    fn default() -> Self {
        Self {
            period: Period::Month,
            back: 0,
            listens: None,
            hidden: Hidden::default(),
            loading: false,
            revision: 0,
            pending: Default::default(),
            retry_at: None,
            hidden_error: false,
            style: settings::get("wrapped_style").and_then(|k| WrappedStyle::from_key(&k)).unwrap_or(WrappedStyle::Index),
            exporting: false,
            note: None,
            expanded: false,
            show_hidden: false,
            clearing: false,
            undo: None,
            data_note: None,
            scroll: ScrollHandle::new(),
            cache: None,
        }
    }
}

fn unix_now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

impl NabyTune {
    // ---- The log -------------------------------------------------------------------

    /// A song started: the one before is logged, this one starts counting.
    pub(crate) fn listen_start(&mut self) {
        self.listen_flush();
        if settings::get("keep_history").as_deref() == Some("0") { return; }
        let Some(track) = self.current() else { return };
        let listen = Listen {
            video_id: track.video_id.clone(),
            title: track.title.to_string(),
            artist: track.artist.to_string(),
            album: track.detail.split(" • ").nth(1).unwrap_or("").to_string(),
            thumbnail: track.thumbnail.clone(),
            at: unix_now(),
            seconds: 0,
            length: self.length.as_secs() as u32,
        };
        self.listening = Some(Listening { listen, generation: self.generation, baseline: Duration::ZERO, heard: 0.0 });
    }

    /// Count samples consumed by the output device. Seeks, silence during buffering
    /// and a delayed UI thread must not add or subtract listening time.
    pub(crate) fn listen_tick(&mut self) {
        let Some(l) = self.listening.as_mut() else { return };
        let status = self.audio.status();
        if status.generation == l.generation {
            l.heard = status.progress.saturating_sub(l.baseline).as_secs_f32();
        }
    }

    /// Logs the song being listened to (if any of it was heard).
    pub(crate) fn listen_flush(&mut self) {
        self.listen_tick();
        let Some(mut l) = self.listening.take() else { return };
        l.listen.seconds = l.heard as u32;
        if l.listen.seconds == 0 {
            return;
        }
        self.stats.pending.push_back(l.listen);
        self.retry_listens(true);
    }
    pub(crate) fn retry_listens(&mut self, force: bool) {
        if self.stats.pending.is_empty() || (!force && self.stats.retry_at.is_some_and(|at| std::time::Instant::now() < at)) {
            return;
        }
        let Some(path) = stats::default_path() else { return };
        while let Some(entry) = self.stats.pending.front() {
            if let Err(e) = stats::record(&path, entry) {
                crate::audio::log(format!("stats record failed: {:?}", e));
                self.stats.retry_at = Some(std::time::Instant::now() + Duration::from_secs(10));
                return;
            }
            self.stats.revision = self.stats.revision.wrapping_add(1);
            let saved = self.stats.pending.pop_front().expect("pending listen");
            if let Some(all) = self.stats.listens.as_mut() {
                all.push(saved);
            }
            self.stats.cache = None;
        }
        self.stats.retry_at = None;
    }

    /// Opens Stats, reading the log (and what's hidden) the first time.
    pub(crate) fn open_stats(&mut self, cx: &mut Context<Self>) {
        self.go_to(Tab::Stats);
        self.read_stats(cx);
    }
    fn read_stats(&mut self, cx: &mut Context<Self>) {
        if self.stats.listens.is_none() && !self.stats.loading {
            let revision = self.stats.revision;
            self.stats.loading = true;
            self.stats.hidden_error = false;
            cx.spawn(async move |this, cx| {
                let (listens, hidden) = cx
                    .background_executor()
                    .spawn(async move {
                        let listens = stats::default_path().map(|p| stats::load(&p)).unwrap_or_default();
                        let hidden = stats::hidden_path().and_then(|p| Hidden::load(&p).ok());
                        (listens, hidden)
                    })
                    .await;
                let _ = this.update(cx, |app, cx| {
                    app.stats.loading = false;
                    if revision != app.stats.revision {
                        app.read_stats(cx);
                        return;
                    }
                    if let Some(hidden) = hidden {
                        app.stats.listens = Some(listens);
                        app.stats.hidden = hidden;
                    } else {
                        app.stats.hidden_error = true;
                        app.discard_blend_preview();
                    }
                    app.stats.cache = None;
                    cx.notify();
                });
            })
            .detach();
        }
        cx.notify();
    }

    /// The summary of the period on screen, of the listens that count (what's playing now
    /// included), worked out again only when something in it changed.
    fn stats_summary(&mut self) -> (Rc<Summary>, Option<u64>, i64) {
        let now = unix_now();
        let key = CacheKey {
            period: self.stats.period,
            back: self.stats.back,
            listens: self.stats.listens.as_ref().map_or(0, Vec::len),
            now: now / 300,
            playing: self.listening.as_ref().map(|l| (l.listen.at, l.heard as u32 / 10)),
        };
        if let Some(c) = self.stats.cache.as_ref().filter(|c| c.key == key) {
            return (c.summary.clone(), c.earliest, c.offset);
        }
        let offset = stats::local_offset();
        let mut all = stats::visible(self.stats.listens.as_deref().unwrap_or_default(), &self.stats.hidden);
        if let Some(l) = &self.listening {
            let mut current = l.listen.clone();
            current.seconds = l.heard as u32;
            if current.seconds > 0 && !self.stats.hidden.hides(&current) {
                all.push(current);
            }
        }
        let earliest = all.iter().map(|l| l.at).min();
        let summary = Rc::new(stats::summary_back(&all, key.period, key.back, now, offset));
        self.stats.cache = Some(Cached { key, summary: summary.clone(), earliest, offset });
        (summary, earliest, offset)
    }

    // ---- The page ------------------------------------------------------------------

    pub(crate) fn stats_page(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let scroll = self.stats.scroll.clone();
        // A readable column in the middle, however wide the window.
        let page = |column: gpui::Div| {
            div()
                .id("stats")
                .size_full()
                .overflow_y_scroll()
                .track_scroll(&scroll)
                .px(px(32.0))
                .pt(px(28.0))
                .pb(px(48.0))
                .flex()
                .flex_col()
                .items_center()
                .child(column)
                .into_any_element()
        };
        let mut column = div().w_full().max_w(px(1100.0)).flex().flex_col().gap_8();
        if !self.stats.pending.is_empty() {
            column = column.child(t("Recent listens are waiting to be saved"));
        }
        let Some(listens) = self.stats.listens.as_ref() else {
            column = column.child(Self::heading(t("Stats"), 30.0));
            if self.stats.hidden_error {
                column = column.child(t("Cannot read hidden songs and artists. Check stats_hidden.json and try again."))
                    .child(pill_button("stats-retry", "\u{E72C}", t("Try again"), false)
                        .on_click(cx.listener(|app, _, _, cx| app.open_stats(cx))));
            } else {
                column = column.child(div().text_color(rgba(SECONDARY)).child(t("Reading your listening…")));
            }
            return page(column);
        };
        let has_history = !listens.is_empty();
        if !has_history && self.listening.as_ref().is_none_or(|l| l.heard < 1.0) {
            column = column.child(Self::heading(t("Stats"), 30.0)).child(welcome());
            if !self.stats.hidden.is_empty() {
                column = column.child(self.manage_section(None, false, cx));
            }
            return page(column);
        }

        let (summary, earliest, offset) = self.stats_summary();
        for song in &summary.top_songs {
            self.fetch_art(&song_track(song), cx);
        }
        for artist in &summary.top_artists {
            if let Some(url) = &artist.thumbnail {
                self.fetch_art_at(url.clone(), url.clone(), 120, 120, cx);
            }
        }

        column = column.child(self.stats_header(&summary, earliest, offset, cx));
        if summary.seconds == 0 {
            column = column.child(self.empty_period(&summary, cx));
        } else {
            column = column
                .child(self.stats_hero(&summary, cx))
                .child(numbers(&summary))
                .children(self.undo_bar(cx))
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap_8()
                        .items_start()
                        .child(div().flex_1().min_w(px(360.0)).child(self.top_songs(&summary, cx)))
                        .child(div().flex_1().min_w(px(300.0)).max_w(px(420.0)).child(self.top_artists(&summary, cx))),
                )
                .child(when_you_listen(&summary));
            if summary.period != Period::All && !summary.discoveries.is_empty() {
                column = column.child(self.discoveries(&summary, cx));
            }
            column = column.child(self.wrapped_section(&summary, cx));
        }
        column = column.child(self.manage_section(Some(&summary), has_history, cx));
        page(column)
    }

    /// The title, the kind of period (week, month, year, all time) and which one, with ‹ ›.
    fn stats_header(&self, summary: &Summary, earliest: Option<u64>, offset: i64, cx: &mut Context<Self>) -> gpui::Div {
        let (period, back) = (self.stats.period, self.stats.back);
        let mut kinds = div().flex().gap(px(2.0)).p(px(3.0)).rounded(px(10.0)).bg(rgba(0x0000_0033)).border_1().border_color(rgba(STROKE));
        for (n, (kind, name)) in [(Period::Week, "Week"), (Period::Month, "Month"), (Period::Year, "Year"), (Period::All, "All time")].into_iter().enumerate() {
            let on = kind == period;
            kinds = kinds.child(
                div()
                    .id(("stats-period", n))
                    .h(px(32.0))
                    .px(px(16.0))
                    .flex()
                    .items_center()
                    .rounded(px(7.0))
                    .cursor_pointer()
                    .text_size(crate::controls::text(13.0))
                    .map(|d| match on {
                        true => d.bg(rgb(accent())).text_color(rgb(on_accent())).font_weight(FontWeight::SEMIBOLD),
                        false => d.text_color(rgba(SECONDARY)).hover(|s| s.bg(rgba(SUBTLE_STRONG)).text_color(rgb(0xffffff))),
                    })
                    .child(t(name))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.stats.period = kind;
                        this.stats.back = 0;
                        this.stats.note = None;
                        cx.notify();
                    })),
            );
        }
        // Back as far as there's anything to see; ahead up to now.
        let can_go_back = period != Period::All && earliest.is_some_and(|e| e < period.span(back + 1, unix_now(), offset).end);
        let can_go_ahead = back > 0;
        let arrow = |id: &'static str, glyph: &'static str, enabled: bool| {
            div()
                .id(id)
                .size(px(32.0))
                .flex()
                .items_center()
                .justify_center()
                .rounded_full()
                .border_1()
                .border_color(rgba(STROKE))
                .bg(rgba(SUBTLE))
                .font_family(icon_font())
                .text_size(crate::controls::text(11.0))
                .when(enabled, |d| d.cursor_pointer().hover(|s| s.bg(rgba(SUBTLE_STRONG))))
                .when(!enabled, |d| d.opacity(0.3))
                .child(glyph)
        };
        let navigator = (period != Period::All).then(|| {
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(arrow("stats-back", "\u{E76B}", can_go_back).on_click(cx.listener(move |this, _, _, cx| {
                    if can_go_back {
                        this.stats.back += 1;
                        this.stats.note = None;
                        cx.notify();
                    }
                })))
                .child(div().min_w(px(160.0)).text_center().text_size(crate::controls::text(15.0)).font_weight(FontWeight::SEMIBOLD).child(summary.label.clone()))
                .child(arrow("stats-ahead", "\u{E76C}", can_go_ahead).on_click(cx.listener(move |this, _, _, cx| {
                    this.stats.back = this.stats.back.saturating_sub(1);
                    this.stats.note = None;
                    cx.notify();
                })))
                .when(back > 0, |d| {
                    d.child(
                        div()
                            .id("stats-now")
                            .ml_2()
                            .text_size(crate::controls::text(13.0))
                            .text_color(rgb(accent()))
                            .cursor_pointer()
                            .hover(|s| s.underline())
                            .child(t("Back to now"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.stats.back = 0;
                                this.stats.note = None;
                                cx.notify();
                            })),
                    )
                })
        });
        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(Self::heading(t("Stats"), 30.0))
                    .child(div().text_size(crate::controls::text(14.0)).text_color(rgba(SECONDARY)).child(t("What you've been listening to, in plain numbers"))),
            )
            .child(div().flex().flex_wrap().items_center().justify_between().gap_4().child(kinds).children(navigator))
    }

    /// The period in a sentence or two, the top song beside it, and a button to play the top songs.
    fn stats_hero(&self, s: &Summary, cx: &mut Context<Self>) -> gpui::Div {
        let top = s.top_songs.first();
        let cover = top.and_then(|x| self.art.get(&x.video_id)).map(|a| a.small.clone());
        let queue: Vec<Track> = s.top_songs.iter().map(song_track).collect();
        let mut facts = tf("That's {} by {}.", &[&i18n::songs(s.plays as usize), &plural(s.artists as usize, "{} artist", "{} artists")]);
        if let Some(c) = comparison(s) {
            facts.push(' ');
            facts.push_str(&c);
        }
        let picture = match cover {
            Some(image) => artwork(Some(image), 136.0, 14.0).shadow_lg(),
            None => div().size(px(136.0)).flex_none().rounded(px(14.0)).bg(rgba(SUBTLE_STRONG)).flex().items_center().justify_center().child(brand_mark(44.0)),
        };
        div()
            .p(px(24.0))
            .flex()
            .items_center()
            .gap_6()
            .rounded(px(16.0))
            .border_1()
            .border_color(rgba(accent_wash(0x4d)))
            .bg(linear_gradient(120.0, linear_color_stop(rgba(accent_wash(0x30)), 0.0), linear_color_stop(rgba(0xffff_ff08), 1.0)))
            .child(picture)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .child(div().text_size(crate::controls::text(12.0)).font_weight(FontWeight::SEMIBOLD).text_color(rgb(accent())).child(s.label.to_uppercase()))
                    .child(div().font_family(display_font()).text_size(px(30.0)).line_height(px(36.0)).font_weight(FontWeight::BOLD).child(headline(s, self.stats.back)))
                    .child(div().text_size(crate::controls::text(14.0)).text_color(rgba(SECONDARY)).child(facts))
                    .when_some(top, |d, song| {
                        d.child(
                            div()
                                .text_size(crate::controls::text(14.0))
                                .child(format!("{} · {}", tf("Your #1 song is “{}” by {}", &[&song.title, &song.artist]), plural(song.plays as usize, "{} play", "{} plays"))),
                        )
                    })
                    .when(s.plays < 5, |d| d.child(div().text_size(crate::controls::text(12.0)).text_color(rgba(TERTIARY)).child(t("Just getting started: the more you listen, the fuller this gets."))))
                    .when(!queue.is_empty(), |d| {
                        d.child(
                            div().pt_2().flex().child(
                                pill_button("stats-play-top", "\u{E768}", t("Play your top songs"), true)
                                    .on_click(cx.listener(move |this, _, _, cx| this.play_from(queue.clone(), 0, cx))),
                            ),
                        )
                    }),
            )
    }

    /// Nothing heard in the period on screen (but there's history elsewhere).
    fn empty_period(&self, s: &Summary, cx: &mut Context<Self>) -> gpui::Div {
        // (The period's name is right above, by the arrows.)
        div()
            .py(px(48.0))
            .px(px(24.0))
            .flex()
            .flex_col()
            .items_center()
            .gap_3()
            .rounded(px(16.0))
            .bg(rgba(SUBTLE))
            .border_1()
            .border_color(rgba(STROKE))
            .child(brand_mark(40.0))
            .child(div().font_family(display_font()).text_size(px(22.0)).font_weight(FontWeight::SEMIBOLD).child(t("No music here yet")))
            .child(div().text_size(crate::controls::text(14.0)).text_color(rgba(SECONDARY)).text_center().child(t("Nothing was played in this stretch. Pick another one above, or see everything at once.")))
            .when(s.period != Period::All, |d| {
                d.child(div().pt_2().child(pill_button("stats-see-all", "\u{E81C}", t("See all time"), true).on_click(cx.listener(|this, _, _, cx| {
                    this.stats.period = Period::All;
                    this.stats.back = 0;
                    cx.notify();
                }))))
            })
    }

    /// "“Song” is hidden · Undo", after hiding something.
    fn undo_bar(&self, cx: &mut Context<Self>) -> Option<gpui::Div> {
        let undo = self.stats.undo.clone()?;
        let what = match &undo {
            Undo::Song { title, .. } => tf("“{}” is hidden from your stats", &[title]),
            Undo::Artist(name) => tf("{} is hidden from your stats, with their songs", &[name]),
        };
        Some(
            div()
                .px(px(16.0))
                .py(px(10.0))
                .flex()
                .items_center()
                .gap_3()
                .rounded(px(10.0))
                .bg(rgba(SUBTLE_STRONG))
                .border_1()
                .border_color(rgba(STROKE))
                .child(div().font_family(icon_font()).text_size(crate::controls::text(14.0)).text_color(rgba(SECONDARY)).child("\u{ECE4}"))
                .child(div().flex_1().min_w_0().text_size(crate::controls::text(13.0)).child(what))
                .child(
                    div()
                        .id("stats-undo")
                        .px(px(12.0))
                        .h(px(28.0))
                        .flex()
                        .items_center()
                        .rounded_full()
                        .cursor_pointer()
                        .text_size(crate::controls::text(13.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(accent()))
                        .hover(|s| s.bg(rgba(SUBTLE_STRONG)))
                        .child(t("Undo"))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            match &undo {
                                Undo::Song { id, .. } => this.stats.hidden.show_song(id),
                                Undo::Artist(name) => this.stats.hidden.show_artist(name),
                            };
                            this.stats.undo = None;
                            this.hidden_changed();
                            cx.notify();
                        })),
                )
                .child(
                    div()
                        .id("stats-undo-close")
                        .size(px(28.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded_full()
                        .cursor_pointer()
                        .font_family(icon_font())
                        .text_size(crate::controls::text(10.0))
                        .text_color(rgba(SECONDARY))
                        .hover(|s| s.bg(rgba(SUBTLE_STRONG)))
                        .child("\u{E711}")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.stats.undo = None;
                            cx.notify();
                        })),
                ),
        )
    }

    /// A section heading, with a line under it and, on the right, an optional control.
    fn section_head(title: &'static str, hint: Option<&'static str>, control: Option<AnyElement>) -> gpui::Div {
        div()
            .flex()
            .items_end()
            .justify_between()
            .gap_4()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .child(Self::heading(t(title), 20.0))
                    .when_some(hint, |d, h| d.child(div().text_size(crate::controls::text(12.0)).text_color(rgba(TERTIARY)).child(t(h)))),
            )
            .children(control)
    }

    /// "Show top 10" / "Show fewer", for both lists.
    fn more_toggle(&self, id: &'static str, cx: &mut Context<Self>) -> AnyElement {
        div()
            .id(id)
            .text_size(crate::controls::text(13.0))
            .text_color(rgb(accent()))
            .cursor_pointer()
            .hover(|s| s.underline())
            .child(if self.stats.expanded { t("Show fewer") } else { t("Show top 10") })
            .on_click(cx.listener(|this, _, _, cx| {
                this.stats.expanded = !this.stats.expanded;
                cx.notify();
            }))
            .into_any_element()
    }

    fn top_songs(&self, s: &Summary, cx: &mut Context<Self>) -> gpui::Div {
        let count = if self.stats.expanded { stats::TOP } else { SHORT_LIST };
        let tracks: Vec<Track> = s.top_songs.iter().map(song_track).collect();
        let mut list = div().flex().flex_col();
        for (n, (song, track)) in s.top_songs.iter().zip(tracks.iter().cloned()).enumerate().take(count) {
            let queue = tracks.clone();
            let group: SharedString = format!("stats-song-{n}").into();
            let hide = song.clone();
            let menu_track = track.clone();
            list = list.child(
                div()
                    .id(("top-song", n))
                    .group(group.clone())
                    .h(px(58.0))
                    .px_2()
                    .flex()
                    .items_center()
                    .gap_3()
                    .rounded(px(8.0))
                    .cursor_pointer()
                    .hover(|s| s.bg(rgba(SUBTLE)))
                    .child(rank(n))
                    .child(artwork(self.art.get(&track.video_id).map(|a| a.small.clone()), 44.0, 6.0))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(div().text_size(crate::controls::text(14.0)).font_weight(FontWeight::SEMIBOLD).truncate().child(song.title.clone()))
                            .child(div().text_size(crate::controls::text(12.0)).text_color(rgba(SECONDARY)).truncate().child(song.artist.clone())),
                    )
                    .child(div().flex_none().text_size(crate::controls::text(12.0)).text_color(rgba(SECONDARY)).child(plural(song.plays as usize, "{} play", "{} plays")))
                    .child(hide_button(("hide-song", n), group).on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.hide_song(&hide);
                        cx.notify();
                    })))
                    .on_mouse_down(
                        gpui::MouseButton::Right,
                        cx.listener(move |this, event: &gpui::MouseDownEvent, _, cx| {
                            this.open_track_menu(menu_track.clone(), event.position, None);
                            cx.notify();
                        }),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| this.play_from(queue.clone(), n, cx))),
            );
        }
        let toggle = (s.top_songs.len() > SHORT_LIST).then(|| self.more_toggle("stats-more-songs", cx));
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(Self::section_head("Top songs", Some("Played the most. Click one to play it."), toggle))
            .child(list.mx(px(-8.0)))
    }

    fn top_artists(&self, s: &Summary, cx: &mut Context<Self>) -> gpui::Div {
        let count = if self.stats.expanded { stats::TOP } else { SHORT_LIST };
        let mut list = div().flex().flex_col();
        let most = s.top_artists.first().map_or(1, |a| a.minutes.max(1)) as f32;
        for (n, artist) in s.top_artists.iter().enumerate().take(count) {
            let name = artist.name.clone();
            let hide = artist.name.clone();
            let group: SharedString = format!("stats-artist-{n}").into();
            let picture = artist.thumbnail.as_ref().and_then(|u| self.art.get(u)).map(|a| a.small.clone());
            list = list.child(
                div()
                    .id(("top-artist", n))
                    .group(group.clone())
                    .h(px(58.0))
                    .px_2()
                    .flex()
                    .items_center()
                    .gap_3()
                    .rounded(px(8.0))
                    .cursor_pointer()
                    .hover(|s| s.bg(rgba(SUBTLE)))
                    .child(rank(n))
                    .child(artwork(picture, 40.0, 20.0))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(5.0))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(div().flex_1().min_w_0().truncate().text_size(crate::controls::text(14.0)).font_weight(FontWeight::SEMIBOLD).child(artist.name.clone()))
                                    .child(div().flex_none().text_size(crate::controls::text(12.0)).text_color(rgba(SECONDARY)).child(tf("{} min", &[&artist.minutes]))),
                            )
                            .child(
                                div()
                                    .h(px(4.0))
                                    .rounded_full()
                                    .bg(rgba(SUBTLE_STRONG))
                                    .child(div().h_full().rounded_full().w(gpui::relative((artist.minutes as f32 / most).clamp(0.02, 1.0))).bg(rgb(accent()))),
                            ),
                    )
                    .child(hide_button(("hide-artist", n), group).on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.hide_artist(&hide);
                        cx.notify();
                    })))
                    // Their songs, through search.
                    .on_click(cx.listener(move |this, _, _, cx| this.run_search(name.clone(), cx))),
            );
        }
        let toggle = (s.top_artists.len() > SHORT_LIST && s.top_songs.len() <= SHORT_LIST).then(|| self.more_toggle("stats-more-artists", cx));
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(Self::section_head("Top artists", Some("By minutes heard. Click one to find their songs."), toggle))
            .child(list.mx(px(-8.0)))
    }

    /// Artists heard for the first time in this stretch; a click finds their songs.
    fn discoveries(&self, s: &Summary, cx: &mut Context<Self>) -> gpui::Div {
        let mut chips = div().flex().flex_wrap().gap_2();
        for (n, a) in s.discoveries.iter().enumerate() {
            let name = a.name.clone();
            chips = chips.child(
                div()
                    .id(("stats-new", n))
                    .h(px(32.0))
                    .px(px(14.0))
                    .flex()
                    .items_center()
                    .gap_2()
                    .rounded_full()
                    .cursor_pointer()
                    .bg(rgba(SUBTLE))
                    .border_1()
                    .border_color(rgba(STROKE))
                    .hover(|s| s.bg(rgba(SUBTLE_STRONG)))
                    .text_size(crate::controls::text(13.0))
                    .child(div().font_weight(FontWeight::SEMIBOLD).child(a.name.clone()))
                    .child(div().text_color(rgba(SECONDARY)).child(tf("{} min", &[&a.minutes])))
                    .on_click(cx.listener(move |this, _, _, cx| this.run_search(name.clone(), cx))),
            );
        }
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .child(Self::heading(t("New to you"), 20.0))
                    .child(div().text_size(crate::controls::text(12.0)).text_color(rgba(TERTIARY)).child(tf("{} artists you hadn't played before", &[&s.new_artists]))),
            )
            .child(chips)
    }

    // ---- Hiding --------------------------------------------------------------------

    fn hide_song(&mut self, song: &SongStat) {
        if self.stats.hidden.hide_song(song.key(), &song.title, &song.artist) {
            self.stats.undo = Some(Undo::Song { id: song.key().to_string(), title: song.title.clone() });
            self.hidden_changed();
        }
    }

    fn hide_artist(&mut self, name: &str) {
        if self.stats.hidden.hide_artist(name) {
            self.stats.undo = Some(Undo::Artist(name.to_string()));
            self.hidden_changed();
        }
    }

    /// What's hidden changed: counted again, and kept.
    fn hidden_changed(&mut self) {
        self.discard_blend_preview();
        self.stats.cache = None;
        if let Some(path) = stats::hidden_path() {
            if let Err(e) = self.stats.hidden.save(&path) {
                crate::audio::log(format!("stats: couldn't keep what's hidden: {e:#}"));
                self.stats.data_note = Some(tf("Couldn't save that: {}", &[&format!("{e:#}")]).into());
            }
        }
    }

    // ---- Clearing ------------------------------------------------------------------

    /// Deletes the listening history for good: `span`'s, or all of it.
    fn clear_history(&mut self, span: Option<stats::Span>, label: String, cx: &mut Context<Self>) {
        let Some(path) = stats::default_path() else { return };
        let result = match span {
            Some(span) => stats::clear_span(&path, span).map(|_| ()),
            None => stats::clear_all(&path),
        };
        match result {
            Ok(()) => {
                self.stats.revision = self.stats.revision.wrapping_add(1);
                self.stats.pending.retain(|entry| span.is_some_and(|s| !s.contains(entry.at)));
                self.discard_blend_preview();
                if let Some(all) = self.stats.listens.as_mut() {
                    match span {
                        Some(span) => all.retain(|l| !span.contains(l.at)),
                        None => all.clear(),
                    }
                }
                // The song playing now starts counting afresh, if it was in what went.
                if let Some(l) = self.listening.as_mut() {
                    if span.is_none_or(|s| s.contains(l.listen.at)) {
                        l.heard = 0.0;
                        l.baseline = self.audio.status().progress;
                        l.listen.at = unix_now();
                    }
                }
                self.stats.data_note = Some(match span {
                    Some(_) => tf("{} is cleared", &[&label]).into(),
                    None => t("Your listening history is cleared").into(),
                });
                if span.is_none() {
                    self.stats.back = 0;
                }
                self.stats.undo = None;
            }
            Err(e) => {
                crate::audio::log(format!("stats: couldn't clear the history: {e:#}"));
                self.stats.data_note = Some(tf("Couldn't clear it: {}", &[&format!("{e:#}")]).into());
            }
        }
        self.stats.clearing = false;
        self.stats.cache = None;
        cx.notify();
    }

    /// Hidden songs and artists, and clearing the history; then how it's all counted.
    fn manage_section(&self, summary: Option<&Summary>, has_history: bool, cx: &mut Context<Self>) -> gpui::Div {
        let hidden = &self.stats.hidden;
        let row = |glyph: &'static str, title: &'static str, hint: &'static str, control: AnyElement| {
            div()
                .min_h(px(68.0))
                .px(px(16.0))
                .py(px(12.0))
                .flex()
                .items_center()
                .gap_4()
                .child(div().w(px(20.0)).flex_none().font_family(icon_font()).text_size(crate::controls::text(16.0)).text_color(rgba(SECONDARY)).child(glyph))
                .child(
                    div()
                        .flex_1()
                        .min_w(px(180.0))
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .child(div().text_size(crate::controls::text(14.0)).child(t(title)))
                        .child(div().text_size(crate::controls::text(12.0)).text_color(rgba(SECONDARY)).child(t(hint))),
                )
                .child(control)
        };
        let hidden_control = if hidden.is_empty() {
            div().text_size(crate::controls::text(13.0)).text_color(rgba(TERTIARY)).child(t("None")).into_any_element()
        } else {
            pill_button("stats-hidden-toggle", if self.stats.show_hidden { "\u{E70E}" } else { "\u{E70D}" }, if self.stats.show_hidden { t("Close").into() } else { tf("Show all {}", &[&hidden.len()]) }, false)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.stats.show_hidden = !this.stats.show_hidden;
                    cx.notify();
                }))
                .into_any_element()
        };
        let mut card = div().flex().flex_col().rounded(px(12.0)).bg(rgba(SUBTLE)).border_1().border_color(rgba(STROKE)).child(row(
            "\u{ECE4}",
            "Hidden songs and artists",
            "Left out of everything here, minutes and Wrapped too. Hiding an artist hides songs they're on. Hover a song or artist above and press Hide.",
            hidden_control,
        ));
        if self.stats.show_hidden && !hidden.is_empty() {
            let mut list = div().flex().flex_col().px(px(16.0)).pb(px(12.0)).gap(px(2.0));
            let entries = hidden
                .songs
                .iter()
                .map(|s| (true, s.id.clone(), if s.artist.is_empty() { s.title.clone() } else { format!("{} — {}", s.title, s.artist) }))
                .chain(hidden.artists.iter().map(|a| (false, a.clone(), a.clone())));
            for (n, (song, id, name)) in entries.enumerate() {
                list = list.child(
                    div()
                        .h(px(44.0))
                        .pl(px(36.0))
                        .flex()
                        .items_center()
                        .gap_3()
                        .rounded(px(8.0))
                        .child(div().font_family(icon_font()).text_size(crate::controls::text(13.0)).text_color(rgba(TERTIARY)).child(if song { "\u{E8D6}" } else { "\u{E77B}" }))
                        .child(div().flex_1().min_w_0().truncate().text_size(crate::controls::text(13.0)).child(name))
                        .child(div().flex_none().text_size(crate::controls::text(12.0)).text_color(rgba(TERTIARY)).child(if song { t("Song") } else { t("Artist") }))
                        .child(pill_button(("stats-unhide", n), "\u{E890}", t("Show again"), false).on_click(cx.listener(move |this, _, _, cx| {
                            if song {
                                this.stats.hidden.show_song(&id);
                            } else {
                                this.stats.hidden.show_artist(&id);
                            }
                            this.stats.undo = None;
                            this.hidden_changed();
                            if this.stats.hidden.is_empty() {
                                this.stats.show_hidden = false;
                            }
                            cx.notify();
                        }))),
                );
            }
            card = card.child(list);
        }
        if has_history {
            let armed = self.stats.clearing;
            card = card.child(div().h(px(1.0)).mx(px(16.0)).bg(rgba(STROKE))).child(row(
                "\u{E74D}",
                "Clear listening history",
                "Start your stats and Wrapped over. Your playlists, likes and songs stay as they are.",
                pill_button("stats-clear", "\u{E74D}", if armed { t("Cancel") } else { t("Clear…") }, false)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.stats.clearing = !this.stats.clearing;
                        this.stats.data_note = None;
                        cx.notify();
                    }))
                    .into_any_element(),
            ));
            if armed {
                let (period, back) = (self.stats.period, self.stats.back);
                let this_one = summary.filter(|_| period != Period::All).map(|s| (s.span, s.label.clone(), clear_label(period, back, &s.label)));
                card = card.child(
                    div()
                        .mx(px(16.0))
                        .mb(px(16.0))
                        .p(px(16.0))
                        .flex()
                        .flex_col()
                        .gap_3()
                        .rounded(px(10.0))
                        .bg(rgba(0xc42b_1c1f))
                        .border_1()
                        .border_color(rgba(0xc42b_1c66))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_3()
                                .child(div().font_family(icon_font()).text_size(px(18.0)).text_color(rgb(0xff99a4)).child("\u{E7BA}"))
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap(px(2.0))
                                        .child(div().text_size(crate::controls::text(14.0)).font_weight(FontWeight::SEMIBOLD).child(t("Clear your listening history for good?")))
                                        .child(div().text_size(crate::controls::text(12.0)).text_color(rgba(SECONDARY)).child(t("This can't be undone. Hidden songs and artists stay hidden."))),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .gap_2()
                                .when_some(this_one, |d, (span, label, button)| {
                                    d.child(danger_button("stats-clear-period", button).on_click(cx.listener(move |this, _, _, cx| this.clear_history(Some(span), label.clone(), cx))))
                                })
                                .child(danger_button("stats-clear-all", t("Clear everything").into()).on_click(cx.listener(|this, _, _, cx| this.clear_history(None, String::new(), cx))))
                                .child(pill_button("stats-clear-cancel", "\u{E711}", t("Cancel"), false).on_click(cx.listener(|this, _, _, cx| {
                                    this.stats.clearing = false;
                                    cx.notify();
                                }))),
                        ),
                );
            }
        }
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(Self::heading(t("Manage your stats"), 20.0))
            .child(card)
            .when_some(self.stats.data_note.clone(), |d, note| d.child(div().text_size(crate::controls::text(12.0)).text_color(rgba(SECONDARY)).child(note)))
            .child(div().text_size(crate::controls::text(12.0)).text_color(rgba(TERTIARY)).child(t(
                "How it's counted: a song counts as played once you've heard 30 seconds of it (or half, for a short one). Minutes count everything you heard. It all stays on this PC.",
            )))
    }

}

impl StatsView {
    fn period_label(&self) -> String {
        stats::Period::label(self.period, self.back, unix_now(), stats::local_offset()).replace(['/', '\\', ':'], "-")
    }
}

// ---- The page's pieces ----------------------------------------------------------------

/// A top song, as a track to play.
fn song_track(s: &SongStat) -> Track {
    Track {
        video_id: s.video_id.clone(),
        title: s.title.clone().into(),
        artist: s.artist.clone().into(),
        detail: if s.album.is_empty() { s.artist.clone().into() } else { format!("{} • {}", s.artist, s.album).into() },
        duration: SharedString::default(),
        thumbnail: s.thumbnail.clone(),
        local: None,
    }
}

/// Where the top song's large cover is kept among the artwork.
fn big_key(video_id: &str) -> String {
    format!("{video_id}#wrapped")
}

/// A pill button: accent-filled for the main action, quiet for the rest.
fn pill_button(id: impl Into<gpui::ElementId>, glyph: &'static str, label: impl Into<SharedString>, primary: bool) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .flex_none()
        .h(px(34.0))
        .px(px(16.0))
        .flex()
        .items_center()
        .gap_2()
        .rounded_full()
        .cursor_pointer()
        .text_size(crate::controls::text(13.0))
        .font_weight(FontWeight::SEMIBOLD)
        .map(|d| {
            if primary {
                d.bg(rgb(accent())).text_color(rgb(on_accent())).hover(|s| s.opacity(0.9))
            } else {
                d.bg(rgba(SUBTLE_STRONG)).border_1().border_color(rgba(STROKE)).hover(|s| s.bg(rgba(0xffff_ff26)))
            }
        })
        .child(div().font_family(icon_font()).text_size(crate::controls::text(12.0)).child(glyph))
        .child(label.into())
}

/// A red button that deletes for good.
fn danger_button(id: &'static str, label: SharedString) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .h(px(34.0))
        .px(px(16.0))
        .flex()
        .items_center()
        .gap_2()
        .rounded_full()
        .cursor_pointer()
        .text_size(crate::controls::text(13.0))
        .font_weight(FontWeight::SEMIBOLD)
        .bg(rgb(0xc42b1c))
        .text_color(rgb(0xffffff))
        .hover(|s| s.bg(rgb(0xd83b2c)))
        .child(div().font_family(icon_font()).text_size(crate::controls::text(12.0)).child("\u{E74D}"))
        .child(label)
}

/// "Hide", shown while the row it's on is hovered.
fn hide_button(id: impl Into<gpui::ElementId>, group: SharedString) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .flex_none()
        .h(px(28.0))
        .px(px(10.0))
        .flex()
        .items_center()
        .gap(px(6.0))
        .rounded_full()
        .cursor_pointer()
        .text_size(crate::controls::text(12.0))
        .text_color(rgba(SECONDARY))
        .bg(rgba(SUBTLE_STRONG))
        .opacity(0.0)
        .group_hover(group, |s| s.opacity(1.0))
        .hover(|s| s.bg(rgba(0xffff_ff26)).text_color(rgb(0xffffff)))
        .child(div().font_family(icon_font()).text_size(crate::controls::text(11.0)).child("\u{ECE4}"))
        .child(t("Hide"))
        .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
}

/// A row's place in a top list.
fn rank(n: usize) -> gpui::Div {
    div()
        .w(px(22.0))
        .flex_none()
        .text_right()
        .text_size(crate::controls::text(14.0))
        .font_weight(FontWeight::BOLD)
        .text_color(if n == 0 { rgb(accent()) } else { rgba(TERTIARY) })
        .child(format!("{}", n + 1))
}

/// No history at all yet.
fn welcome() -> gpui::Div {
    div()
        .py(px(56.0))
        .px(px(24.0))
        .flex()
        .flex_col()
        .items_center()
        .gap_3()
        .rounded(px(16.0))
        .bg(rgba(SUBTLE))
        .border_1()
        .border_color(rgba(STROKE))
        .child(brand_mark(48.0))
        .child(div().font_family(display_font()).text_size(px(24.0)).font_weight(FontWeight::SEMIBOLD).child(t("Your stats start here")))
        .child(
            div()
                .max_w(px(520.0))
                .text_center()
                .text_size(crate::controls::text(14.0))
                .text_color(rgba(SECONDARY))
                .child(t("Play some music and NabyTune keeps count: your top songs and artists, when you listen, and a Wrapped card to share.")),
        )
        .child(div().text_size(crate::controls::text(12.0)).text_color(rgba(TERTIARY)).child(t("It all stays on this PC.")))
}

/// A count of minutes as people say it: "45 minutes", "2 hours 15 minutes", "12 hours".
fn friendly_time(minutes: u32) -> String {
    if minutes < 60 {
        return plural(minutes as usize, "{} minute", "{} minutes");
    }
    let (hours, rest) = ((minutes / 60) as usize, (minutes % 60) as usize);
    if hours < 10 && rest > 0 {
        format!("{} {}", plural(hours, "{} hour", "{} hours"), plural(rest, "{} minute", "{} minutes"))
    } else {
        plural(((minutes + 30) / 60) as usize, "{} hour", "{} hours")
    }
}

/// "You listened for 12 hours this month".
fn headline(s: &Summary, back: u32) -> String {
    let time = friendly_time(s.minutes);
    match (s.period, back) {
        (Period::All, _) => tf("You've listened for {} in all", &[&time]),
        (Period::Week, 0) => tf("You listened for {} this week", &[&time]),
        (Period::Week, 1) => tf("You listened for {} last week", &[&time]),
        (Period::Month, 0) => tf("You listened for {} this month", &[&time]),
        (Period::Year, 0) => tf("You listened for {} this year", &[&time]),
        _ => tf("You listened for {} in {}", &[&time, &s.label]),
    }
}

/// How the period compares with the one before, in words.
fn comparison(s: &Summary) -> Option<String> {
    let change = s.change?;
    let pct = format!("{:.0}", change.abs());
    let (same, more, less) = match s.period {
        Period::Week => ("About the same as the week before.", "{}% more than the week before.", "{}% less than the week before."),
        Period::Month => ("About the same as the month before.", "{}% more than the month before.", "{}% less than the month before."),
        Period::Year => ("About the same as the year before.", "{}% more than the year before.", "{}% less than the year before."),
        Period::All => return None,
    };
    Some(if change.abs() < 2.0 {
        t(same).to_string()
    } else if change > 0.0 {
        tf(more, &[&pct])
    } else {
        tf(less, &[&pct])
    })
}

/// "Clear this week", "Clear October 2026".
fn clear_label(period: Period, back: u32, label: &str) -> SharedString {
    match (period, back) {
        (Period::Week, 0) => t("Clear this week").into(),
        (Period::Week, 1) => t("Clear last week").into(),
        (Period::Month, 0) => t("Clear this month").into(),
        (Period::Year, 0) => t("Clear this year").into(),
        _ => tf("Clear {}", &[&label]).into(),
    }
}

/// An hour as a clock shows it, in the UI's language: "22:00", "22.00".
fn clock_hour(hour: usize) -> String {
    if i18n::language() == "id" { format!("{hour:02}.00") } else { format!("{hour:02}:00") }
}

/// A count with its thousands set apart, as the UI's language writes it: "1,234", "1.234".
fn grouped(n: u32) -> String {
    let separator = match i18n::language() { "id" => '.', "ru" | "uk" => '\u{a0}', _ => ',' };
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(separator);
        }
        out.push(c);
    }
    out
}

/// The big numbers: minutes, plays, artists and days in a row, each with a line on it.
fn numbers(s: &Summary) -> gpui::Div {
    let tile = |glyph: &'static str, label: &'static str, value: String, note: Option<String>| {
        div()
            .flex_1()
            .min_w(px(190.0))
            .p(px(18.0))
            .flex()
            .flex_col()
            .gap(px(6.0))
            .rounded(px(14.0))
            .bg(rgba(SUBTLE))
            .border_1()
            .border_color(rgba(STROKE))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().font_family(icon_font()).text_size(crate::controls::text(14.0)).text_color(rgb(accent())).child(glyph))
                    .child(div().text_size(crate::controls::text(13.0)).text_color(rgba(SECONDARY)).child(t(label))),
            )
            .child(div().font_family(display_font()).text_size(px(32.0)).line_height(px(38.0)).font_weight(FontWeight::BOLD).child(value))
            .when_some(note, |d, n| d.child(div().text_size(crate::controls::text(12.0)).text_color(rgba(TERTIARY)).child(n)))
    };
    let busiest = s.busiest_day.as_ref().map(|b| tf("Most on {} ({} min)", &[&b.date.label(), &b.minutes]));
    div()
        .flex()
        .flex_wrap()
        .gap_4()
        .child(tile("\u{E823}", "Minutes listened", grouped(s.minutes), busiest))
        .child(tile("\u{E8D6}", "Songs played", grouped(s.plays), Some(tf("{} different", &[&s.songs]))))
        .child(tile("\u{E77B}", "Artists", grouped(s.artists), (s.new_artists > 0 && s.period != Period::All).then(|| tf("{} new to you", &[&s.new_artists]))))
        .child(tile("\u{E787}", "Days in a row", s.current_streak.to_string(), Some(plural(s.longest_streak as usize, "Longest: {} day", "Longest: {} days"))))
}

/// When in the day and the week the music plays: a sentence, then bars.
fn when_you_listen(s: &Summary) -> gpui::Div {
    let bars = |values: &[f32], labels: Vec<Option<String>>, height: f32| {
        let most = values.iter().cloned().fold(0.0f32, f32::max).max(1.0);
        let mut row = div().flex().items_end().gap(px(4.0)).h(px(height + 18.0));
        for (v, label) in values.iter().zip(labels) {
            row = row.child(
                div()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_end()
                    .gap(px(4.0))
                    .h_full()
                    .child(div().w_full().h(px((v / most * height).max(2.0))).rounded_t(px(3.0)).bg(if *v >= most { rgb(accent()) } else { rgba(accent_wash(0x66)) }))
                    .child(div().h(px(12.0)).text_size(crate::controls::text(10.0)).text_color(rgba(TERTIARY)).whitespace_nowrap().children(label)),
            );
        }
        row
    };
    let hours: Vec<Option<String>> = (0..24).map(|h| (h % 6 == 0).then(|| clock_hour(h))).collect();
    let days: Vec<Option<String>> = (0..7).map(|d| Some(stats::weekday_name(d).chars().take(3).collect())).collect();
    let mut words = Vec::new();
    if let Some(h) = s.favourite_hour() {
        let who = match h {
            5..=11 => t("You're a morning listener"),
            12..=16 => t("You're an afternoon listener"),
            17..=21 => t("You're an evening listener"),
            _ => t("You're a night owl"),
        };
        words.push(tf("{}: most of your music plays around {}.", &[&who, &clock_hour(h)]));
    }
    if let Some(d) = s.favourite_weekday() {
        words.push(tf("{} is your biggest day of the week.", &[&stats::weekday_name(d)]));
    }
    let panel = |label: &'static str, chart: gpui::Div| {
        div()
            .p(px(18.0))
            .flex()
            .flex_col()
            .gap_3()
            .rounded(px(14.0))
            .bg(rgba(SUBTLE))
            .border_1()
            .border_color(rgba(STROKE))
            .child(div().text_size(crate::controls::text(12.0)).text_color(rgba(SECONDARY)).child(t(label)))
            .child(chart)
    };
    div()
        .flex()
        .flex_col()
        .gap_3()
        .child(NabyTune::heading(t("When you listen"), 20.0))
        .child(div().text_size(crate::controls::text(14.0)).text_color(rgba(SECONDARY)).child(words.join(" ")))
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap_4()
                .child(div().flex_1().min_w(px(360.0)).child(panel("By hour", bars(&s.by_hour, hours, 90.0))))
                .child(div().w(px(300.0)).flex_none().child(panel("By day", bars(&s.by_weekday, days, 90.0)))),
        )
}

// ---- The Wrapped cards ----------------------------------------------------------------

#[test]
fn all_wrapped_styles_are_reachable_and_keep_saved_selections() {
    let mut keys=std::collections::HashSet::new();
    for style in WrappedStyle::ALL {
        assert!(keys.insert(style.key()));
        assert!(WrappedStyle::from_key(style.key())==Some(style));
    }
    assert!(WrappedStyle::from_key("unknown").is_none());
}
