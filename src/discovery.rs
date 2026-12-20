//! Home has independent request lifetimes. Neither refresh path owns playback state.
use super::*;

#[derive(Default)]
pub(super) struct Discovery {
    feed: Request,
    rows: Vec<HomeRow>,
    viewport: Option<gpui::ListState>,
    recommendations: Request,
    rotation: usize,
    pub(super) target: Option<usize>,
    pub(super) recent_pages: Vec<youtube::Card>,
    pub(super) feedback: Option<&'static str>,
    pub(super) recommendation_feedback: Option<&'static str>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum HomeRow {
    Header,
    Resume,
    Playlists,
    History,
    Picks,
    Status,
    Shelf { index: usize, title: SharedString, mix: bool },
}

fn ordered_rows(feed: &Feed, personal: Vec<HomeRow>, mixes_first: bool) -> Vec<HomeRow> {
    let mut rows = vec![HomeRow::Header];
    let mut rest = Vec::new();
    if let Feed::Ready(shelves) = feed {
        for (index, shelf) in shelves.iter().enumerate() {
            let mix = shelf.is_mix();
            let row = HomeRow::Shelf {
                index,
                title: shelf.title.clone(),
                mix,
            };
            if mixes_first && mix {
                rows.push(row);
            } else {
                rest.push(row);
            }
        }
    } else {
        rest.push(HomeRow::Status);
    }
    rows.extend(personal);
    rows.extend(rest);
    rows
}

fn anchor(rows: &[HomeRow], previous: &HomeRow) -> Option<usize> {
    rows.iter().position(|row| match (row, previous) {
        (HomeRow::Shelf { title: a, .. }, HomeRow::Shelf { title: b, .. }) => a == b,
        _ => row == previous,
    })
}

impl Discovery {
    fn update_rows(&mut self, rows: Vec<HomeRow>) -> gpui::ListState {
        let list = self
            .viewport
            .get_or_insert_with(|| gpui::ListState::new(0, gpui::ListAlignment::Top, px(180.0)));
        if self.rows != rows {
            let mut top = list.logical_scroll_top();
            let index = self.rows.get(top.item_ix).and_then(|old| anchor(&rows, old));
            list.reset(rows.len());
            if let Some(index) = index {
                top.item_ix = index;
                list.scroll_to(top);
            }
            self.rows = rows;
        }
        list.clone()
    }
}

#[derive(Default)]
struct Request {
    seq: u64,
    busy: bool,
}

impl Request {
    fn begin(&mut self, replace: bool) -> Option<u64> {
        if self.busy && !replace {
            return None;
        }
        self.seq = self.seq.wrapping_add(1);
        self.busy = true;
        Some(self.seq)
    }

    fn accept(&mut self, seq: u64, account: u64, current: u64) -> bool {
        account == current && self.finish(seq)
    }

    fn finish(&mut self, seq: u64) -> bool {
        if self.seq != seq || !self.busy {
            return false;
        }
        self.busy = false;
        true
    }
}

impl From<youtube::Shelf> for FeedShelf {
    fn from(shelf: youtube::Shelf) -> Self {
        let mut songs = Vec::new();
        let mut cards = Vec::new();
        for item in shelf.items {
            match item {
                youtube::ShelfItem::Song(s) => songs.push(Track::from(s)),
                youtube::ShelfItem::Card(c) => cards.push(c),
            }
        }
        Self {
            title: shelf.title.into(),
            songs,
            cards,
        }
    }
}

impl FeedShelf {
    pub(super) fn is_mix(&self) -> bool {
        let title = self.title.to_lowercase();
        self.cards
            .iter()
            .any(|c| c.browse_id.as_deref().and_then(youtube::mix_id).is_some())
            || title
                .split(|c: char| !c.is_alphanumeric())
                .any(|s| matches!(s, "mix" | "mixes" | "mixed" | "campuran"))
    }

    fn same_items(&self, other: &Self) -> bool {
        self.cards == other.cards
            && self.songs.len() == other.songs.len()
            && self.songs.iter().zip(&other.songs).all(|(a, b)| {
                a.video_id == b.video_id
                    && a.title == b.title
                    && a.artist == b.artist
                    && a.duration == b.duration
                    && a.thumbnail == b.thumbnail
            })
    }
}

