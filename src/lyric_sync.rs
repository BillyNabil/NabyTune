//! One clock for the main player, desktop, mini player, lyric seeks and exports.
//! A listener may mark one line for a constant delay and a second to correct drift.
use super::*;

#[derive(Default, Clone, Copy, Debug, PartialEq)]
pub(super) struct Correction {
    pub offset: i64,
    // Change in recording time per lyric second, parts per million.
    pub drift: i64,
}
type Point = (i64, i64);

fn millis(d: Duration) -> i64 {
    d.as_millis().min(i64::MAX as u128) as i64
}
fn duration(ms: f64) -> Duration {
    Duration::from_millis(ms.round().max(0.) as u64)
}
impl Correction {
    fn rate(self) -> f64 {
        1. + (self.drift as f64) / 1_000_000.
    }
    fn position(self, at: Duration) -> Duration {
        duration((millis(at) as f64 - self.offset as f64) / self.rate())
    }
    // A positive delay places lyric zero in the future. Saturating signed
    // time to zero here would light a zero-stamped first line too early.
    fn started(self, audio: Duration) -> Option<Duration> {
        (millis(audio) >= self.offset).then(|| self.position(audio))
    }
    fn inverse(self, stamp: Duration) -> Duration {
        duration(millis(stamp) as f64 * self.rate() + self.offset as f64)
    }
    fn aligned((lyric, audio): Point, earlier: Option<Point>) -> Option<Self> {
        let drift = if let Some((first, heard)) = earlier {
            if lyric - first < 15_000 || audio <= heard {
                return None;
            }
            let ratio = (audio - heard) as f64 / (lyric - first) as f64;
            if !(0.90..=1.10).contains(&ratio) {
                return None;
            }
            ((ratio - 1.) * 1_000_000.).round() as i64
        } else {
            0
        };
        let offset = audio - (lyric as f64 * (1. + drift as f64 / 1_000_000.)).round() as i64;
        (offset.unsigned_abs() <= 60_000).then_some(Self { offset, drift })
    }
    fn load(id: &str, source: &str) -> Self {
        let key = settings::song_key(&format!("sync_v2_{source}"), id);
        if let Some(v) = settings::get(&key) {
            if let Some((offset, drift)) = v.split_once(',') {
                return Self {
                    offset: offset.parse::<i64>().unwrap_or(0).clamp(-60_000, 60_000),
                    drift: drift.parse::<i64>().unwrap_or(0).clamp(-100_000, 100_000),
                };
            }
        }
        let legacy = settings::get(&settings::song_key("lyrics_offset", id))
            .and_then(|s| s.parse::<i64>().ok())
            .unwrap_or(0);
        Self {
            offset: legacy.clamp(-10_000, 10_000),
            drift: 0,
        }
    }
}

#[derive(Default, PartialEq, Eq, Clone, Copy)]
pub(super) enum Sheet {
    #[default]
    Closed,
    Timing,
    Search,
}
pub(super) struct Tools {
    pub view: Sheet,
    pub title: Entity<SearchBox>,
    pub artist: Entity<SearchBox>,
    pub busy: bool,
    pub drift: i64,
    mark: Option<Point>,
    pressed_at: Option<Duration>,
    selected: usize,
    status: Option<&'static str>,
}
impl Tools {
    pub fn new(cx: &mut Context<NabyTune>) -> Self {
        Self {
            view: Sheet::Closed,
            title: cx.new(|cx| SearchBox::field("Song title", 346., cx)),
            artist: cx.new(|cx| SearchBox::field("Artist", 346., cx)),
            busy: false,
            drift: 0,
            mark: None,
            pressed_at: None,
            selected: 0,
            status: None,
        }
    }
    pub(super) fn start_editing(&mut self) {
        self.mark = None;
        self.status = None;
    }
    pub fn reset(&mut self) {
        self.view = Sheet::Closed;
        self.mark = None;
        self.drift = 0;
        self.selected = 0;
        self.pressed_at = None;
        self.status = None;
        self.busy = false;
    }
}

