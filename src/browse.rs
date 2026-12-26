//! Finding music: search, Home's shelves, artwork and its cache, the account and addons,
//! playlists, and the rows and cards pages are built from.

use super::*;

impl NabyTune {
    pub(crate) fn want_art(&mut self, key: &str) -> bool {
        if self.art.contains_key(key) || self.art_pending.contains(key) ||
            self.art_failed.get(key).is_some_and(|at| at.elapsed() < Duration::from_secs(90)) { return false; }
        if self.art_failed.len() > 4096 {
            self.art_failed.retain(|_, time| time.elapsed() < Duration::from_secs(90));
        }
        self.art_failed.remove(key);
        self.art_pending.insert(key.to_string())
    }

    /// The row-sized artwork for `track`, fetched once in the background.
    pub(crate) fn fetch_art(&mut self, track: &Track, cx: &mut Context<Self>) {
        if local::is_local(&track.video_id) {
            self.fetch_local_art(track, cx);
        } else if let Some(url) = track.thumbnail.clone() {
            self.fetch_art_at(track.video_id.clone(), url, 120, 120, cx);
        }
    }

    /// Keep a bounded cache. Home cards can be fetched again when they come into view.
    pub(crate) fn keep_art(&mut self, key: String, art: Art) {
        self.art_bytes += ambient::bytes_of(&art.small);
        match self.art.insert(key.clone(), art) {
            Some(old) => self.art_bytes = self.art_bytes.saturating_sub(ambient::bytes_of(&old.small)),
            None => self.art_order.push_back(key),
        }
        if self.art_bytes <= ART_BUDGET {
            return;
        }
        let mut keep: HashSet<String> = HashSet::new();
        if let Feed::Ready(shelves) = &self.feed {
            for shelf in shelves { keep.extend(shelf.songs.iter().take(12).map(|t| t.video_id.clone())); }
        }
        keep.extend(self.current().map(|t| t.video_id.clone()));
        let mut kept = 0;
        while self.art_bytes > ART_BUDGET && kept < self.art_order.len() {
            let Some(oldest) = self.art_order.pop_front() else { break };
            if keep.contains(&oldest) {
                self.art_order.push_back(oldest);
                kept += 1;
                continue;
            }
            if let Some(gone) = self.art.remove(&oldest) {
                self.art_bytes = self.art_bytes.saturating_sub(ambient::bytes_of(&gone.small));
            }
        }
    }

    /// Artwork under `key`: fetched at `fetch` px, kept at `keep` px for display.
    pub(crate) fn fetch_art_at(&mut self, key: String, url: String, fetch: u32, keep: u32, cx: &mut Context<Self>) {
        if !self.want_art(&key) {
            return;
        }
        let youtube = self.youtube.clone();
        let id = key;
        cx.spawn(async move |this, cx| {
            let art = cx
                .background_executor()
                .spawn(async move {
                    let source = youtube.image(&youtube::sized(&url, fetch))?;
                    anyhow::Ok(Art { small: ambient::cover(&source, keep) })
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.art_pending.remove(&id);
                if let Ok(art) = art {
                    app.keep_art(id, art);
                    cx.notify();
                } else {
                    app.art_failed.insert(id, Instant::now());
                }
            });
        })
        .detach();
    }

    // ---- Home ------------------------------------------------------------------

    /// A card plays: its one song, or its playlist or album from the top.
    pub(crate) fn open_card(&mut self, card: youtube::Card, cx: &mut Context<Self>) {
        if let (None, Some(video_id)) = (&card.browse_id, &card.video_id) {
            let track = Track::from(youtube::SearchItem {
                video_id: video_id.clone(),
                title: card.title.clone(),
                artist: card.subtitle.clone(),
                album: String::new(),
                duration: String::new(),
                thumbnail: card.thumbnail.clone(),
            });
            self.play_from(vec![track], 0, cx);
            return;
        }
        if youtube::is_artist(&card) {
            let id = card.browse_id.clone().unwrap_or_default();
            self.open_artist(id, card.title.clone().into(), cx);
            return;
        }
        // Albums and playlists open as a page, to play from or look through.
        if card.browse_id.is_some() {
            self.open_collection(card, cx);
        }
    }

