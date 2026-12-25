//! The full-screen player: its layouts and backgrounds, the rail at the right edge, its
//! volume pop-out, and opening and closing it.

use super::*;

impl NabyTune {
    /// Opens the full-screen player, or starts it sliding away (it's gone once it has).
    pub(crate) fn set_full_screen(&mut self, open: bool) {
        if !open {
            if self.full_screen && self.stage_closing.is_none() {
                self.stage_closing = Some(Instant::now());
                self.stage_close_drawn = false;
                self.player_menu = None;
            }
            return;
        }
        if !self.full_screen || self.stage_closing.is_some() {
            self.stage_motion = MotionState::default();
            self.stage_cover_motion = MotionState::default();
        }
        self.stage_closing = None;
        if !self.full_screen {
            self.full_screen = true;
            self.player_menu = None;
            // One lyric column at a time: its scroll and measurements are shared.
            self.lyric_motion.scroll = MotionState::default();
        }
    }

    /// The full-screen player is up and staying (not on its way out).
    pub(crate) fn stage_open(&self) -> bool {
        self.full_screen && self.stage_closing.is_none()
    }

    pub(crate) fn dismiss_player_menu(&mut self) {
        self.dismissed_menu = self.player_menu.take().map(|which| (which, Instant::now()));
    }

    pub(crate) fn toggle_menu(&mut self, which: PlayerMenu, cx: &mut Context<Self>) {
        // A mouse-down on the active icon already dismissed its popup. Other
        // buttons should react immediately, even when switching very quickly.
        let dismissed = self
            .dismissed_menu
            .take()
            .is_some_and(|(old, at)| old == which && at.elapsed() < Duration::from_millis(250));
        self.player_menu = (!dismissed && self.player_menu != Some(which)).then_some(which);
        cx.notify();
    }

