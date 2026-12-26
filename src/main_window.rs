//! The main window, which on Linux comes and goes while NabyTune stays: Wayland has no hidden
//! windows, so "to the tray" closes it, and the tray icon opens another on the same app.

use std::cell::{Cell, RefCell};

use gpui::{px, size, AnyWindowHandle, App, Bounds, Entity, TitlebarOptions, WindowBackgroundAppearance, WindowBounds, WindowOptions};

use crate::NabyTune;

#[cfg_attr(windows, allow(dead_code))] // Windows hides its window and keeps it.
struct Main {
    /// Keeps the app alive while no window shows it.
    app: Entity<NabyTune>,
    window: AnyWindowHandle,
    /// Where the window was when it was closed to the tray.
    bounds: Option<WindowBounds>,
}

thread_local! {
    static MAIN: RefCell<Option<Main>> = const { RefCell::new(None) };
    static HIDDEN: Cell<bool> = const { Cell::new(false) };
}

pub(crate) fn options(cx: &App) -> WindowOptions {
    let bounds = MAIN.with_borrow(|m| m.as_ref().and_then(|m| m.bounds));
    WindowOptions {
        window_bounds: Some(bounds.unwrap_or_else(|| WindowBounds::Windowed(Bounds::centered(None, size(px(1280.0), px(820.0)), cx)))),
        window_min_size: Some(size(px(960.0), px(620.0))),
        titlebar: Some(TitlebarOptions { title: Some("NabyTune".into()), appears_transparent: true, ..Default::default() }),
        window_background: WindowBackgroundAppearance::MicaBackdrop,
        // For Linux: the page draws its own title bar, and desktops match the window
        // to its icon by this name (nabytune.desktop).
        window_decorations: Some(crate::window_frame::decorations()),
        app_id: Some("nabytune".into()),
        ..Default::default()
    }
}

/// The window NabyTune started with.
pub(crate) fn opened(app: Entity<NabyTune>, window: AnyWindowHandle) {
    MAIN.set(Some(Main { app, window, bounds: None }));
}

/// Closed to the tray, with NabyTune running on.
pub(crate) fn hidden() -> bool {
    HIDDEN.get()
}

/// The window is about to close, and NabyTune is not.
#[cfg(not(windows))]
pub(crate) fn hiding(window: &gpui::Window) {
    crate::blur::end();
    HIDDEN.set(true);
    MAIN.with_borrow_mut(|m| {
        if let Some(m) = m {
            m.bounds = Some(window.window_bounds());
        }
    });
}

/// The page's own close button, with "Keep running in the tray" on.
#[cfg(not(windows))]
pub(crate) fn close_to_tray(cx: &mut App) {
    cx.defer(|cx| {
        let Some(window) = MAIN.with_borrow(|m| m.as_ref().map(|m| m.window)) else { return };
        let _ = window.update(cx, |_, window, _| {
            hiding(window);
            window.remove_window();
        });
    });
}

/// Brings the window to the front, opening it again if it was closed to the tray. `token` is
/// the desktop's leave to take the focus, where the click came with one.
#[cfg(not(windows))]
pub(crate) fn show(token: Option<String>, cx: &mut App) {
    // Deferred: the app is usually being updated right now, and the window reads it.
    cx.defer(move |cx| {
        let Some((app, window)) = MAIN.with_borrow(|m| m.as_ref().map(|m| (m.app.clone(), m.window))) else { return };
        if !HIDDEN.get() {
            let _ = window.update(cx, |_, window, _| {
                if !token.is_some_and(|token| crate::blur::activate(window, token)) {
                    window.activate_window();
                }
            });
            return;
        }
        let options = options(cx);
        HIDDEN.set(false);
        let opened = cx.open_window(options, |window, cx| {
            app.update(cx, |app, cx| app.attach(window, cx));
            app
        });
        match opened {
            Ok(handle) => MAIN.with_borrow_mut(|m| {
                if let Some(m) = m {
                    m.window = handle.into();
                }
            }),
            Err(e) => {
                HIDDEN.set(true);
                crate::audio::log(format!("window not opened again: {e}"));
            }
        }
    });
}

/// Lets go of the app, for the end.
#[cfg(not(windows))]
pub(crate) fn forget() {
    drop(MAIN.take());
}
