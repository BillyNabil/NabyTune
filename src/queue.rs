//! Queue edits preserve the current item and invalidate obsolete background jobs.
use super::*;

#[derive(Clone)]
struct QueueDrag {
    generation: u64,
    index: usize,
    id: String,
    title: SharedString,
}

impl Render for QueueDrag {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .max_w(px(260.0))
            .truncate()
            .p_2()
            .rounded_md()
            .bg(rgb(0x232327))
            .text_color(rgb(0xffffff))
            .child(self.title.clone())
    }
}

pub(crate) struct Removed {
    generation: u64,
    index: usize,
    tracks: Vec<Track>,
}

fn move_upcoming<T>(queue: &mut Vec<T>, current: usize, from: usize, to: usize) -> bool {
    if from <= current || to <= current || from >= queue.len() || to >= queue.len() || from == to {
        return false;
    }
    let item = queue.remove(from);
    queue.insert(to, item);
    true
}

impl NabyTune {
    pub(crate) fn reorder(&mut self, from: usize, to: usize, cx: &mut Context<Self>) {
        if let Some(current) = self.index {
            if move_upcoming(&mut self.queue, current, from, to) {
                self.queue_changed(cx);
            }
        }
    }

    pub(crate) fn remember_removed(&mut self, index: usize, tracks: Vec<Track>) {
        self.queue_undo = Some(Removed {
            generation: self.generation,
            index,
            tracks,
        });
    }

    pub(crate) fn queue_controls(&self, i: usize, cx: &mut Context<Self>) -> gpui::Div {
        let button = |id: &'static str, glyph: &'static str, label: &'static str| {
            controls::icon_control(div().id(id), label)
                .flex_none()
                .size(px(32.))
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .rounded_md()
                .text_color(rgba(SECONDARY))
                .hover(|s| s.bg(rgba(SUBTLE_STRONG)).text_color(rgb(0xffffff)))
                .child(icon(glyph, 14.))
        };
        let undo = self
            .queue_undo
            .as_ref()
            .is_some_and(|u| u.generation == self.generation && u.index > i && u.index <= self.queue.len());
        div()
            .w_full()
            .flex_none()
            .flex()
            .items_center()
            .px_3()
            .h(px(52.))
            .gap_1()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_size(controls::text(16.))
                            .child(t("Up Next")),
                    )
                    .child(
                        div()
                            .text_size(controls::text(12.))
                            .text_color(rgba(SECONDARY))
                            .child(self.queue.len().saturating_sub(i + 1).to_string()),
                    ),
            )
            .child(
                button("queue-save", "\u{E74E}", "Save playlist").on_click(cx.listener(|app, _, _, cx| {
                    let Some(at) = app.index else { return };
                    let p = app.library.new_playlist();
                    let mut seen = HashSet::new();
                    app.library.playlists[p].tracks = app
                        .queue
                        .iter()
                        .skip(at)
                        .filter(|tr| seen.insert(&tr.video_id))
                        .map(library::Saved::from)
                        .collect();
                    app.library.save();
                    if !app.library.save_failed && !app.library.recovery_needed {
                        app.note(tf("Saved as {}", &[&app.library.playlists[p].name]), cx);
                    }
                })),
            )
            .when(i + 1 < self.queue.len(), |d| {
                d.child(
                    button("queue-clear", "\u{E74D}", "Clear next").on_click(cx.listener(|app, _, _, cx| {
                        let Some(at) = app.index else { return };
                        if at + 1 >= app.queue.len() {
                            return;
                        }
                        let tracks = app.queue.split_off(at + 1);
                        app.stop_radio(cx);
                        app.queue_changed(cx);
                        app.remember_removed(at + 1, tracks);
                    })),
                )
            })
            .when(undo, |d| {
                d.child(button("queue-undo", "\u{E7A7}", "Undo").on_click(cx.listener(|app, _, _, cx| {
                    let Some(u) = app.queue_undo.take() else { return };
                    if u.generation == app.generation && app.index.is_some_and(|n| n < u.index) && u.index <= app.queue.len() {
                        app.queue.splice(u.index..u.index, u.tracks);
                        app.queue_changed(cx);
                    }
                })))
            })
    }

    pub(crate) fn queue_row(&self, j: usize, track: &Track, cx: &mut Context<Self>) -> gpui::Stateful<gpui::Div> {
        let here = self.index == Some(j);
        let data = QueueDrag {
            generation: self.generation,
            index: j,
            id: track.video_id.clone(),
            title: track.title.clone(),
        };
        let scroll = self.queue_scroll.clone();
        let dot = || div().size(px(3.)).rounded_full().bg(rgba(0xffffff85));
        let grip = div()
            .flex_none()
            .w(px(24.))
            .h_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(3.))
            .when(here, |d| d.child(icon("\u{E767}", 14.).text_color(rgb(accent()))))
            .when(!here, |d| {
                d.cursor(gpui::CursorStyle::OpenHand)
                    .children((0..3).map(|_| div().flex().gap(px(3.)).child(dot()).child(dot())))
            });
        let song = controls::control(div().id(("next", j)), track.title.clone())
            .h_full()
            .flex_1()
            .min_w_0()
            .flex()
            .items_center()
            .gap_2()
            .cursor_pointer()
            .child(grip)
            .child(artwork(self.art.get(&track.video_id).map(|a| a.small.clone()), 36., 6.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .w_full()
                            .text_size(controls::text(13.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .truncate()
                            .when(here, |d| d.text_color(rgb(accent())))
                            .child(track.title.clone()),
                    )
                    .child(
                        div()
                            .w_full()
                            .text_size(controls::text(12.))
                            .text_color(rgba(SECONDARY))
                            .truncate()
                            .child(track.artist.clone()),
                    ),
            )
            .when(!here, |d| {
                d.on_drag(data, move |drag, _, window, cx| {
                    let handle = scroll.clone();
                    let start = Instant::now();
                    window.on_next_frame(move |window, cx| scroll_during_drag(handle, start, window, cx));
                    cx.new(|_| drag.clone())
                })
            })
            .on_click(cx.listener(move |app, _, _, cx| {
                if !here && j < app.queue.len() {
                    app.index = Some(j);
                    app.playing = true;
                    app.start(cx);
                }
            }));
        let menu = track.clone();
        div()
            .id(("queue-line", j))
            .relative()
            .w_full()
            .h(px(56.))
            .flex_none()
            .flex()
            .items_center()
            .pr_2()
            .pl_1()
            .gap_1()
            .rounded(px(6.))
            .border_t_2()
            .border_b_2()
            .border_color(rgba(0))
            .when(here, |d| d.bg(rgba(SUBTLE_STRONG)))
            .hover(|s| s.bg(rgba(SUBTLE)))
            .child(song)
            .child(
                controls::icon_control(div().id(("queue-more", j)), "Song options")
                    .flex_none()
                    .size(px(32.))
                    .rounded_md()
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .text_color(rgba(SECONDARY))
                    .hover(|s| s.bg(rgba(SUBTLE_STRONG)).text_color(rgb(0xffffff)))
                    .child(icon("\u{E712}", 14.))
                    .on_click(cx.listener(move |app, event: &gpui::ClickEvent, _, cx| {
                        app.open_track_menu(menu.clone(), event.position(), Some(j));
                        cx.notify();
                    })),
            )
            .when(!here, |d| {
                d.drag_over::<QueueDrag>(move |s, drag, _, _| {
                    if drag.index == j {
                        return s.opacity(0.42);
                    }
                    if drag.index < j {
                        s.border_b_2().border_color(rgb(accent())).bg(rgba(SUBTLE_STRONG))
                    } else {
                        s.border_t_2().border_color(rgb(accent())).bg(rgba(SUBTLE_STRONG))
                    }
                })
                .on_drop(cx.listener(move |app, drag: &QueueDrag, _, cx| {
                    if drag.generation == app.generation && app.queue.get(drag.index).is_some_and(|tr| tr.video_id == drag.id) {
                        app.reorder(drag.index, j, cx);
                    }
                }))
            })
            .on_mouse_down(gpui::MouseButton::Right, {
                let selected = track.clone();
                cx.listener(move |app, event: &gpui::MouseDownEvent, _, cx| {
                    app.open_track_menu(selected.clone(), event.position, Some(j));
                    cx.notify();
                })
            })
    }
}

