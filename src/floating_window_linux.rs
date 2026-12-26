//! The small windows, on Linux. Wayland tells no window where it or the pointer is, so what
//! the Windows version works out from screen coordinates is None here, and a drag is handed
//! to the compositor.

use gpui::{point, px, size, App, AsyncApp, Bounds, Context, DisplayId, Pixels, Point, Size, Window};

// Named as in the Windows version, whose callers these serve.
#[allow(clippy::upper_case_acronyms)]
#[derive(Clone, Copy)]
pub(crate) struct POINT {
    pub(crate) x: i32,
    pub(crate) y: i32,
}

#[allow(clippy::upper_case_acronyms)]
#[derive(Clone, Copy)]
pub(crate) struct RECT {
    pub(crate) left: i32,
    pub(crate) top: i32,
    pub(crate) right: i32,
    pub(crate) bottom: i32,
}

pub(crate) struct DragPosition {
    pub(crate) rect: RECT,
    pub(crate) wanted: POINT,
    pub(crate) work: RECT,
}

pub(crate) fn hwnd(_window: &Window) -> isize {
    0
}

pub(crate) fn initial_bounds(
    cx: &App,
    _key: &str,
    requested: Size<Pixels>,
    default_origin: impl FnOnce(Bounds<Pixels>, Size<Pixels>) -> Point<Pixels>,
) -> (Bounds<Pixels>, Option<DisplayId>) {
    let display = cx.primary_display().or_else(|| cx.displays().into_iter().next());
    let screen = display.as_ref().map_or(Bounds::new(point(px(0.), px(0.)), size(px(1920.), px(1080.))), |d| d.visible_bounds());
    (Bounds::new(default_origin(screen, requested), requested), display.map(|d| d.id()))
}

pub(crate) fn rect(_hwnd: isize) -> Option<RECT> {
    None
}

pub(crate) fn cursor() -> Option<POINT> {
    None
}

pub(crate) fn work_area(_at: POINT) -> Option<RECT> {
    None
}

pub(crate) fn center(rect: RECT) -> POINT {
    POINT { x: rect.left + (rect.right - rect.left) / 2, y: rect.top + (rect.bottom - rect.top) / 2 }
}

pub(crate) fn place(_hwnd: isize, _current: RECT, _left: i32, _top: i32, _work: RECT) {}

/// The compositor moves the window from here on; nothing is tracked, so this answers false.
pub(crate) fn track_drag<T: 'static>(
    window: &Window,
    _cx: &mut Context<T>,
    _moved: impl FnMut(DragPosition, &mut AsyncApp) + 'static,
    _done: impl FnOnce(&mut T, &mut Context<T>) + 'static,
) -> bool {
    window.start_window_move();
    false
}

pub(crate) fn drag<T: 'static>(window: &Window, _cx: &mut Context<T>) {
    window.start_window_move();
}
