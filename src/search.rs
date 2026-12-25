//! Local matches are independent of the network. A revision also distinguishes
//! repeated searches for the same text with a different filter.
use super::*;

#[derive(Default, Copy, Clone, PartialEq, Eq)]
enum Filter {
    #[default]
    All,
    Songs,
    Local,
    Artists,
    Albums,
    Playlists,
}

impl Filter {
    fn prefix(self) -> Option<&'static str> {
        match self {
            Self::Albums => Some("MPRE"),
            Self::Artists => Some("UC"),
            Self::Playlists => Some("VL"),
            _ => None,
        }
    }
}

#[derive(Default)]
pub(crate) struct SearchState {
    revision: u64,
    filter: Filter,
    cards: Vec<youtube::Card>,
    recent: Vec<String>,
}

pub(crate) fn private_query(text: &str) -> bool {
    let q = text.trim();
    q.get(..5).is_some_and(|s| s.eq_ignore_ascii_case("file:"))
        || q.contains('\\')
        || q.starts_with('/')
        || q.as_bytes().get(1..3) == Some(b":/")
}

fn collection_link(query: &str) -> Option<youtube::Card> {
    let url = reqwest::Url::parse(query).ok()?;
    if !matches!(url.host_str()?, "music.youtube.com" | "www.youtube.com" | "youtube.com") {
        return None;
    }
    let id = if url.path() == "/playlist" {
        let (_, list) = url.query_pairs().find(|(k, _)| k == "list")?;
        format!("VL{list}")
    } else {
        let id = url
            .path()
            .strip_prefix("/browse/")
            .or_else(|| url.path().strip_prefix("/channel/"))?;
        if !["MPRE", "UC", "VL"].iter().any(|p| id.starts_with(p)) {
            return None;
        }
        id.to_owned()
    };
    if id.len() <= 4 || !id.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-')) {
        return None;
    }
    Some(youtube::Card {
        title: "YouTube Music".into(),
        subtitle: String::new(),
        thumbnail: None,
        browse_id: Some(id),
        video_id: None,
    })
}

impl NabyTune {
    pub(crate) fn accept_suggestion(&mut self, hit: search_box::Suggestion, cx: &mut Context<Self>) {
        match hit {
            search_box::Suggestion::Artist(card) => self.open_card(card, cx),
            search_box::Suggestion::Query(query) => {
                self.run_search(query, cx);
                return;
            }
            search_box::Suggestion::Song(track) => {
                // Play this result directly without discarding the upcoming queue.
                if let Some(i) = self.index.filter(|i| *i < self.queue.len()) {
                    self.stop_following(cx);
                    self.radio = None;
                    if self.queue[i].video_id != track.video_id {
                        self.play_next(track, cx);
                        self.index = self.index.map(|at| at + 1);
                    }
                    self.playing = true;
                    self.start(cx);
                } else {
                    self.play_from(vec![track], 0, cx);
                }
            }
        }
        cx.notify();
    }

    pub(crate) fn reset_search(&mut self, cx: &mut Context<Self>) {
        let revision = self.search_state.revision.wrapping_add(1);
        self.search_state = SearchState {
            revision,
            ..Default::default()
        };
        self.searching = false;
        self.search_error = None;
        self.query = SharedString::default();
        self.results.clear();
        self.search.update(cx, |field, cx| {
            field.local_only = false;
            field.clear_text(cx);
        });
        if self.tab == Tab::Search {
            self.tab = Tab::Home;
        }
    }

    pub(crate) fn update_local_results(&mut self) {
        if self.query.is_empty() {
            return;
        }
        let limit = match self.search_state.filter {
            Filter::Local => usize::MAX,
            Filter::All => 8,
            _ => return,
        };
        let mut matches = self.local_matches(&self.query, limit);
        matches.extend(self.results.drain(..).filter(|tr| !local::is_local(&tr.video_id)));
        self.results = matches;
    }

