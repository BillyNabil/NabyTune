//! Sharing a song: its YouTube Music link, copied for pasting into a chat or anywhere else.
//! A short note in the dock says it's done; the same note carries other small news
//! (a listen-along invite copied, a Blend made) and goes away on its own.

use std::time::{Duration, Instant};

use gpui::{div, prelude::*, px, rgb, rgba, ClipboardItem, Context, SharedString};

use crate::i18n::{t, tf};
use crate::{NabyTune, Track, icon_font, SECONDARY, SUBTLE_STRONG};

/// How long a note stays in the dock.
const NOTE: Duration = Duration::from_secs(4);

/// The song's page on YouTube Music: it opens there, or in the YouTube Music app on a phone.
pub(crate) fn song_link(video_id: &str) -> String {
    format!("https://music.youtube.com/watch?v={video_id}")
}

/// A shared cover must come from a YouTube image host. A relay message
/// cannot nominate a local file or an unrelated server as artwork.
pub(crate) fn shared_cover(raw: &str) -> bool {
    let Ok(url) = reqwest::Url::parse(raw) else { return false };
    let Some(host) = url.host_str() else { return false };
    url.scheme() == "https" && url.username().is_empty() && url.password().is_none() && url.port().is_none()
        && ["googleusercontent.com", "ytimg.com", "ggpht.com"].iter().any(|suffix| {
            host == *suffix || host.strip_suffix(suffix).is_some_and(|prefix| prefix.ends_with('.'))
        })
}

/// The song in a link found in pasted text: a music.youtube.com or youtube.com watch link,
/// a youtu.be one, or a bare id.
pub(crate) fn video_id_in(text: &str) -> Option<String> {
    let text = text.trim();
    let valid = |id: &str| crate::youtube::VideoId::parse(id).is_some();
    if valid(text) {
        return Some(text.to_string());
    }
    let id = if let Some(rest) = text.split("youtu.be/").nth(1) {
        rest.split(['?', '&', '#', '/']).next()
    } else {
        text.split(['?', '&']).find_map(|part| part.strip_prefix("v="))
    }?;
    let id = id.split(['&', '#']).next()?;
    valid(id).then(|| id.to_string())
}

fn playlist_link(browse_id: &str) -> Option<String> {
    let id = browse_id.strip_prefix("VL")?;
    (id.len() > 2 && id.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_')))
        .then(|| format!("https://music.youtube.com/playlist?list={id}"))
}

impl NabyTune {
    pub(crate) fn share_collection(&mut self, title: &str, browse_id: Option<&str>, tracks: &[Track], cx: &mut Context<Self>) {
        if let Some(link) = browse_id.and_then(playlist_link) {
            cx.write_to_clipboard(ClipboardItem::new_string(link));
            self.note(t("Playlist link copied. Private playlists need sharing access on YouTube Music."), cx);
            return;
        }
        let links: Vec<_> = tracks.iter().filter_map(|track| {
            let id = crate::youtube::VideoId::parse(&track.video_id)?.get();
            Some(format!("{} — {}\n{}", track.title, track.artist, song_link(id)))
        }).collect();
        if links.is_empty() {
            self.note(t("There are no shareable songs in this playlist"), cx);
            return;
        }
        cx.write_to_clipboard(ClipboardItem::new_string(format!("{title}\n\n{}", links.join("\n\n"))));
        self.note(if links.len() == tracks.len() {
            t("Song links copied. Paste them to share.")
        } else {
            t("Song links copied. Files from this PC were skipped.")
        }, cx);
    }

    /// A note in the dock for a few seconds.
    pub(crate) fn note(&mut self, text: impl Into<SharedString>, cx: &mut Context<Self>) {
        let shown = Instant::now();
        self.note = Some((text.into(), shown));
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(NOTE).await;
            let _ = this.update(cx, |app, cx| {
                if app.note.as_ref().is_some_and(|(_, at)| *at == shown) {
                    app.note = None;
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    /// The note showing, if one is.
    pub(crate) fn current_note(&self) -> Option<SharedString> {
        self.note.as_ref().filter(|(_, at)| at.elapsed() < NOTE).map(|(text, _)| text.clone())
    }

    /// Copies `track`'s link, to paste and share.
    pub(crate) fn share_link(&mut self, track: &Track, cx: &mut Context<Self>) {
        if crate::local::is_local(&track.video_id) {
            self.note(t("Songs from this PC have no link to share"), cx);
            return;
        }
        cx.write_to_clipboard(ClipboardItem::new_string(song_link(&track.video_id)));
        self.note(tf("Link to “{}” copied: paste it to share", &[&track.title]), cx);
    }

    /// The playing song's share button, beside its heart.
    pub(crate) fn share_button(&self, id: &'static str, size_px: f32, cx: &mut Context<Self>) -> gpui::Stateful<gpui::Div> {
        crate::controls::icon_control(div().id(id), "share")
            .flex_none()
            .size(px(size_px + 12.0))
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .cursor_pointer()
            .font_family(icon_font())
            .text_size(px(size_px))
            .text_color(rgba(SECONDARY))
            .hover(|s| s.bg(rgba(SUBTLE_STRONG)).text_color(rgb(0xffffff)))
            .child(SHARE)
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(|this, _, _, cx| {
                cx.stop_propagation();
                if let Some(track) = this.current().cloned() {
                    this.share_link(&track, cx);
                }
            }))
    }
}

/// Segoe Fluent Icons' Share.
pub(crate) const SHARE: &str = "\u{E72D}";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_known_online_artwork_is_shared() {
        assert!(shared_cover("https://i.ytimg.com/vi/cover.jpg"));
        assert!(shared_cover("https://lh3.googleusercontent.com/xyz"));
        for invalid in ["https://other.test/", "https://fakeggpht.com/", "https://ytimg.com@other.test/", "file:///a.jpg"] {
            assert!(!shared_cover(invalid));
        }
    }

    #[test]
    fn uses_shareable_playlist_ids() {
        assert_eq!(playlist_link("VLPLfoo_bar-12").as_deref(), Some("https://music.youtube.com/playlist?list=PLfoo_bar-12"));
        assert_eq!(playlist_link("VLLM"), None);
        assert_eq!(playlist_link("local:liked"), None);
        assert_eq!(playlist_link("VLPLabc&extra=1"), None);
    }

    #[test]
    fn finds_the_song_in_a_link() {
        assert_eq!(song_link("dQw4w9WgXcQ"), "https://music.youtube.com/watch?v=dQw4w9WgXcQ");
        for link in [
            "https://music.youtube.com/watch?v=dQw4w9WgXcQ",
            "https://music.youtube.com/watch?v=dQw4w9WgXcQ&list=RDAMVM",
            "https://www.youtube.com/watch?feature=share&v=dQw4w9WgXcQ",
            "https://youtu.be/dQw4w9WgXcQ?si=abc",
            " dQw4w9WgXcQ ",
        ] {
            assert_eq!(video_id_in(link).as_deref(), Some("dQw4w9WgXcQ"), "{link}");
        }
        assert_eq!(video_id_in("https://music.youtube.com/"), None);
        assert_eq!(video_id_in("hello"), None);
    }
}
