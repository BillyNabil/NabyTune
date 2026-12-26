//! Blur behind the window through ext-background-effect-v1, which GPUI doesn't speak (it knows
//! KWin's older protocol only). The requests go over GPUI's own Wayland connection, on an
//! event queue of their own, so neither sees the other's events.

use std::cell::RefCell;

use gpui::Window;
use raw_window_handle::{HasDisplayHandle, HasWindowHandle, RawDisplayHandle, RawWindowHandle};
use wayland_backend::client::{Backend, ObjectId};
use wayland_client::globals::{registry_queue_init, GlobalListContents};
use wayland_client::protocol::{wl_compositor::WlCompositor, wl_region::WlRegion, wl_registry::WlRegistry, wl_surface::WlSurface};
use wayland_client::{delegate_noop, Connection, Dispatch, EventQueue, Proxy, QueueHandle};
use wayland_protocols::ext::background_effect::v1::client::{
    ext_background_effect_manager_v1::ExtBackgroundEffectManagerV1, ext_background_effect_surface_v1::ExtBackgroundEffectSurfaceV1,
};

use wayland_protocols::xdg::activation::v1::client::xdg_activation_v1::XdgActivationV1;

struct Events;

impl Dispatch<WlRegistry, GlobalListContents> for Events {
    fn event(_: &mut Self, _: &WlRegistry, _: <WlRegistry as Proxy>::Event, _: &GlobalListContents, _: &Connection, _: &QueueHandle<Self>) {}
}
delegate_noop!(Events: XdgActivationV1);
delegate_noop!(Events: WlCompositor);
delegate_noop!(Events: WlRegion);
delegate_noop!(Events: ignore ExtBackgroundEffectManagerV1);
delegate_noop!(Events: ExtBackgroundEffectSurfaceV1);

struct Blur {
    connection: Connection,
    _queue: EventQueue<Events>,
    _manager: ExtBackgroundEffectManagerV1,
    effect: ExtBackgroundEffectSurfaceV1,
}

thread_local! {
    /// The main window's, while it's on. Windows live on this thread only.
    static ON: RefCell<Option<Blur>> = const { RefCell::new(None) };
}

/// Off, before the window goes.
pub fn end() {
    ON.with_borrow_mut(|now| {
        if let Some(blur) = now.take() {
            blur.effect.destroy();
            let _ = blur.connection.flush();
        }
    });
}

/// Turns the blur behind the main window on or off, where the compositor offers it. It shows
/// from the window's next frame.
pub fn set(window: &Window, on: bool) {
    ON.with_borrow_mut(|now| {
        if !on {
            if let Some(blur) = now.take() {
                blur.effect.destroy();
                let _ = blur.connection.flush();
            }
        } else if now.is_none() {
            *now = ask(window);
        }
    });
}

/// GPUI's connection and the window's surface, for requests GPUI doesn't make.
fn foreign(window: &Window) -> Option<(Connection, WlSurface)> {
    let RawDisplayHandle::Wayland(display) = HasDisplayHandle::display_handle(window).ok()?.as_raw() else { return None };
    let RawWindowHandle::Wayland(surface) = HasWindowHandle::window_handle(window).ok()?.as_raw() else { return None };
    // SAFETY: GPUI's live display and surface, which outlast these calls: the window is borrowed.
    let (backend, id) = unsafe {
        let backend = Backend::from_foreign_display(display.display.as_ptr().cast());
        (backend, ObjectId::from_ptr(WlSurface::interface(), surface.surface.as_ptr().cast()).ok()?)
    };
    let connection = Connection::from_backend(backend);
    let surface = WlSurface::from_id(&connection, id).ok()?;
    Some((connection, surface))
}

/// Brings the window to the front with a token from the desktop (a click on the tray icon).
/// False where that can't be asked for.
pub fn activate(window: &Window, token: String) -> bool {
    let ask = || {
        let (connection, surface) = foreign(window)?;
        let (globals, queue) = registry_queue_init::<Events>(&connection).ok()?;
        let activation: XdgActivationV1 = globals.bind(&queue.handle(), 1..=1, ()).ok()?;
        activation.activate(token, &surface);
        activation.destroy();
        connection.flush().ok()
    };
    ask().is_some()
}

fn ask(window: &Window) -> Option<Blur> {
    let (connection, surface) = foreign(window)?;
    let (globals, queue) = registry_queue_init::<Events>(&connection).ok()?;
    let handle = queue.handle();
    let manager: ExtBackgroundEffectManagerV1 = globals.bind(&handle, 1..=1, ()).ok()?;
    let compositor: WlCompositor = globals.bind(&handle, 1..=1, ()).ok()?;
    let effect = manager.get_background_effect(&surface, &handle, ());
    // The compositor clips this to the window, whatever size it takes later.
    let region = compositor.create_region(&handle, ());
    region.add(0, 0, i32::MAX, i32::MAX);
    effect.set_blur_region(Some(&region));
    region.destroy();
    connection.flush().ok()?;
    Some(Blur { connection, _queue: queue, _manager: manager, effect })
}
