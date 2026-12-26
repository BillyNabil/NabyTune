//! The mini player: a small window that stays on top of others, with the cover, the song,
//! the line being sung and the buttons. The main window steps aside while it's up, and
//! comes back from its arrow.
//!
//! The sung line can show the original, Latin letters, or a companion reading or translation.
//! Each new line rises in as the last one leaves.

use std::time::Duration;

use gpui::{
    div, ease_out_quint, img, prelude::*, px, rgb, rgba, size, Animation, AnimationExt as _, App, Context, Entity, FontWeight, MouseButton,
    ObjectFit, SharedString, Subscription, TitlebarOptions, Window, WindowBackgroundAppearance, WindowBounds, WindowHandle, WindowKind,
    WindowOptions,
};

use crate::appearance::{accent, on_accent};
use crate::floating_window;
use crate::i18n::t;
use crate::lyrics_view::LyricLanguage;
use crate::sleeve::{mix, Inks};
use crate::{display_font, icon_font, settings, text_font, track_menu, Lyrics, NabyTune, SECONDARY};

const WIDTH: f32 = 420.0;
const HEIGHT: f32 = 152.0;
const ART: f32 = 120.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Preset {
    #[default]
    Classic,
    Paper,
    Wide,
    Type,
    Frame,
}

impl Preset {
    pub(crate) const ALL: [Self; 5] = [Self::Classic, Self::Paper, Self::Wide, Self::Type, Self::Frame];

    fn key(self) -> &'static str {
        match self {
            Self::Classic => "classic",
            Self::Paper => "folio",
            Self::Wide => "dusk",
            Self::Type => "studio",
            Self::Frame => "coast",
        }
    }

    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Classic => t("Classic"),
            Self::Paper => t("Paper"),
            Self::Wide => t("Wide"),
            Self::Type => t("Type"),
            Self::Frame => t("Frame"),
        }
    }

    fn from_key(key: &str) -> Self {
        Self::ALL.into_iter().find(|p| p.key() == key).unwrap_or_default()
    }

    pub(crate) fn selected() -> Self {
        Self::from_key(&settings::get("mini_preset").unwrap_or_default())
    }

    fn next(self) -> Self {
        let index = Self::ALL.iter().position(|item| *item == self).unwrap_or_default();
        Self::ALL[(index + 1) % Self::ALL.len()]
    }

    fn palette(self, inks: Inks) -> Palette {
        let dark = mix(inks.ink, inks.spot, 18);
        let muted = (mix(inks.light, inks.matte, 22) << 8) | 0xff;
        let (paper, ink, quiet, accent, contrast) = match self {
            Self::Classic => (0x141414d9, 0xffffff, SECONDARY, accent(), on_accent()),
            Self::Paper => (
                (inks.paper << 8) | 255,
                inks.ink,
                (mix(inks.ink, inks.paper, 29) << 8) | 255,
                dark,
                inks.light,
            ),
            Self::Wide => ((inks.matte << 8) | 255, inks.light, muted, inks.accent, inks.ink),
            Self::Type => ((inks.ink << 8) | 255, inks.light, muted, inks.accent, inks.ink),
            Self::Frame => (
                (inks.light << 8) | 255,
                inks.ink,
                (mix(inks.ink, inks.light, 27) << 8) | 255,
                inks.matte,
                inks.light,
            ),
        };
        Palette {
            paper,
            ink,
            quiet,
            accent,
            contrast,
        }
    }
}

#[derive(Clone, Copy)]
struct Palette {
    paper: u32,
    ink: u32,
    quiet: u32,
    accent: u32,
    contrast: u32,
}

/// Leave the entire surface available for dragging, except the actual hit boxes
/// of controls. Stopping just the down event preserves click and keyboard use.
fn button(id: &'static str, label: &'static str, side: f32, color: Palette) -> gpui::Stateful<gpui::Div> {
    crate::controls::icon_control(div().id(id), label)
        .size(px(side))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .cursor_pointer()
        .font_family(icon_font())
        .text_size(px(if side < 30. { 11. } else { 14. }))
        .when(id != "mini-play", |d| d.hover(move |s| s.bg(rgba((color.ink << 8) | 0x1c))))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
}

