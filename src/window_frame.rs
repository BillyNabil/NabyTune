//! The window's own frame: the strip it's dragged by, its buttons, and on Linux its edges.
//! Windows is told which part is which and does the rest itself; on Linux GPUI passes none of
//! that on, so the clicks are handled here.

use gpui::{Div, Stateful, WindowControlArea};
#[cfg(not(windows))]
use gpui::{div, prelude::*, px, AnyElement, CursorStyle, MouseButton, ResizeEdge, Window};

pub(crate) trait FrameArea {
    fn frame_area(self, area: WindowControlArea) -> Self;
}

#[cfg(windows)]
impl FrameArea for Stateful<Div> {
    fn frame_area(self, area: WindowControlArea) -> Self {
        gpui::InteractiveElement::window_control_area(self, area)
    }
}

#[cfg(not(windows))]
impl FrameArea for Stateful<Div> {
    fn frame_area(self, area: WindowControlArea) -> Self {
        match area {
            WindowControlArea::Drag => self.on_mouse_down(MouseButton::Left, |event, window, _| {
                if event.click_count == 2 {
                    window.zoom_window();
                } else {
                    window.start_window_move();
                }
            }),
            WindowControlArea::Min => self.on_click(|_, window, _| window.minimize_window()),
            WindowControlArea::Max => self.on_click(|_, window, _| window.zoom_window()),
            WindowControlArea::Close => self.on_click(|_, window, cx| window.dispatch_action(Box::new(crate::CloseWindow), cx)),
        }
    }
}

/// Who draws the frame: NabyTune has its own title bar, so it does, except on the tiling
/// desktops that add no title bar of theirs. Asked to draw it, those put their border around
/// the window; otherwise niri paints it as a full rectangle behind, which shows through Acrylic.
/// For an X11 window even those bring a title bar, through Xwayland.
pub(crate) fn decorations() -> gpui::WindowDecorations {
    let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default().to_lowercase();
    let wayland = std::env::var_os("WAYLAND_DISPLAY").is_some_and(|name| !name.is_empty());
    if wayland && desktop.split(':').any(|d| ["niri", "hyprland", "river"].contains(&d)) {
        gpui::WindowDecorations::Server
    } else {
        gpui::WindowDecorations::Client
    }
}

/// Whether the system drew its title bar though NabyTune asked to do without: GPUI leaves it
/// that on X11 with no compositor running. NabyTune's own buttons would be a second set.
pub(crate) fn framed_by_system(window: &gpui::Window) -> bool {
    cfg!(not(windows)) && decorations() == gpui::WindowDecorations::Client && matches!(window.window_decorations(), gpui::Decorations::Server)
}

/// Thin strips along the window's edges that resize it.
#[cfg(not(windows))]
pub(crate) fn resize_edges(window: &Window) -> Vec<AnyElement> {
    if window.is_maximized() || window.is_fullscreen() || framed_by_system(window) {
        return Vec::new();
    }
    const SIDE: f32 = 5.;
    const CORNER: f32 = 12.;
    [
        (ResizeEdge::Top, CursorStyle::ResizeUpDown),
        (ResizeEdge::Bottom, CursorStyle::ResizeUpDown),
        (ResizeEdge::Left, CursorStyle::ResizeLeftRight),
        (ResizeEdge::Right, CursorStyle::ResizeLeftRight),
        (ResizeEdge::TopLeft, CursorStyle::ResizeUpLeftDownRight),
        (ResizeEdge::BottomRight, CursorStyle::ResizeUpLeftDownRight),
        (ResizeEdge::TopRight, CursorStyle::ResizeUpRightDownLeft),
        (ResizeEdge::BottomLeft, CursorStyle::ResizeUpRightDownLeft),
    ]
    .into_iter()
    .enumerate()
    .map(|(i, (edge, cursor))| {
        let strip = div().id(("resize", i)).absolute().cursor(cursor);
        let strip = match edge {
            ResizeEdge::Top => strip.top_0().left_0().right_0().h(px(SIDE)),
            ResizeEdge::Bottom => strip.bottom_0().left_0().right_0().h(px(SIDE)),
            ResizeEdge::Left => strip.left_0().top_0().bottom_0().w(px(SIDE)),
            ResizeEdge::Right => strip.right_0().top_0().bottom_0().w(px(SIDE)),
            // The top right corner is the close button's, mostly.
            ResizeEdge::TopRight => strip.top_0().right_0().size(px(SIDE)),
            ResizeEdge::TopLeft => strip.top_0().left_0().size(px(CORNER)),
            ResizeEdge::BottomLeft => strip.bottom_0().left_0().size(px(CORNER)),
            ResizeEdge::BottomRight => strip.bottom_0().right_0().size(px(CORNER)),
        };
        strip
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                cx.stop_propagation();
                window.start_window_resize(edge);
            })
            .into_any_element()
    })
    .collect()
}

#[cfg(windows)]
pub(crate) fn quit(cx: &mut gpui::App) {
    cx.quit();
}

/// Ends NabyTune with its windows closed first. Leaving them for the compositor to clear away
/// once the connection drops can take the whole session down: niri 26.04 moves the focus on
/// from each, and aborts when that means telling a client that is already gone
/// (github.com/Smithay/wayland-rs/issues/1004).
#[cfg(not(windows))]
pub(crate) fn quit(cx: &mut gpui::App) {
    use std::sync::atomic::{AtomicBool, Ordering};
    static ENDING: AtomicBool = AtomicBool::new(false);
    if ENDING.swap(true, Ordering::Relaxed) {
        return;
    }
    // Deferred: this may be called from inside one of the windows.
    cx.defer(|cx| {
        crate::blur::end();
        for window in cx.windows() {
            let _ = window.update(cx, |_, window, _| window.remove_window());
        }
        cx.spawn(async move |cx| {
            // For the requests to go out and be handled while this end is still there.
            cx.background_executor().timer(std::time::Duration::from_millis(250)).await;
            cx.update(|cx| {
                crate::main_window::forget();
                cx.quit();
            });
        })
        .detach();
    });
}

#[cfg(not(windows))]
static ASKED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

#[cfg(not(windows))]
pub(crate) fn asked_to_end() -> bool {
    ASKED.load(std::sync::atomic::Ordering::Relaxed)
}

/// `kill`, Ctrl+C and the end of the session close NabyTune as its close button does. A second
/// signal ends it at once.
#[cfg(not(windows))]
pub(crate) fn end_on_signals() {
    extern "C" fn note(_: libc::c_int) {
        ASKED.store(true, std::sync::atomic::Ordering::Relaxed);
    }
    for signal in [libc::SIGTERM, libc::SIGINT, libc::SIGHUP] {
        // SAFETY: the handler only stores to an atomic.
        unsafe {
            let mut action: libc::sigaction = std::mem::zeroed();
            action.sa_sigaction = note as extern "C" fn(libc::c_int) as usize;
            action.sa_flags = libc::SA_RESETHAND | libc::SA_RESTART;
            libc::sigaction(signal, &action, std::ptr::null_mut());
        }
    }
}