    fn stage_controls(&self, height: f32, cx: &mut Context<Self>) -> AnyElement {
        let button = |id: &'static str, kind: PlayerMenu, glyph: &'static str, label: &'static str, cx: &mut Context<Self>| {
            let active = self.player_menu == Some(kind);
            controls::icon_control(div().id(id), label)
                .aria_selected(active)
                .size(px(38.))
                .flex()
                .items_center()
                .justify_center()
                .rounded_full()
                .cursor_pointer()
                .text_color(rgba(0xffffffce))
                .hover(|d| d.bg(rgba(0xffffff1c)).text_color(rgb(0xffffff)))
                .when(active, |d| d.bg(rgba(0xffffff30)).text_color(rgb(0xffffff)))
                .child(icon(glyph, 16.))
                .on_click(cx.listener(move |app, _, _, cx| app.toggle_menu(kind, cx)))
        };
        let popup = match self.player_menu {
            Some(PlayerMenu::Volume) => Some(self.stage_volume(cx)),
            Some(PlayerMenu::View) => Some(self.layout_menu_card(cx).into_any_element()),
            Some(PlayerMenu::Language) => Some(self.language_popover(cx)),
            Some(PlayerMenu::Lyrics) => Some(self.look_menu_card(cx).into_any_element()),
            _ => None,
        };
        let half = height * 0.5;
        div()
            .absolute()
            .top(px(half - 90.))
            .right(px(14.))
            .w(px(38.))
            .h(px(180.))
            .flex()
            .flex_col()
            .items_center()
            .justify_between()
            .child(
                button("s-volume", PlayerMenu::Volume, volume_glyph(self.muted, self.volume), "Volume", cx)
                    .on_scroll_wheel(cx.listener(|app, e: &gpui::ScrollWheelEvent, _, cx| app.volume_wheel(e, cx))),
            )
            .child(button("stage-layout", PlayerMenu::View, "\u{F0E2}", "View", cx))
            .child(div().h(px(1.)).w(px(16.)).bg(rgba(0xffffff40)))
            .child(button("stage-language", PlayerMenu::Language, "\u{E775}", "Lyric language", cx))
            .child(button("stage-lyrics", PlayerMenu::Lyrics, "\u{E8D2}", "Lyric style and timing", cx))
            .when_some(popup, |d, content| {
                let offset = match self.player_menu {
                    Some(PlayerMenu::Volume) => -71.,
                    Some(PlayerMenu::Language) => half - 70.,
                    _ => 0.,
                };
                d.child(
                    deferred(
                        div()
                            .absolute()
                            .right(px(50.))
                            .top(px(90. - half + offset))
                            .h(px(height))
                            .flex()
                            .flex_col()
                            .when(self.player_menu != Some(PlayerMenu::Language), |d| d.justify_center())
                            .child(content),
                    )
                    .with_priority(2),
                )
            })
            .into_any_element()
    }

    fn language_popover(&self, cx: &mut Context<Self>) -> AnyElement {
        div()
            .id("language-menu")
            .max_h(px(302.))
            .overflow_y_scroll()
            .w(px(238.))
            .p(px(6.))
            .rounded(px(12.))
            .bg(rgb(0x222225))
            .border_1()
            .border_color(rgba(STROKE))
            .shadow_lg()
            .occlude()
            .on_mouse_down_out(cx.listener(|app, _, _, cx| {
                app.dismiss_player_menu();
                cx.notify();
            }))
            .child(
                div()
                    .px_3()
                    .py_2()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_size(px(12.))
                    .text_color(rgba(SECONDARY))
                    .child(t("Lyric language")),
            )
            .children(lyrics_view::LyricLanguage::ALL.into_iter().enumerate().map(|(id, mode)| {
                let active = self.lyric_language == mode;
                controls::control(div().id(("stage-lang", id)), mode.label())
                    .aria_selected(active)
                    .flex()
                    .items_center()
                    .justify_between()
                    .h(px(37.))
                    .px_3()
                    .rounded_md()
                    .cursor_pointer()
                    .text_size(px(14.))
                    .when(active, |d| d.bg(rgba(SUBTLE_STRONG)).font_weight(FontWeight::SEMIBOLD))
                    .hover(|d| d.bg(rgba(0xffffff19)))
                    .child(mode.label())
                    .when(active, |d| d.child(icon("\u{E73E}", 14.)))
                    .on_click(cx.listener(move |app, _, _, cx| {
                        app.player_menu = None;
                        app.set_lyric_language(mode, cx);
                    }))
            }))
            .when_some(self.lyric_language_note(), |d, note| {
                d.child(div().px_3().py_2().text_size(px(12.)).text_color(rgba(SECONDARY)).child(note))
            })
            .into_any_element()
    }

    fn volume_wheel(&mut self, event: &gpui::ScrollWheelEvent, cx: &mut Context<Self>) {
        let dy = f32::from(event.delta.pixel_delta(px(20.)).y);
        if dy != 0. {
            self.set_volume(self.volume + if dy > 0. { 0.05 } else { -0.05 });
            cx.notify();
        }
    }

    fn stage_volume(&self, cx: &mut Context<Self>) -> AnyElement {
        let level = if self.muted { 0 } else { (self.volume * 100.0).round() as u32 };
        div()
            .id("stage-volume-pop")
            .h(px(44.0))
            .w(px(184.))
            .pl(px(6.0))
            .pr(px(14.0))
            .flex()
            .items_center()
            .gap(px(10.0))
            .rounded_full()
            .bg(rgba(GLASS))
            .backdrop_blur(px(24.0))
            .border_1()
            .border_color(rgba(STROKE))
            .shadow_lg()
            .occlude()
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                this.dismiss_player_menu();
                cx.notify();
            }))
            .on_scroll_wheel(cx.listener(|this, event: &gpui::ScrollWheelEvent, _, cx| this.volume_wheel(event, cx)))
            .child(
                action("s-mute", volume_glyph(self.muted, self.volume), self.muted).on_click(cx.listener(|this, _, _, cx| {
                    this.muted = !this.muted;
                    this.audio.mute(this.muted);
                    cx.notify();
                })),
            )
            .child(self.volume_slider(true, cx))
            .child(
                div()
                    .w(px(28.0))
                    .text_size(px(12.0))
                    .text_color(rgba(SECONDARY))
                    .child(format!("{level}")),
            )
            .into_any_element()
    }

    pub(crate) fn fluid_running(&self) -> bool {
        self.stage_open()
            && self.stage_backdrop == StageBackdrop::Fluid
            && self.stage_layout != StageLayout::Bleed
            && self.stage_art.is_some()
            && self.playing
            && !self.loading
            && !self.reduced_motion
    }

    /// The full-screen player's background, as chosen (the full-bleed layout always shows
    /// the cover itself).
    pub(crate) fn stage_backdrop(&mut self, layout: StageLayout, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let fill = |image: Arc<RenderImage>| {
            div()
                .absolute()
                .inset_0()
                .child(img(image).object_fit(ObjectFit::Cover).size_full())
        };
        let mode = if layout == StageLayout::Bleed {
            StageBackdrop::Cover
        } else {
            self.stage_backdrop
        };
        let mut back = div().absolute().inset_0().bg(rgb(0x0b0b0b));
        match mode {
            StageBackdrop::Ambient => {
                if let Some(previous) = self.previous_ambient.clone() {
                    back = back.child(fill(previous));
                }
                if let Some(current) = self.ambient.clone() {
                    back = back.child(fill(current));
                }
                back = back.child(div().absolute().inset_0().bg(rgba(0x0000_0026)));
            }
            StageBackdrop::SoftCover => {
                if let Some(art) = &self.stage_art {
                    back = back.child(fill(art.soft.clone()));
                }
                back = back.child(div().absolute().inset_0().bg(rgba(0x0000_0033)));
            }
            StageBackdrop::Cover => {
                let image = if self.cover_sharp {
                    self.cover_large.clone()
                } else {
                    self.stage_art.as_ref().map(|art| art.soft.clone()).or_else(|| self.ambient.clone())
                };
                if let Some(cover) = image {
                    back = back.child(fill(cover));
                }
                // Darker towards the bottom and the left, where the text sits.
                back = back
                    .child(div().absolute().inset_0().bg(rgba(0x0000_0059)))
                    .child(div().absolute().inset_0().bg(gpui::linear_gradient(
                        180.0,
                        gpui::linear_color_stop(gpui::hsla(0.0, 0.0, 0.0, 0.0), 0.35),
                        gpui::linear_color_stop(gpui::hsla(0.0, 0.0, 0.0, 0.85), 1.0),
                    )))
                    .child(div().absolute().inset_0().bg(gpui::linear_gradient(
                        90.0,
                        gpui::linear_color_stop(gpui::hsla(0.0, 0.0, 0.0, 0.55), 0.0),
                        gpui::linear_color_stop(gpui::hsla(0.0, 0.0, 0.0, 0.0), 0.6),
                    )));
            }
            StageBackdrop::Dark => {}
            StageBackdrop::Fluid => {
                if let Some(art) = &self.stage_art {
                    let moving = self.fluid_running() && controls::is_visible(self.hwnd);
                    if let Some(old) = self.fluid.update(&art.soft, moving, Instant::now()) {
                        cx.drop_image(old, Some(window));
                    }
                    if let Some(image) = self.fluid.image() {
                        back = back.child(fill(image));
                    }
                }
            }
        }
        back.into_any_element()
    }

    /// Cover, title and artist, seek line and transport, stacked to `width`.
    pub(crate) fn stage_info(
        &mut self,
        track: &Track,
        cover: Option<gpui_ce_motion::Frame>,
        width: f32,
        centred: bool,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let transport = self.transport(true, cx);
        let seek = self.seek_line("stage-seek", self.stage_seek.clone(), (width - 96.0).max(160.0), cx);
        let title_size = (width * 0.07).clamp(22.0, 32.0);
        let mut column = div()
            .w(px(width))
            .flex_none()
            .flex()
            .flex_col()
            .gap_4()
            .when(centred, |d| d.items_center());
        if let Some(frame) = cover {
            column = column.child(
                frame.apply(
                    self.cover_art(self.cover_large.clone(), width, (width * 0.035).max(10.0))
                        .shadow_lg(),
                ),
            );
        }
        column
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .when(centred, |d| d.items_center().text_center())
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .items_center()
                            .gap_3()
                            .when(centred, |d| d.justify_center())
                            .child(
                                div()
                                    .min_w_0()
                                    .font_family(display_font())
                                    .text_size(px(title_size))
                                    .font_weight(FontWeight::BOLD)
                                    .truncate()
                                    .child(track.title.clone()),
                            )
                            .child(self.heart_button("stage-heart", (title_size * 0.55).clamp(14.0, 18.0), cx)),
                    )
                    .child(
                        div().max_w_full().flex().when(centred, |d| d.justify_center()).child(
                            self.artist_link("stage-artist", track, title_size * 0.6, cx)
                                .text_color(rgba(0xffffffb3)),
                        ),
                    ),
            )
            .child(seek)
            .child(div().w_full().flex().justify_center().child(transport))
    }

    /// The whole window for the song, in the chosen layout over the chosen background.
    /// Every size follows the window, so a maximised window fills out rather than leaving
    /// a small player in one corner.
    /// The second value tells the root when the stage fully covers the page.
    pub(crate) fn stage(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<(AnyElement, bool)> {
        if !self.full_screen {
            return None;
        }
        // On its way out: down and away, quicker at the end, the page showing through.
        const CLOSE: Duration = Duration::from_millis(320);
        if self.stage_closing.is_some() && !self.stage_close_drawn {
            self.stage_close_drawn = true;
            self.stage_closing = Some(Instant::now());
        }
        let leaving = match self.stage_closing {
            Some(at) if self.reduced_motion || at.elapsed() >= CLOSE => {
                self.stage_closing = None;
                self.full_screen = false;
                self.lyric_motion.scroll = MotionState::default();
                return None;
            }
            Some(at) => {
                window.request_animation_frame();
                let k = at.elapsed().as_secs_f32() / CLOSE.as_secs_f32();
                // Ease in: it lets go at once, then gathers speed.
                Some(k * k)
            }
            None => None,
        };
        let Some(track) = self.current().cloned() else {
            self.full_screen = false;
            self.stage_closing = None;
            return None;
        };
        let enter = self.stage_motion.frame(
            Motion::new(Target::default().y(0.0).opacity(1.0))
                .initial(if self.reduced_motion {
                    Target::default().y(0.).opacity(1.)
                } else {
                    Target::default().y(28.0).opacity(0.0)
                })
                .transition(Transition::Spring(self.spring)),
            window,
            cx,
        );
        let cover_frame = self.stage_cover_motion.frame(
            Motion::new(Target::default().y(0.0).opacity(1.0))
                .initial(if self.reduced_motion {
                    Target::default().y(0.).opacity(1.)
                } else {
                    Target::default().y(18.0).opacity(0.0)
                })
                .transition(Transition::Spring(self.spring)),
            window,
            cx,
        );
        let viewport = window.viewport_size();
        let (vw, vh) = (f32::from(viewport.width), f32::from(viewport.height));
        let area = (vh - 52.0 - 40.0).max(240.0);
        let rail = self.stage_controls(vh, cx);
        let layout = self.stage_layout;
        let backdrop = self.stage_backdrop(layout, window, cx);

        let caption = |id: &'static str, glyph: &'static str, area: WindowControlArea, close: bool| {
            div()
                .id(id)
                .w(px(46.0))
                .h(px(32.0))
                .flex()
                .items_center()
                .justify_center()
                .font_family(icon_font())
                .text_size(px(10.0))
                .window_control_area(area)
                .hover(move |s| if close { s.bg(rgb(0xc42b1c)) } else { s.bg(rgba(SUBTLE_STRONG)) })
                .child(glyph)
        };
        // The name, quietly, over the middle: a plain "Naby" and a serif italic "Tune", half-lit,
        // part of the strip the window is dragged by. Words only: no mark.
        let wordmark = div()
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .h(px(52.0))
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .id("stage-wordmark")
                    .h(px(32.0))
                    .px_3()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .opacity(0.62)
                    .window_control_area(WindowControlArea::Drag)
                    .when(cfg!(target_os = "macos"), |d| {
                        d.on_mouse_down(gpui::MouseButton::Left, |_, window, _| window.start_window_move())
                    })
                    .child(
                        div()
                            .flex()
                            .items_baseline()
                            .text_size(px(15.0))
                            .child(div().font_family(display_font()).font_weight(FontWeight::SEMIBOLD).child("Naby"))
                            .child(
                                div()
                                    .font_family("Georgia")
                                    .italic()
                                    .text_size(px(16.0))
                                    .text_color(rgba(0xffffffd9))
                                    .child("Tune"),
                            ),
                    ),
            );
        let top = div()
            .relative()
            .flex()
            .items_center()
            .h(px(52.0))
            .pl(px(if cfg!(target_os = "macos") { 86.0 } else { 12.0 }))
            .child(wordmark)
            .child(action("stage-close", "\u{E70D}", false).on_click(cx.listener(|this, _, _, cx| {
                this.set_full_screen(false);
                cx.notify();
            })))
            .child(
                div()
                    .id("stage-drag")
                    .flex_1()
                    .h_full()
                    .window_control_area(WindowControlArea::Drag)
                    .when(cfg!(target_os = "macos"), |d| {
                        d.on_mouse_down(gpui::MouseButton::Left, |_, window, _| window.start_window_move())
                    }),
            )
            .when(!cfg!(target_os = "macos"), |d| {
                d.child(
                    div()
                        .flex()
                        .self_start()
                        .child(caption("s-min", "\u{E921}", WindowControlArea::Min, false))
                        .child(caption("s-max", "\u{E922}", WindowControlArea::Max, false))
                        .child(caption("s-close", "\u{E8BB}", WindowControlArea::Close, true)),
                )
            });

        let lyric_style = |text: f32, anchor: f32| LyricStyle {
            text,
            line_height: text * 1.3,
            gap: text * 0.62,
            pad: 8.0,
            anchor,
            blur_step: 1.3,
            blur_max: 4.5,
        };
        let subtitle = LyricStyle {
            text: 19.0,
            line_height: 26.0,
            gap: 0.0,
            pad: 0.0,
            anchor: 0.5,
            blur_step: 0.0,
            blur_max: 0.0,
        };

        let body: AnyElement = match layout {
            // Cover and controls beside the lyrics, the pair centred as one group.
            StageLayout::Side => {
                let size = (area * 0.62).min(vw * 0.3).clamp(240.0, 640.0);
                let gap = (vw * 0.05).clamp(40.0, 110.0);
                let room = ((vw - 128.0).min(1500.0) - size - gap).max(200.0);
                // The lyrics get a column of their own width, sized from the window and the
                // cover, never from the song: the group (cover, gap, column) then sits in the
                // same place for every song, whether its lines are short or long, and the
                // words are the same size throughout.
                let column = room.min(size * 1.45).min(860.0);
                let info = self.stage_info(&track, Some(cover_frame), size, false, cx);
                let lyrics = self.lyric_column(&lyric_style((vh * 0.04).min(column * 0.058).clamp(20.0, 48.0), 0.42), window, cx);
                div()
                    .size_full()
                    .flex()
                    .justify_center()
                    .pl(px(64.0))
                    .pr(px(64.0))
                    .pb(px(40.0))
                    .child(
                        div()
                            .h_full()
                            .flex()
                            .items_center()
                            .gap(px(gap))
                            .child(info)
                            .child(div().w(px(column)).flex_none().h_full().py(px(24.0)).child(lyrics)),
                    )
                    .into_any_element()
            }
            // Everything on one axis: the cover, the title, the sung line as a subtitle, controls.
            StageLayout::Center => {
                let size = (area * 0.5).min(vw * 0.4).min(area - 304.).clamp(180.0, 600.0);
                let cover = cover_frame.apply(self.cover_art(self.cover_large.clone(), size, (size * 0.035).max(10.0)).shadow_lg());
                // The subtitle reads from across the room: a size up from the card's.
                let line = self.subtitle_line(
                    &LyricStyle {
                        text: 24.0,
                        line_height: 32.0,
                        ..subtitle
                    },
                    window,
                    cx,
                );
                let info = self.stage_info(&track, None, size.max(360.0), true, cx);
                div()
                    .size_full()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap_2()
                    .pb(px(22.0))
                    .child(cover)
                    .child(div().w(px((vw * 0.7).min(1000.0))).h(px(104.0)).overflow_hidden().child(line))
                    .child(info)
                    .into_any_element()
            }
            // The cover is the room: a big title bottom-left, the lyrics up the right.
            StageLayout::Bleed => {
                let title = (vh * 0.065).clamp(34.0, 76.0);
                let seek = self.seek_line("stage-seek", self.stage_seek.clone(), (vw * 0.28).clamp(260.0, 520.0), cx);
                let transport = self.transport(true, cx);
                let lyrics_width = vw * 0.42;
                let lyrics = self.lyric_column(
                    &lyric_style((vh * 0.032).min(lyrics_width * 0.06).clamp(20.0, 40.0), 0.45),
                    window,
                    cx,
                );
                div()
                    .size_full()
                    .flex()
                    .gap(px(64.0))
                    .pl(px(64.0))
                    .pr(px(60.0))
                    .pb(px(48.0))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .flex()
                            .flex_col()
                            .justify_end()
                            // Title, seek line and buttons as one centred block: a left-hung
                            // title over a centred row of buttons read as two things.
                            .items_center()
                            .gap_3()
                            .child(
                                div()
                                    .text_center()
                                    .font_family(display_font())
                                    .text_size(px(title))
                                    .line_height(px(title * 1.08))
                                    .font_weight(FontWeight::BLACK)
                                    .line_clamp(6)
                                    .child(track.title.clone()),
                            )
                            .child(
                                div()
                                    .text_center()
                                    .text_size(px(title * 0.36))
                                    .line_clamp(2)
                                    .text_color(rgba(0xffffffcc))
                                    .child(track.artist.clone()),
                            )
                            .child(div().pt_3().child(seek))
                            .child(transport),
                    )
                    .child(div().w(px(lyrics_width)).flex_none().h_full().py(px(24.0)).child(lyrics))
                    .into_any_element()
            }
            // The words are the show: lyrics large across the middle, the song small below.
            StageLayout::Lyrics => {
                let lyrics_width = (vw * 0.74).min(1150.0).min(vw - 96.0);
                let lyrics = self.lyric_column(
                    &lyric_style((vh * 0.054).min(lyrics_width * 0.06).clamp(24.0, 66.0), 0.45),
                    window,
                    cx,
                );
                let seek = self.seek_line("stage-seek", self.stage_seek.clone(), (vw * 0.26).clamp(240.0, 480.0), cx);
                let transport = self.transport(true, cx);
                div()
                    .size_full()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .flex_1()
                            .min_h_0()
                            .flex()
                            .justify_center()
                            .child(div().w(px(lyrics_width)).h_full().child(lyrics)),
                    )
                    .child(
                        div()
                            .h(px(108.0))
                            .px(px(48.0))
                            .flex()
                            .items_center()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .items_center()
                                    .gap_3()
                                    .child(self.cover_art(self.cover.clone(), 56.0, 10.0).shadow_md())
                                    .child(
                                        div()
                                            .min_w_0()
                                            .flex()
                                            .flex_col()
                                            .child(
                                                div()
                                                    .text_size(px(15.0))
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .truncate()
                                                    .child(track.title.clone()),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(13.0))
                                                    .text_color(rgba(SECONDARY))
                                                    .truncate()
                                                    .child(track.artist.clone()),
                                            ),
                                    ),
                            )
                            .child(div().flex().flex_col().items_center().gap_1().child(transport).child(seek))
                            .child(div().flex_1()),
                    )
                    .into_any_element()
            }
            StageLayout::Card => {
                let inks = sleeve::Inks::from_cover(self.cover.as_deref());
                let side = (vw * 0.42).min(area * 0.80).clamp(356., 552.);
                let margin = (side * 0.085).max(24.);
                let width = side - 2. * margin;
                let cover = cover_frame.apply(self.cover_art(self.cover_large.clone(), side, 0.));
                let info = self.stage_info(&track, None, width, false, cx);
                let line = self.subtitle_line(
                    &LyricStyle {
                        text: (side * 0.048).clamp(17., 24.),
                        ..subtitle
                    },
                    window,
                    cx,
                );
                let panel = div()
                    .size(px(side))
                    .flex_none()
                    .px(px(margin))
                    .py(px(margin * 0.85))
                    .flex()
                    .flex_col()
                    .justify_center()
                    .bg(rgb(inks.matte))
                    .child(info)
                    .child(div().w_full().h(px(1.)).mt(px(margin * 0.62)).bg(rgba((inks.accent << 8) | 0x40)))
                    .child(
                        div()
                            .w_full()
                            .mt(px(margin * 0.36))
                            .h(px(side * 0.25))
                            .overflow_hidden()
                            .child(line),
                    );
                div()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .pb(px(16.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .rounded(px(9.))
                            .overflow_hidden()
                            .shadow_lg()
                            .child(cover)
                            .child(panel),
                    )
                    .into_any_element()
            }
            StageLayout::Vinyl => {
                let side = (area * 0.69).min(vw * 0.32).clamp(236., 520.);
                let disc = record_sleeve(
                    side,
                    self.cover_large.clone(),
                    self.stage_art.as_ref().map_or(0xc0674b, |a| a.colors[0]),
                );
                let info = self.stage_info(&track, None, (vw * 0.34).clamp(322., 480.), false, cx);
                let words = self.subtitle_line(
                    &LyricStyle {
                        text: (vh * 0.03).clamp(18., 36.),
                        ..subtitle
                    },
                    window,
                    cx,
                );
                div()
                    .size_full()
                    .pb(px(30.))
                    .flex()
                    .flex_col()
                    .justify_center()
                    .items_center()
                    .gap_5()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px((vw * 0.055).min(96.)))
                            .child(cover_frame.apply(disc))
                            .child(info),
                    )
                    .child(
                        div()
                            .w(px((vw * 0.78).min(960.)))
                            .h(px((area * 0.22).min(158.)))
                            .overflow_hidden()
                            .child(words),
                    )
                    .into_any_element()
            }
            StageLayout::Panorama => {
                let side = (area * 0.72).min(vw * 0.31).min(area - 188.).clamp(214., 600.);
                let width = (vw * 0.50).min(890.);
                let words = self.lyric_column(&lyric_style((vh * 0.044).min(width * 0.064).clamp(22., 52.), 0.45), window, cx);
                let info = self.stage_info(&track, Some(cover_frame), side, true, cx);
                div()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap(px((vw * 0.06).min(120.)))
                    .pb(px(24.))
                    .child(div().flex_none().h_full().w(px(width)).py_4().child(words))
                    .child(info)
                    .into_any_element()
            }
            StageLayout::Cinema => {
                let word_style = lyric_style((vh * 0.062).clamp(28., 74.), 0.5);
                let words = if self.lyrics_synced {
                    self.subtitle_line(&word_style, window, cx)
                } else {
                    self.lyric_column(&lyric_style(24., 0.5), window, cx)
                };
                let seek = self.seek_line("stage-seek", self.stage_seek.clone(), (vw * 0.52).min(760.), cx);
                let controls = self.transport(true, cx);
                div()
                    .size_full()
                    .flex()
                    .flex_col()
                    .items_center()
                    .py(px(32.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_3()
                            .max_w(px(vw * 0.76))
                            .child(self.cover_art(self.cover.clone(), 48., 6.))
                            .child(
                                div()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .child(
                                        div()
                                            .truncate()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_size(px(16.))
                                            .child(track.title.clone()),
                                    )
                                    .child(
                                        div()
                                            .truncate()
                                            .text_color(rgba(SECONDARY))
                                            .text_size(px(14.))
                                            .child(track.artist.clone()),
                                    ),
                            )
                            .child(self.heart_button("stage-heart", 16., cx)),
                    )
                    .child(div().flex_1().min_h_0().w(px((vw * 0.78).min(1280.))).child(words))
                    .child(div().flex().flex_col().items_center().gap_3().child(seek).child(controls))
                    .into_any_element()
            }
        };

        let drop = leaving.map_or(0.0, |k| k * vh * 0.75);
        let covers_page = leaving.is_none() && !enter.is_animating();
        Some((
            div()
                .absolute()
                .left_0()
                .right_0()
                .top(px(drop))
                .h(px(vh))
                .when_some(leaving, |d, k| d.opacity(1.0 - k * 0.85))
                // Over the whole window: clicks stop here instead of reaching the page and dock beneath.
                .occlude()
                .child(
                    enter.apply(
                        div()
                            .size_full()
                            .flex()
                            .flex_col()
                            .child(backdrop)
                            .child(top)
                            .child(div().flex_1().min_h_0().child(body))
                            .child(rail),
                    ),
                )
                .into_any_element(),
            covers_page,
        ))
    }

    fn layout_menu_card(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let header = |name: &'static str| {
            div()
                .pt_1()
                .pb_1()
                .text_color(rgba(SECONDARY))
                .text_size(px(12.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(t(name))
        };
        let choice = |id: (&'static str, usize), label: &'static str, selected: bool| {
            controls::control(div().id(id), label)
                .flex()
                .items_center()
                .gap_1()
                .rounded_md()
                .border_1()
                .border_color(rgba(0xffffff0d))
                .bg(rgba(SUBTLE))
                .cursor_pointer()
                .text_size(px(12.))
                .text_color(rgba(0xffffffd9))
                .hover(|s| s.bg(rgba(SUBTLE_STRONG)))
                .when(selected, |d| {
                    d.border_color(rgb(accent())).bg(rgba(0xffffff1c)).text_color(rgb(0xffffff))
                })
        };
        let mut layouts = div().flex().flex_wrap().gap(px(6.));
        for (n, layout) in StageLayout::ALL.into_iter().enumerate() {
            layouts = layouts.child(
                choice(("layout", n), layout.name(), self.stage_layout == layout)
                    .w(px(91.))
                    .h(px(58.))
                    .justify_center()
                    .flex_col()
                    .child(layout_preview(layout))
                    .child(layout.name())
                    .on_click(cx.listener(move |app, _, _, cx| {
                        app.stage_layout = layout;
                        settings::set("stage_layout", layout.key());
                        app.lyric_motion = LyricMotion::new(match &app.lyrics {
                            Lyrics::Ready(lines) => lines.len(),
                            _ => 0,
                        });
                        app.stage_cover_motion = MotionState::default();
                        cx.notify();
                    })),
            );
        }
        let fixed = self.stage_layout == StageLayout::Bleed;
        let mut backgrounds = div().flex().flex_wrap().gap(px(6.));
        let inks = sleeve::Inks::from_cover(self.cover.as_deref());
        for (n, theme) in StageBackdrop::ALL.into_iter().enumerate() {
            let (a, b, angle) = match theme {
                StageBackdrop::Cover => (inks.paper, inks.ink, 90.),
                StageBackdrop::Ambient => (inks.spot, inks.matte, 150.),
                StageBackdrop::Fluid => (inks.accent, inks.spot, 45.),
                StageBackdrop::Dark => (0x151515, 0, 135.),
                StageBackdrop::SoftCover => (inks.spot, inks.ink, 70.),
            };
            let swatch = div()
                .flex_none()
                .size(px(17.))
                .rounded_full()
                .border_1()
                .border_color(rgba(0xffffff22))
                .bg(stage_gradient(a, b, angle));
            backgrounds = backgrounds.child(
                choice(("backdrop", n), theme.name(), theme == self.stage_backdrop)
                    .h(px(34.))
                    .w(px(123.))
                    .px_2()
                    .gap_2()
                    .child(swatch)
                    .child(div().truncate().child(theme.name()))
                    .on_click(cx.listener(move |app, _, _, cx| {
                        app.stage_backdrop = theme;
                        settings::set("stage_backdrop", theme.key());
                        cx.notify();
                    })),
            );
        }
        let desk = if self.desk_lyrics.is_some() {
            t("Hide desktop lyrics")
        } else {
            t("Desktop lyrics")
        };
        div()
            .id("layout-menu")
            .w(px(412.))
            .max_h(px(500.))
            .overflow_y_scroll()
            .p(px(13.))
            .rounded(px(14.))
            .bg(rgb(0x222225))
            .border_1()
            .border_color(rgba(0xffffff22))
            .shadow_lg()
            .occlude()
            .on_mouse_down_out(cx.listener(|app, _, _, cx| {
                app.dismiss_player_menu();
                cx.notify();
            }))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(header("Layout"))
                    .child(layouts)
                    .child(header("Background"))
                    .child(if fixed {
                        div()
                            .py_2()
                            .text_color(rgba(SECONDARY))
                            .text_size(px(13.))
                            .child(t("Full cover always uses the cover"))
                    } else {
                        backgrounds
                    })
                    .child(div().my_2().h(px(1.)).bg(rgba(0xffffff15)))
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .child(
                                choice(("view-window", 0), t("Mini player"), self.mini.is_some())
                                    .flex_1()
                                    .h(px(36.))
                                    .gap_2()
                                    .justify_center()
                                    .child(icon("\u{E8A7}", 14.))
                                    .child(t("Mini player"))
                                    .on_click(cx.listener(|app, _, _, cx| {
                                        app.player_menu = None;
                                        app.open_mini_player(cx);
                                    })),
                            )
                            .child(
                                choice(("view-window", 1), desk, self.desk_lyrics.is_some())
                                    .flex_1()
                                    .h(px(36.))
                                    .gap_2()
                                    .justify_center()
                                    .child(icon("\u{E7F4}", 14.))
                                    .child(desk)
                                    .on_click(cx.listener(|app, _, _, cx| {
                                        app.player_menu = None;
                                        app.toggle_desktop_lyrics(cx);
                                    })),
                            ),
                    ),
            )
    }
}

