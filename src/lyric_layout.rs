//! Cache the measured height of wrapped lyrics, including optional second lines.
//! Preserve the absolute scroll coordinate while drawing just the viewport and
//! a margin for fast seeks and the scroll spring.
use super::{lyrics_view::LyricLanguage, Look, LyricStyle, StageLayout};
use std::ops::Range;

#[derive(Clone, Copy, PartialEq)]
pub(super) struct Metrics {
    pub width: f32,
    pub dpi: f32,
    pub ui_scale: u32,
    pub stage: Option<StageLayout>,
    pub style: LyricStyle,
    pub font: u32,
    pub scale: f32,
    pub spacing: f32,
    pub centered: bool,
    pub look: Look,
    pub language: LyricLanguage,
    pub secondary: bool,
}

#[derive(Default)]
pub(super) struct Layout {
    pub rows: Vec<(f32, f32)>,
    pub metrics: Option<Metrics>,
}

impl Layout {
    pub fn visible(&self, scroll: f32, height: f32) -> Range<usize> {
        if height <= 0. {
            return 0..self.rows.len();
        }
        let margin = (height * 0.65).max(180.);
        let start = self.rows.partition_point(|&(top, h)| top + h + scroll < -margin);
        let end = self.rows.partition_point(|&(top, _)| top + scroll <= height + margin);
        // Keep one measured line even when a seek overshoots the column.
        let start = start.min(self.rows.len().saturating_sub(1));
        start..end.max(start + 1).min(self.rows.len())
    }

    /// Growing the active line can wrap a word onto another line. Shift the
    /// remaining cached rows by the change in height without reshaping them.
    pub fn update(&mut self, range: Range<usize>, measured: impl Iterator<Item = (f32, f32)>) {
        if range.start == 0 && range.end >= self.rows.len() {
            self.rows.clear();
            self.rows.extend(measured);
            return;
        }
        let end = range.end;
        let bottom = |(y, h): (f32, f32)| y + h;
        let previous = bottom(self.rows[end - 1]);
        for (row, new) in self.rows[range].iter_mut().zip(measured) {
            *row = new;
        }
        let delta = bottom(self.rows[end - 1]) - previous;
        if delta.abs() > 0.01 {
            for (y, _) in &mut self.rows[end..] {
                *y += delta;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seek_keeps_the_visible_region_and_reflow_shifts_later_rows() {
        let mut layout = Layout::default();
        layout.update(0..600, (0..600).map(|n| (n as f32 * 50., 40.)));
        assert_eq!(layout.visible(0., 0.), 0..600);
        for line in [0, 45, 220, 598, 599, 3] {
            let range = layout.visible(140. - line as f32 * 50., 400.);
            assert!(range.contains(&line));
            assert!(range.len() < 24);
        }
        layout.update(3..5, [(150., 80.), (240., 40.)].into_iter());
        assert_eq!(layout.rows[2], (100., 40.));
        assert_eq!(layout.rows[5], (290., 40.));
        assert_eq!(layout.rows[599], (29990., 40.));
        layout.update(3..5, [(150., 40.), (200., 40.)].into_iter());
        assert_eq!(layout.rows[599], (29950., 40.));
    }
}
