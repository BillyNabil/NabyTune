//! Wrapped preview, print styles and export. The export view owns an immutable
//! snapshot of the data and renders just the card, independent of page scroll.
use super::*;

#[path = "wrapped_edition.rs"]
mod edition;

struct Preview(WrappedStyle, CardData);

impl Render for Preview {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .font_family(crate::text_font())
            .text_color(rgb(0xffffff))
            .child(draw_card(self.0, &self.1))
    }
}

impl NabyTune {
    // ---- Wrapped -------------------------------------------------------------------

    /// What a Wrapped card shows, gathered once for whichever style draws it.
    fn card_data(&self, s: &Summary) -> CardData {
        let art = |id: &str| self.art.get(id).map(|a| a.small.clone());
        let top = s.top_songs.first();
        let big = top.and_then(|x| self.art.get(&big_key(&x.video_id))).map(|a| a.small.clone());
        let covers: Vec<_> = s.top_songs.iter().take(5).map(|x| art(&x.video_id)).collect();
        let inks = crate::sleeve::Inks::from_cover(big.as_deref().or_else(|| covers.first().and_then(Option::as_deref)));
        CardData {
            label: s.label.clone(),
            minutes: s.minutes,
            plays: s.plays,
            songs: s.songs,
            artists: s.artists,
            streak: s.longest_streak,
            hour: s.favourite_hour(),
            by_hour: s.by_hour,
            songs_top: s.top_songs.iter().take(5).cloned().collect(),
            artists_top: s.top_artists.iter().take(5).cloned().collect(),
            covers,
            big,
            inks,
        }
    }

