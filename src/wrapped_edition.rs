//! Wrapped prints. The picker, the full preview and the export share one set of
//! coordinates. At thumbnail size only the shape of small text is painted.
use super::*;
use crate::sleeve::{mix, Inks};

struct Print<'a> {
    d: &'a CardData,
    inks: Inks,
    scale: f32,
    fg: u32,
    bg: u32,
}

type Line = (f32, f32, f32);

impl Print<'_> {
    fn block(&self, x: f32, y: f32, w: f32, h: f32, c: u32) -> gpui::Div {
        let z = self.scale;
        div().absolute().left(px(x * z)).top(px(y * z)).w(px(w * z)).h(px(h * z)).bg(rgb(c))
    }

    fn rule(&self, x: f32, y: f32, w: f32) -> gpui::Div {
        self.block(x, y, w, 1., mix(self.fg, self.bg, 63))
    }

    fn circle(&self, x: f32, y: f32, w: f32, c: u32) -> gpui::Div {
        self.block(x, y, w, w, c).rounded_full()
    }

    fn line(&self, (x, y, w): Line, size: f32, content: impl AsRef<str>) -> gpui::Div {
        let z = self.scale;
        let text = content.as_ref().trim();
        if z < 1. {
            let width = (text.chars().count() as f32 * size * 0.52).min(w);
            return self.block(x, y + size * 0.24, width, size * 0.58, self.fg);
        }
        div()
            .absolute()
            .left(px(x))
            .top(px(y))
            .w(px(w))
            .font_family(crate::text_font())
            .text_size(px(size))
            .line_height(px(size * 1.22))
            .truncate()
            .child(text.to_owned())
    }

    fn mark(&self, pos: Line, value: impl AsRef<str>) -> gpui::Div {
        self.line(pos, 13., value)
            .font_family(crate::fonts::family(MONO))
            .font_weight(FontWeight::SEMIBOLD)
    }

    fn title(&self, pos: Line, size: f32, value: impl AsRef<str>) -> gpui::Div {
        let s = value.as_ref();
        let units: f32 = s
            .chars()
            .map(|c| match c {
                'i' | 'j' | 'l' | 'I' | ' ' | '.' | ',' | ':' | '\'' => 0.30,
                'W' | 'M' | 'w' | 'm' => 0.92,
                _ if c.is_ascii_uppercase() => 0.70,
                _ if c.is_ascii() => 0.57,
                _ => 1.,
            })
            .sum();
        let size = (pos.2 / units.max(1.)).clamp(14., size);
        self.line(pos, size, s).font_family(display_font()).font_weight(FontWeight::BOLD)
    }

    fn art(&self, n: usize, x: f32, y: f32, w: f32, h: f32) -> gpui::Div {
        let cover = if n == 0 { self.d.big_cover() } else { self.d.cover(n) };
        let base = self.block(x, y, w, h, mix(self.fg, self.bg, 89)).overflow_hidden();
        if let Some(cover) = cover {
            return base.child(gpui::img(cover).size_full().object_fit(gpui::ObjectFit::Cover));
        }
        // Missing artwork remains an index number, never a substitute album.
        let number = if n < self.d.songs_top.len() {
            format!("{:02}", n + 1)
        } else {
            "—".into()
        };
        let size = w.min(h) * 0.38;
        base.child(
            self.line((0., h * 0.5 - size * 0.61, w), size, number)
                .font_family(crate::fonts::family(MONO))
                .text_center(),
        )
    }

    fn sheet(&self) -> gpui::Div {
        div()
            .relative()
            .flex_none()
            .w(px(CARD_W * self.scale))
            .h(px(CARD_H * self.scale))
            .overflow_hidden()
            .bg(rgb(self.bg))
            .text_color(rgb(self.fg))
    }

    fn mast(&self) -> gpui::Div {
        self.sheet()
            .child(
                self.line((26., 21., 189.), 16., "NabyTune  /  Wrapped")
                    .font_weight(FontWeight::SEMIBOLD),
            )
            .child(self.mark((217., 24., 237.), self.d.label.to_uppercase()).text_right())
    }

    fn summary(&self, sheet: gpui::Div) -> gpui::Div {
        self.figures(sheet, ("MINUTES", self.d.minutes))
    }

    fn figures(&self, mut sheet: gpui::Div, first: (&'static str, u32)) -> gpui::Div {
        let y = 514.;
        let d = self.d;
        sheet = sheet.child(self.rule(26., y, 428.));
        for (n, (name, number)) in [first, ("PLAYS", d.plays), ("SONGS", d.songs), ("ARTISTS", d.artists)]
            .into_iter()
            .enumerate()
        {
            let x = 26. + n as f32 * 110.;
            sheet = sheet
                .child(self.mark((x, y + 12., 102.), t(name)))
                .child(self.title((x, y + 32., 102.), 25., grouped(number)));
        }
        sheet
    }

    fn song(&self) -> (&str, &str) {
        self.d
            .songs_top
            .first()
            .map(|s| (s.title.as_str(), s.artist.as_str()))
            .unwrap_or((t("No plays yet"), ""))
    }

    fn lead_artist(&self) -> &str {
        self.d.artists_top.first().map_or("—", |a| a.name.as_str())
    }

    fn disc(&self, x: f32, y: f32, side: f32) -> gpui::Div {
        let mut disc = self.circle(x, y, side, 0x131314);
        if self.scale == 1. {
            for n in 1..10 {
                let offset = side * 0.029 * n as f32;
                disc = disc.child(
                    self.circle(offset, offset, side - 2. * offset, 0x131314)
                        .border_1()
                        .border_color(rgb(0x292929)),
                );
            }
        }
        disc.child(self.circle(side * 0.32, side * 0.32, side * 0.36, self.inks.spot))
            .child(self.circle(side * 0.484, side * 0.484, side * 0.032, self.inks.light))
    }

    fn chart(&self, sheet: gpui::Div, y: f32, height: f32) -> gpui::Div {
        let mut chart = sheet;
        for (i, v) in hourly_levels(&self.d.by_hour).into_iter().enumerate() {
            let x = 26. + 18. * i as f32;
            let col = if Some(i) == self.d.hour {
                self.fg
            } else {
                mix(self.fg, self.bg, 50)
            };
            chart = chart.child(self.block(x, y - height * v, 13., height * v, col));
            if i % 6 == 0 {
                chart = chart.child(self.mark((x, y + 10., 70.), format!("{i:02}:00")));
            }
        }
        chart.child(self.rule(26., y, 428.))
    }

    fn songs(&self, mut sheet: gpui::Div) -> gpui::Div {
        let (top, step) = (161., 66.);
        for (n, song) in self.d.songs_top.iter().enumerate() {
            let y = top + n as f32 * step;
            let x = 114.;
            let pos = (x, y + 7., 380. - x);
            sheet = sheet
                .child(self.rule(26., y, 428.))
                .child(self.mark((26., y + step * 0.5 - 8., 26.), format!("{:02}", n + 1)))
                .child(self.art(n, 56., y + 8., 46., 46.))
                .child(self.title(pos, 20., &song.title))
                .child(self.line((x, y + 32., 380. - x), 14., &song.artist).opacity(0.76))
                .child(self.mark((381., y + step * 0.5 - 8., 73.), grouped(song.plays)).text_right());
        }
        sheet
    }
}

