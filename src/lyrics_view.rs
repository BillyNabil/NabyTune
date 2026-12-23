//! Lyrics on screen: finding them, their romaji, which line is sung, and the views that
//! show them (the scrolling column, the single line, plain text) with the look menu.

use super::*;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum LyricLanguage {
    Original,
    LatinBelow,
    LatinOnly,
    English,
}

impl LyricLanguage {
    pub(crate) const ALL: [Self; 4] = [Self::Original, Self::LatinBelow, Self::LatinOnly, Self::English];

    pub(crate) fn load() -> Self {
        match settings::get("lyrics_language").as_deref() {
            Some("romaji") => Self::LatinBelow,
            Some(key) => Self::from_key(key),
            None if settings::get("lyrics_romaji").as_deref() == Some("1") => Self::LatinBelow,
            None => Self::Original,
        }
    }

    pub(crate) fn load_mini() -> Self {
        match settings::get("mini_romaji").as_deref() {
            Some("both") => Self::LatinBelow,
            Some("romaji") => Self::LatinOnly,
            Some(key) => Self::from_key(key),
            None => Self::Original,
        }
    }

    fn from_key(key: &str) -> Self {
        Self::ALL.into_iter().find(|mode| mode.key() == key).unwrap_or(Self::Original)
    }

    pub(crate) fn key(self) -> &'static str {
        match self {
            Self::Original => "original",
            Self::LatinBelow => "latin_below",
            Self::LatinOnly => "latin_only",
            Self::English => "english",
        }
    }

    pub(crate) fn label(self) -> &'static str {
        t(match self {
            Self::Original => "Original",
            Self::LatinBelow => "Original + Latin",
            Self::LatinOnly => "Latin only",
            Self::English => "English translation",
        })
    }

    pub(crate) fn short_label(self) -> &'static str {
        t(match self {
            Self::Original => "Orig",
            Self::LatinBelow => "A+",
            Self::LatinOnly => "ABC",
            Self::English => "EN",
        })
    }

    pub(crate) fn next(self) -> Self {
        match self {
            Self::Original => Self::LatinBelow,
            Self::LatinBelow => Self::LatinOnly,
            Self::LatinOnly => Self::English,
            Self::English => Self::Original,
        }
    }

    pub(crate) fn wants_latin(self) -> bool {
        matches!(self, Self::LatinBelow | Self::LatinOnly)
    }

    pub(crate) fn display<'a>(self, original: &'a str, extra: Option<&'a str>) -> (&'a str, Option<&'a str>) {
        let extra = extra.map(str::trim).filter(|line| !line.is_empty() && *line != original.trim());
        match self {
            Self::Original => (original, None),
            Self::LatinBelow | Self::English => (original, extra),
            Self::LatinOnly => (extra.unwrap_or(original), None),
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Lookup {
    Auto,
    Retry,
    Correct,
}

/// An explicit search may audition a different source. A saved spelling or an
/// offline retry must never hide a local sidecar.
fn sidecar(id: &str, mode: Lookup, online: bool) -> Option<lyrics::Found> {
    if online && mode == Lookup::Correct {
        return None;
    }
    let file = local_files::path_of(id)?;
    ["lrc", "ttml"]
        .into_iter()
        .find_map(|ext| lyrics::from_lrc(&file.with_extension(ext)))
}

impl NabyTune {
    pub(crate) fn set_lyric_language(&mut self, language: LyricLanguage, cx: &mut Context<Self>) {
        self.lyric_language = language;
        settings::set("lyrics_language", language.key());
        self.fetch_extras(cx);
        cx.notify();
    }

    pub(crate) fn cycle_lyric_language(&mut self, cx: &mut Context<Self>) {
        self.set_lyric_language(self.lyric_language.next(), cx);
    }

    pub(crate) fn lyric_language_note(&self) -> Option<SharedString> {
        match self.lyric_language {
            LyricLanguage::English if matches!(self.lyrics, Lyrics::Ready(_)) && self.extras.english.is_none() =>
                Some(t("English translation unavailable for this song").into()),
            LyricLanguage::LatinBelow | LyricLanguage::LatinOnly => self.extras.note.clone(),
            _ => None,
        }
    }

    pub(crate) fn lyric_extras(&self, mode: LyricLanguage) -> Option<&[Option<String>]> {
        match mode {
            LyricLanguage::Original => None,
            LyricLanguage::LatinBelow | LyricLanguage::LatinOnly => self.extras.romaji.as_deref(),
            LyricLanguage::English => self.extras.english.as_deref(),
        }
    }

    pub(crate) fn displayed_lyric<'a>(&'a self, mode: LyricLanguage, text: &'a str, index: usize) -> (&'a str, Option<&'a str>) {
        mode.display(text, extra_at(self.lyric_extras(mode), index))
    }

    /// The lyrics, once the track's length is known (the exact matches need it): every source
    /// at once. The one picked for this song before is shown, else the best.
    pub(crate) fn fetch_lyrics(
        &mut self,
        generation: u64,
        video_id: String,
        title: String,
        artist: String,
        length: Duration,
        cx: &mut Context<Self>,
    ) {
        self.request_lyrics(generation, video_id, (title, artist), length, Lookup::Auto, cx);
    }

    pub(super) fn correct_lyrics(&mut self, track: Track, title: String, artist: String, cx: &mut Context<Self>) {
        self.request_lyrics(self.generation, track.video_id, (title, artist), self.length, Lookup::Correct, cx);
        cx.notify();
    }

    pub(crate) fn retry_lyrics(&mut self, cx: &mut Context<Self>) {
        let Some(track) = self.current().cloned() else { return };
        if !matches!(self.lyrics, Lyrics::Ready(_)) {
            self.lyrics = Lyrics::Loading;
        }
        self.request_lyrics(
            self.generation,
            track.video_id,
            (track.title.to_string(), track.artist.to_string()),
            self.length,
            Lookup::Retry,
            cx,
        );
        cx.notify();
    }

    fn request_lyrics(
        &mut self,
        generation: u64,
        video_id: String,
        (title, artist): (String, String),
        length: Duration,
        mode: Lookup,
        cx: &mut Context<Self>,
    ) {
        let retry = mode != Lookup::Auto;
        let corrected = if mode == Lookup::Correct {
            Some((title.clone(), artist.clone()))
        } else {
            self.corrected_credit()
        };
        let lookup = corrected.clone();
        self.lyric_tools.busy = true;
        if retry {
            self.note(t("Finding lyrics…"), cx);
        }
        let youtube = self.youtube.clone();
        self.lyric_revision = self.lyric_revision.wrapping_add(1);
        let revision = self.lyric_revision;
        let online = !local::is_local(&video_id) || self.local_lyrics;
        cx.spawn(async move |this, cx| {
            // Let rapid skips settle before starting any provider requests.
            if !retry {
                cx.background_executor().timer(Duration::from_millis(260)).await;
            }
            if !this
                .update(cx, |app, _| app.generation == generation && app.lyric_revision == revision)
                .unwrap_or(false)
            {
                return;
            }
            let id = video_id.clone();
            let cache_key = if lookup.is_some() || local::is_local(&id) {
                let (title, artist) = lookup.clone().unwrap_or_else(|| (title.clone(), artist.clone()));
                lyrics::lookup_key(&id, &title, &artist, length.as_secs())
            } else {
                id.clone()
            };
            let read_key = cache_key.clone();
            let (found, unavailable, save) = cx
                .background_executor()
                .spawn(async move {
                    if let Some(own) = sidecar(&id, mode, online) {
                        return (vec![own], false, false);
                    }
                    if !online {
                        return (vec![], false, false);
                    }
                    if lookup.is_some() || local::is_local(&id) {
                        if !retry {
                            if let Some(list) = lyrics::cached(&read_key, length.as_secs()) {
                                return (list, false, false);
                            }
                        }
                        // The path and local file identifier never go to a provider.
                        let (title, artist) = lookup.unwrap_or((title, artist));
                        let (list, down) = lyrics::fetch_status(&youtube.client(), &title, &artist, length);
                        return (list, down, true);
                    }
                    if youtube::VideoId::parse(&id).is_none() {
                        return (vec![], false, false);
                    }
                    if !retry {
                        if let Some(list) = lyrics::cached(&id, length.as_secs()) {
                            return (list, false, false);
                        }
                    }
                    let (list, down) = youtube.lyrics_status(&id, &title, &artist, length);
                    (list, down, true)
                })
                .await;
            // Only save the reply if a manual search or a track change has not superseded it.
            let found = if save && !found.is_empty() {
                if !this
                    .read_with(cx, |app, _| app.generation == generation && app.lyric_revision == revision)
                    .unwrap_or(false)
                {
                    return;
                }
                cx.background_executor()
                    .spawn(async move {
                        lyrics::keep(&cache_key, &found);
                        found
                    })
                    .await
            } else {
                found
            };
            let _ = this.update(cx, |app, cx| {
                if app.generation != generation || app.lyric_revision != revision {
                    return;
                }
                app.lyric_tools.busy = false;
                if mode == Lookup::Correct && !found.is_empty() {
                    if let (Some(track), Some(credit)) = (app.current(), corrected) {
                        if let Ok(value) = serde_json::to_string(&credit) {
                            settings::set(&settings::song_key("lyrics_credit", &track.video_id), &value);
                        }
                        settings::remove(&settings::song_key("lyrics_source", &track.video_id));
                    }
                }
                if retry && found.is_empty() && matches!(app.lyrics, Lyrics::Ready(_)) {
                    app.note(t("No new lyrics found. Keeping your current lyrics."), cx);
                    return;
                }
                app.lyric_style.unavailable = unavailable;
                app.lyric_options = found.into_iter().filter(|f| !f.lines.is_empty()).collect();
                app.show_lyrics(app.preferred_lyric_index(), cx);
                if retry {
                    if app.lyric_options.is_empty() {
                        app.note(t("No matching lyrics found"), cx);
                    } else {
                        app.note(tf("Lyrics from {}", &[&app.lyrics_source]), cx);
                    }
                }
            });
        })
        .detach();
    }

    fn import_lyrics(&mut self, cx: &mut Context<Self>) {
        let generation = self.generation;
        let dialog = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(t("Open LRC or TTML").into()),
        });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = dialog.await else {
                return;
            };
            let parsed = cx
                .background_executor()
                .spawn(async move { lyrics::from_lrc(paths.first()?) })
                .await;
            let _ = this.update(cx, |app, cx| {
                if app.generation != generation {
                    return;
                }
                let Some(found) = parsed else {
                    app.note(t("Choose an LRC or TTML file up to 1 MB with line timestamps."), cx);
                    return;
                };
                app.lyric_revision = app.lyric_revision.wrapping_add(1);
                app.lyric_options.retain(|o| o.source != found.source);
                app.lyric_options.insert(0, found);
                app.extras_cache.retain(|k, _| !k.ends_with(":LRC") && !k.ends_with(":TTML"));
                app.show_lyrics(0, cx);
                app.note(t("Lyrics loaded for this playback"), cx);
            });
        })
        .detach();
    }

    /// The explicit track choice wins over the global preference and the
    /// automatic ranking. Local imports and drafts are never discarded by
    /// changing a global preference.
    fn preferred_lyric_index(&self) -> usize {
        let selected = self
            .current()
            .and_then(|track| settings::get(&settings::song_key("lyrics_source", &track.video_id)));
        let position = |name: &str| self.lyric_options.iter().position(|f| f.source == name);
        selected
            .and_then(|name| position(&name))
            .or_else(|| position(&self.preferred_source))
            .unwrap_or(0)
    }

    pub(super) fn apply_lyric_preference(&mut self, cx: &mut Context<Self>) {
        if self.lyric_style.edit.is_some() || !lyrics::SOURCES.contains(&self.lyrics_source.as_ref()) {
            return;
        }
        let chosen = self.preferred_lyric_index();
        if self
            .lyric_options
            .get(chosen)
            .is_some_and(|f| f.source != self.lyrics_source.as_ref())
        {
            self.show_lyrics(chosen, cx);
        }
    }

    /// Shows version `i` of the song's lyrics (from `lyric_options`), from where the song is.
    pub(crate) fn show_lyrics(&mut self, i: usize, cx: &mut Context<Self>) {
        self.lyric_tools.busy = false;
        self.lyric_style.edit = None;
        self.extras = LyricExtras::default();
        self.lyrics = match self.lyric_options.get(i) {
            Some(found) => {
                self.lyric_motion = LyricMotion::new(found.lines.len());
                self.lyrics_source = found.source.into();
                self.lyrics_synced = found.synced;
                let other = self
                    .lyric_options
                    .iter()
                    .filter(|alternative| alternative.synced && found.synced)
                    .flat_map(|alternative| &alternative.lines)
                    .filter(|line| line.english.is_some())
                    .collect::<Vec<_>>();
                let english: Vec<_> = found
                    .lines
                    .iter()
                    .map(|line| {
                        line.english
                            .clone()
                            .or_else(|| {
                                other
                                    .iter()
                                    .filter(|candidate| {
                                        candidate.text == line.text && candidate.at.abs_diff(line.at) <= Duration::from_millis(750)
                                    })
                                    .min_by_key(|candidate| candidate.at.abs_diff(line.at))
                                    .and_then(|candidate| candidate.english.clone())
                            })
                            .filter(|text| text.trim() != line.text.trim())
                    })
                    .collect();
                self.extras.english = english.iter().any(Option::is_some).then_some(english);
                Lyrics::Ready(Rc::from(found.lines.as_slice()))
            }
            None => Lyrics::Missing,
        };
        if matches!(self.lyrics, Lyrics::Ready(_)) {
            self.load_correction();
        } else {
            self.lyrics_synced = false;
            self.lyrics_source = SharedString::default();
        }
        self.fetch_extras(cx);
        cx.notify();
    }

    /// The listener picked another source for this song's lyrics: show it, and keep to it
    /// next time the song plays.
    pub(crate) fn pick_lyrics(&mut self, i: usize, cx: &mut Context<Self>) {
        if let (Some(track), Some(found)) = (self.current(), self.lyric_options.get(i)) {
            settings::set(&settings::song_key("lyrics_source", &track.video_id), found.source);
        }
        self.lyric_revision = self.lyric_revision.wrapping_add(1);
        self.show_lyrics(i, cx);
    }

    /// Romanisation of the lyrics, worked out once per song and source when switched on, and
    /// kept: playing the song again redoes nothing.
    pub(crate) fn fetch_extras(&mut self, cx: &mut Context<Self>) {
        let Lyrics::Ready(lines) = &self.lyrics else { return };
        let texts: Vec<String> = lines.iter().map(|l| l.text.clone()).collect();
        let generation = self.generation;
        let source = self.lyrics_source.clone();
        // LRC files and refreshed online sources can change under the same name.
        use std::hash::{DefaultHasher, Hash, Hasher};
        let mut hash = DefaultHasher::new();
        texts.hash(&mut hash);
        let key = self
            .current()
            .map(|t| format!("{}:{}:{}", t.video_id, hash.finish(), source))
            .unwrap_or_default();
        if self.extras.romaji.is_none() {
            self.extras.romaji = self.extras_cache.get(&key).cloned();
        }
        // Worked out for the lyrics view, or for the mini player when it shows romaji.
        let wanted = self.lyric_language.wants_latin() || (self.mini.is_some() && self.mini_lyric_language.wants_latin());
        if wanted && self.extras.romaji.is_none() && !self.extras.romaji_pending {
            self.extras.romaji_pending = true;
            self.extras.note = None;
            cx.spawn(async move |this, cx| {
                let (result, texts) = cx
                    .background_executor()
                    .spawn(async move { (romaji::romanize(&texts), texts) })
                    .await;
                let _ = this.update(cx, |app, cx| {
                    if app.generation != generation || app.lyrics_source != source { return; }
                    let Lyrics::Ready(lines) = &app.lyrics else { return; };
                    if !lines.iter().map(|l| &l.text).eq(&texts) { return; }
                    app.extras.romaji_pending = false;
                    match result {
                        Ok(romaji) => {
                            if app.extras_cache.len() >= 64 { app.extras_cache.clear(); }
                            app.extras_cache.insert(key, romaji.clone());
                            app.extras.romaji = Some(romaji);
                        }
                        Err(e) => app.extras.note = Some(short_error(t("Latin script"), &e)),
                    }
                    cx.notify();
                });
            })
            .detach();
        }
    }

    /// A single timestamp convention for line and word highlighting.
    pub(crate) fn sung_line(&self) -> Option<usize> {
        let Lyrics::Ready(lines) = &self.lyrics else { return None };
        // Text without timings has no line being sung.
        if !self.lyrics_synced {
            return None;
        }
        let now = self.lyric_now()?;
        lines.partition_point(|l| l.at <= now).checked_sub(1)
    }

    /// Lyrics show in the full-screen player, or in the side panel when that's open instead.
    pub(crate) fn lyrics_on_screen(&self) -> bool {
        self.full_screen || self.panel == Panel::Lyrics
    }

    // ---- Side panel -------------------------------------------------------------------

    /// Synced lyrics in the chosen look. The multi-line looks glide on a spring to keep the
    /// sung line at `style.anchor` of the view; a line seeks there when clicked.
    pub(crate) fn lyric_column(&mut self, style: &LyricStyle, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let message = |text: SharedString| {
            div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .px_6()
                .text_center()
                .text_size(px(14.0))
                .text_color(rgba(SECONDARY))
                .child(text)
                .into_any_element()
        };
        let lines = match &self.lyrics {
            Lyrics::Ready(lines) => lines.clone(),
            Lyrics::Loading => return message(t("Finding lyrics…").into()),
            Lyrics::Missing => {
                return div()
                    .size_full()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap_3()
                    .child(t(
                        if self.current().is_some_and(|tr| local::is_local(&tr.video_id)) && !self.local_lyrics {
                            "Place a matching LRC or TTML beside the song, or open one here."
                        } else if self.lyric_style.unavailable {
                            "Lyric services are unavailable. Check your connection and retry."
                        } else {
                            "No lyrics found for this song"
                        },
                    ))
                    .when(self.lyric_lookup_allowed(), |d| {
                        d.child(
                            library_page::button("find-lyrics", "\u{E721}", t("Find lyrics"), true)
                                .on_click(cx.listener(|app, _, win, cx| app.open_lyric_search(win, cx))),
                        )
                    })
                    .child(
                        library_page::button(
                            "retry-lyrics",
                            "\u{E72C}",
                            t(if self.lyric_tools.busy { "Finding lyrics…" } else { "Try again" }),
                            false,
                        )
                        .on_click(cx.listener(|app, _, _, cx| app.retry_lyrics(cx))),
                    )
                    .child(
                        library_page::button("open-lyrics", "\u{E8E5}", t("Open LRC or TTML"), false)
                            .on_click(cx.listener(|app, _, _, cx| app.import_lyrics(cx))),
                    )
                    .into_any_element()
            }
            Lyrics::Idle => return message(t("Play a song to see its lyrics").into()),
        };
        if !self.lyrics_synced {
            return self.plain_lyrics(style, &lines);
        }
        if self.look == Look::Single {
            return self.single_line(style, &lines, window, cx);
        }

        let mode = self.lyric_language;
        let extras = match mode {
            LyricLanguage::Original => None,
            LyricLanguage::LatinBelow | LyricLanguage::LatinOnly => self.extras.romaji.as_deref(),
            LyricLanguage::English => self.extras.english.as_deref(),
        };
        let look = self.look;
        let blur_on = self.blur_lyrics && !self.high_contrast && look.blurs();
        let now = self.lyric_now().unwrap_or_default();
        let active = self.sung_line();
        // Per look: how dim the other lines are, their weight, a size factor for all lines,
        // and how much bigger the sung one grows.
        let (dim, weight, size, grow) = match look {
            Look::Focus => (0.3, FontWeight::BOLD, 1.0, 1.0),
            Look::Karaoke => (0.35, FontWeight::BOLD, 1.0, 1.0),
            Look::Center => (0.32, FontWeight::BOLD, 0.92, 1.14),
            Look::Minimal => (0.26, FontWeight::MEDIUM, 0.78, 1.0),
            Look::Neon => (0.28, FontWeight::BOLD, 1.0, 1.06),
            Look::Single => unreachable!(),
        };
        let size = size * self.lyric_style.scale();
        let dim = if self.high_contrast { 0.75 } else { dim };
        let grow = if self.reduced_motion { 1.0 } else { grow };
        let centred = self.lyric_style.centered(look == Look::Center);
        let metrics = lyric_layout::Metrics {
            width: f32::from(window.viewport_size().width),
            dpi: window.scale_factor(),
            ui_scale: controls::scale(),
            stage: self.full_screen.then_some(self.stage_layout),
            style: *style,
            font: self.lyric_style.family,
            scale: size,
            spacing: self.lyric_style.spacing(),
            centered: centred,
            look,
            language: mode,
            secondary: extras.is_some(),
        };
        let motion = &mut self.lyric_motion;
        let viewport = motion.viewport.get();
        let target = {
            let layout = &motion.layout.borrow().rows;
            let offset = match active.and_then(|i| layout.get(i)) {
                Some((top, height)) => viewport * style.anchor - (top + height / 2.0),
                None => viewport * style.anchor - layout.first().map_or(0.0, |(_, h)| h / 2.0),
            };
            // Whole pixels: a target that wobbles by fractions would keep the spring awake.
            offset.round()
        };
        // At rest within a pixel: the default threshold is so fine the spring's tail would
        // outlive the gap between lines, and every frame of the glide redraws the blurred lines
        // at the display's rate (120 a second on many screens).
        let glide = Spring::visual(Duration::from_millis(480), 0.0).and_then(|s| s.rest(1.0, 8.0)).expect("valid spring");
        let transition = if self.reduced_motion { Transition::Tween(Duration::from_millis(1), Easing::EaseOut) } else { Transition::Spring(glide) };
        let scroll = motion.scroll.frame(Motion::new(Target::default().y(target)).transition(transition), window, cx);

        // Lines fade out towards the view's top and bottom edges rather than being cut there:
        // where each line sits now (the scroll as drawn this frame, plus its measured place).
        let scrolled = scroll.target().y_px();
        let cached = motion.layout.borrow();
        let geometry = &cached.rows;
        let measure = cached.metrics != Some(metrics) || geometry.len() != lines.len();
        let visible = if measure {
            0..lines.len()
        } else {
            cached.visible(scrolled, viewport)
        };
        let origin = geometry.get(visible.start).map_or(0., |row| row.0);
        let fade_zone = (viewport * 0.16).clamp(48.0, 130.0);
        let edge_fade = |i: usize| -> f32 {
            if viewport <= 0.0 {
                return 1.0;
            }
            geometry.get(i).map_or(1.0, |(top, height)| {
                let centre = scrolled + top + height / 2.0;
                (centre.min(viewport - centre) / fade_zone).clamp(0.0, 1.0)
            })
        };

        let fade = Transition::Tween(Duration::from_millis(260), Easing::EaseOut);
        let mut column = div().flex().flex_col().gap(px(style.gap * self.lyric_style.spacing() * size)).px(px(style.pad));
        let mut easing = false;
        for i in visible.clone() {
            let line = &lines[i];
            let lit = Some(i) == active;
            let opacity = motion.lines.get_mut(i).map(|state| {
                state.frame(Motion::new(Target::default().opacity(if lit { 1.0 } else { dim })).transition(fade), window, cx)
            });
            // Out of focus by distance from the sung line: the next line is barely soft,
            // the far ones properly blurred. Before the first line, all of them are.
            let distance = active.map_or(i + 1, |a| i.abs_diff(a));
            let blur = motion.blur.get_mut(i).map(|tween| {
                // Switched off, every line eases back into focus rather than snapping.
                tween.aim(if blur_on { (distance as f32 * style.blur_step).min(style.blur_max) } else { 0.0 });
                easing |= !tween.settled();
                tween.value()
            });
            let scale = motion.scale.get_mut(i).map_or(1.0, |tween| {
                tween.aim(if lit { grow } else { 1.0 });
                easing |= !tween.settled();
                tween.value()
            });
            let text_size = style.text * size * scale;
            let at = line.at;
            let (shown, secondary) = mode.display(&line.text, extra_at(extras, i));
            let text = if shown.is_empty() { "♪" } else { shown };
            let row = div()
                // The filter only where it shows: an unblurred line, or one far off screen,
                // skips the offscreen pass a blur costs.
                .when_some(blur.filter(|b| *b > 0.1 && distance <= BLUR_REACH), |d, b| d.blur(px(b)))
                .id(("lyric", i))
                .flex()
                .flex_col()
                .when(centred, |d| d.items_center())
                .cursor_pointer()
                .font_family(self.lyric_style.font())
                .text_size(px(text_size))
                .line_height(px(style.line_height * size * scale))
                .font_weight(weight)
                .when(centred, |d| d.text_center())
                .when(look == Look::Neon && lit, |d| d.text_color(rgb(accent())))
                .on_click(cx.listener(move |this, _, _, cx| {
                    if this.length > Duration::ZERO {
                        this.seek_to(this.lyric_position(at));
                    }
                    cx.notify();
                }));
            let row = if look == Look::Karaoke && lit && shown == line.text && !line.words.is_empty() {
                // Each word lights as it's sung, by the source's own word timings.
                let mut spans = div().flex().flex_wrap();
                for word in &line.words {
                    let span = word.end.saturating_sub(word.at).max(Duration::from_millis(60));
                    let lit_part = (now.saturating_sub(word.at).as_secs_f32() / span.as_secs_f32()).clamp(0.0, 1.0);
                    let lit_part = if now < word.at { 0.0 } else { lit_part };
                    spans = spans.child(
                        div()
                            .when(word.gap, |d| d.mr(px(text_size * 0.28)))
                            .text_color(gpui::hsla(0.0, 0.0, 1.0, 0.35 + 0.65 * lit_part))
                            .child(word.text.clone()),
                    );
                }
                row.child(spans)
            } else if look == Look::Karaoke && lit && !line.text.is_empty() {
                // Whole-line timings only: each word lights across its share of the line's time,
                // by length. Japanese and Chinese, without spaces, go character by character.
                let end = lines.get(i + 1).map_or(at + Duration::from_secs(5), |next| next.at);
                let span = end.saturating_sub(at).max(Duration::from_millis(800)).mul_f32(0.9);
                let progress = (now.saturating_sub(at).as_secs_f32() / span.as_secs_f32()).clamp(0.0, 1.0);
                let mut units: Vec<(String, bool)> = Vec::new();
                for word in shown.split_whitespace() {
                    if word.chars().any(|c| (c as u32) >= 0x2E80) {
                        let chars: Vec<char> = word.chars().collect();
                        units.extend(chars.iter().enumerate().map(|(n, c)| (c.to_string(), n + 1 == chars.len())));
                    } else {
                        units.push((word.to_string(), true));
                    }
                }
                let total: usize = units.iter().map(|(w, _)| w.chars().count()).sum::<usize>().max(1);
                let mut start = 0usize;
                let mut spans = div().flex().flex_wrap();
                for (word, gap) in units {
                    let len = word.chars().count();
                    let from = start as f32 / total as f32;
                    let share = len as f32 / total as f32;
                    start += len;
                    let lit_part = ((progress - from) / share.max(0.0001)).clamp(0.0, 1.0);
                    spans = spans.child(
                        div()
                            .when(gap, |d| d.mr(px(text_size * 0.28)))
                            .text_color(gpui::hsla(0.0, 0.0, 1.0, 0.35 + 0.65 * lit_part))
                            .child(word),
                    );
                }
                row.child(spans)
            } else {
                row.child(text.to_owned())
            };
            let row = row.children(secondary.map(|text| extras_under(text, text_size, centred)));
            let row = match opacity {
                Some(f) => f.apply(row).into_any_element(),
                None => row.into_any_element(),
            };
            // The edge fade wraps the line, so it multiplies with the line's own dimming.
            column = column.child(div().opacity(edge_fade(i)).child(row));
        }
        if easing {
            window.request_animation_frame();
        }
        let layout = motion.layout.clone();
        let column = column.on_children_prepainted(move |bounds, window, _| {
            if bounds.len() != visible.len() {
                return;
            }
            let first = bounds.first().map_or(0.0, |b| f32::from(b.origin.y));
            let mut layout = layout.borrow_mut();
            layout.metrics = Some(metrics);
            layout.update(
                visible.clone(),
                bounds
                    .iter()
                    .map(|b| (origin + (f32::from(b.origin.y) - first), f32::from(b.size.height))),
            );
            if measure {
                window.request_animation_frame();
            }
        });
        let viewport_cell = motion.viewport.clone();
        div()
            .size_full()
            .overflow_hidden()
            .on_children_prepainted(move |bounds, _, _| {
                if let Some(b) = bounds.first() {
                    viewport_cell.set(f32::from(b.size.height));
                }
            })
            .child(div().size_full().overflow_hidden().child(scroll.apply(column).top(px(scrolled + origin))))
            .into_any_element()
    }

    /// The sung line on its own, for the layouts that show lyrics as a subtitle.
    pub(crate) fn subtitle_line(&mut self, style: &LyricStyle, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let note = |text: &'static str| {
            div().size_full().flex().items_center().justify_center().text_size(px(13.0)).text_color(rgba(TERTIARY)).child(text).into_any_element()
        };
        match &self.lyrics {
            Lyrics::Ready(lines) => {
                if !self.lyrics_synced { return self.plain_lyrics(style, lines); }
                let lines = lines.clone();
                self.single_line(style, &lines, window, cx)
            }
            Lyrics::Loading => note(t("Finding lyrics…")),
            _ => note(""),
        }
    }

    /// Lyrics without timings (YouTube Music's own text): every line plain, scrolled by hand.
    fn plain_lyrics(&self, style: &LyricStyle, lines: &[lyrics::Line]) -> AnyElement {
        let text = style.text * self.lyric_style.scale() * 0.8;
        let mut column = div().flex().flex_col().gap(px(style.gap * self.lyric_style.spacing() * 0.7)).px(px(style.pad)).pb(px(40.0));
        column = column.child(
            div()
                .text_size(px(12.0))
                .text_color(rgba(TERTIARY))
                .child(tf("Lyrics from {} · not time-synced", &[&self.lyrics_source])),
        );
        for (i, line) in lines.iter().enumerate() {
            let (shown, secondary) = self.displayed_lyric(self.lyric_language, &line.text, i);
            column = column.child(
                div()
                    .flex()
                    .flex_col()
                    .font_family(self.lyric_style.font())
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_size(px(text))
                    .when(self.lyric_style.centered(false), |d| d.text_center())
                    .line_height(px(text * 1.3))
                    .text_color(rgba(0xffffffd9))
                    .child(shown.to_owned())
                    .children(secondary.map(|line| extras_under(line, text, false))),
            );
        }
        div().id("plain-lyrics").size_full().overflow_y_scroll().child(column).into_any_element()
    }

    /// The single-line look: the sung line large in the middle, rising in as it changes,
    /// with the next one waiting small underneath.
    pub(crate) fn single_line(&mut self, style: &LyricStyle, lines: &[lyrics::Line], window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let active = self.sung_line();
        let current = active.map(|i| self.displayed_lyric(self.lyric_language, &lines[i].text, i));
        let main = current.map(|(text, _)| text).filter(|text| !text.is_empty()).unwrap_or("♪").to_owned();
        let secondary = current.and_then(|(_, reading)| reading).map(str::to_owned);
        let next_index = active.map_or(0, |i| i + 1);
        let upcoming = lines.get(next_index)
            .map(|line| self.displayed_lyric(self.lyric_language, &line.text, next_index).0)
            .filter(|text| !text.is_empty())
            .map(str::to_owned);
        let spring = self.spring;
        let motion = &mut self.lyric_motion;
        if motion.single_line != active {
            motion.single_line = active;
            motion.single = MotionState::default();
        }
        let frame = motion.single.frame(
            Motion::new(Target::default().y(0.0).opacity(1.0))
                .initial(if self.reduced_motion {
                    Target::default().y(0.).opacity(1.)
                } else {
                    Target::default().y(18.).opacity(0.)
                })
                .transition(Transition::Spring(spring)),
            window,
            cx,
        );
        let compact = style.gap == 0. && style.text <= 24.;
        let mut big = style.text * self.lyric_style.scale() * 1.35;
        if compact {
            big = big.min(if style.text <= 16. { 19. } else { 27. });
            if main.chars().count() > 40 {
                big *= 0.85;
            }
        }
        let at = active.map(|i| lines[i].at);
        div()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(if compact { 4. } else { big * 0.44 }))
            .px(px(if compact { 8. } else { 32.0 }))
            .text_center()
            .child(
                frame.apply(
                    div()
                        .id("single-line")
                        .cursor_pointer()
                        .font_family(self.lyric_style.font())
                        .font_weight(FontWeight::BOLD)
                        .flex()
                        .flex_col()
                        .items_center()
                        .text_size(px(big))
                        .line_height(px(big * 1.25))
                        .child(div().when(compact, |d| d.line_clamp(2)).child(main))
                        .children(
                            secondary
                                .as_deref()
                                .map(|line| extras_under(line, big, true).when(compact, |d| d.line_clamp(2))),
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(at) = at.filter(|_| this.length > Duration::ZERO) {
                                this.seek_to(this.lyric_position(at));
                            }
                            cx.notify();
                        })),
                ),
            )
            .when_some(upcoming.filter(|_| !compact || secondary.is_none()), |d, next| {
                d.child(
                    div()
                        .font_family(self.lyric_style.font())
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_size(px((style.text * 0.62).max(11.)))
                        .when(compact, |d| d.truncate().max_w_full())
                        .text_color(rgba(TERTIARY))
                        .child(next),
                )
            })
            .into_any_element()
    }

    /// "Aa" in the side panel's header: opens the look menu below it.
    pub(crate) fn look_button(&self, cx: &mut Context<Self>) -> AnyElement {
        let open = self.player_menu == Some(PlayerMenu::Panel);
        let id = "look-panel";
        div()
            .relative()
            .child(
                div()
                    .id(id)
                    .size(px(30.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(8.0))
                    .cursor_pointer()
                    .font_family(self.lyric_style.font())
                    .text_size(px(14.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(if open { rgb(0xffffff) } else { rgba(SECONDARY) })
                    .when(open, |d| d.bg(rgba(SUBTLE_STRONG)))
                    .hover(|s| s.bg(rgba(SUBTLE_STRONG)).text_color(rgb(0xffffff)))
                    .child("Aa")
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.toggle_menu(PlayerMenu::Panel, cx);
                    })),
            )
            .when(open, |d| d.child(deferred(div().absolute().top(px(36.0)).right_0().child(self.look_menu_card(cx))).with_priority(1)))
            .into_any_element()
    }

    /// The look menu: six looks with a line each, then a small switch for blur.
    fn lyric_lookup_allowed(&self) -> bool {
        self.current().is_some_and(|tr| !local::is_local(&tr.video_id) || self.local_lyrics)
    }

    pub(crate) fn look_menu_card(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let card = div()
            .id("look-menu")
            .w(px(310.))
            .max_h(px(if self.player_menu == Some(PlayerMenu::Lyrics) { 510. } else { 400. }))
            .overflow_y_scroll()
            .p(px(6.0))
            .gap(px(2.0))
            .rounded(px(12.0))
            .bg(rgb(0x222225))
            .border_1()
            .border_color(rgba(STROKE))
            .shadow_lg()
            .occlude()
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                this.dismiss_player_menu();
                cx.notify();
            }))
            .when(self.current().is_some(), |d| {
                d.child(
                    div()
                        .flex()
                        .items_center()
                        .flex_wrap()
                        .p_1()
                        .gap_1()
                        .when(self.lyric_lookup_allowed(), |d| {
                            d.child(
                                library_page::button("lyrics-find-song", "\u{E721}", t("Find lyrics"), false)
                                    .on_click(cx.listener(|app, _, win, cx| app.open_lyric_search(win, cx))),
                            )
                        })
                        .when(matches!(self.lyrics, Lyrics::Ready(_)), |d| {
                            d.child(
                                library_page::button("lyrics-sync-song", "\u{E823}", t("Sync lyrics"), false)
                                    .on_click(cx.listener(|app, _, _, cx| app.open_timing(cx))),
                            )
                        }),
                )
            })
            .child(
                div()
                    .px(px(10.0))
                    .pt(px(6.0))
                    .pb(px(4.0))
                    .text_size(px(11.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgba(TERTIARY))
                    .child(t("LYRIC STYLE")),
            );
        let chip = |id: (&'static str, usize), width: f32, label: &'static str, selected: bool| {
            crate::controls::control(div().id(id), label)
                .aria_selected(selected)
                .h(px(32.))
                .w(px(width))
                .rounded(px(7.))
                .cursor_pointer()
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(12.))
                .bg(if selected { rgba(accent_wash(0x32)) } else { rgba(SUBTLE) })
                .border_1()
                .border_color(if selected { rgb(accent()) } else { rgba(0xffffff10) })
                .hover(|s| s.bg(rgba(SUBTLE_STRONG)))
                .child(label)
        };
        let looks = div()
            .w_full()
            .flex()
            .flex_wrap()
            .gap(px(4.))
            .children(Look::ALL.into_iter().enumerate().map(|(n, look)| {
                chip(("look", n), 95., look.name(), self.look == look).on_click(cx.listener(move |app, _, _, cx| {
                    app.look = look;
                    settings::set("lyric_look", look.key());
                    app.lyric_motion.scroll = MotionState::default();
                    cx.notify();
                }))
            }));
        let languages = div()
            .w_full()
            .flex()
            .flex_wrap()
            .gap(px(4.))
            .children(LyricLanguage::ALL.into_iter().enumerate().map(|(n, mode)| {
                chip(("look-language", n), 145., mode.label(), self.lyric_language == mode)
                    .on_click(cx.listener(move |app, _, _, cx| app.set_lyric_language(mode, cx)))
            }));
        let card = card.child(looks).child(
            div()
                .px_2()
                .pt_1()
                .text_size(px(11.))
                .text_color(rgba(TERTIARY))
                .child(self.look.hint()),
        );
        // Small switches: the knob slides right and the track lights when on.
        let switch_row = |id: &'static str, label: &'static str, on: bool, dimmed: bool| {
            div()
                .id(id)
                .h(px(34.0))
                .px(px(10.0))
                .flex()
                .items_center()
                .justify_between()
                .rounded(px(8.0))
                .cursor_pointer()
                .hover(|s| s.bg(rgba(SUBTLE)))
                .when(dimmed, |d| d.opacity(0.4))
                .child(div().text_size(px(13.0)).text_color(rgba(0xffffffcc)).child(label))
                .child(
                    div()
                        .w(px(30.0))
                        .h(px(18.0))
                        .p(px(2.0))
                        .flex()
                        .items_center()
                        .rounded_full()
                        .map(|d| if on { d.justify_end().bg(rgb(accent())) } else { d.justify_start().bg(rgba(0xffffff33)) })
                        .child(div().size(px(14.0)).rounded_full().bg(if on { rgb(on_accent()) } else { rgb(0xffffff) })),
                )
        };
        // Full screen has its own language button.
        let footnote = self.lyric_language_note();
        // Every version of the lyrics found, to pick another when the shown one is off.
        let mut sources = div().flex().flex_col().gap(px(1.0));
        for (n, found) in self.lyric_options.iter().enumerate() {
            let selected = found.source == self.lyrics_source.as_ref();
            let kind = if found.lines.iter().any(|l| !l.words.is_empty()) {
                t("Word by word")
            } else if found.synced {
                t("Synced")
            } else {
                t("Not synced")
            };
            sources = sources.child(
                div()
                    .id(("lyric-source", n))
                    .h(px(34.0))
                    .px(px(10.0))
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .rounded(px(8.0))
                    .cursor_pointer()
                    .text_size(px(13.0))
                    .text_color(if selected { rgb(0xffffff) } else { rgba(0xffffffcc) })
                    .when(selected, |d| d.bg(rgba(SUBTLE)).font_weight(FontWeight::SEMIBOLD))
                    .hover(|s| s.bg(rgba(SUBTLE)))
                    .child(div().flex_1().child(found.source))
                    .child(div().text_size(px(11.0)).font_weight(FontWeight::NORMAL).text_color(rgba(TERTIARY)).child(kind))
                    .child(div().size(px(6.0)).rounded_full().when(selected, |d| d.bg(rgb(accent()))))
                    .on_click(cx.listener(move |this, _, _, cx| this.pick_lyrics(n, cx))),
            );
        }
        let has_sources = !self.lyric_options.is_empty();
        card.child(div().my(px(4.0)).mx(px(6.0)).h(px(1.0)).bg(rgba(STROKE)))
            .child(
                switch_row("look-blur", t("Blur other lines"), self.blur_lyrics, !self.look.blurs()).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.blur_lyrics = !this.blur_lyrics;
                        settings::set("blur_lyrics", if this.blur_lyrics { "1" } else { "0" });
                        cx.notify();
                    },
                )),
            )
            .when(self.player_menu == Some(PlayerMenu::Panel), |d| {
                d.child(div().px_2().py_1().font_weight(FontWeight::SEMIBOLD)
                    .text_size(px(11.)).text_color(rgba(TERTIARY)).child(t("LANGUAGE")))
                    .child(languages)
                    .when_some(footnote, |d, note| {
                        d.child(div().px_2().pt_1().text_size(px(11.)).text_color(rgba(TERTIARY)).child(note))
                    })
            })
            .when(self.current().is_some(), |d| {
                d.child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap_1()
                        .mt_2()
                        .child(
                            library_page::button("look-import", "\u{E8E5}", t("Open file"), false)
                                .on_click(cx.listener(|app, _, _, cx| app.import_lyrics(cx))),
                        )
                        .child(
                            library_page::button(
                                "look-retry",
                                "\u{E72C}",
                                t(if self.lyric_tools.busy { "Finding lyrics…" } else { "Try again" }),
                                false,
                            )
                            .on_click(cx.listener(|app, _, _, cx| app.retry_lyrics(cx))),
                        )
                        .when(self.sung_line().is_some(), |d| {
                            d.child(
                                library_page::button("look-copy", "\u{E8C8}", t("Copy line"), false).on_click(cx.listener(
                                    |app, _, _, cx| {
                                        if let (Some(i), Lyrics::Ready(lines)) = (app.sung_line(), &app.lyrics) {
                                            if let Some(line) = lines.get(i) {
                                                cx.write_to_clipboard(gpui::ClipboardItem::new_string(line.text.clone()));
                                                app.note(t("Line copied"), cx);
                                            }
                                        }
                                    },
                                )),
                            )
                        }),
                )
            })
            .when(has_sources, |d| {
                d.child(div().my(px(4.0)).mx(px(6.0)).h(px(1.0)).bg(rgba(STROKE)))
                    .child(
                        div()
                            .px(px(10.0))
                            .pt(px(6.0))
                            .pb(px(4.0))
                            .text_size(px(11.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgba(TERTIARY))
                            .child(t("LYRICS SOURCE")),
                    )
                    .child(sources)
            })
            // Timing: when the lyrics run ahead or behind, nudge them (kept for this song).
            .when(self.lyrics_synced && matches!(self.lyrics, Lyrics::Ready(_)), |d| {
                let nudge = |id: &'static str, glyph: &'static str, by: i64| {
                    div()
                        .id(id)
                        .size(px(26.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(6.0))
                        .cursor_pointer()
                        .font_family(icon_font())
                        .text_size(px(10.0))
                        .hover(|s| s.bg(rgba(SUBTLE)))
                        .child(glyph)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.nudge_lyrics(by);
                            cx.notify();
                        }))
                };
                d.child(div().my(px(4.0)).mx(px(6.0)).h(px(1.0)).bg(rgba(STROKE))).child(
                    div()
                        .h(px(34.0))
                        .px(px(10.0))
                        .flex()
                        .items_center()
                        .gap(px(4.0))
                        .text_size(px(13.0))
                        .child(div().flex_1().child(t("Timing")))
                        .child(nudge("timing-minus", "\u{E738}", -100))
                        .child(
                            div()
                                .w(px(54.0))
                                .text_center()
                                .text_size(px(12.0))
                                .text_color(rgba(SECONDARY))
                                .child(format!("{:+.2} s", self.lyric_offset as f32 / 1000.0)),
                        )
                        .child(nudge("timing-plus", "\u{E710}", 100)),
                )
            })
    }
}