impl NabyTune {
    fn correction(&self) -> Correction {
        Correction {
            offset: self.lyric_offset,
            drift: self.lyric_tools.drift,
        }
    }
    pub(super) fn lyric_now(&self) -> Option<Duration> {
        self.correction().started(self.now())
    }
    pub(super) fn lyric_position(&self, stamp: Duration) -> Duration {
        self.correction().inverse(stamp)
    }
    pub(super) fn load_correction(&mut self) {
        self.lyric_tools.mark = None;
        self.lyric_tools.selected = 0;
        self.lyric_tools.status = None;
        if let Some(t) = self.current() {
            let c = Correction::load(&t.video_id, &self.lyrics_source);
            self.lyric_offset = c.offset;
            self.lyric_tools.drift = c.drift;
        }
    }
    fn set_correction(&mut self, c: Correction) {
        self.lyric_offset = c.offset;
        self.lyric_tools.drift = c.drift;
        if let Some(t) = self.current().filter(|_| !self.lyrics_source.is_empty()) {
            let key = settings::song_key(&format!("sync_v2_{}", self.lyrics_source), &t.video_id);
            if c == Correction::default() && settings::get(&settings::song_key("lyrics_offset", &t.video_id)).is_none() {
                settings::remove(&key);
            } else {
                settings::set(&key, &format!("{},{}", c.offset, c.drift));
            }
        }
    }
    pub(super) fn reset_correction(&mut self) {
        self.set_correction(Correction::default());
        self.lyric_tools.mark = None;
        self.lyric_tools.status = None;
    }
    pub(super) fn nudge_lyrics(&mut self, ms: i64) {
        self.set_correction(Correction {
            offset: self.lyric_offset.saturating_add(ms).clamp(-60_000, 60_000),
            ..self.correction()
        });
        self.lyric_tools.mark = None;
        self.lyric_tools.status = None;
    }
    pub(super) fn open_timing(&mut self, cx: &mut Context<Self>) {
        let Lyrics::Ready(lines) = &self.lyrics else { return };
        let at = self.sung_line().unwrap_or(0);
        self.lyric_tools.selected = lines
            .iter()
            .enumerate()
            .skip(at)
            .find(|(_, l)| !l.text.is_empty())
            .map_or(at, |p| p.0);
        self.lyric_tools.view = Sheet::Timing;
        self.lyric_tools.status = None;
        self.player_menu = None;
        cx.notify();
    }
    fn move_line(&mut self, next: bool) {
        let Lyrics::Ready(lines) = &self.lyrics else {
            return;
        };
        let current = self.lyric_tools.selected;
        let mut eligible = lines.iter().enumerate().filter(|(_, l)| !l.text.trim().is_empty());
        let target = if next {
            eligible.find(|(i, _)| *i > current)
        } else {
            eligible.rfind(|(i, _)| *i < current)
        };
        if let Some((i, _)) = target {
            self.lyric_tools.selected = i;
        }
        self.lyric_tools.status = None;
    }
    // Timestamp the press. A slow release or a cancelled click should
    // neither move a timestamp forward nor commit an unintended mark.
    pub(super) fn timing_pressed(&mut self, _: &gpui::MouseDownEvent, _: &mut Window, _: &mut Context<Self>) {
        self.lyric_tools.pressed_at = Some(self.now());
    }
    pub(super) fn timing_click(&mut self, event: &gpui::ClickEvent) -> Duration {
        let at = self.lyric_tools.pressed_at.take();
        if matches!(event, gpui::ClickEvent::Mouse(_)) {
            if let Some(at) = at {
                return at;
            }
        }
        self.now()
    }
    pub(super) fn timing_key(&mut self, event: &gpui::KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.lyric_tools.view != Sheet::Timing
            || event.keystroke.key != "t"
            || event.is_held
            || event.keystroke.modifiers != gpui::Modifiers::default()
        {
            return;
        }
        let at = self.now();
        if self.lyric_style.edit.is_some() {
            self.stamp_draft(at, cx);
        } else if self.lyrics_synced {
            self.mark_line(at);
        } else {
            return;
        }
        cx.stop_propagation();
        cx.notify();
    }
    pub(super) fn timing_feedback(&mut self, message: &'static str, cx: &mut Context<Self>) {
        if self.lyric_tools.view == Sheet::Timing {
            self.lyric_tools.status = Some(message);
        } else {
            self.note(t(message), cx);
        }
    }
    fn mark_line(&mut self, at: Duration) {
        let Lyrics::Ready(lines) = &self.lyrics else {
            return;
        };
        let Some(line) = lines.get(self.lyric_tools.selected) else {
            return;
        };
        let point = (millis(line.at), millis(at));
        let first = self.lyric_tools.mark;
        if let Some(c) = Correction::aligned(point, first) {
            self.set_correction(c);
            self.lyric_tools.mark = if first.is_some() { None } else { Some(point) };
            self.move_line(true);
            self.lyric_tools.status = Some(if first.is_some() {
                "Timing and drift saved"
            } else {
                "Saved. For drift, mark another line at least 15 seconds later."
            });
        } else {
            self.lyric_tools.status = Some("Check the selected line and mark it when it starts.");
        }
    }