    pub(crate) fn focus_local_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.run_local_search(String::new(), cx);
        self.search.focus_handle(cx).focus(window, cx);
    }

    pub(crate) fn run_local_search(&mut self, query: String, cx: &mut Context<Self>) {
        self.search_state.filter = Filter::Local;
        self.run_search(query, cx);
    }

    pub(crate) fn run_search(&mut self, query: String, cx: &mut Context<Self>) {
        if self.search_state.filter != Filter::Local && !private_query(&query) {
            if let Some(card) = collection_link(&query) {
                self.open_card(card, cx);
                return;
            }
        }
        self.go_to(Tab::Search);
        self.search_state.revision = self.search_state.revision.wrapping_add(1);
        let request = self.search_state.revision;
        if private_query(&query) {
            self.search_state.filter = Filter::Local;
        }
        let filter = self.search_state.filter;
        self.search.update(cx, |field, cx| {
            field.local_only = filter == Filter::Local;
            field.set_text(&query);
            cx.notify();
        });
        if filter != Filter::Local && !private_query(&query) && !query.contains("://") && query.len() <= 120 && !query.trim().is_empty() {
            let recent = &mut self.search_state.recent;
            recent.retain(|q| q != &query);
            recent.insert(0, query.clone());
            recent.truncate(6);
        }
        self.query = query.clone().into();
        self.search_state.cards.clear();
        self.results.clear();
        self.update_local_results();
        self.search_error = None;
        self.searching = filter != Filter::Local && !query.trim().is_empty();
        cx.notify();
        if !self.searching {
            return;
        }
        if filter == Filter::All && !query.contains("://") {
            let youtube = self.youtube.account_snapshot();
            let q = query.clone();
            cx.spawn(async move |this, cx| {
                let mut cards = cx
                    .background_executor()
                    .spawn(async move { youtube.search_cards(&q, "").unwrap_or_default() })
                    .await;
                cards.truncate(5);
                let _ = this.update(cx, |app, cx| {
                    if app.search_state.revision != request {
                        return;
                    }
                    app.search_state.cards = cards;
                    cx.notify();
                });
            })
            .detach();
        }
        let youtube = self.youtube.account_snapshot();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    if let Some(prefix) = filter.prefix() {
                        return youtube.search_cards(&query, prefix).map(|cards| (vec![], cards));
                    }
                    let linked = (query.contains("youtu") || query.trim().len() == 11)
                        .then(|| share::video_id_in(&query))
                        .flatten();
                    let songs = match linked {
                        Some(id) => youtube.song(&id).map(|song| vec![song]).or_else(|_| youtube.search(&query)),
                        None => youtube.search(&query),
                    }?;
                    anyhow::Ok((songs, vec![]))
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                if app.search_state.revision != request {
                    return;
                }
                app.searching = false;
                match result {
                    Ok((songs, cards)) => {
                        app.results = songs.into_iter().map(Track::from).collect();
                        app.update_local_results();
                        for card in &cards {
                            if let Some(url) = card.thumbnail.clone() {
                                app.fetch_art_at(card_key(card), url, CARD_FETCH, CARD_KEEP, cx);
                            }
                        }
                        if filter.prefix().is_some() {
                            app.search_state.cards = cards;
                        }
                    }
                    Err(_) => app.search_error = Some(t("Could not reach YouTube Music. Local search still works.").into()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Fetch and render only visible rows, including rows beyond the first screen.
    pub(crate) fn virtual_songs(&self, source: Source, count: usize, cx: &mut Context<Self>) -> gpui::UniformList {
        let this = cx.entity();
        let revision = if matches!(source, Source::Results) {
            self.search_state.revision
        } else {
            self.page_revision
        };
        gpui::uniform_list(
            SharedString::from(format!("rows-{}-{revision}", source.key())),
            count,
            move |range, _, cx| {
                this.update(cx, |app, cx| {
                    range
                        .filter_map(|i| {
                            let tr = match source {
                                Source::Results => app.results.get(i)?.clone(),
                                Source::Collection => app.collection_view.as_ref()?.tracks.get(i)?.clone(),
                                Source::Local => local::track_of(app.local_tracks.get(i)?),
                                Source::Playlist(n) => Track::from(app.library.playlists.get(n)?.tracks.get(i)?),
                                _ => return None,
                            };
                            app.fetch_art(&tr, cx);
                            Some(app.row(source, i, &tr, true, cx))
                        })
                        .collect()
                })
            },
        )
        .flex_1()
        .min_h_0()
    }

    pub(crate) fn search_page(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let filter = self.search_state.filter;
        let count = self.results.len();
        let cards = &self.search_state.cards;
        let subtitle: SharedString = match (&self.search_error, self.searching) {
            (Some(e), _) => e.clone().into(),
            (None, true) => t("Searching YouTube Music…").into(),
            _ if self.query.is_empty() && filter == Filter::Local => t("Type a title or artist to search only on this PC.").into(),
            _ if count == 0 && cards.is_empty() => t("No matches. Try a shorter title or another filter.").into(),
            _ if filter.prefix().is_some() => tf("{} results", &[&cards.len()]).into(),
            _ => songs(count).into(),
        };
        let tabs = self.segmented(
            "search-filter",
            [
                (Filter::All, "All"),
                (Filter::Songs, "Songs"),
                (Filter::Local, "On this PC"),
                (Filter::Artists, "Artists"),
                (Filter::Albums, "Albums"),
                (Filter::Playlists, "Playlists"),
            ]
            .into_iter()
            .map(|(v, name)| (v, t(name).into()))
            .collect(),
            filter,
            |app, selected, _, cx| {
                if selected == app.search_state.filter {
                    return;
                }
                app.search_state.filter = selected;
                app.run_search(app.query.to_string(), cx);
            },
            cx,
        );
        let mut recent = div().flex().items_center().flex_wrap().gap_2();
        for (i, q) in self.search_state.recent.iter().enumerate().skip(1).take(3) {
            let query = q.clone();
            recent = recent.child(
                div()
                    .id(("recent-search", i))
                    .cursor_pointer()
                    .text_size(crate::controls::text(13.0))
                    .text_color(rgba(SECONDARY))
                    .max_w(px(168.0))
                    .truncate()
                    .child(query.clone())
                    .on_click(cx.listener(move |app, _, _, cx| app.run_search(query.clone(), cx))),
            );
        }
        if self.search_state.recent.len() > 1 {
            recent = recent.child(
                library_page::button("forget-search", "\u{E711}", t("Clear searches"), false).on_click(cx.listener(|app, _, _, cx| {
                    app.search_state.recent.clear();
                    cx.notify();
                })),
            );
        }
        let mut page = div()
            .size_full()
            .flex()
            .flex_col()
            .px_5()
            .pt_4()
            .pb_2()
            .gap_2()
            .child(
                Self::heading(
                    if self.query.is_empty() {
                        t("Search").to_owned()
                    } else {
                        tf("Results for “{}”", &[&self.query])
                    },
                    26.0,
                )
                .truncate(),
            )
            .child(tabs.justify_start())
            .child(recent)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .text_size(crate::controls::text(13.0))
                    .text_color(rgba(SECONDARY))
                    .child(subtitle)
                    .when(self.search_error.is_some(), |d| {
                        d.child(
                            library_page::button("retry-search", "\u{E72C}", t("Try again"), false)
                                .on_click(cx.listener(|app, _, _, cx| app.run_search(app.query.to_string(), cx))),
                        )
                    }),
            );
        if filter == Filter::All && !cards.is_empty() {
            let mut links = div().flex().flex_wrap().gap_2();
            for (i, card) in cards.iter().cloned().enumerate() {
                let kind = if youtube::is_artist(&card) {
                    "Artists"
                } else if card.browse_id.as_deref().is_some_and(|id| id.starts_with("VL")) {
                    "Playlists"
                } else {
                    "Albums"
                };
                let label = format!("{} · {}", t(kind), card.title);
                links = links.child(
                    controls::control(div().id(("result-link", i)), label.clone())
                        .bg(rgba(SUBTLE))
                        .px_3()
                        .py_1()
                        .rounded_full()
                        .max_w(px(210.0))
                        .truncate()
                        .cursor_pointer()
                        .text_size(controls::text(13.0))
                        .hover(|s| s.bg(rgba(SUBTLE_STRONG)))
                        .child(label)
                        .on_click(cx.listener(move |app, _, _, cx| app.open_card(card.clone(), cx))),
                );
            }
            page = page.child(links);
        }
        if let Some(top) = self.results.first() {
            let next = top.clone();
            let add = top.clone();
            page = page.child(
                div()
                    .flex()
                    .items_center()
                    .flex_wrap()
                    .gap_2()
                    .px_3()
                    .py_2()
                    .rounded_lg()
                    .bg(rgba(SUBTLE))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(120.0))
                            .truncate()
                            .child(tf("{} · {}", &[&t("Top result"), &top.title])),
                    )
                    .child(
                        library_page::button("top-play", "\u{E768}", t("Play"), true)
                            .on_click(cx.listener(|app, _, _, cx| app.play_from(app.tracks_of(Source::Results), 0, cx))),
                    )
                    .child(
                        library_page::button("top-queue", "\u{E8FD}", t("Add to queue"), false)
                            .on_click(cx.listener(move |app, _, _, cx| app.add_to_queue(next.clone(), cx))),
                    )
                    .child(
                        library_page::button("top-add", "\u{E710}", t("Add to playlist…"), false).on_click(cx.listener(
                            move |app, event: &gpui::ClickEvent, _, cx| {
                                app.open_playlist_menu(add.clone(), event.position());
                                cx.notify();
                            },
                        )),
                    ),
            );
        }
        if filter.prefix().is_some() {
            let mut grid = div()
                .id("search-cards")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .flex()
                .flex_wrap()
                .gap_4();
            for (i, card) in cards.iter().cloned().enumerate() {
                let art = self.art.get(&card_key(&card)).map(|a| a.small.clone());
                grid = grid.child(
                    Self::card(
                        ("found-card", i).into(),
                        art,
                        card.title.clone().into(),
                        card.subtitle.clone().into(),
                        false,
                    )
                    .on_click(cx.listener(move |app, _, _, cx| app.open_card(card.clone(), cx))),
                );
            }
            page = page.child(grid);
        } else if count > 0 {
            page = page.child(self.virtual_songs(Source::Results, count, cx));
        }
        page.into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn paths_are_private_and_youtube_collections_open_directly() {
        for path in [r"C:\music\me.mp3", "file:D:/music", r"\\home\audio", "/media/record.ogg"] {
            assert!(private_query(path));
        }
        assert!(!private_query("A/B"));
        assert_eq!(
            collection_link("https://music.youtube.com/playlist?list=PLabc")
                .unwrap()
                .browse_id
                .as_deref(),
            Some("VLPLabc")
        );
        assert!(collection_link("https://example.com/playlist?list=PLabc").is_none());
        assert!(collection_link("https://music.youtube.com/watch?v=abcdefghijk&list=PLabc").is_none());
    }
}