impl NabyTune {
    pub(crate) fn set_mini_preset(&mut self, preset: Preset, cx: &mut Context<Self>) {
        settings::set("mini_preset", preset.key());
        cx.notify();
    }
}

pub(crate) struct MiniPlayer {
    app: Entity<NabyTune>,
    _observe: Subscription,
    /// The line shown now and the one before it (it leaves as the new one rises in).
    line: Option<usize>,
    leaving: Option<usize>,
    generation: u64,
}

impl MiniPlayer {
    fn new(app: Entity<NabyTune>, cx: &mut Context<Self>) -> Self {
        // Whatever repaints the app repaints this too: the song, the line, the buttons.
        let observe = cx.observe(&app, |_, _, cx| cx.notify());
        Self {
            app,
            _observe: observe,
            line: None,
            leaving: None,
            generation: 0,
        }
    }
}

impl NabyTune {
    /// Opens the mini player (or brings it back), and steps the main window aside.
    pub(crate) fn open_mini_player(&mut self, cx: &mut Context<Self>) {
        if let Some(handle) = self.mini {
            if handle.update(cx, |_, window, _| window.activate_window()).is_ok() {
                return;
            }
        }
        let app = cx.entity();
        let (bounds, display_id) = floating_window::initial_bounds(cx, "mini_at", size(px(WIDTH), px(HEIGHT)), |screen, dimensions| {
            gpui::point(
                screen.origin.x + screen.size.width - dimensions.width - px(24.0),
                screen.origin.y + screen.size.height - dimensions.height - px(24.0),
            )
        });
        // Opened once this update is over: the mini player reads the app as it draws.
        cx.defer(move |cx: &mut App| {
            let entity = app.clone();
            let opened = cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    display_id,
                    titlebar: Some(TitlebarOptions {
                        title: Some(t("NabyTune mini player").into()),
                        appears_transparent: true,
                        ..Default::default()
                    }),
                    // Linux: a child of the main window, which tiling desktops let float.
                    kind: if cfg!(windows) { WindowKind::PopUp } else { WindowKind::Floating },
                    is_resizable: false,
                    is_movable: false,
                    is_minimizable: false,
                    window_background: WindowBackgroundAppearance::MicaBackdrop,
                    window_decorations: Some(crate::window_frame::decorations()),
                    ..Default::default()
                },
                |window, cx| {
                    let app = entity.clone();
                    window.on_window_should_close(cx, move |window, cx| {
                        app.update(cx, |app, cx| app.restore_from_mini(window, cx));
                        true
                    });
                    cx.new(|cx| MiniPlayer::new(entity, cx))
                },
            );
            if let Ok(handle) = opened {
                app.update(cx, |app, cx| {
                    app.mini = Some(handle);
                    crate::integrations::minimize_window(app.hwnd);
                    // Work out the Latin reading if the mini player needs it.
                    app.fetch_extras(cx);
                    cx.notify();
                });
            }
        });
    }

    fn cycle_mini_lyric_language(&mut self, cx: &mut Context<Self>) {
        self.mini_lyric_language = self.mini_lyric_language.next();
        settings::set("mini_romaji", self.mini_lyric_language.key());
        self.fetch_extras(cx);
        cx.notify();
    }
}

impl NabyTune {
    fn restore_from_mini(&mut self, window: &Window, cx: &mut Context<Self>) {
        let at = window.bounds().origin;
        settings::set("mini_at", &format!("{},{}", f32::from(at.x).round(), f32::from(at.y).round()));
        self.mini = None;
        #[cfg(windows)]
        crate::integrations::show_window(self.hwnd);
        #[cfg(not(windows))]
        if crate::main_window::hidden() {
            crate::main_window::show(None, cx);
        }
        cx.notify();
    }
}

impl MiniPlayer {
    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.app.update(cx, |app, cx| app.restore_from_mini(window, cx));
        window.remove_window();
    }
}

pub(crate) type MiniHandle = WindowHandle<MiniPlayer>;