    pub(super) fn open_lyric_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(track) = self.current() else {
            return;
        };
        let (title, artist) = self
            .corrected_credit()
            .unwrap_or_else(|| (track.title.to_string(), track.artist.to_string()));
        self.lyric_tools.status = None;
        self.lyric_tools.view = Sheet::Search;
        self.player_menu = None;
        self.lyric_tools.title.update(cx, |input, cx| {
            input.set_text(&title);
            cx.notify();
        });
        self.lyric_tools.artist.update(cx, |input, cx| {
            input.set_text(&artist);
            cx.notify();
        });
        self.lyric_tools.title.focus_handle(cx).focus(window, cx);
        cx.notify();
    }
    pub(super) fn corrected_credit(&self) -> Option<(String, String)> {
        let track = self.current()?;
        let val = settings::get(&settings::song_key("lyrics_credit", &track.video_id))?;
        serde_json::from_str(&val).ok()
    }
    pub(super) fn submit_lyric_search(&mut self, original: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.lyric_tools.view != Sheet::Search {
            return;
        }
        let title = self.lyric_tools.title.read(cx).text().trim().to_string();
        let artist = self.lyric_tools.artist.read(cx).text().trim().to_string();
        if !original
            && [&title, &artist]
                .iter()
                .any(|s| s.is_empty() || s.chars().count() > 180 || s.contains(['\r', '\n', '\\']) || s.contains("://"))
        {
            self.lyric_tools.status = Some("Enter a song title and artist.");
            cx.notify();
            return;
        }
        let Some(track) = self.current().cloned() else { return };
        self.dismiss_lyric_sheet(window, cx);
        if original {
            settings::remove(&settings::song_key("lyrics_credit", &track.video_id));
            settings::remove(&settings::song_key("lyrics_source", &track.video_id));
            self.retry_lyrics(cx);
        } else {
            self.correct_lyrics(track, title, artist, cx);
        }
    }
    pub(super) fn dismiss_lyric_sheet(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.lyric_tools.view = Sheet::Closed;
        self.lyric_tools.status = None;
        self.root.focus(window, cx);
        cx.notify();
    }
    pub(super) fn lyric_sheet(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        use library_page::button;
        let tools = &self.lyric_tools;
        if tools.view == Sheet::Closed {
            return None;
        }
        let heading = if tools.view == Sheet::Timing {
            "Sync lyrics"
        } else {
            "Find lyrics"
        };
        let mut panel = div()
            .id("lyric-assistant")
            .flex()
            .flex_col()
            .gap_3()
            .p_5()
            .w(px(392.))
            .rounded(px(16.))
            .bg(rgb(0x202024))
            .border_1()
            .border_color(rgba(0xffffff22))
            .shadow_xl()
            .text_size(px(14.))
            .occlude()
            .on_mouse_down_out(cx.listener(|app, _, window, cx| app.dismiss_lyric_sheet(window, cx)))
            .child(
                div()
                    .flex()
                    .items_center()
                    .child(
                        div()
                            .flex_1()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_size(px(19.))
                            .child(t(heading)),
                    )
                    .child(
                        controls::icon_control(div().id("lyric-tool-close"), "Close")
                            .size(px(32.))
                            .rounded_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .hover(|d| d.bg(rgba(SUBTLE_STRONG)))
                            .child(icon("\u{E711}", 12.))
                            .on_click(cx.listener(|app, _, window, cx| app.dismiss_lyric_sheet(window, cx))),
                    ),
            );
        if tools.view == Sheet::Search {
            panel = panel
                .child(
                    div()
                        .text_color(rgba(SECONDARY))
                        .child(t("Only the lyrics search changes. The song stays in your library as it is.")),
                )
                .child(div().flex().flex_col().gap_1().child(t("Song title")).child(tools.title.clone()))
                .child(div().flex().flex_col().gap_1().child(t("Artist")).child(tools.artist.clone()))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .when(self.corrected_credit().is_some(), |d| {
                            d.child(
                                button("lyric-original", "\u{E777}", t("Use original"), false)
                                    .on_click(cx.listener(|app, _, win, cx| app.submit_lyric_search(true, win, cx))),
                            )
                        })
                        .child(div().flex_1())
                        .child(
                            button("lyric-search-do", "\u{E721}", t("Find lyrics"), true)
                                .on_click(cx.listener(|app, _, win, cx| app.submit_lyric_search(false, win, cx))),
                        ),
                );
        } else if !self.lyrics_synced || self.lyric_style.edit.is_some() {
            let hint = if self.lyric_style.edit.is_some() {
                "Tap the button or press T when each line begins."
            } else {
                "Play the song and mark each line as it begins."
            };
            panel = panel
                .child(div().text_color(rgba(SECONDARY)).child(t(hint)))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            button("sync-replay", "\u{E777}", t("Start over"), false).on_click(cx.listener(|app, _, _, cx| {
                                app.seek_to(Duration::ZERO);
                                app.lyric_tools.start_editing();
                                if let Some(draft) = &mut app.lyric_style.edit {
                                    draft.rewind();
                                }
                                cx.notify();
                            })),
                        )
                        .child(
                            button(
                                "sync-playback",
                                if self.playing { "\u{E769}" } else { "\u{E768}" },
                                t(if self.playing { "Pause" } else { "Play" }),
                                false,
                            )
                            .on_click(cx.listener(|app, _, _, cx| app.toggle(cx))),
                        ),
                )
                .child(self.sync_editor(cx));
        } else {
            let Lyrics::Ready(lines) = &self.lyrics else {
                return None;
            };
            let selected = lines.get(tools.selected).or_else(|| lines.first())?;
            let switch = |id: &'static str, code: &'static str, label: &'static str, next: bool| {
                controls::icon_control(div().id(id), label)
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_full()
                    .size(px(34.))
                    .hover(|d| d.bg(rgba(SUBTLE_STRONG)))
                    .child(icon(code, 14.))
                    .on_click(cx.listener(move |app, _, _, cx| {
                        app.move_line(next);
                        cx.notify();
                    }))
            };
            panel = panel
                .child(
                    div()
                        .text_color(rgba(SECONDARY))
                        .child(t("Pick a line. Click below or press T when you hear it start.")),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .rounded_lg()
                        .bg(rgba(SUBTLE))
                        .p_2()
                        .child(switch("sync-prev", "\u{E70E}", "Previous line", false))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .items_center()
                                .gap_1()
                                .child(div().text_color(rgba(SECONDARY)).text_size(px(12.)).child(format!(
                                    "{} / {}   ·   {}",
                                    tools.selected + 1,
                                    lines.len(),
                                    chrome::clock(selected.at)
                                )))
                                .child(
                                    div()
                                        .w_full()
                                        .max_h(px(94.))
                                        .overflow_hidden()
                                        .text_center()
                                        .text_size(px(17.))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .child(selected.text.clone()),
                                ),
                        )
                        .child(switch("sync-next", "\u{E70D}", "Next line", true)),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_center()
                        .gap_2()
                        .child(
                            button(
                                "sync-toggle",
                                if self.playing { "\u{E769}" } else { "\u{E768}" },
                                t(if self.playing { "Pause" } else { "Play" }),
                                false,
                            )
                            .on_click(cx.listener(|app, _, _, cx| app.toggle(cx))),
                        )
                        .child(
                            button("sync-now", "\u{E823}", t("Line starts now"), true)
                                .on_mouse_down(gpui::MouseButton::Left, cx.listener(Self::timing_pressed))
                                .on_click(cx.listener(|app, event, _, cx| {
                                    let at = app.timing_click(event);
                                    app.mark_line(at);
                                    cx.notify();
                                })),
                        ),
                )
                .child(div().h(px(1.)).bg(rgba(STROKE)))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            button("sync-minus", "\u{E738}", "0.1 s", false).on_click(cx.listener(|app, _, _, cx| {
                                app.nudge_lyrics(-100);
                                cx.notify();
                            })),
                        )
                        .child(
                            div()
                                .flex_1()
                                .text_center()
                                .child(format!("{:+.2} s", self.lyric_offset as f64 / 1000.)),
                        )
                        .child(
                            button("sync-plus", "\u{E710}", "0.1 s", false).on_click(cx.listener(|app, _, _, cx| {
                                app.nudge_lyrics(100);
                                cx.notify();
                            })),
                        )
                        .child(
                            button("sync-reset", "\u{E777}", t("Reset"), false).on_click(cx.listener(|app, _, _, cx| {
                                app.reset_correction();
                                cx.notify();
                            })),
                        ),
                );
        }
        if tools.view == Sheet::Timing && self.lyrics_synced && self.lyric_style.edit.is_none() {
            panel = panel.child(self.sync_editor(cx));
        }
        panel = panel.when_some(tools.status, |d, note| {
            d.child(div().text_color(rgba(SECONDARY)).text_size(px(13.)).child(t(note)))
        });
        Some(
            deferred(
                div()
                    .absolute()
                    .inset_0()
                    .occlude()
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(rgba(0x00000070))
                    .child(panel),
            )
            .with_priority(5)
            .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn zero_stamped_intro_waits_for_a_positive_delay() {
        let delayed = Correction { offset: 1200, drift: 0 };
        assert_eq!(delayed.started(Duration::from_millis(1199)), None);
        assert_eq!(delayed.started(Duration::from_millis(1200)), Some(Duration::ZERO));
        let early = Correction { offset: -200, drift: 0 };
        assert_eq!(early.started(Duration::ZERO), Some(Duration::from_millis(200)));
    }

    #[test]
    fn align_and_seek_share_an_inverse_clock() {
        let first = (10_000, 11_250);
        let c = Correction::aligned(first, None).unwrap();
        assert_eq!(c.position(Duration::from_millis(11_250)), Duration::from_secs(10));
        let c = Correction::aligned((110_000, 112_250), Some(first)).unwrap();
        assert_eq!(c.drift, 10_000);
        assert_eq!(c.offset, 1150);
        assert_eq!(c.inverse(Duration::from_secs(110)), Duration::from_millis(112_250));
        for ms in [0, 100, 10000, 80000, 130500] {
            let time = Duration::from_millis(ms);
            assert_eq!(c.position(c.inverse(time)), time);
        }
        assert!(Correction::aligned((11_000, 13_000), Some(first)).is_none());
        assert!(Correction::aligned((110_000, 151_000), Some(first)).is_none());
    }
}