fn replace_mix(old: &mut [FeedShelf], n: usize, fresh: Vec<FeedShelf>) -> Option<bool> {
    let shelf = old.get_mut(n)?;
    let next = fresh
        .into_iter()
        .find(|s| s.title == shelf.title && (!s.cards.is_empty() || !s.songs.is_empty()))?;
    let changed = !shelf.same_items(&next);
    *shelf = next;
    Some(changed)
}

impl Feed {
    // Apply only Home data. Queue, playback and local history have independent
    // lifetimes, including when refreshing the shelf a song was started from.
    fn apply_refresh(&mut self, target: Option<usize>, mut fresh: Vec<FeedShelf>) -> Option<bool> {
        if fresh.is_empty() {
            return None;
        }
        if let Some(n) = target {
            let Self::Ready(old) = self else { return None };
            return replace_mix(old, n, fresh);
        }
        let mut changed = true;
        if let Self::Ready(old) = self {
            // Keep an optional releases shelf in its original position when its
            // endpoint is down, including when comparing for "no new picks".
            let mut retained = None;
            if !fresh.iter().any(|s| s.title.as_ref() == "New releases") {
                if let Some(i) = old.iter().position(|s| s.title.as_ref() == "New releases") {
                    retained = Some((i, old.remove(i)));
                }
            }
            changed = old.len() != fresh.len() || old.iter().zip(&fresh).any(|(a, b)| a.title != b.title || !a.same_items(b));
            if let Some((i, releases)) = retained {
                fresh.insert(i.min(fresh.len()), releases);
            }
        }
        *self = Self::Ready(fresh);
        Some(changed)
    }
}

impl NabyTune {
    /// Startup and an account change explicitly discard the previous user's shelves.
    pub(super) fn load_feed(&mut self, cx: &mut Context<Self>) {
        self.discovery.recent_pages.clear();
        self.discovery.viewport = None;
        self.discovery.rows.clear();
        self.feed = Feed::Loading;
        self.recommended.clear();
        self.discovery.rotation = 0;
        self.request_feed(None, true, cx);
        self.recommend(false, cx);
    }

    pub(super) fn refresh_home(&mut self, cx: &mut Context<Self>) {
        if self.discovery.feed.busy {
            return;
        }
        self.request_feed(None, false, cx);
        self.recommend(true, cx);
    }

