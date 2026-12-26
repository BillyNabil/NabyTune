//! Lyric layout and a tap-to-sync editor. Timings are a draft until applied.
//! Existing .lrc files and provider caches are never replaced.
use super::*;

pub struct Preferences {
    pub size: u32,
    pub gap: u32,
    pub family: u32,
    pub alignment: u32,
    pub unavailable: bool,
    pub edit: Option<Draft>,
}

impl Preferences {
    pub fn load() -> Self {
        let read = |key, default| settings::get(key).and_then(|s| s.parse::<u32>().ok()).unwrap_or(default);
        Self {
            size: read("lyric_scale", 100).clamp(80, 130),
            gap: read("lyric_spacing", 100).clamp(60, 150),
            family: read("lyric_font", 0).min(2),
            alignment: read("lyric_align", 0).min(2),
            unavailable: false,
            edit: None,
        }
    }
    pub fn scale(&self) -> f32 {
        self.size as f32 / 100.0
    }
    pub fn spacing(&self) -> f32 {
        self.gap as f32 / 100.0
    }
    pub fn font(&self) -> &'static str {
        match self.family {
            1 => crate::fonts::family("Georgia"),
            2 => crate::fonts::family("Bahnschrift"),
            _ => display_font(),
        }
    }
    pub fn centered(&self, default: bool) -> bool {
        match self.alignment {
            1 => false,
            2 => true,
            _ => default,
        }
    }
}

#[derive(Default)]
pub struct Draft {
    lines: Vec<String>,
    stamps: Vec<Duration>,
}

impl Draft {
    pub(crate) fn rewind(&mut self) {
        self.stamps.clear();
    }
    fn mark(&mut self, at: Duration) -> bool {
        if self.stamps.len() == self.lines.len() || self.stamps.last().is_some_and(|last| at <= *last) {
            return false;
        }
        self.stamps.push(at);
        true
    }
    fn finish(self) -> Option<lyrics::Found> {
        if self.lines.is_empty() || self.lines.len() != self.stamps.len() {
            return None;
        }
        let lines = self
            .stamps
            .into_iter()
            .zip(self.lines)
            .map(|(at, text)| lyrics::Line::new(at, text))
            .collect();
        Some(lyrics::Found {
            lines,
            synced: true,
            source: "LRC",
            length: None,
        })
    }
}

fn encode(lines: &[lyrics::Line]) -> String {
    let mut out = String::new();
    for line in lines {
        use std::fmt::Write;
        let at = line.at;
        let _ = writeln!(
            out,
            "[{:02}:{:02}.{:03}]{}",
            at.as_secs() / 60,
            at.as_secs() % 60,
            at.subsec_millis(),
            line.text.replace(['\r', '\n'], " ")
        );
    }
    out
}

