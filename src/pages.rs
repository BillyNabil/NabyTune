//! Pages opened from inside others: an artist's (top songs, albums, singles, artists like
//! them) and an album's or playlist's (its header and songs). The way back is the arrow at
//! their top, the mouse's back button, or any tab.

use gpui::{div, prelude::*, px, rgb, rgba, AnyElement, Context, FontWeight, SharedString};

use crate::appearance::{accent, on_accent};
use crate::i18n::{songs, t, tf};
use crate::youtube::{self, ArtistPage, Card, Header};
use crate::{artwork, card_key, NabyTune, Source, Tab, Track, CARD_FETCH, CARD_KEEP, display_font, icon_font, SECONDARY, STROKE, SUBTLE_STRONG, TERTIARY};

/// An artist's page, as it loads.
pub(crate) struct ArtistView {
    pub name: SharedString,
    pub page: Option<ArtistPage>,
    pub songs: Vec<Track>,
    pub error: Option<String>,
}

/// An album or playlist, as it loads.
pub(crate) struct CollectionView {
    pub card: Card,
    pub header: Option<Header>,
    pub tracks: Vec<Track>,
    pub error: Option<String>,
}

pub(crate) struct History {
    tab: Tab,
    artist: Option<ArtistView>,
    collection: Option<CollectionView>,
}

impl NabyTune {
    /// Goes to page `tab`, remembering where from (for the way back).
    pub(crate) fn go_to(&mut self, tab: Tab) {
        if self.tab != tab || matches!(tab, Tab::Artist | Tab::Collection) {
            self.page_revision = self.page_revision.wrapping_add(1);
            let entry = History { tab: self.tab, artist: self.artist_view.take(), collection: self.collection_view.take() };
            // A pending request becomes obsolete when leaving. Avoid returning to a
            // spinner that can no longer complete, including artist/album lookups.
            let keep = match entry.tab {
                Tab::Artist => entry.artist.as_ref().is_some_and(|a| a.page.is_some()),
                Tab::Collection => entry.collection.as_ref().is_some_and(|c| c.header.is_some()),
                _ => true,
            };
            if keep {
                if self.back_stack.len() >= 20 { self.back_stack.remove(0); }
                self.back_stack.push(entry);
            }
        }
        self.tab = tab;
    }

    pub(crate) fn go_back(&mut self) {
        self.page_revision = self.page_revision.wrapping_add(1);
        let previous = self.back_stack.pop().unwrap_or(History { tab: Tab::Home, artist: None, collection: None });
        self.tab = previous.tab;
        self.artist_view = previous.artist;
        self.collection_view = previous.collection;
    }