    fn request_feed(&mut self, target: Option<usize>, reset: bool, cx: &mut Context<Self>) {
        let Some(seq) = self.discovery.feed.begin(reset) else { return };
        let title = match (&self.feed, target) {
            (Feed::Ready(shelves), Some(n)) => shelves.get(n).map(|s| s.title.to_string()),
            _ => None,
        };
        self.discovery.feedback = None;
        self.discovery.target = target;
        let revision = self.account_revision;
        let youtube = self.youtube.account_snapshot();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let shelves = if reset {
                        youtube.home()
                    } else {
                        youtube.home_sections(title.as_deref(), true)
                    }?;
                    anyhow::Ok(shelves.into_iter().map(FeedShelf::from).collect::<Vec<_>>())
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                if !app.discovery.feed.accept(seq, revision, app.account_revision) {
                    return;
                }
                let changed = result.ok().and_then(|fresh| app.feed.apply_refresh(target, fresh));
                if let Feed::Ready(shelves) = &app.feed {
                    if changed.is_some() {
                        app.feed_motion.resize_with(shelves.len(), MotionState::default);
                        let keep: HashSet<_> = shelves.iter().map(|s| format!("home-{}", s.title)).collect();
                        if let Some(list) = &app.discovery.viewport {
                            list.remeasure();
                        }
                        app.shelves
                            .retain(|key, _| !key.starts_with("home-") || keep.contains(key.as_ref()));
                    }
                    app.discovery.feedback = match changed {
                        None => Some("Refresh failed. Your previous picks are still here."),
                        Some(false) => Some("No new recommendations yet."),
                        Some(true) if !reset => Some("Recommendations updated"),
                        _ => None,
                    };
                } else {
                    app.feed = Feed::Failed(t("Home is unavailable. Check your connection and retry.").to_owned());
                }

                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn update_home_history(&mut self, cx: &mut Context<Self>) {
        let recent: Vec<_> = self.library.history.iter().take(8).map(Track::from).collect();
        for t in &recent {
            self.fetch_art(t, cx);
        }
        self.home = Listing::new(recent);
        self.discovery.rotation = 0;
        self.recommended
            .retain(|song| !self.library.history.iter().take(30).any(|s| s.video_id == song.video_id));
        // Avoid a pair of network calls for every rapid skip.
        let generation = self.generation;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(5)).await;
            let _ = this.update(cx, |app, cx| {
                if app.generation == generation && !app.discovery.recommendations.busy {
                    app.recommend(false, cx);
                }
            });
        })
        .detach();
    }

    pub(super) fn recommend(&mut self, manual: bool, cx: &mut Context<Self>) {
        if settings::get("home_picks").as_deref() == Some("0") {
            self.discovery.recommendations.begin(true);
            self.discovery.recommendations.busy = false;
            return;
        }
        let Some(seq) = self.discovery.recommendations.begin(!manual) else {
            return;
        };
        let mut seeds: Vec<_> = self
            .library
            .history
            .iter()
            .filter(|s| youtube::VideoId::parse(&s.video_id).is_some() && !self.library.is_disliked(&s.video_id))
            .take(8)
            .map(|s| s.video_id.clone())
            .collect();
        self.discovery.recommendation_feedback = None;
        if seeds.is_empty() {
            self.discovery.recommendations.finish(seq);
            self.recommended.clear();
            return;
        }
        if manual {
            self.discovery.rotation = (self.discovery.rotation + 1) % seeds.len();
        }
        let rotation = self.discovery.rotation % seeds.len();
        seeds.rotate_left(rotation);
        seeds.truncate(2);
        let youtube = self.youtube.account_snapshot();
        let revision = self.account_revision;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let lists = cx
                .background_executor()
                .spawn(async move { seeds.into_iter().filter_map(|id| youtube.radio(&id).ok()).collect::<Vec<_>>() })
                .await;
            let _ = this.update(cx, |app, cx| {
                if !app.discovery.recommendations.accept(seq, revision, app.account_revision) {
                    return;
                }
                let mut seen: HashSet<_> = app.library.history.iter().take(30).map(|s| s.video_id.clone()).collect();
                let mut picked = Vec::new();
                for i in 0..lists.iter().map(Vec::len).max().unwrap_or(0) {
                    for item in lists.iter().filter_map(|l| l.get(i)) {
                        if !app.library.is_disliked(&item.video_id) && seen.insert(item.video_id.clone()) {
                            picked.push(Track::from(item.clone()));
                        }
                    }
                }
                if manual {
                    picked.sort_by_key(|t| app.recommended.iter().any(|old| old.video_id == t.video_id));
                }
                picked.truncate(12);
                if lists.is_empty() {
                    app.discovery.recommendation_feedback = Some("Couldn’t load recommendations. Try again.");
                } else if picked.is_empty() || picked.iter().map(|s| &s.video_id).eq(app.recommended.iter().map(|s| &s.video_id)) {
                    app.discovery.recommendation_feedback = manual.then_some("No new recommendations yet.");
                } else {
                    for t in &picked {
                        app.fetch_art(t, cx);
                    }
                    app.recommended = picked;
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Build just the metadata here. GPUI will construct the actual rows in
    /// the viewport plus a small margin, including during playback repaints.
    pub(crate) fn home_page(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let enabled = |name: &str| settings::get(name).as_deref() != Some("0");
        let mut personal = Vec::with_capacity(4);
        if enabled("home_resume") && !self.discovery.recent_pages.is_empty() {
            personal.push(HomeRow::Resume);
        }
        if enabled("home_playlists") && !self.library.playlists.is_empty() {
            personal.push(HomeRow::Playlists);
        }
        let history = enabled("home_recent") && !self.home.tracks.is_empty();
        let picks_first = enabled("home_picks_first");
        if history && !picks_first {
            personal.push(HomeRow::History);
        }
        if enabled("home_picks") && (!self.recommended.is_empty() || self.discovery.recommendation_feedback.is_some()) {
            personal.push(HomeRow::Picks);
        }
        if history && picks_first {
            personal.push(HomeRow::History);
        }
        let rows = ordered_rows(&self.feed, personal, enabled("home_mixes_first"));
        let list = self.discovery.update_rows(rows);
        let this = cx.entity();
        gpui::list(list, move |i, window, cx| {
            this.update(cx, |app, cx| {
                let Some(row) = app.discovery.rows.get(i).cloned() else {
                    return div().into_any_element();
                };
                let content = app.home_row(row, window, cx);
                div()
                    .w_full()
                    .px(px(32.0))
                    .pb(px(24.0))
                    .when(i == 0, |d| d.pt(px(24.0)))
                    .when(i + 1 == app.discovery.rows.len(), |d| d.pb(px(40.0)))
                    .child(content)
                    .into_any_element()
            })
        })
        .size_full()
        .into_any_element()
    }

    pub(super) fn home_resume(&mut self, window: &mut Window, cx: &mut Context<Self>) -> gpui::Div {
        let mut cards = vec![];
        for (n, card) in self.discovery.recent_pages.clone().into_iter().enumerate() {
            let art = self.art.get(&card_key(&card)).map(|a| a.small.clone());
            if let Some(url) = card.thumbnail.clone() {
                self.fetch_art_at(card_key(&card), url, CARD_FETCH, CARD_KEEP, cx);
            }
            cards.push(
                Self::card(
                    ("resume", n).into(),
                    art,
                    card.title.clone().into(),
                    card.subtitle.clone().into(),
                    false,
                )
                .on_click(cx.listener(move |app, _, _, cx| {
                    if !app.shelf_dragged {
                        app.open_card(card.clone(), cx);
                    }
                }))
                .into_any_element(),
            );
        }
        self.shelf("resume".into(), Self::heading(t("Jump back in"), 20.0), cards, window, cx)
    }

    pub(super) fn home_playlists(&mut self, window: &mut Window, cx: &mut Context<Self>) -> gpui::Div {
        let mut cards = vec![];
        for n in 0..self.library.playlists.len().min(8) {
            let list = &self.library.playlists[n];
            let title = list.name.clone();
            let count = songs(list.tracks.len());
            let track = list.tracks.first().map(Track::from);
            let art = track.as_ref().and_then(|s| self.art.get(&s.video_id)).map(|a| a.small.clone());
            if let Some(track) = track {
                self.fetch_art(&track, cx);
            }
            cards.push(
                Self::card(("playlist-shortcut", n).into(), art, title.into(), count.into(), false)
                    .on_click(cx.listener(move |app, _, _, cx| {
                        if app.shelf_dragged || n >= app.library.playlists.len() {
                            return;
                        }
                        app.go_to(Tab::Library);
                        app.open_playlist = Some(n);
                        app.renaming = false;
                        app.delete_armed = None;
                        cx.notify();
                    }))
                    .into_any_element(),
            );
        }
        self.shelf("list-shortcuts".into(), Self::heading(t("Your playlists"), 20.0), cards, window, cx)
    }

    pub(super) fn refresh_button(&self, shelf: Option<usize>, recommendations: bool, cx: &mut Context<Self>) -> gpui::Stateful<gpui::Div> {
        let busy = if recommendations {
            self.discovery.recommendations.busy
        } else {
            self.discovery.feed.busy
        };
        let active = busy && (recommendations || shelf == self.discovery.target);
        let label = if active {
            "Refreshing…"
        } else if recommendations {
            "More picks"
        } else if shelf.is_some() {
            "Refresh mixes"
        } else if matches!(self.feed, Feed::Failed(_)) {
            "Try again"
        } else {
            "Refresh Home"
        };
        controls::control(
            div().id(SharedString::from(format!("refresh-{shelf:?}-{recommendations}"))),
            t(label),
        )
        .flex()
        .items_center()
        .gap_2()
        .h(px(32.0))
        .px_3()
        .rounded_full()
        .bg(rgba(SUBTLE_STRONG))
        .text_size(crate::controls::text(13.0))
        .child(icon("\u{E72C}", 13.0))
        .child(t(label))
        .when(busy, |d| d.opacity(0.65))
        .when(!busy, |d| {
            d.cursor_pointer()
                .hover(|s| s.bg(rgba(STROKE)))
                .on_click(cx.listener(move |app, _, _, cx| {
                    if recommendations {
                        app.recommend(true, cx);
                    } else if shelf.is_some() {
                        app.request_feed(shelf, false, cx);
                    } else {
                        app.refresh_home(cx);
                    }
                }))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn shelf(title: &str, id: &str) -> FeedShelf {
        FeedShelf {
            title: title.to_owned().into(),
            songs: vec![],
            cards: vec![youtube::Card {
                title: "Mix".into(),
                subtitle: String::new(),
                thumbnail: None,
                browse_id: Some(id.to_string()),
                video_id: None,
            }],
        }
    }

    #[test]
    fn virtual_home_keeps_personal_rows_and_anchors_after_reordering() {
        let feed = Feed::Ready(vec![shelf("Albums", "MP1"), shelf("Mixes", "VLRD01"), shelf("More", "MP2")]);
        let personal = vec![HomeRow::Resume, HomeRow::Playlists, HomeRow::Picks, HomeRow::History];
        let rows = ordered_rows(&feed, personal.clone(), true);
        assert_eq!(rows.len(), 8);
        assert_eq!(&rows[2..6], personal.as_slice());
        assert!(matches!(rows[1], HomeRow::Shelf { index: 1, mix: true, .. }));
        let original = ordered_rows(&feed, personal.clone(), false);
        assert_eq!(&original[1..5], personal.as_slice());
        assert_eq!(anchor(&original, &rows[1]), Some(6));
        let moved = ordered_rows(&Feed::Ready(vec![shelf("Mixes", "VLRD02")]), vec![], false);
        assert_eq!(anchor(&moved, &rows[1]), Some(1));
        let offline = ordered_rows(&Feed::Failed("offline".into()), personal.clone(), true);
        assert_eq!(&offline[1..5], personal.as_slice());
        assert_eq!(offline.last(), Some(&HomeRow::Status));
    }

    #[test]
    fn duplicate_and_outdated_jobs_are_ignored() {
        let mut gate = Request::default();
        let old = gate.begin(false).unwrap();
        assert!(gate.begin(false).is_none());
        let current = gate.begin(true).unwrap();
        assert!(!gate.finish(old));
        assert!(gate.busy);
        assert!(gate.finish(current));
        assert!(!gate.finish(current));
    }

    #[test]
    fn sign_out_invalidates_both_refresh_paths() {
        let mut state = Discovery::default();
        for gate in [&mut state.feed, &mut state.recommendations] {
            let old = gate.begin(false).unwrap();
            assert!(!gate.accept(old, 3, 4));
            let new = gate.begin(true).unwrap();
            assert!(!gate.accept(old, 3, 4));
            assert!(gate.accept(new, 4, 4));
        }
    }

    #[test]
    fn failed_or_partial_home_keeps_usable_shelves() {
        let mut home = Feed::Ready(vec![shelf("For you", "VLRD01"), shelf("New releases", "MP1")]);
        assert_eq!(home.apply_refresh(None, vec![]), None);
        assert_eq!(home.apply_refresh(Some(0), vec![shelf("Other", "VLRD02")]), None);
        assert_eq!(home.apply_refresh(None, vec![shelf("For you", "VLRD01")]), Some(false));
        assert_eq!(home.apply_refresh(None, vec![shelf("For you", "VLRD02")]), Some(true));
        let Feed::Ready(shelves) = home else {
            panic!("lost home while refreshing")
        };
        assert_eq!(shelves.len(), 2);
        assert_eq!(shelves[1].cards[0].browse_id.as_deref(), Some("MP1"));
    }

    #[test]
    fn a_mix_can_rotate_under_the_same_playlist_id() {
        let mut old = vec![shelf("Mixes", "VLRD01")];
        let before = card_key(&old[0].cards[0]);
        let mut fresh = shelf("Mixes", "VLRD01");
        fresh.cards[0].subtitle = "A different artist".into();
        assert!(!old[0].same_items(&fresh));
        fresh.cards[0].thumbnail = Some("https://i.ytimg.com/new.jpg".into());
        assert_eq!(replace_mix(&mut old, 0, vec![fresh]), Some(true));
        assert_ne!(before, card_key(&old[0].cards[0]));
    }

    #[test]
    fn only_selected_mix_changes_and_empty_responses_preserve_data() {
        let mut home = vec![shelf("New releases", "MP1"), shelf("Untuk kamu", "VLRD01")];
        assert!(home[1].is_mix());
        assert!(!shelf("Remixes", "VLPL").is_mix());
        assert_eq!(replace_mix(&mut home, 1, vec![]), None);
        assert_eq!(replace_mix(&mut home, 1, vec![shelf("Untuk kamu", "VLRD01")]), Some(false));
        assert_eq!(replace_mix(&mut home, 1, vec![shelf("Untuk kamu", "VLRD02")]), Some(true));
        assert_eq!(home[0].cards[0].browse_id.as_deref(), Some("MP1"));
        assert_eq!(home[1].cards[0].browse_id.as_deref(), Some("VLRD02"));
    }
}