impl Render for MiniPlayer {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let app = self.app.read(cx);
        let track = app.current().cloned();
        let cover = app.cover.clone();
        let sharp = app.cover_sharp;
        let playing = app.playing;
        let liked = track.as_ref().is_some_and(|t| app.is_liked(&t.video_id));
        let mode = app.mini_lyric_language;
        let preset = Preset::selected();
        let inks = Inks::from_cover(cover.as_deref());
        let color = preset.palette(inks);
        let accent = rgb(color.accent);
        let secondary = rgba(color.quiet);
        let has_lyrics = app.lyrics_synced && matches!(app.lyrics, Lyrics::Ready(_));
        let pending = mode.wants_latin() && app.extras.romaji_pending;
        let at = |i: usize| -> Option<(SharedString, Option<SharedString>)> {
            let Lyrics::Ready(lines) = &app.lyrics else { return None };
            let line = lines.get(i).filter(|l| !l.text.trim().is_empty())?;
            let (shown, secondary) = app.displayed_lyric(mode, &line.text, i);
            Some((shown.to_owned().into(), secondary.map(|text| text.to_owned().into())))
        };
        if self.generation != app.generation {
            self.generation = app.generation;
            self.line = None;
            self.leaving = None;
        }
        let sung = app.sung_line();
        if sung != self.line {
            self.leaving = self.line;
            self.line = sung;
        }
        let elapsed = app.now();
        let progress = if app.length.is_zero() {
            0.0
        } else {
            (elapsed.as_secs_f32() / app.length.as_secs_f32()).clamp(0., 1.)
        };
        let (title, artist): (SharedString, SharedString) = match &track {
            Some(t) if app.playback_error.is_some() => (t.title.clone(), app.playback_error.clone().unwrap_or_default().into()),
            Some(track) if app.loading => (track.title.clone(), app.loading_label().into()),
            Some(track) if app.audio.status().buffering => (track.title.clone(), t("Buffering…").into()),
            Some(t) => (t.title.clone(), t.artist.clone()),
            None => (t("Nothing playing").into(), t("Pick a song in NabyTune").into()),
        };