fn extra_at(extras: Option<&[Option<String>]>, index: usize) -> Option<&str> {
    extras?.get(index)?.as_deref()
}

fn extras_under(text: &str, size: f32, centred: bool) -> gpui::Div {
    div()
        .text_size(px(size * 0.56))
        .line_height(px(size * 0.56 * 1.3))
        .font_weight(FontWeight::MEDIUM)
        .text_color(rgba(0xffffffcc))
        .when(centred, |d| d.text_center())
        .child(text.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offline_and_automatic_queries_prefer_a_local_lrc() {
        let file = std::env::temp_dir().join(format!(
            "naby-sidecar-{}-{}.lrc",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let mut bytes = vec![0xff, 0xfe];
        bytes.extend(
            "[00:01.25]First line\n[00:05.00]Second line"
                .encode_utf16()
                .flat_map(u16::to_le_bytes),
        );
        std::fs::write(&file, bytes).unwrap();
        let id = format!("file:{}", file.with_extension("flac").display());
        let automatic = sidecar(&id, Lookup::Auto, true);
        let offline = sidecar(&id, Lookup::Retry, false);
        let manual = sidecar(&id, Lookup::Correct, true);
        std::fs::remove_file(file).unwrap();
        assert_eq!(automatic.unwrap().lines[0].at, Duration::from_millis(1250));
        assert!(offline.unwrap().synced);
        assert!(manual.is_none());
    }

    #[test]
    fn displays_the_same_reading_across_lyric_views() {
        let original = "같이 걸어요";
        let reading = Some("Gachi georeoyo");
        assert_eq!(LyricLanguage::LatinBelow.display(original, reading), (original, reading));
        assert_eq!(LyricLanguage::LatinOnly.display(original, reading), ("Gachi georeoyo", None));
        assert_eq!(LyricLanguage::LatinOnly.display("Hello", None), ("Hello", None));
        assert_eq!(LyricLanguage::LatinBelow.display("Hello", Some("Hello")), ("Hello", None));
        assert_eq!(LyricLanguage::English.display(original, Some("Let's walk together")), (original, Some("Let's walk together")));
        assert!(LyricLanguage::ALL.into_iter().all(|mode| LyricLanguage::from_key(mode.key()) == mode));
    }
}