    /// Opens the artist page `browse_id` ("UC…").
    pub(crate) fn open_artist(&mut self, browse_id: String, name: SharedString, cx: &mut Context<Self>) {
        self.go_to(Tab::Artist);
        self.artist_view = Some(ArtistView { name, page: None, songs: Vec::new(), error: None });
        cx.notify();
        let youtube = self.youtube.clone();
        let request = self.page_revision;
        cx.spawn(async move |this, cx| {
            let result = cx.background_executor().spawn(async move { youtube.artist(&browse_id) }).await;
            let _ = this.update(cx, |app, cx| {
                if app.page_revision != request { return; }
                let Some(view) = app.artist_view.as_mut() else { return };
                match result {
                    Ok(page) => {
                        view.songs = page.songs.iter().cloned().map(Track::from).collect();
                        view.name = page.name.clone().into();
                        let photo = page.thumbnail.clone();
                        let cards: Vec<Card> = page.shelves.iter().flat_map(|(_, c)| c.iter().cloned()).collect();
                        let songs = view.songs.clone();
                        view.page = Some(page);
                        if let Some(url) = photo {
                            app.fetch_art_at(format!("artist-photo:{url}"), youtube::sized(&url, 400), 400, 400, cx);
                        }
                        for track in &songs {
                            app.fetch_art(track, cx);
                        }
                        for card in cards {
                            if let Some(url) = card.thumbnail.clone() {
                                app.fetch_art_at(card_key(&card), url, CARD_FETCH, CARD_KEEP, cx);
                            }
                        }
                    }
                    Err(e) => view.error = Some(format!("{e:#}")),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Opens the page of `track`'s artist: the one its row links, else the best match by name.
    pub(crate) fn open_artist_of(&mut self, track: &Track, cx: &mut Context<Self>) {
        let name = track.artist.clone();
        if crate::local::is_local(&track.video_id) {
            self.run_local_search(name.to_string(), cx);
            return;
        }
        // "A, B & C": the first named.
        let first: String = name.split([',', '&']).next().unwrap_or("").trim().to_string();
        self.go_to(Tab::Artist);
        self.artist_view = Some(ArtistView { name: first.clone().into(), page: None, songs: Vec::new(), error: None });
        cx.notify();
        let (youtube, video_id) = (self.youtube.clone(), track.video_id.clone());
        let request = self.page_revision;
        cx.spawn(async move |this, cx| {
            let id = cx
                .background_executor()
                .spawn(async move {
                    let linked = youtube.song_links(&video_id).ok().and_then(|(artist, _)| artist);
                    match linked {
                        Some(id) => Ok(id),
                        None => youtube.find_artist(&first)?.ok_or_else(|| anyhow::anyhow!(tf("YouTube Music has no artist page for {}", &[&first]))),
                    }
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                if app.page_revision != request { return; }
                match id {
                    Ok(id) => {
                        // Still wanted: the listener hasn't gone elsewhere meanwhile.
                        if app.tab == Tab::Artist {
                            let name = app.artist_view.as_ref().map(|v| v.name.clone()).unwrap_or_default();
                            app.open_artist(id, name, cx);
                        }
                    }
                    Err(e) => {
                        if let Some(view) = app.artist_view.as_mut() {
                            view.error = Some(format!("{e:#}"));
                        }
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    /// Opens the album `track` is from: the one its row links, else the best match by name.
    pub(crate) fn open_album_of(&mut self, track: &Track, cx: &mut Context<Self>) {
        // "Artist • Album" (search rows): the album named, when there is one.
        let album = track.detail.split(" • ").nth(1).map(str::to_string);
        if crate::local::is_local(&track.video_id) {
            self.run_local_search(album.unwrap_or_else(|| track.artist.to_string()), cx);
            return;
        }
        let placeholder = Card { title: album.clone().unwrap_or_else(|| track.title.to_string()), subtitle: track.artist.to_string(), thumbnail: track.thumbnail.clone(), browse_id: None, video_id: None };
        self.go_to(Tab::Collection);
        self.collection_view = Some(CollectionView { card: placeholder, header: None, tracks: Vec::new(), error: None });
        cx.notify();
        let (youtube, video_id, artist) = (self.youtube.clone(), track.video_id.clone(), track.artist.to_string());
        let request = self.page_revision;
        cx.spawn(async move |this, cx| {
            let id = cx
                .background_executor()
                .spawn(async move {
                    if let Ok((_, Some(id))) = youtube.song_links(&video_id) {
                        return Ok(id);
                    }
                    let name = album.ok_or_else(|| anyhow::anyhow!(t("This song's album isn't known")))?;
                    youtube.find_album(&name, &artist)?.ok_or_else(|| anyhow::anyhow!(tf("YouTube Music has no page for “{}”", &[&name])))
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                if app.page_revision != request { return; }
                match id {
                    Ok(id) => {
                        if app.tab == Tab::Collection {
                            let mut card = app.collection_view.as_ref().map(|v| v.card.clone()).unwrap_or_else(|| Card { title: String::new(), subtitle: String::new(), thumbnail: None, browse_id: None, video_id: None });
                            card.browse_id = Some(id);
                            app.open_collection(card, cx);
                        }
                    }
                    Err(e) => {
                        if let Some(view) = app.collection_view.as_mut() {
                            view.error = Some(format!("{e:#}"));
                        }
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    /// The songs given a heart, as a page to play from.
    pub(crate) fn open_liked(&mut self, cx: &mut Context<Self>) {
        let tracks: Vec<Track> = self.library.liked.iter().map(Track::from).collect();
        for track in tracks.iter().take(60) {
            self.fetch_art(track, cx);
        }
        let card = Card { title: "Liked songs".into(), subtitle: String::new(), thumbnail: None, browse_id: Some("local:liked".into()), video_id: None };
        let header = Header { title: "Liked songs".into(), subtitle: "PLAYLIST".into(), byline: "Your hearts, newest first".into(), thumbnail: None };
        self.go_to(Tab::Collection);
        self.collection_view = Some(CollectionView { card, header: Some(header), tracks, error: None });
        cx.notify();
    }

    /// Opens an album's or playlist's page.
    pub(crate) fn open_collection(&mut self, card: Card, cx: &mut Context<Self>) {
        let Some(browse_id) = card.browse_id.clone() else { return };
        self.go_to(Tab::Collection);
        self.collection_view = Some(CollectionView { card: card.clone(), header: None, tracks: Vec::new(), error: None });
        cx.notify();
        let youtube = self.youtube.clone();
        let revision = self.account_revision;
        let requested = browse_id.clone();
        let request = self.page_revision;
        cx.spawn(async move |this, cx| {
            let result = cx.background_executor().spawn(async move { youtube.collection(&browse_id, &card) }).await;
            let _ = this.update(cx, |app, cx| {
                if app.page_revision != request { return; }
                if app.account_revision != revision {
                    return;
                }
                let Some(view) = app.collection_view.as_mut().filter(|view| view.card.browse_id.as_deref() == Some(requested.as_str())) else { return };
                match result {
                    Ok((header, items)) => {
                        view.tracks = items.into_iter().map(Track::from).collect();
                        let cover = header.thumbnail.clone().or_else(|| view.card.thumbnail.clone());
                        view.card.thumbnail.clone_from(&cover);
                        let key = card_key(&view.card);
                        let mut recent = view.card.clone();
                        recent.title = header.title.clone();
                        app.discovery.recent_pages.retain(|c| c.browse_id != recent.browse_id);
                        app.discovery.recent_pages.insert(0, recent);
                        app.discovery.recent_pages.truncate(6);
                        view.header = Some(header);
                        let tracks: Vec<_> = view.tracks.iter().take(16).cloned().collect();
                        if let Some(url) = cover {
                            app.fetch_art_at(key, youtube::sized(&url, 400), 400, CARD_KEEP, cx);
                        }
                        for track in tracks.iter().take(60) {
                            app.fetch_art(track, cx);
                        }
                    }
                    Err(e) => view.error = Some(format!("{e:#}")),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The arrow back, at the top of the pages opened from others.
    fn back_button(&self, cx: &mut Context<Self>) -> gpui::Stateful<gpui::Div> {
        div()
            .id("page-back")
            .size(px(32.0))
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .cursor_pointer()
            .font_family(icon_font())
            .text_size(crate::controls::text(12.0))
            .text_color(rgba(SECONDARY))
            .bg(rgba(SUBTLE_STRONG))
            .hover(|s| s.bg(rgba(0xffffff26)).text_color(rgb(0xffffff)))
            .child("\u{E72B}")
            .on_click(cx.listener(|this, _, _, cx| {
                this.go_back();
                cx.notify();
            }))
    }

    /// Play and Shuffle, for a page's songs.
    fn play_buttons(&self, id: &'static str, source: Source, cx: &mut Context<Self>) -> gpui::Div {
        let button = |glyph: &'static str, label: &'static str, primary: bool| {
            div()
                .id((id, if primary { 0usize } else { 1 }))
                .h(px(38.0))
                .px(px(18.0))
                .flex()
                .items_center()
                .gap_2()
                .rounded_full()
                .cursor_pointer()
                .text_size(crate::controls::text(14.0))
                .font_weight(FontWeight::SEMIBOLD)
                .map(|d| {
                    if primary {
                        d.bg(rgb(accent())).text_color(rgb(on_accent())).hover(|s| s.opacity(0.9))
                    } else {
                        d.bg(rgba(SUBTLE_STRONG)).border_1().border_color(rgba(STROKE)).hover(|s| s.bg(rgba(0xffffff26)))
                    }
                })
                .child(div().font_family(icon_font()).text_size(crate::controls::text(12.0)).child(glyph))
                .child(label)
        };
        div()
            .flex()
            .gap_2()
            .child(button("\u{E768}", t("Play"), true).on_click(cx.listener(move |this, _, _, cx| {
                let tracks = this.tracks_of(source);
                if !tracks.is_empty() {
                    this.shuffle = false;
                    this.play_from(tracks, 0, cx);
                }
            })))
            .child(button("\u{E8B1}", t("Shuffle"), false).on_click(cx.listener(move |this, _, _, cx| {
                let tracks = this.tracks_of(source);
                if !tracks.is_empty() {
                    this.shuffle = true;
                    let start = (std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.subsec_nanos() as usize)) % tracks.len();
                    this.play_from(tracks, start, cx);
                }
            })))
    }

    /// A page's frame: the back arrow over its content, scrolling.
    fn sub_page(&self, id: &'static str, cx: &mut Context<Self>) -> gpui::Stateful<gpui::Div> {
        div()
            .id(id)
            .size_full()
            .overflow_y_scroll()
            .px(px(32.0))
            .pt(px(20.0))
            .pb(px(40.0))
            .flex()
            .flex_col()
            .gap_6()
            .child(div().flex().child(self.back_button(cx)))
    }

    pub(crate) fn artist_page(&mut self, window: &mut gpui::Window, cx: &mut Context<Self>) -> AnyElement {
        let mut page = self.sub_page("artist-page", cx);
        let Some(view) = self.artist_view.as_ref() else { return page.into_any_element() };
        let photo = view.page.as_ref().and_then(|p| p.thumbnail.as_deref()).and_then(|url| self.art.get(&format!("artist-photo:{url}"))).map(|a| a.small.clone());
        let subtitle: SharedString = match (&view.error, &view.page) {
            (Some(e), _) => e.clone().into(),
            (None, None) => t("Loading…").into(),
            (None, Some(p)) => p.subtitle.clone().into(),
        };
        page = page.child(
            div()
                .flex()
                .items_center()
                .gap(px(24.0))
                .child(artwork(photo, 160.0, 80.0).shadow_lg())
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(div().text_size(crate::controls::text(12.0)).font_weight(FontWeight::SEMIBOLD).text_color(rgba(TERTIARY)).child(t("ARTIST")))
                        .child(div().font_family(display_font()).text_size(px(40.0)).font_weight(FontWeight::BOLD).child(view.name.clone()))
                        .child(div().text_size(crate::controls::text(13.0)).text_color(rgba(SECONDARY)).child(subtitle))
                        .when(!view.songs.is_empty(), |d| {
                            let radio = view.page.as_ref().and_then(|p| p.radio.clone());
                            let name = view.name.clone();
                            d.child(div().pt_2().flex().gap_2().child(self.play_buttons("artist-play", Source::Artist, cx)).when_some(radio, |d, playlist| {
                                d.child(
                                    div()
                                        .id("artist-radio")
                                        .h(px(38.0))
                                        .px(px(18.0))
                                        .flex()
                                        .items_center()
                                        .gap_2()
                                        .rounded_full()
                                        .cursor_pointer()
                                        .text_size(crate::controls::text(14.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .bg(rgba(SUBTLE_STRONG))
                                        .border_1()
                                        .border_color(rgba(STROKE))
                                        .hover(|s| s.bg(rgba(0xffffff26)))
                                        .child(div().font_family(icon_font()).text_size(crate::controls::text(12.0)).child("\u{EC05}"))
                                        .child(t("Radio"))
                                        .on_click(cx.listener(move |this, _, _, cx| this.start_artist_radio(playlist.clone(), name.clone(), cx))),
                                )
                            }))
                        }),
                ),
        );
        let Some(artist) = view.page.clone() else { return page.into_any_element() };
        let songs = view.songs.clone();
        if !songs.is_empty() {
            let mut list = div().flex().flex_col().mx(px(-12.0));
            for (i, track) in songs.iter().enumerate() {
                list = list.child(self.row(Source::Artist, i, track, true, cx));
            }
            page = page.child(div().flex().flex_col().gap_3().child(Self::heading(t("Top songs"), 20.0)).child(list));
        }
        for (n, (title, cards)) in artist.shelves.iter().enumerate() {
            // Named by its first card too, so another artist's row starts at its start.
            let key: SharedString = format!("artist-{n}-{}", cards.first().map(card_key).unwrap_or_default()).into();
            let mut row = Vec::new();
            for (i, card) in cards.iter().cloned().enumerate() {
                let id = gpui::ElementId::NamedInteger(format!("artist-card-{n}").into(), i as u64);
                let art = self.art.get(&card_key(&card)).map(|a| a.small.clone());
                let (title, subtitle): (SharedString, SharedString) = (card.title.clone().into(), card.subtitle.clone().into());
                // Artists in a circle, as YouTube Music shows them.
                let element = if youtube::is_artist(&card) { person_card(id, art, title, subtitle) } else { Self::card(id, art, title, subtitle, false) };
                let element = element.on_click(cx.listener(move |this, _, _, cx| {
                    if !this.shelf_dragged {
                        this.open_card(card.clone(), cx);
                    }
                }));
                row.push(element.into_any_element());
            }
            page = page.child(self.shelf(key, Self::heading(title.clone(), 20.0), row, window, cx));
        }
        page.into_any_element()
    }

    pub(crate) fn collection_page(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let mut page = self.sub_page("collection-page", cx);
        let Some(view) = self.collection_view.as_ref() else { return page.into_any_element() };
        let cover = self.art.get(&card_key(&view.card)).map(|a| a.small.clone());
        let (title, kind, byline): (SharedString, SharedString, SharedString) = match &view.header {
            Some(h) => (h.title.clone().into(), h.subtitle.clone().into(), h.byline.clone().into()),
            None => (view.card.title.clone().into(), view.card.subtitle.clone().into(), SharedString::default()),
        };
        // Liked songs is NabyTune's own page, so its header is in the UI's language.
        let browse_id = view.card.browse_id.as_deref();
        let liked = browse_id == Some("local:liked");
        let liked_music = liked || browse_id == Some("VLLM");
        let playlist = browse_id.is_some_and(|id| id.starts_with("VL"));
        let account_playlist = self.account_playlists.iter().any(|card| card.browse_id.as_deref() == browse_id);
        let (title, kind, byline) = if liked { (t("Liked songs").into(), t("PLAYLIST").into(), t("Your hearts, newest first").into()) } else { (title, kind, byline) };
        let status: Option<SharedString> = match (&view.error, view.header.is_some()) {
            (Some(e), _) => Some(e.clone().into()),
            (None, false) => Some(t("Loading…").into()),
            _ => None,
        };
        let count = view.tracks.len();
        let length: f64 = view.tracks.iter().filter_map(|t| crate::clock_seconds(&t.duration)).sum();
        let summary: SharedString = match (count, length) {
            (0, _) => SharedString::default(),
            (1, _) => songs(1).into(),
            (n, l) if l >= 60.0 => tf("{} songs • {} min", &[&n, &((l / 60.0).round() as u64)]).into(),
            (n, _) => songs(n).into(),
        };
        page = page.child(
            div()
                .flex()
                .items_end()
                .gap(px(24.0))
                .child(if view.card.browse_id.as_deref() == Some("local:liked") {
                    // Liked songs: the heart, on the accent.
                    div()
                        .size(px(200.0))
                        .flex_none()
                        .rounded(px(12.0))
                        .shadow_lg()
                        .bg(gpui::linear_gradient(135.0, gpui::linear_color_stop(rgb(accent()), 0.0), gpui::linear_color_stop(rgba(crate::appearance::accent_wash(0x40)), 1.0)))
                        .flex()
                        .items_center()
                        .justify_center()
                        .font_family(icon_font())
                        .text_size(px(56.0))
                        .text_color(rgb(on_accent()))
                        .child(crate::track_menu::HEART_FILLED)
                } else {
                    artwork(cover, 200.0, 12.0).shadow_lg()
                })
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(div().text_size(crate::controls::text(12.0)).font_weight(FontWeight::SEMIBOLD).text_color(rgba(TERTIARY)).child(kind))
                        .child(div().font_family(display_font()).text_size(px(34.0)).line_height(px(40.0)).font_weight(FontWeight::BOLD).child(title))
                        .when(!byline.is_empty(), |d| d.child(div().text_size(crate::controls::text(14.0)).font_weight(FontWeight::SEMIBOLD).child(byline)))
                        .child(div().text_size(crate::controls::text(13.0)).text_color(rgba(SECONDARY)).child(status.unwrap_or(summary)))
                        .when(count > 0, |d| d.child(
                            div().pt_2().flex().flex_wrap().gap_2()
                                .child(self.play_buttons("collection-play", Source::Collection, cx))
                                .when(playlist || liked, |d| d.child(
                                    crate::library_page::button(
                                        "collection-share",
                                        crate::share::SHARE,
                                        t(if liked_music { "Share liked songs" } else { "Share playlist" }),
                                        false,
                                    ).on_click(cx.listener(move |this, _, _, cx| {
                                        if let Some(view) = &this.collection_view {
                                            let title = if liked { t("Liked songs").to_string() } else { view.card.title.clone() };
                                            let tracks = view.tracks.clone();
                                            let id = (!liked_music).then(|| view.card.browse_id.clone()).flatten();
                                            this.share_collection(&title, id.as_deref(), &tracks, cx);
                                        }
                                    }))
                                ))
                                .when(account_playlist && !liked_music, |d| d.child(
                                    crate::library_page::button("collection-share-tracks", crate::share::SHARE, t("Copy song links"), false)
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            if let Some(view) = &this.collection_view {
                                                let title = view.card.title.clone();
                                                let tracks = view.tracks.clone();
                                                this.share_collection(&title, None, &tracks, cx);
                                            }
                                        }))
                                ))
                        )),
                ),
        );
        if count > 0 {
            page = page.child(self.virtual_songs(Source::Collection, count, cx).min_h(px(112.0)));
        }
        page.into_any_element()
    }
}

/// An artist's card: their photo in a circle, the name under it.
fn person_card(id: gpui::ElementId, art: Option<std::sync::Arc<gpui::RenderImage>>, title: SharedString, subtitle: SharedString) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .w(px(168.0))
        .flex_none()
        .flex()
        .flex_col()
        .items_center()
        .gap_2()
        .cursor_pointer()
        .child(artwork(art, 152.0, 76.0).shadow_lg())
        .child(
            div()
                .w_full()
                .flex()
                .flex_col()
                .items_center()
                .child(div().text_size(crate::controls::text(13.0)).font_weight(FontWeight::SEMIBOLD).truncate().child(title))
                .child(div().text_size(crate::controls::text(12.0)).text_color(rgba(SECONDARY)).truncate().child(subtitle)),
        )
}