    /// Reads every added addon's manifest (in the background), in order.
    pub(crate) fn connect_addons(&mut self, cx: &mut Context<Self>) {
        let urls = self.addon_urls.clone();
        if urls.is_empty() {
            self.addons.clear();
            return;
        }
        let http = self.youtube.client();
        cx.spawn(async move |this, cx| {
            let answers = cx.background_executor().spawn(async move { urls.iter().map(|u| (u.clone(), addon::connect(&http, u))).collect::<Vec<_>>() }).await;
            let _ = this.update(cx, |app, cx| {
                if app.addon_urls != answers.iter().map(|(u, _)| u.clone()).collect::<Vec<_>>() { return; }
                app.addons.clear();
                app.addon_errors.clear();
                for (url, answer) in answers {
                    match answer {
                        Ok(a) => app.addons.push(a),
                        Err(e) => {
                            app.addon_errors.insert(url, format!("{e:#}"));
                        }
                    }
                }
                app.invalidate_prefetch(cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// Adds the addon at `raw`, once its manifest answers; the address is kept.
    pub(crate) fn add_addon(&mut self, raw: String, cx: &mut Context<Self>) {
        let base = addon::normalize_base(&raw);
        if base.is_empty() || self.adding_addon || self.addon_urls.contains(&base) {
            return;
        }
        self.adding_addon = true;
        self.addon_errors.remove("");
        cx.notify();
        let http = self.youtube.client();
        cx.spawn(async move |this, cx| {
            let answer = cx.background_executor().spawn(async move { addon::connect(&http, &base) }).await;
            let _ = this.update(cx, |app, cx| {
                app.adding_addon = false;
                match answer {
                    Ok(a) => {
                        app.addon_urls.push(a.base.clone());
                        app.addons.push(a);
                        app.invalidate_prefetch(cx);
                        app.save_addons();
                        app.addon_field.update(cx, |f, cx| f.clear_text(cx));
                    }
                    // Kept under "" for the add row to show.
                    Err(e) => {
                        app.addon_errors.insert(String::new(), format!("{e:#}"));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn remove_addon(&mut self, base: &str) {
        self.addon_urls.retain(|u| u != base);
        self.addons.retain(|a| a.base != base);
        self.addon_errors.remove(base);
        self.save_addons();
    }

    pub(crate) fn save_addons(&self) {
        settings::remove_prefixed("addon.");
        for (i, url) in self.addon_urls.iter().enumerate() {
            settings::set(&format!("addon.{i}"), url);
        }
    }

    /// Who is signed in, and their playlists.
    pub(crate) fn load_account(&mut self, cx: &mut Context<Self>) {
        let revision = self.account_revision;
        let youtube = self.youtube.account_snapshot();
        cx.spawn(async move |this, cx| {
            let found = cx.background_executor().spawn(async move { (youtube.account_info(), youtube.account_playlists()) }).await;
            let _ = this.update(cx, |app, cx| {
                if app.account_revision != revision {
                    return;
                }
                match found {
                    (Ok(info), playlists) => {
                        if let Some(photo) = info.photo.clone() {
                            app.fetch_art_at(format!("account:{}", app.account_revision), photo, 96, 64, cx);
                        }
                        app.account = Some(info);
                        app.account_error = None;
                        app.account_playlists = playlists.unwrap_or_default();
                        for card in app.account_playlists.clone() {
                            if let Some(url) = card.thumbnail.clone() {
                                app.fetch_art_at(card_key(&card), url, CARD_FETCH, CARD_KEEP, cx);
                            }
                        }
                    }
                    (Err(e), playlists) => {
                        // Who it is didn't come (YouTube Music's menu changes now and then), but
                        // the session may still be good: playlists and likes are tried anyway.
                        app.account_error = Some(e.downcast_ref::<account::SignInIssue>()
                            .map(|issue| t(issue.message()).to_owned())
                            .unwrap_or_else(|| format!("{e:#}")));
                        if let Ok(playlists) = playlists {
                            app.account_playlists = playlists;
                        }
                    }
                }
                // Likes both ways, whether or not the account's name came.
                app.load_account_likes(cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// Opens Google's sign-in window; once signed in, everything reloads as the account.
    pub(crate) fn sign_in(&mut self, cx: &mut Context<Self>) {
        if self.sign_in_cancel.is_some() {
            return;
        }
        let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        self.sign_in_cancel = Some(cancel.clone());
        self.account_error = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let worker_cancel = cancel.clone();
            let result = cx.background_executor().spawn(async move { account::sign_in(&worker_cancel, i18n::language()) }).await;
            let cancelled = cancel.load(std::sync::atomic::Ordering::Relaxed);
            // Not on the thread that draws: a system keyring may ask for its password first.
            let result = match result {
                Ok(Some(cookie)) if !cancelled => cx.background_executor().spawn(async move { account::save(&cookie).map(|()| Some(cookie)) }).await,
                other => other,
            };
            let _ = this.update(cx, |app, cx| {
                app.sign_in_cancel = None;
                if cancelled {
                    cx.notify();
                    return;
                }
                match result {
                    Ok(Some(cookie)) => {
                        let Some(profile) = profile::Profile::parse(&cookie) else { return };
                        #[cfg(not(windows))]
                        {
                            app.account_locked = false;
                        }
                        app.change_profile(Some(profile), cx);
                        app.load_account(cx);
                        app.load_feed(cx);
                    }
                    Ok(None) => {}
                    Err(e) => app.account_error = Some(e.downcast_ref::<account::SignInIssue>()
                        .map(|issue| t(issue.message()).to_owned())
                        .unwrap_or_else(|| format!("{e:#}"))),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Opens the session saved behind the system keyring, which may take its owner's password
    /// or card: the app is there meanwhile, as a guest.
    #[cfg(not(windows))]
    pub(crate) fn unlock_account(&mut self, cx: &mut Context<Self>) {
        if !account::locked() {
            return;
        }
        self.account_locked = true;
        self.account_error = None;
        let revision = self.account_revision;
        cx.spawn(async move |this, cx| {
            let found = cx.background_executor().spawn(async { account::unlock() }).await;
            let _ = this.update(cx, |app, cx| {
                // Signed in or out while the keyring was asking.
                if app.account_revision != revision || !app.account_locked {
                    return;
                }
                match found {
                    Ok(profile) => {
                        app.account_locked = false;
                        app.change_profile(Some(profile), cx);
                        app.load_account(cx);
                        app.load_feed(cx);
                    }
                    Err(e) => app.account_error = Some(format!("{e:#}")),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Moves saved secrets into plain files, or back behind the keyring.
    #[cfg(not(windows))]
    pub(crate) fn keep_secrets_in_files(&mut self, on: bool, cx: &mut Context<Self>) {
        self.secrets_in_files = on;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let done = cx.background_executor().spawn(async move { account::keep_in_files(on) }).await;
            let _ = this.update(cx, |app, cx| {
                match done {
                    Ok(()) => settings::set("secrets_in_files", if on { "1" } else { "0" }),
                    Err(e) => {
                        nabytune::secrets::keep_in_files(!on);
                        app.secrets_in_files = !on;
                        app.note(format!("{e:#}"), cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn cancel_sign_in(&mut self, cx: &mut Context<Self>) {
        if let Some(cancel) = &self.sign_in_cancel {
            cancel.store(true, std::sync::atomic::Ordering::Relaxed);
            cx.notify();
        }
    }

    pub(crate) fn sign_out(&mut self, cx: &mut Context<Self>) {
        self.cancel_sign_in(cx);
        if let Err(error) = account::sign_out() {
            self.note(tf("Couldn't sign out: {}", &[&format!("{error:#}")]), cx);
            return;
        }
        #[cfg(not(windows))]
        {
            self.account_locked = false;
        }
        cx.background_executor().spawn(async { account::clear_legacy_browser_data() }).detach();
        self.change_profile(None, cx);
        self.load_feed(cx);
        cx.notify();
    }

    fn change_profile(&mut self, next: Option<profile::Profile>, cx: &mut Context<Self>) {
        if self.youtube.signed_in() {
            self.library.leave_profile(next.is_none());
            self.library.save();
        }
        self.close_profile_queue();
        self.track_menu = None;
        self.open_playlist = None;
        self.delete_armed = None;
        self.renaming = false;
        self.artist_view = None;
        // Drain the coalescing writer before changing its library destination.
        nabytune::writer::disk().flush();
        let _ = nabytune::writer::disk().result(nabytune::writer::LIBRARY);
        self.library = library::Library::load(next.as_ref().map_or("", |p| p.key.as_str()));
        self.home = Listing::new(self.library.history.iter().take(8).map(Track::from).collect());
        self.playlist_menu = None;
        self.art.remove(&format!("account:{}", self.account_revision));
        self.account_revision += 1;
        self.youtube.set_account(next);
        self.restore_session(cx);
        self.back_stack.clear();
        self.discard_blend_preview();
        self.reset_search(cx);
        self.account = None;
        self.collection_view = None;
        if matches!(self.tab, Tab::Collection | Tab::Artist) {
            self.tab = Tab::Library;
        }
        self.account_playlists.clear();
        self.likes_error = false;
        self.likes_read = false;
        self.like_progress = None;
        self.account_error = None;
    }

    /// Adds `track` to one of the account's playlists on YouTube Music; the menu closes.
    pub(crate) fn add_to_account_playlist(&mut self, card: youtube::Card, track: &Track, cx: &mut Context<Self>) {
        self.playlist_menu = None;
        self.playlist_menu_closed = Instant::now();
        if youtube::VideoId::parse(&track.video_id).is_none() { return; }
        let Some(id) = card.browse_id.clone() else { return };
        let revision = self.account_revision;
        let (youtube, video_id) = (self.youtube.account_snapshot(), track.video_id.clone());
        cx.spawn(async move |this, cx| {
            let result = cx.background_executor().spawn(async move { youtube.add_to_playlist(&id, &video_id) }).await;
            let _ = this.update(cx, |app, cx| {
                if app.account_revision != revision {
                    return;
                }
                if let Err(e) = result {
                    app.error = Some(tf("Couldn't add to “{}”: {}", &[&card.title, &format!("{e:#}")]));
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Adds `track` to playlist `i` (or a new one when `i` is None); the menu closes.
    pub(crate) fn add_to_playlist(&mut self, i: Option<usize>, track: &Track) {
        let i = i.unwrap_or_else(|| self.library.new_playlist());
        self.library.add(i, library::Saved::from(track));
        self.library.save();
        self.playlist_menu = None;
        self.playlist_menu_closed = Instant::now();
    }

    /// The menu of playlists to add a song to, at the point it was opened from.
    pub(crate) fn playlist_menu_card(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let menu = self.playlist_menu.as_ref()?;
        let item = |id: (&'static str, usize), glyph: &'static str, label: SharedString, hint: SharedString| {
            div()
                .id(id)
                .h(px(36.0))
                .px(px(10.0))
                .flex()
                .items_center()
                .gap(px(10.0))
                .rounded(px(8.0))
                .cursor_pointer()
                .text_size(crate::controls::text(13.0))
                .hover(|s| s.bg(rgba(SUBTLE)))
                .child(div().w(px(16.0)).font_family(icon_font()).text_size(crate::controls::text(13.0)).text_color(rgba(SECONDARY)).child(glyph))
                .child(div().flex_1().truncate().child(label))
                .child(div().text_size(crate::controls::text(11.0)).text_color(rgba(TERTIARY)).child(hint))
        };
        let mut card = div()
            .id("playlist-menu")
            .w(px(260.0))
            .max_h(px(440.0))
            .overflow_y_scroll()
            .p(px(6.0))
            .flex()
            .flex_col()
            .gap(px(1.0))
            .rounded(px(12.0))
            .bg(rgba(GLASS))
            .backdrop_blur(px(24.0))
            .border_1()
            .border_color(rgba(STROKE))
            .shadow_lg()
            .occlude()
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                this.playlist_menu = None;
                this.playlist_menu_closed = Instant::now();
                cx.notify();
            }))
            .child(div().px(px(10.0)).pt(px(6.0)).pb(px(4.0)).text_size(crate::controls::text(11.0)).font_weight(FontWeight::SEMIBOLD).text_color(rgba(TERTIARY)).child(t("ADD TO PLAYLIST")));
        let track = menu.track.clone();
        for (n, playlist) in self.library.playlists.iter().enumerate() {
            let has = playlist.tracks.iter().any(|s| s.video_id == track.video_id);
            let t = track.clone();
            card = card.child(
                item(("playlist-pick", n), if has { "\u{E73E}" } else { "\u{E8FD}" }, playlist.name.clone().into(), format!("{}", playlist.tracks.len()).into())
                    .when(has, |d| d.opacity(0.55))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.add_to_playlist(Some(n), &t);
                        cx.notify();
                    })),
            );
        }
        let t = track.clone();
        card = card.child(item(("playlist-new", 0), "\u{E710}", i18n::t("New playlist").into(), SharedString::default()).on_click(cx.listener(move |this, _, _, cx| {
            this.add_to_playlist(None, &t);
            cx.notify();
        })));
        // Signed in: the account's own playlists on YouTube Music ("Liked music" isn't one
        // to add to).
        let online: Vec<(usize, youtube::Card)> = self.account_playlists.iter().filter(|_| youtube::VideoId::parse(&track.video_id).is_some()).cloned().enumerate().filter(|(_, c)| c.browse_id.as_deref() != Some("VLLM")).collect();
        if !online.is_empty() {
            card = card
                .child(div().my(px(4.0)).mx(px(6.0)).h(px(1.0)).bg(rgba(STROKE)))
                .child(div().px(px(10.0)).pt(px(4.0)).pb(px(4.0)).text_size(crate::controls::text(11.0)).font_weight(FontWeight::SEMIBOLD).text_color(rgba(TERTIARY)).child(i18n::t("ON YOUTUBE MUSIC")));
            for (n, playlist) in online {
                let t = track.clone();
                let title: SharedString = playlist.title.clone().into();
                card = card.child(item(("account-pick", n), "\u{E753}", title, SharedString::default()).on_click(cx.listener(move |this, _, _, cx| {
                    this.add_to_account_playlist(playlist.clone(), &t, cx);
                    cx.notify();
                })));
            }
        }
        Some(card.into_any_element())
    }

    /// Opens the "add to playlist" menu for `track` at `at` (or closes it, on a second click).
    pub(crate) fn open_playlist_menu(&mut self, track: Track, at: gpui::Point<Pixels>) {
        if self.playlist_menu_closed.elapsed() > Duration::from_millis(300) {
            self.playlist_menu = Some(PlaylistMenu { track, at });
        }
    }

    // ---- Pages ------------------------------------------------------------------------

    /// One track as a row: number (or the playing mark), artwork, title and detail, length.
    pub(crate) fn row(&self, source: Source, i: usize, track: &Track, numbered: bool, cx: &mut Context<Self>) -> gpui::Stateful<gpui::Div> {
        let here = self.current().is_some_and(|c| c.video_id == track.video_id);
        controls::control(div().id(gpui::ElementId::NamedInteger(format!("row-{}", source.key()).into(), i as u64)), format!("{} — {}", track.title, track.artist))
            .h(px(56.0))
            .flex_none()
            .px_3()
            .flex()
            .items_center()
            .gap_3()
            .rounded(px(6.0))
            .cursor_pointer()
            .hover(|s| s.bg(rgba(SUBTLE)))
            .when(here, |d| d.bg(rgba(SUBTLE_STRONG)))
            .when(numbered, |d| {
                d.child(if here {
                    icon(if self.playing { "\u{E767}" } else { "\u{E769}" }, 13.0).w(px(22.0)).text_color(rgb(accent()))
                } else {
                    div().w(px(22.0)).text_size(crate::controls::text(13.0)).text_color(rgba(TERTIARY)).child((i + 1).to_string())
                })
            })
            .child(artwork(self.art.get(&track.video_id).map(|a| a.small.clone()), 40.0, 6.0))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .text_size(crate::controls::text(13.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .truncate()
                            .when(here, |d| d.text_color(rgb(accent())))
                            .child(track.title.clone()),
                    )
                    .child(div().text_size(crate::controls::text(12.0)).text_color(rgba(SECONDARY)).truncate().child(track.detail.clone())),
            )
            .when(!track.duration.is_empty(), |d| d.child(div().text_size(crate::controls::text(12.0)).text_color(rgba(TERTIARY)).child(track.duration.clone())))
            .child({
                // On hover: + adds the song to a playlist; in a playlist, × takes it out.
                let group: SharedString = format!("row-{}-{i}", source.key()).into();
                let in_playlist = match source {
                    Source::Playlist(p) => Some(p),
                    _ => None,
                };
                let t = track.clone();
                div()
                    .id(gpui::ElementId::NamedInteger(format!("row-act-{}", source.key()).into(), i as u64))
                    .size(px(28.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(6.0))
                    .font_family(icon_font())
                    .text_size(crate::controls::text(12.0))
                    .text_color(rgba(SECONDARY))
                    .opacity(0.0)
                    .group_hover(group, |s| s.opacity(1.0))
                    .hover(|s| s.bg(rgba(SUBTLE_STRONG)).text_color(rgb(0xffffff)))
                    .child(if in_playlist.is_some() { "\u{E711}" } else { "\u{E710}" })
                    .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |this, event: &gpui::ClickEvent, _, cx| {
                        cx.stop_propagation();
                        match in_playlist {
                            Some(p) => {
                                if let Some(list) = this.library.playlists.get_mut(p) {
                                    list.tracks.retain(|s| s.video_id != t.video_id);
                                    this.library.save();
                                }
                            }
                            None => this.open_playlist_menu(t.clone(), event.position()),
                        }
                        cx.notify();
                    }))
            })
            .group(format!("row-{}-{i}", source.key()))
            .on_mouse_down(gpui::MouseButton::Right, {
                let t = track.clone();
                cx.listener(move |this, event: &gpui::MouseDownEvent, _, cx| {
                    this.open_track_menu(t.clone(), event.position, None);
                    cx.notify();
                })
            })
            .on_click(cx.listener(move |this, _, _, cx| {
                let tracks = this.tracks_of(source);
                this.play_from(tracks, i, cx);
            }))
    }

    /// A 168 px card: square artwork with a title and a line under it.
    pub(crate) fn card(id: gpui::ElementId, art: Option<Arc<RenderImage>>, title: SharedString, subtitle: SharedString, here: bool) -> gpui::Stateful<gpui::Div> {
        controls::control(div().id(id), title.clone())
            .w(px(168.0))
            .flex_none()
            .flex()
            .flex_col()
            .gap_2()
            .cursor_pointer()
            .child(artwork(art, 168.0, 10.0).shadow_lg().when(here, |d| d.border_2().border_color(rgb(accent()))))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .child(div().text_size(crate::controls::text(13.0)).font_weight(FontWeight::SEMIBOLD).truncate().child(title))
                    .child(div().text_size(crate::controls::text(12.0)).text_color(rgba(SECONDARY)).truncate().child(subtitle)),
            )
    }

    pub(crate) fn rise(&self, i: usize) -> Motion {
        if self.reduced_motion { return Motion::new(Target::default().y(0.0).opacity(1.0)); }
        Motion::new(Target::default().y(0.0).opacity(1.0))
            .initial(Target::default().y(12.0).opacity(0.0))
            .delay(Duration::from_millis((i as u64 * 24).min(480)))
            .transition(Transition::Spring(self.spring))
    }

    pub(crate) fn heading(text: impl Into<SharedString>, size_px: f32) -> gpui::Div {
        div().font_family(display_font()).text_size(px(size_px)).font_weight(FontWeight::SEMIBOLD).child(text.into())
    }

    pub(super) fn home_row(&mut self, row: discovery::HomeRow, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        use discovery::HomeRow;
        match row {
            HomeRow::Header => {
                div().flex().items_center().gap_3().child(Self::heading(t("Home"), 30.0))
                    .child(div().flex_1())
                    .when_some(self.discovery.feedback.filter(|_| self.discovery.target.is_none()), |d, msg| d.child(div().text_size(crate::controls::text(12.0)).text_color(rgba(SECONDARY)).child(t(msg))))
                    .child(library_page::button("home-customize", "\u{E713}", t("Customize Home"), false)
                        .on_click(cx.listener(|app, _, _, cx| { app.show_settings_group(1, cx); app.go_to(Tab::Settings); cx.notify(); })))
                    .child(self.refresh_button(None, false, cx)).into_any_element()
            }
            HomeRow::History => {
                let current = self.current().map(|c| c.video_id.clone());
                let art = |this: &Self, key: &str| this.art.get(key).map(|a| a.small.clone());
                let seeds = self.home.tracks.clone();
                // Sideways when it's wider than the page (up to 8 songs).
                let mut again = Vec::new();
                for (i, track) in seeds.iter().enumerate() {
                    self.fetch_art(track, cx);
                    let rise = self.rise(i);
                    let Some(frame) = self.home.motion.get_mut(i).map(|state| state.frame(rise, window, cx)) else { continue };
                    let card = Self::card(("seed", i).into(), art(self, &track.video_id), track.title.clone(), track.artist.clone(), current.as_deref() == Some(track.video_id.as_str()))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if this.shelf_dragged {
                                return;
                            }
                            let list = this.tracks_of(Source::Seeds);
                            this.play_from(list, i, cx);
                        }));
                    again.push(frame.apply(card).into_any_element());
                }
                self.shelf("listen-again".into(), Self::heading(t("Played lately"), 20.0), again, window, cx).into_any_element()
            }
            HomeRow::Picks => {
                let mut grid = div().flex().flex_wrap();
                for (i, track) in self.recommended.clone().iter().enumerate() {
                    self.fetch_art(track, cx);
                    grid = grid.child(div().w(relative(1.0 / 3.0)).pr_2().child(self.row(Source::Recommended, i, track, false, cx)));
                }
                div()
                        .flex()
                        .flex_col()
                        .gap_3()
                        .child(div().flex().gap_3().items_center()
                            .child(Self::heading(t("Recommended for you"), 20.0))
                            .child(div().flex_1())
                            .when_some(self.discovery.recommendation_feedback, |d, msg| d.child(div().text_size(crate::controls::text(12.0)).child(t(msg))))
                            .child(self.refresh_button(None, true, cx)))
                        .child(div().text_size(crate::controls::text(12.0)).text_color(rgba(TERTIARY)).mt(px(-8.0)).child(t("From what you've played lately")))
                        .child(div().mx(px(-12.0)).child(grid)).into_any_element()
            }
            HomeRow::Resume => self.home_resume(window, cx).into_any_element(),
            HomeRow::Playlists => self.home_playlists(window, cx).into_any_element(),
            HomeRow::Status => {
                let status = match &self.feed {
                    Feed::Loading => t("Loading Home from YouTube Music…").to_owned(),
                    Feed::Failed(e) => e.clone(),
                    Feed::Ready(_) => return div().into_any_element(),
                };
                div().text_size(controls::text(13.0)).text_color(rgba(SECONDARY)).child(status).into_any_element()
            }
            HomeRow::Shelf { index: n, mix: is_mix, title } => {
                let Feed::Ready(shelves) = &self.feed else { return div().into_any_element() };
                let Some(data) = shelves.get(n) else { return div().into_any_element() };
                let cards = data.cards.clone();
                let songs: Vec<_> = data.songs.iter().take(12).cloned().collect();
                for track in &songs { self.fetch_art(track, cx); }
                let display = if title.as_ref() == "New releases" { t("New releases").into() } else { title.clone() };
                let mut heading = Some(div().flex().items_center().gap_3().child(Self::heading(display, 20.0))
                    .when(is_mix, |d| d.child(self.refresh_button(Some(n), false, cx)))
                    .when_some(self.discovery.feedback.filter(|_| self.discovery.target == Some(n)), |d, msg|
                        d.child(div().text_size(crate::controls::text(12.0)).text_color(rgba(SECONDARY)).child(t(msg)))));
                let mut shelf = div().flex().flex_col().gap_3();
                // The title on top, unless the shelf is only cards: then it sits by their ‹ ›.
                if cards.is_empty() || !songs.is_empty() {
                    shelf = shelf.children(heading.take());
                }
                if !songs.is_empty() {
                    let mut grid = div().flex().flex_wrap();
                    for (i, track) in songs.iter().take(12).enumerate() {
                        grid = grid.child(div().w(relative(1.0 / 3.0)).pr_2().child(self.row(Source::Shelf(n), i, track, false, cx)));
                    }
                    shelf = shelf.child(div().mx(px(-12.0)).child(grid));
                }
                if !cards.is_empty() {
                    let key: SharedString = format!("home-{title}").into();
                    let mut row = Vec::new();
                    for (i, card) in cards.into_iter().enumerate() {
                        let key = card_key(&card);
                        let art = self.art.get(&key).map(|a| a.small.clone());
                        let needs_art = art.is_none() && !self.art_pending.contains(&key);
                        let element = Self::card(
                            gpui::ElementId::NamedInteger(format!("card-{n}").into(), i as u64),
                            art,
                            card.title.clone().into(),
                            card.subtitle.clone().into(),
                            false,
                        )
                        .relative()
                        .when_some(card.thumbnail.clone().filter(|_| needs_art), |d, url| {
                            let app = cx.weak_entity();
                            d.child(gpui::canvas(move |bounds, window, cx| {
                                let viewport = window.viewport_size();
                                let visible = bounds.origin.x < viewport.width + px(180.0) && bounds.origin.y < viewport.height + px(200.0)
                                    && bounds.origin.x + bounds.size.width > px(-180.0) && bounds.origin.y + bounds.size.height > px(-200.0);
                                if visible {
                                    cx.defer(move |cx| {
                                        let _ = app.update(cx, |app, cx| app.fetch_art_at(key, url, CARD_FETCH, CARD_KEEP, cx));
                                    });
                                }
                            }, |_, _, _, _| {}).absolute().inset_0())
                        })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if !this.shelf_dragged {
                                this.open_card(card.clone(), cx);
                            }
                        }));
                        row.push(element.into_any_element());
                    }
                    // Songs and cards both: the title is over the songs, the cards under them.
                    shelf = shelf.child(self.shelf(key, div().children(heading), row, window, cx));
                }
                // Keep the short entrance on the first shelves. Scrolling to a
                // later one should show it immediately, without a stagger delay.
                if n < 3 && !self.reduced_motion {
                    let rise = self.rise(n);
                    if let Some(state) = self.feed_motion.get_mut(n) {
                        return state.frame(rise, window, cx).apply(shelf).into_any_element();
                    }
                }
                shelf.into_any_element()
            }
        }
    }
}
