//! Move the colours of the blurred sleeve using two slowly travelling eddies.
//! All sampling happens at thumbnail size. The only full-window operation is a GPU stretch.
use gpui::RenderImage;
use image::{Frame, RgbaImage};
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};

const WIDTH: usize = 128;
const HEIGHT: usize = 80;
const EDGE: usize = 40;

#[derive(Default)]
pub(crate) struct Flow {
    source: Weak<RenderImage>,
    paint: RgbaImage,
    frame: Option<Arc<RenderImage>>,
    tick: Option<Instant>,
    phase: f32,
}

impl Flow {
    /// A frame belongs only to the player. Return the previous texture for immediate
    /// retirement from GPUI's atlas instead of putting frames in the album art cache.
    pub(crate) fn update(&mut self, art: &Arc<RenderImage>, moving: bool, now: Instant) -> Option<Arc<RenderImage>> {
        let fresh = self.source.as_ptr() != Arc::as_ptr(art);
        if fresh {
            self.source = Arc::downgrade(art);
            self.paint = pigment(art);
            self.phase = 0.;
        } else if !moving {
            self.tick = None;
            return None;
        } else if let Some(last) = self.tick {
            let dt = now.saturating_duration_since(last);
            if dt < Duration::from_millis(36) {
                return None;
            }
            self.phase += dt.as_secs_f32().min(0.10);
        } else {
            self.tick = Some(now);
            return None;
        }
        self.tick = moving.then_some(now);
        let pixels = warp(&self.paint, self.phase);
        self.frame.replace(Arc::new(RenderImage::new(vec![Frame::new(pixels)])))
    }

    pub(crate) fn image(&self) -> Option<Arc<RenderImage>> {
        self.frame.clone()
    }
}

// Input and output share GPUI's opaque BGRA order. Sample the already softened art,
// then soften the small colour field further so stretched edges do not reveal text.
fn pigment(art: &RenderImage) -> RgbaImage {
    let size = art.size(0);
    let (w, h) = (size.width.0 as usize, size.height.0 as usize);
    let bytes = art.as_bytes(0).unwrap_or_default();
    let tiny = RgbaImage::from_fn(EDGE as u32, EDGE as u32, |x, y| {
        let p = ((2 * y as usize + 1) * h / (2 * EDGE) * w + (2 * x as usize + 1) * w / (2 * EDGE)) * 4;
        image::Rgba(bytes.get(p..p + 4).and_then(|b| b.try_into().ok()).unwrap_or([16, 16, 16, 255]))
    });
    image::imageops::blur(&tiny, 1.65)
}

fn warp(field: &RgbaImage, t: f32) -> RgbaImage {
    let bytes = field.as_raw();
    let a = (0.28 + 0.16 * (t * 0.27).sin(), 0.40 + 0.23 * (t * 0.31).cos());
    let b = (0.69 + 0.16 * (t * 0.35).cos(), 0.54 + 0.26 * (t * 0.26).sin());
    let wave: [_; WIDTH] = std::array::from_fn(|i| 0.075 * (i as f32 * 0.049 - t * 0.43).sin());
    let mut out = RgbaImage::new(WIDTH as u32, HEIGHT as u32);
    for (j, row) in out.rows_mut().enumerate() {
        let y = (j as f32 + 0.5) / HEIGHT as f32;
        let sway = 0.09 * (y * 5.4 + t * 0.37).sin();
        for (i, pixel) in row.enumerate() {
            let x = (i as f32 + 0.5) / WIDTH as f32;
            let (ax, ay, bx, by) = (x - a.0, y - a.1, x - b.0, y - b.1);
            let p = 1.65 / (1. + 14. * (ax * ax + ay * ay));
            let q = 1.45 / (1. + 11. * (bx * bx + by * by));
            let coord = |v: f32| (v * (EDGE - 1) as f32).clamp(0., (EDGE - 1) as f32 - 0.001);
            let u = coord(x + sway - ay * p + by * q);
            let v = coord(y + wave[i] + ax * p - bx * q);
            let base = (v as usize * EDGE + u as usize) * 4;
            let (du, dv) = (u.fract(), v.fract());
            for k in 0..3 {
                let sample = |at: usize| bytes[at] as f32 * (1. - du) + bytes[at + 4] as f32 * du;
                pixel[k] = (sample(base + k) * (1. - dv) + sample(base + k + 4 * EDGE) * dv + 0.5) as u8;
            }
            pixel[3] = 255;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    fn art() -> Arc<RenderImage> {
        Arc::new(RenderImage::new(vec![Frame::new(RgbaImage::from_fn(80, 80, |x, y| {
            image::Rgba([x as u8, y as u8, 18, 255])
        }))]))
    }

    #[test]
    fn fluid_only_advances_during_playback_and_reuses_still_images() {
        let mut flow = Flow::default();
        let cover = art();
        let now = Instant::now();
        assert!(flow.update(&cover, true, now).is_none());
        let first = flow.image().unwrap();
        assert!(flow.update(&cover, true, now + Duration::from_millis(16)).is_none());
        let replaced = flow.update(&cover, true, now + Duration::from_millis(40)).unwrap();
        assert!(Arc::ptr_eq(&first, &replaced));
        let second = flow.image().unwrap();
        assert_ne!(first.as_bytes(0), second.as_bytes(0));
        assert!(flow.update(&cover, false, now + Duration::from_secs(1)).is_none());
        assert!(flow.update(&cover, true, now + Duration::from_secs(200)).is_none());
        assert!(Arc::ptr_eq(&second, &flow.image().unwrap()));
        assert!(flow.update(&art(), false, now + Duration::from_secs(201)).is_some());
        assert_eq!(flow.phase, 0.);
    }
}
