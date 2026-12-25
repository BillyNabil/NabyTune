use std::time::Duration;

use gpui::{point, px, size, App, AsyncApp, Bounds, Context, DisplayId, Pixels, Point, Size, Window};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

#[cfg(windows)]
pub(crate) use windows_sys::Win32::Foundation::{POINT, RECT};

#[cfg(not(windows))]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct POINT {
    pub x: i32,
    pub y: i32,
}

#[cfg(not(windows))]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct RECT {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

pub(crate) fn hwnd(window: &Window) -> isize {
    match HasWindowHandle::window_handle(window).map(|handle| handle.as_raw()) {
        Ok(RawWindowHandle::Win32(handle)) => handle.hwnd.get(),
        Ok(RawWindowHandle::AppKit(handle)) => handle.ns_view.as_ptr() as isize,
        _ => 0,
    }
}

pub(crate) fn initial_bounds(
    cx: &App,
    key: &str,
    requested: Size<Pixels>,
    default_origin: impl FnOnce(Bounds<Pixels>, Size<Pixels>) -> Point<Pixels>,
) -> (Bounds<Pixels>, Option<DisplayId>) {
    let saved = crate::settings::get(key).and_then(|value| {
        let (x, y) = value.split_once(',')?;
        let (x, y) = (x.parse::<f32>().ok()?, y.parse::<f32>().ok()?);
        (x.is_finite() && y.is_finite()).then(|| point(px(x), px(y)))
    });
    let display = saved
        .and_then(|at| {
            let center = Bounds::new(at, requested).center();
            cx.displays()
                .into_iter()
                .find(|d| d.bounds().contains(&center) || d.bounds().contains(&at))
        })
        .or_else(|| cx.primary_display());
    let display_id = display.as_ref().map(|d| d.id());
    let screen = display
        .map(|d| d.visible_bounds())
        .unwrap_or(Bounds::new(Point::default(), size(px(1920.0), px(1080.0))));
    let dimensions = size(requested.width.min(screen.size.width), requested.height.min(screen.size.height));
    let at = saved.unwrap_or_else(|| default_origin(screen, dimensions));
    let origin = point(
        at.x.max(screen.origin.x).min(screen.origin.x + screen.size.width - dimensions.width),
        at.y.max(screen.origin.y).min(screen.origin.y + screen.size.height - dimensions.height),
    );
    (Bounds::new(origin, dimensions), display_id)
}

pub(crate) struct DragPosition {
    pub(crate) rect: RECT,
    pub(crate) wanted: POINT,
    pub(crate) work: RECT,
}

#[cfg(windows)]
mod platform {
    use super::*;
    use windows_sys::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromPoint, MONITORINFO, MONITOR_DEFAULTTONEAREST};
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON, VK_RBUTTON};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetCursorPos, GetSystemMetrics, GetWindowRect, SetWindowPos, SM_SWAPBUTTON, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER,
    };

    pub(crate) fn rect(hwnd: isize) -> Option<RECT> {
        if hwnd == 0 {
            return None;
        }
        let mut rect = RECT { left: 0, top: 0, right: 0, bottom: 0 };
        (unsafe { GetWindowRect(hwnd as _, &mut rect) } != 0).then_some(rect)
    }

    pub(crate) fn cursor() -> Option<POINT> {
        let mut cursor = POINT { x: 0, y: 0 };
        (unsafe { GetCursorPos(&mut cursor) } != 0).then_some(cursor)
    }

    pub(crate) fn work_area(at: POINT) -> Option<RECT> {
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            rcMonitor: RECT { left: 0, top: 0, right: 0, bottom: 0 },
            rcWork: RECT { left: 0, top: 0, right: 0, bottom: 0 },
            dwFlags: 0,
        };
        let monitor = unsafe { MonitorFromPoint(at, MONITOR_DEFAULTTONEAREST) };
        (unsafe { GetMonitorInfoW(monitor, &mut info) } != 0).then_some(info.rcWork)
    }

    pub(crate) fn place(hwnd: isize, current: RECT, left: i32, top: i32, work: RECT) {
        let current_width = current.right - current.left;
        let width = current_width.min(work.right - work.left);
        let sizing = width != current_width;
        let height = current.bottom - current.top;
        let left = left.clamp(work.left, (work.right - width).max(work.left));
        let top = top.clamp(work.top, (work.bottom - height).max(work.top));
        if sizing || (left, top) != (current.left, current.top) {
            unsafe {
                SetWindowPos(
                    hwnd as _,
                    std::ptr::null_mut(),
                    left,
                    top,
                    width,
                    height,
                    SWP_NOZORDER | SWP_NOACTIVATE | if sizing { 0 } else { SWP_NOSIZE },
                );
            }
        }
    }

    pub(crate) fn button_released() -> bool {
        let button = if unsafe { GetSystemMetrics(SM_SWAPBUTTON) } == 0 { VK_LBUTTON } else { VK_RBUTTON };
        unsafe { GetAsyncKeyState(button as i32) >= 0 }
    }
}

