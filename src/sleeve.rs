//! Compact ink palettes for the player and music prints. Keep quiet sleeves neutral.
use gpui::RenderImage;

#[derive(Clone, Copy, Debug)]
pub(crate) struct Inks {
    pub paper: u32,
    pub ink: u32,
    pub matte: u32,
    pub light: u32,
    pub accent: u32,
    pub spot: u32,
}

pub(crate) fn mix(a: u32, b: u32, k: u32) -> u32 {
    let channel = |n: u32| ((((a >> n) & 255) * (100 - k) + ((b >> n) & 255) * k + 50) / 100) << n;
    channel(16) | channel(8) | channel(0)
}

impl Inks {
    pub(crate) fn from_cover(art: Option<&RenderImage>) -> Self {
        let colour = art.and_then(dominant).unwrap_or(0x898885);
        Self {
            paper: mix(0xfffefa, colour, 16),
            ink: mix(0x101011, colour, 13),
            matte: mix(0x101012, colour, 23),
            light: mix(0xfffefb, colour, 7),
            accent: mix(0xfffefb, colour, 35),
            spot: colour,
        }
    }
}

// Sample a small, regular grid and vote for hue families. A saturated title on a
// near-monochrome album can guide the tint without making a grey album colourful.
fn dominant(art: &RenderImage) -> Option<u32> {
    let size = art.size(0);
    let (w, h) = (size.width.0 as usize, size.height.0 as usize);
    let data = art.as_bytes(0)?;
    let mut bins = [[0u32; 4]; 13];
    for y in 0..14 {
        for x in 0..14 {
            let at = (((y * 2 + 1) * h / 28) * w + (x * 2 + 1) * w / 28) * 4;
            let px = data.get(at..at + 4)?;
            if px[3] < 160 {
                continue;
            }
            let (r, g, b) = (px[2] as i32, px[1] as i32, px[0] as i32);
            let max = r.max(g).max(b);
            let chroma = max - r.min(g).min(b);
            let family = if chroma < 12 {
                12
            } else {
                let hue = if max == r {
                    g - b
                } else if max == g {
                    2 * chroma + b - r
                } else {
                    4 * chroma + r - g
                };
                ((hue * 4 + chroma).div_euclid(2 * chroma)).rem_euclid(12) as usize
            };
            let weight = if family == 12 { 3 } else { 16 + chroma.min(128) as u32 };
            let bin = &mut bins[family];
            bin[0] += weight;
            bin[1] += r as u32 * weight;
            bin[2] += g as u32 * weight;
            bin[3] += b as u32 * weight;
        }
    }
    let [n, r, g, b] = bins.into_iter().max_by_key(|bin| bin[0])?;
    (n > 0).then(|| ((r / n) << 16) | ((g / n) << 8) | (b / n))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn paints_follow_the_record_and_preserve_text_contrast() {
        for bgra in [
            [0, 0, 0, 255],
            [255, 255, 255, 255],
            [8, 8, 245, 255],
            [245, 8, 8, 255],
            [0, 255, 255, 255],
            [32, 32, 32, 255],
        ] {
            let image = RenderImage::new(vec![image::Frame::new(image::RgbaImage::from_pixel(12, 12, image::Rgba(bgra)))]);
            let i = Inks::from_cover(Some(&image));
            assert_eq!(i.spot, u32::from_le_bytes(bgra) & 0xffffff);
            let lum = |c: u32| {
                let linear = |n: u32| {
                    let x = ((c >> n) & 255) as f32 / 255.;
                    if x <= 0.04045 {
                        x / 12.92
                    } else {
                        ((x + 0.055) / 1.055).powf(2.4)
                    }
                };
                0.2126 * linear(16) + 0.7152 * linear(8) + 0.0722 * linear(0)
            };
            for (fg, bg) in [(i.paper, i.ink), (i.light, i.matte), (i.accent, i.matte)] {
                assert!((lum(fg) + 0.05) / (lum(bg) + 0.05) > 4.5);
            }
        }
    }
}