fn hourly_levels(hours: &[f32; 24]) -> [f32; 24] {
    let peak = hours.iter().copied().fold(0f32, f32::max);
    if peak <= 0. {
        return [0.; 24];
    }
    hours.map(|h| (h / peak).clamp(0., 1.))
}

pub(super) fn render(style: WrappedStyle, d: &CardData, small: bool) -> gpui::Div {
    use WrappedStyle::*;
    let inks = d.inks;
    let (bg, fg) = match style {
        Vinyl | Ticket | Postcard | Magazine | Numbers => (inks.paper, inks.ink),
        Hours | Sleeve | Gallery => (inks.matte, inks.light),
        Contact | Cassette | Duet => (inks.ink, inks.light),
        Tracklist => (mix(0xe2e9f3, inks.paper, 35), inks.ink),
        Lineup => (mix(0x252421, inks.matte, 40), inks.paper),
        Poster => (mix(0xf1ca50, inks.spot, 14), inks.ink),
        Minimal => (0xffffff, 0x141414),
        Receipt => (0xebe9e2, 0x24231f),
        InstantPrint => (0xfbf9f1, 0x191716),
        Index => (mix(0xf6f5ee, inks.paper, 21), inks.ink),
    };
    let p = Print {
        d,
        inks,
        scale: if small { 0.10 } else { 1. },
        fg,
        bg,
    };
    let (song, artist) = p.song();
    let minutes = grouped(d.minutes);
    if d.songs_top.is_empty() && d.artists_top.is_empty() && d.plays == 0 {
        return p
            .mast()
            .child(p.rule(26., 61., 428.))
            .child(p.title((26., 248., 428.), 38., t("No plays yet")).text_center());
    }
    match style {
        Index => {
            let mut page = p
                .mast()
                .child(p.rule(26., 60., 428.))
                .child(
                    p.title((26., 74., 236.), 59., &minutes)
                        .font_family(crate::fonts::family(SERIF))
                        .font_weight(FontWeight::NORMAL),
                )
                .child(p.line((28., 149., 222.), 16., crate::i18n::minute_label(d.minutes as usize, true)))
                .child(p.art(0, 283., 78., 171., 171.))
                .child(p.mark((28., 212., 222.), t("TOP SONGS")));
            for (n, s) in d.songs_top.iter().enumerate() {
                let y = 270. + n as f32 * 47.;
                page = page
                    .child(p.rule(26., y, 428.))
                    .child(p.mark((26., y + 16., 32.), format!("{:02}", n + 1)))
                    .child(p.title((64., y + 11., 228.), 19., &s.title))
                    .child(p.line((304., y + 13., 150.), 15., &s.artist).text_right());
            }
            p.figures(page, ("DAY STREAK", d.streak))
        }
        Vinyl => {
            let page = p
                .mast()
                .child(p.disc(146., 86., 310.))
                .child(p.art(0, 24., 77., 328., 328.))
                .child(p.title((26., 426., 428.), 31., song))
                .child(p.line((27., 469., 426.), 18., artist));
            p.summary(page)
        }
        Ticket => {
            let mut page = p
                .sheet()
                .child(p.block(0., 0., 480., 72., fg))
                .child(p.title((24., 17., 221.), 28., "NabyTune").text_color(rgb(bg)))
                .child(p.mark((254., 29., 201.), d.label.to_uppercase()).text_right().text_color(rgb(bg)))
                .child(p.mark((26., 96., 418.), t("TOP ARTIST")))
                .child(
                    p.title((24., 115., 432.), 64., p.lead_artist())
                        .font_family(crate::fonts::family(IMPACT))
                        .font_weight(FontWeight::NORMAL),
                )
                .child(p.art(0, 25., 220., 178., 178.))
                .child(p.mark((230., 224., 215.), t("TOP SONG")))
                .child(p.title((230., 248., 221.), 24., song))
                .child(p.line((230., 284., 220.), 16., artist))
                .child(p.mark((230., 341., 219.), t("MINUTES LISTENED")))
                .child(p.title((230., 359., 212.), 32., &minutes));
            for x in 0..30 {
                page = page.child(p.block(x as f32 * 16., 432., 9., 1., fg));
            }
            page.child(p.mark((26., 461., 203.), t("FAVOURITE HOUR")))
                .child(p.title((26., 483., 201.), 44., d.hour_text()))
                .child(p.mark((263., 461., 190.), t("DAY STREAK")))
                .child(p.title((263., 483., 190.), 44., grouped(d.streak)))
                .child(p.rule(26., 551., 428.))
                .child(p.mark((26., 564., 428.), "NABYTUNE   /   WRAPPED"))
        }
        Hours => {
            let page = p
                .mast()
                .child(p.mark((27., 99., 380.), t("FAVOURITE HOUR")))
                .child(p.title((21., 106., 438.), 114., d.hour_text()).text_color(rgb(inks.accent)))
                .child(p.line((27., 428., 426.), 16., t("TOP ARTIST")))
                .child(p.title((26., 451., 428.), 30., p.lead_artist()));
            p.summary(p.chart(page, 352., 117.))
        }
        Contact => {
            let mut page = p
                .mast()
                .child(p.art(0, 26., 77., 308., 308.))
                .child(p.title((26., 411., 428.), 36., song))
                .child(p.line((26., 462., 428.), 20., artist));
            for n in 1..=4 {
                if n < d.songs_top.len() {
                    let y = 77. + (n - 1) as f32 * 80.;
                    page = page
                        .child(p.art(n, 344., y, 68., 68.))
                        .child(p.mark((420., y, 36.), format!("{:02}", n + 1)));
                }
            }
            p.summary(page)
        }
        Lineup => {
            let mut page = p
                .mast()
                .child(p.rule(26., 62., 428.))
                .child(p.mark((26., 88., 428.), t("TOP ARTISTS")).text_center());
            for (n, act) in d.artists_top.iter().enumerate() {
                let y = [125., 231., 308., 372., 426.][n];
                let size = [77., 55., 43., 34., 28.][n];
                page = page.child(
                    p.title((24., y, 432.), size, act.name.to_uppercase())
                        .font_family(crate::fonts::family(IMPACT))
                        .font_weight(FontWeight::NORMAL)
                        .text_center(),
                );
            }
            p.summary(page)
        }
        Postcard => p
            .sheet()
            .child(p.art(0, 18., 18., 444., 321.))
            .child(
                p.line((27., 356., 423.), 15., d.label.to_uppercase())
                    .font_family(crate::fonts::family(MONO)),
            )
            .child(
                p.title((26., 388., 429.), 39., song)
                    .font_family(crate::fonts::family(SERIF))
                    .font_weight(FontWeight::NORMAL)
                    .italic(),
            )
            .child(p.line((28., 449., 423.), 21., artist))
            .child(p.rule(26., 512., 428.))
            .child(p.title((26., 529., 164.), 32., &minutes))
            .child(p.mark((27., 569., 186.), t("MINUTES")))
            .child(p.line((218., 541., 235.), 19., "NabyTune Wrapped").text_right()),
        Tracklist => {
            let page = p
                .mast()
                .child(p.title((25., 72., 430.), 41., t("Top songs")).font_weight(FontWeight::SEMIBOLD))
                .child(p.mark((310., 137., 144.), t("PLAYS")).text_right());
            p.summary(p.songs(page))
        }
        Sleeve => p
            .sheet()
            .child(p.art(0, 0., 0., 480., 421.))
            .child(p.title((24., 438., 434.), 40., song))
            .child(p.line((26., 492., 428.), 20., artist).text_color(rgb(inks.accent)))
            .child(p.rule(26., 537., 428.))
            .child(p.mark((26., 555., 198.), d.label.to_uppercase()))
            .child(
                p.mark(
                    (238., 555., 216.),
                    format!("{} {}", minutes, crate::i18n::minute_label(d.minutes as usize, false)),
                )
                .text_right(),
            ),
        Poster => p
            .sheet()
            .child(
                p.title((17., 3., 446.), 98., "WRAPPED")
                    .font_family(crate::fonts::family(IMPACT))
                    .font_weight(FontWeight::NORMAL),
            )
            .child(p.block(24., 130., 432., 6., fg))
            .child(p.art(0, 24., 154., 225., 225.))
            .child(p.mark((268., 157., 184.), t("MINUTES")))
            .child(p.title((266., 177., 191.), 48., &minutes))
            .child(p.mark((268., 262., 184.), t("PLAYS")))
            .child(p.title((266., 282., 191.), 48., grouped(d.plays)))
            .child(
                p.title((20., 397., 440.), 68., artist.to_uppercase())
                    .font_family(crate::fonts::family(IMPACT))
                    .font_weight(FontWeight::NORMAL),
            )
            .child(p.line((26., 481., 426.), 20., song))
            .child(p.block(24., 533., 432., 3., fg))
            .child(p.mark((24., 553., 150.), "NABYTUNE"))
            .child(p.mark((185., 553., 270.), d.label.to_uppercase()).text_right()),
        Minimal => {
            let page = p
                .mast()
                .child(p.art(0, 151., 118., 178., 178.))
                .child(
                    p.title((26., 322., 428.), 28., song)
                        .font_family(crate::fonts::family(SERIF))
                        .font_weight(FontWeight::NORMAL)
                        .text_center(),
                )
                .child(p.line((26., 369., 428.), 16., artist).text_center());
            p.summary(page)
        }
        Receipt => {
            let mut page = p
                .sheet()
                .child(
                    p.line((36., 30., 408.), 26., "NabyTune")
                        .font_family(crate::fonts::family(TYPEWRITER))
                        .font_weight(FontWeight::BOLD)
                        .text_center(),
                )
                .child(p.mark((30., 72., 420.), d.label.to_uppercase()).text_center())
                .child(p.rule(32., 108., 416.))
                .child(p.mark((32., 126., 245.), t("TOP SONGS")))
                .child(p.mark((342., 126., 106.), t("PLAYS")).text_right());
            for (n, s) in d.songs_top.iter().enumerate() {
                let y = 162. + n as f32 * 33.;
                page = page
                    .child(p.line((32., y, 312.), 17., &s.title).font_family(crate::fonts::family(TYPEWRITER)))
                    .child(
                        p.line((359., y, 89.), 17., grouped(s.plays))
                            .font_family(crate::fonts::family(TYPEWRITER))
                            .text_right(),
                    );
            }
            page = page.child(p.rule(32., 348., 416.));
            for (n, (label, num)) in [("SONGS", d.songs), ("ARTISTS", d.artists), ("MINUTES LISTENED", d.minutes)]
                .into_iter()
                .enumerate()
            {
                let y = 370. + n as f32 * 36.;
                page = page.child(p.mark((32., y, 265.), t(label))).child(
                    p.line((297., y, 151.), 17., grouped(num))
                        .font_family(crate::fonts::family(TYPEWRITER))
                        .text_right(),
                );
            }
            page.child(p.rule(32., 491., 416.))
                .child(
                    p.line((32., 520., 416.), 18., p.lead_artist())
                        .font_family(crate::fonts::family(TYPEWRITER))
                        .text_center(),
                )
                .child(p.mark((32., 550., 416.), t("TOP ARTIST")).text_center())
        }
        Duet => {
            let mut page = p.mast().child(p.rule(26., 64., 428.));
            for (n, s) in d.songs_top.iter().take(2).enumerate() {
                let x = if d.songs_top.len() == 1 { 135. } else { 26. + 219. * n as f32 };
                page = page
                    .child(p.mark((x, 113., 206.), format!("{:02}", n + 1)))
                    .child(p.art(n, x, 139., 209., 209.))
                    .child(p.title((x, 367., 208.), 23., &s.title))
                    .child(p.line((x, 405., 208.), 17., &s.artist).text_color(rgb(inks.accent)))
                    .child(p.mark((x, 451., 208.), format!("{} {}", grouped(s.plays), t("PLAYS"))));
            }
            p.summary(page)
        }
        Gallery => {
            let mut page = p
                .mast()
                .child(p.art(0, 26., 76., 428., 222.))
                .child(p.title((26., 320., 428.), 30., song).font_family(crate::fonts::family(SERIF)))
                .child(p.line((27., 365., 426.), 17., artist));
            for (n, _) in d.songs_top.iter().enumerate() {
                page = page.child(p.art(n, 26. + n as f32 * 87., 412., 80., 80.));
            }
            p.summary(page)
        }
        Cassette => {
            let mut page = p
                .mast()
                .child(p.rule(26., 61., 428.))
                .child(p.block(26., 90., 428., 125., inks.paper))
                .child(p.circle(64., 117., 71., inks.ink))
                .child(p.circle(345., 117., 71., inks.ink))
                .child(p.circle(88., 141., 23., inks.paper))
                .child(p.circle(369., 141., 23., inks.paper))
                .child(p.title((147., 117., 186.), 36., &minutes).text_center().text_color(rgb(inks.ink)))
                .child(p.mark((147., 166., 186.), t("MINUTES")).text_center().text_color(rgb(inks.ink)))
                .child(p.mark((26., 259., 211.), t("SIDE A · TOP SONGS")).text_color(rgb(inks.accent)))
                .child(p.mark((250., 259., 204.), t("SIDE B · TOP ARTISTS")).text_color(rgb(inks.accent)));
            for n in 0..5 {
                let y = 305. + n as f32 * 46.;
                if let Some(s) = d.songs_top.get(n) {
                    page = page.child(p.title((26., y, 202.), 18., &s.title));
                }
                if let Some(a) = d.artists_top.get(n) {
                    page = page.child(p.line((250., y, 204.), 18., &a.name));
                }
            }
            page.child(p.rule(26., 540., 428.))
                .child(p.mark((26., 555., 428.), format!("{} {}", grouped(d.plays), t("PLAYS"))))
        }
        InstantPrint => p
            .sheet()
            .child(p.art(0, 23., 23., 434., 434.))
            .child(
                p.title((27., 478., 420.), 28., song)
                    .font_family(crate::fonts::family(SERIF))
                    .italic()
                    .font_weight(FontWeight::NORMAL),
            )
            .child(p.line((28., 523., 417.), 17., artist))
            .child(p.mark(
                (28., 563., 200.),
                format!("{} {}", minutes, crate::i18n::minute_label(d.minutes as usize, false)),
            ))
            .child(p.mark((231., 563., 221.), d.label.to_uppercase()).text_right()),
        Numbers => {
            let mut page = p
                .mast()
                .child(p.rule(26., 62., 428.))
                .child(p.title((20., 69., 440.), 100., &minutes))
                .child(p.mark((28., 199., 418.), t("MINUTES LISTENED")))
                .child(p.block(0., 256., 480., 344., fg));
            for (n, (key, value)) in [
                ("PLAYS", d.plays),
                ("ARTISTS", d.artists),
                ("SONGS", d.songs),
                ("DAY STREAK", d.streak),
            ]
            .into_iter()
            .enumerate()
            {
                let x = 26. + 223. * (n % 2) as f32;
                let y = 286. + 144. * (n / 2) as f32;
                page = page
                    .when(small, |d| {
                        d.child(p.block(x, y + 12., 110., 34., bg)).child(p.block(x, y + 79., 58., 8., bg))
                    })
                    .when(!small, |d| {
                        d.child(p.title((x, y, 199.), 52., grouped(value)).text_color(rgb(bg)))
                            .child(p.mark((x, y + 79., 199.), t(key)).text_color(rgb(bg)))
                    });
            }
            page
        }
        Magazine => p
            .sheet()
            .child(
                p.line((21., 10., 437.), 74., "NabyTune")
                    .font_family(crate::fonts::family(SERIF))
                    .italic()
                    .text_center(),
            )
            .child(p.mark((24., 112., 151.), "WRAPPED"))
            .child(p.mark((185., 112., 269.), d.label.to_uppercase()).text_right())
            .child(p.art(0, 0., 146., 480., 294.))
            .child(p.title((25., 453., 432.), 40., artist).font_family(crate::fonts::family(SERIF)))
            .child(p.rule(26., 515., 428.))
            .child(p.line((26., 536., 244.), 19., song))
            .child(
                p.mark(
                    (272., 541., 182.),
                    format!("{} {}", minutes, crate::i18n::minute_label(d.minutes as usize, false)),
                )
                .text_right(),
            ),
    }
}

#[test]
fn hour_chart_uses_only_the_selected_period_and_handles_empty_data() {
    assert_eq!(hourly_levels(&[0.; 24]), [0.; 24]);
    let mut hours = [0.; 24];
    hours[8] = 10.;
    hours[13] = 50.;
    let heights = hourly_levels(&hours);
    assert_eq!(heights[8], 0.2);
    assert_eq!(heights[13], 1.);
    assert_eq!(heights[10], 0.);
}