#[cfg(target_os = "macos")]
mod platform {
    use super::*;
    use objc::runtime::{Object, YES};
    use objc::{class, msg_send, sel, sel_impl};

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct NSPoint {
        x: f64,
        y: f64,
    }
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct NSSize {
        width: f64,
        height: f64,
    }
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct NSRect {
        origin: NSPoint,
        size: NSSize,
    }

    type Id = *mut Object;

    fn view(hwnd: isize) -> Id {
        hwnd as Id
    }

    fn window_of(hwnd: isize) -> Id {
        if hwnd == 0 {
            return std::ptr::null_mut();
        }
        unsafe {
            let view = view(hwnd);
            let window: Id = msg_send![view, window];
            window
        }
    }

    /// Height of the primary screen in points: the origin for flipping Cocoa's bottom-left
    /// coordinates into the top-left coordinates GPUI (and the saved positions) use.
    fn primary_height() -> f64 {
        unsafe {
            let screens: Id = msg_send![class!(NSScreen), screens];
            if screens.is_null() {
                return 0.0;
            }
            let count: usize = msg_send![screens, count];
            if count == 0 {
                return 0.0;
            }
            let screen: Id = msg_send![screens, objectAtIndex: 0usize];
            let frame: NSRect = msg_send![screen, frame];
            frame.size.height
        }
    }

    fn nsrect_to_top_left(rect: NSRect, primary_height: f64) -> RECT {
        let left = rect.origin.x.round() as i32;
        let top = (primary_height - rect.origin.y - rect.size.height).round() as i32;
        let width = rect.size.width.round() as i32;
        let height = rect.size.height.round() as i32;
        RECT { left, top, right: left + width, bottom: top + height }
    }

    pub(crate) fn rect(hwnd: isize) -> Option<RECT> {
        let window = window_of(hwnd);
        if window.is_null() {
            return None;
        }
        unsafe {
            let frame: NSRect = msg_send![window, frame];
            Some(nsrect_to_top_left(frame, primary_height()))
        }
    }

    pub(crate) fn cursor() -> Option<POINT> {
        unsafe {
            let location: NSPoint = msg_send![class!(NSEvent), mouseLocation];
            let height = primary_height();
            Some(POINT { x: location.x.round() as i32, y: (height - location.y).round() as i32 })
        }
    }

    pub(crate) fn work_area(at: POINT) -> Option<RECT> {
        unsafe {
            let screens: Id = msg_send![class!(NSScreen), screens];
            if screens.is_null() {
                return None;
            }
            let height = primary_height();
            let count: usize = msg_send![screens, count];
            let mut fallback = None;
            for i in 0..count {
                let screen: Id = msg_send![screens, objectAtIndex: i];
                let visible: NSRect = msg_send![screen, visibleFrame];
                let area = nsrect_to_top_left(visible, height);
                if i == 0 {
                    fallback = Some(area);
                }
                if at.x >= area.left && at.x < area.right && at.y >= area.top && at.y < area.bottom {
                    return Some(area);
                }
            }
            // The pointer may be over the Dock/menu bar: try the screen frame instead.
            for i in 0..count {
                let screen: Id = msg_send![screens, objectAtIndex: i];
                let frame: NSRect = msg_send![screen, frame];
                let area = nsrect_to_top_left(frame, height);
                if at.x >= area.left && at.x < area.right && at.y >= area.top && at.y < area.bottom {
                    let visible: NSRect = msg_send![screen, visibleFrame];
                    return Some(nsrect_to_top_left(visible, height));
                }
            }
            fallback
        }
    }