    pub(super) fn wrapped_section(&mut self, s: &Summary, cx: &mut Context<Self>) -> gpui::Div {
        let style = self.stats.style;
        if style.big_cover() {
            if let Some(top) = s.top_songs.first() {
                if let (Some(url), false) = (top.thumbnail.clone(), local::is_local(&top.video_id)) {
                    self.fetch_art_at(big_key(&top.video_id), url, 544, 400, cx);
                }
            }
        }
        let data = self.card_data(s);
        let card = draw_card(style, &data).shadow(vec![
            BoxShadow::new(px(0.0), px(16.0), gpui::hsla(0.0, 0.0, 0.0, 0.4)).blur_radius(px(36.0))
        ]);

        let mut grid = div().w(px(258.)).flex().flex_wrap().gap(px(6.));
        for (n, option) in WrappedStyle::ALL.into_iter().enumerate() {
            let on = option == style;
            grid = grid.child(
                crate::controls::control(div().id(("wrapped-style", n)), t(option.name()))
                    .w(px(82.))
                    .p(px(3.0))
                    .flex()
                    .flex_col()
                    .gap(px(3.))
                    .rounded(px(5.0))
                    .cursor_pointer()
                    .border_2()
                    .border_color(if on { rgb(accent()) } else { rgba(0x0000_0000) })
                    .hover(|s| s.bg(rgba(SUBTLE)))
                    .items_center()
                    .aria_selected(on)
                    .child(edition::render(option, &data, true))
                    .child(
                        div()
                            .w_full()
                            .pb(px(2.0))
                            .text_center()
                            .truncate()
                            .text_size(px(11.0))
                            .when(on, |d| d.font_weight(FontWeight::SEMIBOLD))
                            .text_color(if on { rgb(0xffffff) } else { rgba(SECONDARY) })
                            .child(if option == WrappedStyle::Vinyl {
                                t("Record")
                            } else {
                                t(option.name())
                            }),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.stats.style = option;
                        this.stats.note = None;
                        settings::set("wrapped_style", option.key());
                        cx.notify();
                    })),
            );
        }
        let picker = div()
            .flex()
            .flex_col()
            .gap_3()
            .child(div().text_size(px(14.0)).font_weight(FontWeight::SEMIBOLD).child(t("Card style")))
            .child(grid)
            .child(div().w(px(258.)).text_size(px(12.0)).text_color(rgba(TERTIARY)).child(t(
                "Something on the card you'd rather not share? Hover it in Top songs or Top artists and press Hide.",
            )));
        let save = div()
            .flex()
            .items_center()
            .gap_3()
            .child(
                pill_button("save-wrapped", "\u{E74E}", t("Save as picture"), true)
                    .on_click(cx.listener(move |this, _, _, cx| this.save_wrapped(style, data.clone(), cx))),
            )
            .when_some(self.stats.note.clone(), |d, note| {
                d.child(div().flex_1().min_w_0().text_size(px(12.0)).text_color(rgba(SECONDARY)).child(note))
            });
        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .child(Self::heading(t("Your Wrapped"), 20.0))
                    .child(
                        div()
                            .text_size(px(12.0))
                            .text_color(rgba(TERTIARY))
                            .child(t("Your stretch on one card. Pick a style, then save it as a picture to share.")),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_start()
                    .gap_4()
                    .child(div().w(px(CARD_W)).flex_none().flex().flex_col().gap_4().child(card).child(save))
                    .child(picker),
            )
    }

    fn save_wrapped(&mut self, style: WrappedStyle, data: CardData, cx: &mut Context<Self>) {
        if self.stats.exporting {
            return;
        }
        self.stats.exporting = true;
        self.stats.note = Some(t("Saving…").into());
        cx.notify();
        let stem = format!("NabyTune Wrapped {} - {}", self.stats.period_label(), t(style.name()));
        let bounds = Bounds::centered(None, gpui::size(px(CARD_W), px(CARD_H)), cx);
        let app = cx.entity();
        cx.defer(move |cx| {
            let opened = cx.open_window(
                gpui::WindowOptions {
                    window_bounds: Some(gpui::WindowBounds::Windowed(bounds)),
                    titlebar: None,
                    focus: false,
                    kind: gpui::WindowKind::PopUp,
                    is_resizable: false,
                    is_movable: false,
                    is_minimizable: false,
                    ..Default::default()
                },
                |_, cx| cx.new(|_| Preview(style, data)),
            );
            app.update(cx, |app, cx| {
                let Ok(preview) = opened else {
                    app.stats.exporting = false;
                    app.stats.note = Some(t("Could not open the Wrapped preview").into());
                    cx.notify();
                    return;
                };
                cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(Duration::from_millis(250)).await;
                    let frame = match preview.update(cx, |_, window, _| crate::floating_window::hwnd(window)) {
                        Ok(hwnd) => cx.background_executor().spawn(async move { snapshot::capture_preview(hwnd) }).await,
                        Err(_) => Err(anyhow::anyhow!("preview closed")),
                    };
                    let _ = preview.update(cx, |_, window, _| window.remove_window());
                    let result = cx
                        .background_executor()
                        .spawn(async move {
                            let path = snapshot::unique_name(&snapshot::pictures_dir(), &stem);
                            snapshot::save_card(&frame?, &path)?;
                            anyhow::Ok(path)
                        })
                        .await;
                    let _ = this.update(cx, |app, cx| {
                        app.stats.exporting = false;
                        app.stats.note = Some(match result {
                            Ok(path) => tf("Saved to {}", &[&path.display()]).into(),
                            Err(e) => tf("Couldn't save it: {}", &[&format!("{e:#}")]).into(),
                        });
                        cx.notify();
                    });
                })
                .detach();
            });
        });
    }
}

/// What a Wrapped card shows.
#[derive(Clone)]
struct CardData {
    inks: crate::sleeve::Inks,
    label: String,
    minutes: u32,
    plays: u32,
    songs: u32,
    artists: u32,
    /// The longest run of days in a row.
    streak: u32,
    hour: Option<usize>,
    by_hour: [f32; 24],
    /// Up to five each.
    songs_top: Vec<SongStat>,
    artists_top: Vec<ArtistStat>,
    /// The top songs' covers, row-sized, in order.
    covers: Vec<Option<Arc<RenderImage>>>,
    /// The top song's cover, large, once fetched.
    big: Option<Arc<RenderImage>>,
}

impl CardData {
    fn hour_text(&self) -> String {
        self.hour.map(clock_hour).unwrap_or_else(|| "—".into())
    }

    fn cover(&self, i: usize) -> Option<Arc<RenderImage>> {
        self.covers.get(i).cloned().flatten()
    }

    /// The top song's cover, as large as there is.
    fn big_cover(&self) -> Option<Arc<RenderImage>> {
        self.big.clone().or_else(|| self.cover(0))
    }
}

fn draw_card(style: WrappedStyle, d: &CardData) -> gpui::Div {
    edition::render(style, d, false)
}