impl NabyTune {
    fn save_lrc(&self, cx: &mut Context<Self>) {
        let Lyrics::Ready(lines) = &self.lyrics else { return };
        let adjusted: Vec<_> = lines
            .iter()
            .map(|line| lyrics::Line::new(self.lyric_position(line.at), line.text.clone()))
            .collect();
        let text = encode(&adjusted);
        let destination = cx.prompt_for_new_path(&snapshot::pictures_dir(), Some("NabyTune.lrc"));
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(path))) = destination.await else { return };
            let written = cx
                .background_executor()
                .spawn(async move {
                    use std::io::Write;
                    std::fs::File::create_new(path)?.write_all(text.as_bytes())
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.note(
                    t(if written.is_ok() {
                        "Lyrics exported"
                    } else {
                        "Choose a new file name and try again."
                    }),
                    cx,
                )
            });
        })
        .detach();
    }

    pub(super) fn stamp_draft(&mut self, at: Duration, cx: &mut Context<Self>) {
        let Some(draft) = &mut self.lyric_style.edit else { return };
        if draft.lines.len() == draft.stamps.len() {
            return;
        }
        if draft.mark(at) {
            self.lyric_tools.start_editing();
        } else {
            self.timing_feedback("Move past the previous timestamp first.", cx);
        }
    }

    pub(crate) fn sync_editor(&self, cx: &mut Context<Self>) -> AnyElement {
        use library_page::button;
        let modal = self.lyric_tools.view == lyric_sync::Sheet::Timing;
        let mut bar = div().flex().items_center().flex_wrap().gap_2().when(!modal, |d| d.p_4());
        let Lyrics::Ready(lines) = &self.lyrics else {
            return bar.child(t("Play a song with lyrics to edit timing")).into_any_element();
        };
        if let Some(draft) = self.lyric_style.edit.as_ref() {
            let n = draft.stamps.len();
            let done = draft.lines.len() == n;
            bar = bar
                .child(
                    div()
                        .w_full()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .rounded_lg()
                        .p_3()
                        .bg(rgba(SUBTLE))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .text_size(px(12.))
                                .text_color(rgba(SECONDARY))
                                .child(format!("{} / {}", (n + 1).min(draft.lines.len()), draft.lines.len()))
                                .child(chrome::clock(self.now())),
                        )
                        .child(
                            div()
                                .w_full()
                                .h(px(64.))
                                .overflow_hidden()
                                .flex()
                                .items_center()
                                .text_size(px(17.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(draft.lines.get(n).cloned().unwrap_or_else(|| t("All lines marked").into())),
                        )
                        .child(
                            div()
                                .w_full()
                                .truncate()
                                .h(px(22.))
                                .text_size(px(13.))
                                .text_color(rgba(SECONDARY))
                                .child(draft.lines.get(n + 1).cloned().unwrap_or_default()),
                        ),
                )
                .child(
                    button("sync-mark", "\u{E768}", t(if done { "Apply timing" } else { "Mark line" }), true)
                        .on_mouse_down(gpui::MouseButton::Left, cx.listener(Self::timing_pressed))
                        .on_click(cx.listener(move |app, event, _, cx| {
                            if done {
                                if let Some(edition) = app.lyric_style.edit.take().and_then(Draft::finish) {
                                    app.lyric_revision = app.lyric_revision.wrapping_add(1);
                                    app.lyric_options.retain(|o| o.source != "LRC");
                                    app.lyric_options.insert(0, edition);
                                    app.extras_cache.retain(|k, _| !k.ends_with(":LRC"));
                                    app.show_lyrics(0, cx);
                                    app.reset_correction();
                                    app.timing_feedback("Timing applied. Export LRC to keep it.", cx);
                                }
                            } else {
                                let at = app.timing_click(event);
                                app.stamp_draft(at, cx);
                            }
                            cx.notify();
                        })),
                )
                .child(
                    button("sync-undo", "\u{E7A7}", t("Undo"), false)
                        .px_2()
                        .on_click(cx.listener(|app, _, _, cx| {
                            if let Some(draft) = &mut app.lyric_style.edit {
                                draft.stamps.pop();
                                app.lyric_tools.start_editing();
                            }
                            cx.notify();
                        })),
                )
                .child(
                    button("sync-cancel", "\u{E711}", t("Cancel"), false)
                        .px_2()
                        .on_click(cx.listener(|app, _, _, cx| {
                            app.lyric_style.edit = None;
                            app.lyric_tools.start_editing();
                            cx.notify();
                        })),
                );
        } else {
            if let Some(line) = self.sung_line().filter(|_| !modal).and_then(|i| lines.get(i)) {
                bar = bar.child(
                    div()
                        .w_full()
                        .truncate()
                        .child(format!("{:+} ms   {}", self.lyric_offset, line.text)),
                );
            }
            bar = bar
                .child(
                    button("sync-start", "\u{E70F}", t("Edit timing"), false).on_click(cx.listener(|app, _, _, cx| {
                        if let Lyrics::Ready(lines) = &app.lyrics {
                            let lines = lines.iter().filter(|l| !l.text.trim().is_empty()).map(|l| l.text.clone()).collect();
                            app.lyric_style.edit = Some(Draft { lines, stamps: vec![] });
                            app.lyric_tools.start_editing();
                            cx.notify();
                        }
                    })),
                )
                .when(self.lyrics_synced, |d| {
                    d.child(
                        button("sync-export", "\u{E74E}", t("Export LRC"), false).on_click(cx.listener(|app, _, _, cx| app.save_lrc(cx))),
                    )
                });
        }
        bar.into_any_element()
    }
}

#[test]
fn edited_timestamps_must_increase_and_round_trip() {
    let mut d = Draft {
        lines: vec!["first".into(), "kedua".into()],
        stamps: vec![],
    };
    assert!(d.mark(Duration::from_millis(234)));
    assert!(!d.mark(Duration::ZERO));
    assert!(d.mark(Duration::from_millis(62345)));
    assert!(!d.mark(Duration::from_secs(90)));
    let text = encode(&d.finish().unwrap().lines);
    assert_eq!(lyrics::parse_lrc(&text)[1].at, Duration::from_millis(62345));
}