        let mut root = div()
            .id("mini")
            .relative()
            .size_full()
            .overflow_hidden()
            .font_family(text_font())
            .text_color(rgb(color.ink))
            .bg(rgba(color.paper))
            .cursor_move()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|_, _, win, cx| {
                    cx.stop_propagation();
                    floating_window::drag(win, cx);
                }),
            );
        let paper = preset == Preset::Paper;
        let wide = preset == Preset::Wide;
        let typographic = preset == Preset::Type;
        let frame = preset == Preset::Frame;

        // Coordinates are in logical pixels. This window has one fixed client size
        // at every DPI. The controls keep a 28–36px target in each design.
        let (left, top, side, radius) = match preset {
            Preset::Classic => (16., 16., ART, 12.),
            Preset::Paper => (14., 12., 106., 1.),
            Preset::Wide => (WIDTH - HEIGHT, 0., HEIGHT, 0.),
            Preset::Type => (16., 12., 36., 6.),
            Preset::Frame => (17., 17., 116., 0.),
        };
        let art = div()
            .absolute()
            .left(px(left))
            .top(px(top))
            .size(px(side))
            .rounded(px(radius))
            .overflow_hidden()
            .bg(rgba((color.ink << 8) | 0x16))
            .when(preset == Preset::Classic, |d| d.shadow_md())
            .when(wide && cover.is_none(), |d| d.bg(rgb(inks.matte)))
            .when_some(cover, |d, image| {
                d.child(img(image).object_fit(ObjectFit::Cover).size_full().when(!sharp, |i| i.blur(px(3.))))
            });
        if frame {
            root = root.child(div().absolute().left_0().top_0().w(px(150.)).h_full().bg(rgb(inks.matte)));
        }
        root = root.child(art);
        let time = || {
            div()
                .text_color(secondary)
                .font_family(crate::fonts::family("Consolas"))
                .text_size(px(11.))
                .child(format!("{} / {}", crate::chrome::clock(elapsed), crate::chrome::clock(app.length)))
        };
        if paper {
            root = root
                .child(div().absolute().left(px(14.)).top(px(124.)).w(px(106.)).text_center().child(time()))
                .child(
                    div()
                        .absolute()
                        .left(px(136.))
                        .right(px(16.))
                        .top(px(55.))
                        .h(px(1.))
                        .bg(rgba((inks.ink << 8) | 0x2c)),
                );
        }
        if typographic {
            root = root.child(div().absolute().left(px(18.)).bottom(px(24.)).child(time()));
        }
        let (x, ty, ly, bx, by) = match preset {
            Preset::Classic => (150., 14., 58., 145., 101.),
            Preset::Paper => (136., 11., 62., 131., 101.),
            Preset::Wide => (18., 11., 61., 13., 101.),
            Preset::Type => (63., 11., 53., 208., 103.),
            Preset::Frame => (166., 14., 59., 161., 101.),
        };
        let title_font = if paper { crate::fonts::family("Georgia") } else { display_font() };
        let title_size = if wide {
            22.
        } else if paper {
            18.
        } else if typographic {
            14.
        } else {
            16.
        };
        let caption = div()
            .absolute()
            .left(px(x))
            .right(px(if wide { 170. } else { 96. }))
            .top(px(ty))
            .flex()
            .flex_col()
            .child(
                div()
                    .font_family(title_font)
                    .font_weight(FontWeight::BOLD)
                    .text_size(px(title_size))
                    .line_height(px(title_size + 5.))
                    .truncate()
                    .child(title),
            )
            .child(
                div()
                    .text_size(px(12.))
                    .line_height(px(17.))
                    .text_color(secondary)
                    .truncate()
                    .child(artist),
            );
        root = root.child(caption);

        let lyric_size = if typographic {
            19.
        } else if wide {
            15.
        } else {
            13.
        };
        let line_block = |(main, under): (SharedString, Option<SharedString>)| {
            div()
                .flex()
                .flex_col()
                .child(
                    div()
                        .font_family(if typographic {
                            crate::fonts::family("Georgia")
                        } else {
                            text_font()
                        })
                        .font_weight(if typographic { FontWeight::NORMAL } else { FontWeight::SEMIBOLD })
                        .text_color(if typographic || frame { accent } else { rgb(color.ink) })
                        .text_size(px(lyric_size))
                        .line_height(px(lyric_size + 5.))
                        .truncate()
                        .child(main),
                )
                .when_some(under, |d, s| {
                    d.child(
                        div()
                            .text_color(secondary)
                            .text_size(px(11.))
                            .line_height(px(15.))
                            .truncate()
                            .child(s),
                    )
                })
        };
        let mut words = div()
            .id("mini-line")
            .absolute()
            .left(px(if typographic { 16. } else { x }))
            .right(px(if wide { 170. } else { 14. }))
            .top(px(ly))
            .h(px(lyric_size + 21.))
            .overflow_hidden();
        let current = self.line.and_then(at);
        if !app.reduced_motion {
            if let Some((index, line)) = self.leaving.and_then(|i| Some((i, at(i)?))) {
                words = words.child(div().absolute().inset_0().child(line_block(line).with_animation(
                    ("mini-out", index),
                    Animation::new(Duration::from_millis(130)).with_easing(ease_out_quint()),
                    |d, k| d.opacity(1. - k).mt(px(-8. * k)),
                )));
            }
        }
        if let Some(line) = current {
            let block = line_block(line);
            words = words.child(if app.reduced_motion {
                block.into_any_element()
            } else {
                block
                    .with_animation(
                        ("mini-in", self.line.unwrap_or_default()),
                        Animation::new(Duration::from_millis(210)).with_easing(ease_out_quint()),
                        |d, k| d.opacity(k).mt(px(8. * (1. - k))),
                    )
                    .into_any_element()
            });
        } else if !paper && !typographic {
            words = words.child(time());
        } else if !app.length.is_zero() {
            words = words.child(
                div()
                    .mt_2()
                    .w_full()
                    .h(px(2.))
                    .bg(rgba((color.ink << 8) | 0x24))
                    .child(div().h_full().w(gpui::relative(progress)).bg(accent)),
            );
        }

        let controls = div()
            .absolute()
            .left(px(bx))
            .top(px(by))
            .flex()
            .items_center()
            .gap(px(5.))
            .child(
                button("mini-prev", "prev", 32., color)
                    .child("\u{E892}")
                    .on_click(cx.listener(|this, _, _, cx| this.app.update(cx, |app, cx| app.skip(-1, cx)))),
            )
            .child(
                button("mini-play", "play", 36., color)
                    .bg(accent)
                    .text_color(rgb(color.contrast))
                    .hover(move |s| s.bg(accent).opacity(0.87))
                    .when(typographic, |d| d.rounded(px(9.)))
                    .child(if playing { "\u{E769}" } else { "\u{E768}" })
                    .on_click(cx.listener(|this, _, _, cx| this.app.update(cx, |app, cx| app.toggle(cx)))),
            )
            .child(
                button("mini-next", "next", 32., color)
                    .child("\u{E893}")
                    .on_click(cx.listener(|this, _, _, cx| this.app.update(cx, |app, cx| app.skip(1, cx)))),
            )
            .child(
                button("mini-heart", if liked { "Unlike" } else { "Like" }, 32., color)
                    .when(liked, |d| d.text_color(accent))
                    .child(if liked { track_menu::HEART_FILLED } else { track_menu::HEART })
                    .on_click(cx.listener(|this, _, _, cx| this.app.update(cx, |app, cx| app.toggle_like_current(cx)))),
            )
            .when(has_lyrics, |d| {
                d.child(
                    button("mini-romaji", mode.next().label(), 32., color)
                        .w(px(38.))
                        .h(px(26.))
                        .font_family(display_font())
                        .text_size(px(11.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .map(|d| {
                            if mode == LyricLanguage::Original {
                                d.text_color(secondary)
                            } else {
                                d.bg(rgba((color.accent << 8) | 0x20)).text_color(accent)
                            }
                        })
                        .when(pending, |d| d.opacity(0.6))
                        .child(mode.short_label())
                        .on_click(cx.listener(|this, _, _, cx| this.app.update(cx, |app, cx| app.cycle_mini_lyric_language(cx)))),
                )
            });
        let tools = div()
            .absolute()
            .top(px(7.))
            .right(px(6.))
            .flex()
            .items_center()
            .text_color(secondary)
            .when(wide, |d| {
                d.rounded(px(6.)).bg(rgba((inks.ink << 8) | 0xe8)).text_color(rgb(inks.light))
            })
            .child(
                button("mini-preset", "Change mini player theme", 28., color)
                    .child("\u{E790}")
                    .on_click(cx.listener(move |this, _, _, cx| this.app.update(cx, |app, cx| app.set_mini_preset(preset.next(), cx)))),
            )
            .child(
                button("mini-back", "Return to NabyTune", 28., color)
                    .child("\u{E73F}")
                    .on_click(cx.listener(|this, _, win, cx| this.close(win, cx))),
            )
            .child(
                button("mini-close", "Close mini player", 28., color)
                    .child("\u{E8BB}")
                    .on_click(cx.listener(|this, _, win, cx| this.close(win, cx))),
            );
        root.child(words).child(controls).child(tools).child(
            div()
                .absolute()
                .left_0()
                .right_0()
                .bottom_0()
                .h(px(3.))
                .bg(rgba((color.ink << 8) | 0x17))
                .when(paper || typographic, |d| d.h(px(2.)))
                .when(frame, |d| d.left(px(150.)))
                .when(wide, |d| d.right(px(HEIGHT)))
                .child(div().h_full().w(gpui::relative(progress)).bg(accent)),
        )
    }
}

#[test]
fn presets_cycle_and_retired_choices_open_classic() {
    let mut current = Preset::default();
    for theme in Preset::ALL {
        assert_eq!(theme, current);
        assert_eq!(Preset::from_key(theme.key()), theme);
        current = current.next();
    }
    for old in ["vinyl", "cassette", "spotlight", ""] {
        assert_eq!(Preset::from_key(old), Preset::Classic);
    }
    assert_eq!(current, Preset::Classic);
}