fn stage_gradient(a: u32, b: u32, angle: f32) -> gpui::Background {
    gpui::linear_gradient(angle, gpui::linear_color_stop(rgb(a), 0.), gpui::linear_color_stop(rgb(b), 1.))
}

/// A miniature diagram for each arrangement. Keep the labels readable at
/// native DPI and avoid loading duplicate artwork just to show the menu.
fn layout_preview(layout: StageLayout) -> gpui::Div {
    let tile = |s: f32| div().size(px(s)).rounded(px(2.)).bg(rgba(0xffffffcc));
    let lines = || {
        div().flex().flex_col().gap(px(3.)).children(
            [17., 12., 16.]
                .into_iter()
                .map(|width| div().w(px(width)).h(px(2.)).rounded_full().bg(rgba(0xffffff99))),
        )
    };
    let item = div()
        .flex()
        .gap(px(4.))
        .items_center()
        .justify_center()
        .w(px(48.))
        .h(px(25.))
        .rounded(px(3.));
    match layout {
        StageLayout::Side => item.child(tile(17.)).child(lines()),
        StageLayout::Panorama => item.child(lines()).child(tile(17.)),
        StageLayout::Bleed => item.bg(rgba(0xffffff40)).child(lines()),
        StageLayout::Lyrics => item.child(lines()),
        StageLayout::Vinyl => item.child(tile(17.)).child(tile(17.).rounded_full()),
        StageLayout::Card => item.bg(rgba(0xffffff29)).child(tile(21.)).child(lines()),
        StageLayout::Center => item
            .flex_col()
            .child(tile(13.))
            .child(div().w(px(22.)).h(px(2.)).bg(rgba(0xffffffbb))),
        StageLayout::Cinema => item
            .flex_col()
            .child(div().w(px(38.)).h(px(4.)).bg(rgba(0xffffffcc)))
            .child(div().w(px(18.)).h(px(1.)).bg(rgba(0xffffffaa))),
    }
}