    pub(crate) fn place(hwnd: isize, current: RECT, left: i32, top: i32, work: RECT) {
        let window = window_of(hwnd);
        if window.is_null() {
            return;
        }
        let current_width = current.right - current.left;
        let width = current_width.min(work.right - work.left);
        let height = current.bottom - current.top;
        let left = left.clamp(work.left, (work.right - width).max(work.left));
        let top = top.clamp(work.top, (work.bottom - height).max(work.top));
        if (left, top, width) == (current.left, current.top, current_width) {
            return;
        }
        let primary = primary_height();
        let frame = NSRect {
            origin: NSPoint { x: left as f64, y: primary - top as f64 - height as f64 },
            size: NSSize { width: width as f64, height: height as f64 },
        };
        unsafe {
            let _: () = msg_send![window, setFrame: frame display: YES];
        }
    }

    pub(crate) fn button_released() -> bool {
        unsafe {
            let buttons: usize = msg_send![class!(NSEvent), pressedMouseButtons];
            buttons & 1 == 0
        }
    }

    pub(crate) fn apply_style(hwnd: isize, locked: bool, unlock_takes_clicks: bool) {
        let window = window_of(hwnd);
        if window.is_null() {
            return;
        }
        unsafe {
            let ignores = locked && !unlock_takes_clicks;
            let _: () = msg_send![window, setIgnoresMouseEvents: ignores];
            let _: () = msg_send![window, setHasShadow: false];
            // Keep the floating lyrics above ordinary windows.
            const NSFLOATING_WINDOW_LEVEL: i64 = 3;
            let _: () = msg_send![window, setLevel: NSFLOATING_WINDOW_LEVEL];
        }
    }

    pub(crate) fn is_visible(hwnd: isize) -> bool {
        let window = window_of(hwnd);
        if window.is_null() {
            return false;
        }
        unsafe {
            let mini: bool = msg_send![window, isMiniaturized];
            let visible: bool = msg_send![window, isVisible];
            !mini && visible
        }
    }

    pub(crate) fn show(hwnd: isize) {
        let window = window_of(hwnd);
        if window.is_null() {
            return;
        }
        unsafe {
            let mini: bool = msg_send![window, isMiniaturized];
            if mini {
                let _: () = msg_send![window, deminiaturize: std::ptr::null_mut::<Object>()];
            }
            let _: () = msg_send![window, makeKeyAndOrderFront: std::ptr::null_mut::<Object>()];
            let app: Id = msg_send![class!(NSApplication), sharedApplication];
            if !app.is_null() {
                let _: () = msg_send![app, activateIgnoringOtherApps: YES];
            }
        }
    }

    pub(crate) fn minimize(hwnd: isize) {
        let window = window_of(hwnd);
        if !window.is_null() {
            unsafe {
                let _: () = msg_send![window, miniaturize: std::ptr::null_mut::<Object>()];
            }
        }
    }

    pub(crate) fn hide(hwnd: isize) {
        let window = window_of(hwnd);
        if !window.is_null() {
            unsafe {
                let _: () = msg_send![window, orderOut: std::ptr::null_mut::<Object>()];
            }
        }
    }

    pub(crate) fn window_number(hwnd: isize) -> Option<i64> {
        let window = window_of(hwnd);
        if window.is_null() {
            return None;
        }
        unsafe {
            let number: i64 = msg_send![window, windowNumber];
            Some(number)
        }
    }

