//! Common keyboard, tooltip and screen-reader behavior for native controls.
use super::*;
use std::sync::atomic::{AtomicU32, Ordering};

static SCALE: AtomicU32 = AtomicU32::new(100);

pub fn set_scale(value: u32) {
    SCALE.store(value.clamp(90, 120), Ordering::Relaxed);
}
pub fn scale() -> u32 {
    SCALE.load(Ordering::Relaxed)
}
pub fn text(value: f32) -> Pixels {
    px(value * scale() as f32 / 100.0)
}

struct Hint(SharedString);
impl Render for Hint {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .rounded_md()
            .bg(rgb(0x25252b))
            .text_color(rgb(0xffffff))
            .font_family(text_font())
            .text_size(text(13.0))
            .border_1()
            .border_color(rgba(STROKE))
            .px_3()
            .py_2()
            .child(self.0.clone())
    }
}

pub fn control(d: gpui::Stateful<gpui::Div>, label: impl Into<SharedString>) -> gpui::Stateful<gpui::Div> {
    d.tab_index(0)
        .key_context("Button")
        .role(gpui::Role::Button)
        .aria_label(label)
        .focus_visible(|s| s.border_2().border_color(rgb(0xffffff)).bg(rgb(0x37404b)).text_color(rgb(0xffffff)))
}

pub fn icon_control(d: gpui::Stateful<gpui::Div>, id: &'static str) -> gpui::Stateful<gpui::Div> {
    let label = t(match id {
        "play" | "s-play" => "Play or pause",
        "prev" | "s-prev" => "Previous song",
        "next" | "s-next" => "Next song",
        "shuffle" | "s-shuffle" => "Shuffle",
        "repeat" | "s-repeat" => "Repeat",
        "queue" => "Up Next",
        "lyrics" => "Lyrics",
        "dock-add" => "Add to playlist…",
        "together" => "Together",
        "mini" => "Mini player",
        "expand" => "Full screen",
        "stage-close" => "Leave full screen",
        "volume" | "s-mute" => "Mute",
        "open-settings" => "Settings",
        "share" => "Share",
        _ => id,
    });
    control(d, label).tooltip(move |_, cx| cx.new(|_| Hint(label.into())).into())
}

pub fn is_visible(hwnd: isize) -> bool {
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::WindowsAndMessaging::{IsIconic, IsWindowVisible};
        return unsafe { IsIconic(hwnd as _) == 0 && IsWindowVisible(hwnd as _) != 0 };
    }
    #[cfg(target_os = "macos")]
    {
        return crate::floating_window::is_visible(hwnd);
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let _ = hwnd;
        false
    }
}