fn record_sleeve(side: f32, art: Option<Arc<RenderImage>>, label: u32) -> gpui::Div {
    let disc = side * 0.975;
    let mut record = div()
        .absolute()
        .right_0()
        .top(px((side - disc) * 0.5))
        .size(px(disc))
        .rounded_full()
        .bg(stage_gradient(0x303039, 0x07070a, 125.))
        .shadow_lg();
    for i in 0..23 {
        let inset = disc * (0.03 + i as f32 * 0.013);
        record = record.child(
            div()
                .absolute()
                .top(px(inset))
                .left(px(inset))
                .size(px(disc - inset * 2.))
                .rounded_full()
                .border_1()
                .border_color(rgba(if i % 5 == 0 { 0xffffff26 } else { 0xffffff0e })),
        );
    }
    let label = div()
        .absolute()
        .top(px(disc * 0.345))
        .left(px(disc * 0.345))
        .size(px(disc * 0.31))
        .rounded_full()
        .bg(rgb(label))
        .flex()
        .items_center()
        .justify_center()
        .child(div().size(px(10.)).rounded_full().bg(rgb(0x171617)));
    div()
        .relative()
        .h(px(side))
        .w(px(side * 1.44))
        .child(record.child(label))
        .child(artwork(art, side, 4.).bg(rgb(0x252529)).shadow_lg())
}

#[test]
fn stage_theme_keys_round_trip() {
    for design in StageLayout::ALL {
        assert!(StageLayout::from_key(design.key()) == Some(design));
    }
    assert_eq!(
        StageBackdrop::ALL.map(StageBackdrop::key),
        ["ambient", "soft", "cover", "dark", "fluid"]
    );
    for old in ["gradient", "twilight", "pacific", "ember", "graphite"] {
        assert!(StageBackdrop::from_key(old).is_none());
    }
    for wall in StageBackdrop::ALL {
        assert!(StageBackdrop::from_key(wall.key()) == Some(wall));
    }
}