    pub(crate) fn hide_window_buttons(hwnd: isize) {
        let window = window_of(hwnd);
        if window.is_null() {
            return;
        }
        unsafe {
            // NSWindowCloseButton, NSWindowMiniaturizeButton, NSWindowZoomButton.
            for which in 0..3i64 {
                let button: Id = msg_send![window, standardWindowButton: which];
                if !button.is_null() {
                    let _: () = msg_send![button, setHidden: YES];
                }
            }
        }
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
mod platform {
    use super::*;

    pub(crate) fn rect(_hwnd: isize) -> Option<RECT> {
        None
    }
    pub(crate) fn cursor() -> Option<POINT> {
        None
    }
    pub(crate) fn work_area(_at: POINT) -> Option<RECT> {
        None
    }
    pub(crate) fn place(_hwnd: isize, _current: RECT, _left: i32, _top: i32, _work: RECT) {}
    pub(crate) fn button_released() -> bool {
        true
    }
}

pub(crate) fn rect(hwnd: isize) -> Option<RECT> {
    platform::rect(hwnd)
}

pub(crate) fn cursor() -> Option<POINT> {
    platform::cursor()
}

pub(crate) fn work_area(at: POINT) -> Option<RECT> {
    platform::work_area(at)
}

pub(crate) fn center(rect: RECT) -> POINT {
    POINT { x: rect.left + (rect.right - rect.left) / 2, y: rect.top + (rect.bottom - rect.top) / 2 }
}

pub(crate) fn place(hwnd: isize, current: RECT, left: i32, top: i32, work: RECT) {
    platform::place(hwnd, current, left, top, work)
}

/// Makes the floating lyrics transparent to clicks while locked, and restores clicks on
/// their Unlock button while the mouse is over it.
pub(crate) fn apply_style(hwnd: isize, locked: bool, unlock_takes_clicks: bool) {
    #[cfg(target_os = "macos")]
    platform::apply_style(hwnd, locked, unlock_takes_clicks);
    #[cfg(not(target_os = "macos"))]
    let _ = (hwnd, locked, unlock_takes_clicks);
}

/// The native window number of a window, for `screencapture -l`.
#[cfg(target_os = "macos")]
pub(crate) fn window_number(hwnd: isize) -> Option<i64> {
    platform::window_number(hwnd)
}

/// Panels that draw their own controls (mini player, desktop lyrics) should not show the
/// system traffic lights over their content.
pub(crate) fn hide_window_buttons(hwnd: isize) {
    #[cfg(target_os = "macos")]
    platform::hide_window_buttons(hwnd);
    #[cfg(not(target_os = "macos"))]
    let _ = hwnd;
}

#[cfg(target_os = "macos")]
pub(crate) fn is_visible(hwnd: isize) -> bool {
    platform::is_visible(hwnd)
}

#[cfg(target_os = "macos")]
pub(crate) fn show(hwnd: isize) {
    platform::show(hwnd)
}

#[cfg(target_os = "macos")]
pub(crate) fn minimize(hwnd: isize) {
    platform::minimize(hwnd)
}

#[cfg(target_os = "macos")]
pub(crate) fn hide(hwnd: isize) {
    platform::hide(hwnd)
}

#[cfg(not(target_os = "macos"))]
pub(crate) fn is_visible(_hwnd: isize) -> bool {
    false
}

#[cfg(not(target_os = "macos"))]
pub(crate) fn show(_hwnd: isize) {}

#[cfg(not(target_os = "macos"))]
pub(crate) fn minimize(_hwnd: isize) {}

#[cfg(not(target_os = "macos"))]
pub(crate) fn hide(_hwnd: isize) {}

/// Follow the pointer while a window is dragged.
pub(crate) fn track_drag<T: 'static>(
    window: &Window,
    cx: &mut Context<T>,
    mut moved: impl FnMut(DragPosition, &mut AsyncApp) + 'static,
    done: impl FnOnce(&mut T, &mut Context<T>) + 'static,
) -> bool {
    let hwnd = hwnd(window);
    let (Some(start), Some(original)) = (cursor(), rect(hwnd)) else {
        return false;
    };
    cx.spawn(async move |this, cx| {
        let mut previous = start;
        loop {
            cx.background_executor().timer(Duration::from_millis(12)).await;
            if this.upgrade().is_none() {
                return;
            }
            let released = platform::button_released();
            let (Some(at), Some(rect)) = (cursor(), rect(hwnd)) else { break };
            if (at.x, at.y) != (previous.x, previous.y) {
                if let Some(work) = work_area(at) {
                    let wanted = POINT {
                        x: original.left + at.x - start.x,
                        y: original.top + at.y - start.y,
                    };
                    moved(DragPosition { rect, wanted, work }, cx);
                    previous = at;
                }
            }
            if released {
                break;
            }
        }
        let _ = this.update(cx, done);
    })
    .detach();
    true
}

pub(crate) fn drag<T: 'static>(window: &Window, cx: &mut Context<T>) {
    #[cfg(target_os = "macos")]
    {
        let _ = cx;
        window.start_window_move();
    }
    #[cfg(not(target_os = "macos"))]
    {
        let hwnd = hwnd(window);
        track_drag(
            window,
            cx,
            move |position, _| {
                place(hwnd, position.rect, position.wanted.x, position.wanted.y, position.work);
            },
            |_, _| {},
        );
    }
}