// Long queues stay virtualized. Scroll only while a real drag is held at
// an edge. Use elapsed time so high refresh displays do not scroll faster.
fn scroll_during_drag(handle: gpui::UniformListScrollHandle, last: Instant, window: &mut Window, cx: &mut App) {
    if !cx.has_active_drag() {
        return;
    }
    let base = handle.0.borrow().base_handle.clone();
    let bounds = base.bounds();
    let point = window.mouse_position();
    if bounds.contains(&point) {
        let mut offset = base.offset();
        let prior = offset.y;
        offset.y = px(drag_offset(
            f32::from(prior),
            f32::from(base.max_offset().y),
            f32::from(point.y - bounds.top()),
            f32::from(bounds.bottom() - point.y),
            last.elapsed().as_secs_f32(),
        ));
        if offset.y != prior {
            base.set_offset(offset);
            window.refresh();
        }
    }
    // This callback runs between renders. GPUI CE 0.2.2's request_animation_frame
    // requires a rendering view and panics here. on_next_frame schedules the
    // next tick on its own. Only refresh the window when the scroll offset moves.
    let now = Instant::now();
    window.on_next_frame(move |w, cx| scroll_during_drag(handle, now, w, cx));
}

fn drag_offset(prior: f32, maximum: f32, top: f32, bottom: f32, elapsed: f32) -> f32 {
    let edge = 32.0_f32.min((top + bottom).max(0.0) / 2.0);
    let speed = (edge - top).max(0.0) - (edge - bottom).max(0.0);
    (prior + speed * 18.0 * elapsed.clamp(0.0, 0.05)).clamp(-maximum.max(0.0), 0.0)
}

#[test]
fn dragging_the_queue_scrolls_at_edges_including_short_and_resized_lists() {
    assert_eq!(drag_offset(-75., 120., 80., 80., 0.016), -75.);
    assert!(drag_offset(-75., 120., 8., 200., 0.016) > -75.);
    assert!(drag_offset(-75., 120., 200., 8., 0.016) < -75.);
    assert_eq!(drag_offset(0., 0., 4., 200., 0.1), 0.);
    assert_eq!(drag_offset(-10., -2., 4., 16., 0.1), 0.);
    assert_eq!(drag_offset(-119., 120., 200., 0., 0.05), -120.);
    assert_eq!(drag_offset(-1., 120., 0., 200., 0.05), 0.);
    assert_eq!(drag_offset(-24., 120., 10., 10., 0.2), -24.);
}

#[test]
fn reordering_preserves_history_and_current_track() {
    let mut q = vec![1, 2, 3, 4, 5];
    for (from, to) in [(0, 3), (1, 2), (4, 1), (9, 4), (3, 3)] {
        assert!(!move_upcoming(&mut q, 1, from, to));
    }
    assert!(move_upcoming(&mut q, 1, 4, 2));
    assert_eq!(q, [1, 2, 5, 3, 4]);
    assert!(move_upcoming(&mut q, 1, 2, 4));
    assert_eq!(q, [1, 2, 3, 4, 5]);
}
