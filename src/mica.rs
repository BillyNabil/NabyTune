//! Mica and Mica Alt on Linux. Windows makes them from the desktop wallpaper: blurred until
//! only its colours are left, brought down to the dark theme's brightness, and tinted. No
//! compositor offers that, so it's worked out here, with the recipe WinUI documents for its
//! dark theme. Acrylic isn't made here: that is the compositor's own blur (appearance.rs).

use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

use gpui::RenderImage;
use image::{imageops, Rgb, Rgb32FImage, RgbaImage};

/// How a kind is mixed: the tint (its brightness is the one the wallpaper is brought to)
/// and how much of it covers the wallpaper's colours.
const MICA: ([f32; 3], f32) = ([32. / 255.; 3], 0.8);
const MICA_ALT: ([f32; 3], f32) = ([10. / 255.; 3], 0.0);
const THUMB: u32 = 96;
const OUT: u32 = 768;

struct Made {
    from: (PathBuf, Option<SystemTime>),
    mica: Arc<RenderImage>,
    alt: Arc<RenderImage>,
}

static MADE: Mutex<Option<Made>> = Mutex::new(None);

/// The picture to draw behind the page, once there is one.
pub fn image(alt: bool) -> Option<Arc<RenderImage>> {
    let made = MADE.lock().unwrap_or_else(|e| e.into_inner());
    made.as_ref().map(|m| if alt { m.alt.clone() } else { m.mica.clone() })
}

/// Looks the wallpaper up and works both pictures out again if it changed. Whether it did.
/// Slow (reads and decodes a picture): not for the main thread.
pub fn refresh() -> bool {
    let Some(path) = wallpaper() else { return false };
    let from = (path.clone(), std::fs::metadata(&path).and_then(|m| m.modified()).ok());
    if MADE.lock().unwrap_or_else(|e| e.into_inner()).as_ref().is_some_and(|m| m.from == from) {
        return false;
    }
    let Some(soft) = soften(&path) else { return false };
    let made = Made {
        from,
        mica: crate::ambient::render_image(mix(&soft, MICA)),
        alt: crate::ambient::render_image(mix(&soft, MICA_ALT)),
    };
    *MADE.lock().unwrap_or_else(|e| e.into_inner()) = Some(made);
    true
}

/// The wallpaper with nothing left but its colours.
fn soften(path: &Path) -> Option<Rgb32FImage> {
    let picture = image::ImageReader::open(path).ok()?.with_guessed_format().ok()?.decode().ok()?;
    let (w, h) = (picture.width().max(1), picture.height().max(1));
    let scale = |side: u32| ((side as u64 * THUMB as u64 / w.max(h) as u64) as u32).max(2);
    let thumb = picture.thumbnail_exact(scale(w), scale(h)).to_rgb32f();
    Some(imageops::blur(&thumb, THUMB as f32 / 14.))
}

fn brightness(c: [f32; 3]) -> f32 {
    0.3 * c[0] + 0.59 * c[1] + 0.11 * c[2]
}

/// The "luminosity" blend: `c`'s hue and saturation at brightness `to`, as far as they fit.
fn at_brightness(c: [f32; 3], to: f32) -> [f32; 3] {
    let shift = to - brightness(c);
    let mut c = c.map(|v| v + shift);
    let low = c.iter().copied().fold(f32::MAX, f32::min);
    let high = c.iter().copied().fold(f32::MIN, f32::max);
    if low < 0. {
        c = c.map(|v| to + (v - to) * to / (to - low));
    }
    if high > 1. {
        c = c.map(|v| to + (v - to) * (1. - to) / (high - to));
    }
    c
}

fn mix(soft: &Rgb32FImage, (tint, cover): ([f32; 3], f32)) -> RgbaImage {
    let (w, h) = soft.dimensions();
    let (ow, oh) = (w * OUT / w.max(h), h * OUT / w.max(h));
    let to = brightness(tint);
    let small = Rgb32FImage::from_fn(w, h, |x, y| {
        let c = at_brightness(soft.get_pixel(x, y).0, to);
        Rgb([0, 1, 2].map(|i| c[i] * (1. - cover) + tint[i] * cover))
    });
    let large = imageops::resize(&small, ow.max(1), oh.max(1), imageops::FilterType::CatmullRom);
    // So few dark levels band without dither.
    let mut seed = 0x9e37_79b9u32;
    let mut noise = || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed as f32 / u32::MAX as f32
    };
    RgbaImage::from_fn(large.width(), large.height(), |x, y| {
        let c = large.get_pixel(x, y).0.map(|v| (v * 255. + noise() - noise() + 0.5).clamp(0., 255.) as u8);
        image::Rgba([c[0], c[1], c[2], 255])
    })
}

// ---- Which picture is the wallpaper ---------------------------------------------------

/// The `mica_wallpaper` setting, else what the desktop shell shows.
fn wallpaper() -> Option<PathBuf> {
    let home = PathBuf::from(std::env::var_os("HOME")?);
    let dir = |var: &str, or: &str| std::env::var_os(var).filter(|v| !v.is_empty()).map_or_else(|| home.join(or), PathBuf::from);
    let (config, state) = (dir("XDG_CONFIG_HOME", ".config"), dir("XDG_STATE_HOME", ".local/state"));
    let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default().to_lowercase();
    let read = |p: PathBuf| std::fs::read_to_string(p).unwrap_or_default();
    let mut found = vec![crate::settings::get("mica_wallpaper")];
    if desktop.contains("kde") {
        found.push(value_of(&read(config.join("plasma-org.kde.plasma.desktop-appletsrc")), "Image"));
    } else if ["gnome", "unity", "cinnamon", "budgie"].iter().any(|d| desktop.contains(d)) {
        let base = if desktop.contains("cinnamon") { "org.cinnamon.desktop.background" } else { "org.gnome.desktop.background" };
        for key in ["picture-uri-dark", "picture-uri"] {
            found.push(output("gsettings", &["get", base, key]));
        }
    } else {
        found.push(noctalia(&read(state.join("noctalia/settings.toml"))));
        found.push(from_processes());
        for tool in ["awww", "swww"] {
            found.push(output(tool, &["query"]).and_then(|s| Some(s.lines().next()?.split_once("image: ")?.1.to_string())));
        }
        let hypr = read(config.join("hypr/hyprpaper.conf"));
        found.push(value_of(&hypr, "path").or_else(|| Some(value_of(&hypr, "wallpaper")?.rsplit_once(',')?.1.to_string())));
    }
    found.into_iter().flatten().filter_map(|s| as_path(&s, &home)).find(|p| p.is_file())
}

fn as_path(text: &str, home: &Path) -> Option<PathBuf> {
    let text = text.trim().trim_matches(['\'', '"']);
    let path = if let Some(uri) = text.strip_prefix("file://") {
        PathBuf::from(unescape(uri))
    } else if let Some(rest) = text.strip_prefix("~/") {
        home.join(rest)
    } else {
        PathBuf::from(text)
    };
    path.is_absolute().then_some(path)
}

/// Percent-escapes, as `file://` addresses have them.
fn unescape(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let code = (bytes[i] == b'%').then(|| text.get(i + 1..i + 3)).flatten().and_then(|h| u8::from_str_radix(h, 16).ok());
        out.push(code.unwrap_or(bytes[i]));
        i += if code.is_some() { 3 } else { 1 };
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The first `key = value` in a config file.
fn value_of(text: &str, key: &str) -> Option<String> {
    text.lines().filter_map(|l| l.split_once('=')).find(|(k, _)| k.trim() == key).map(|(_, v)| v.trim().to_string())
}

/// Noctalia keeps the last picture set, then a default one.
fn noctalia(text: &str) -> Option<String> {
    ["[wallpaper.last]", "[wallpaper.default]"].iter().find_map(|section| {
        let (_, rest) = text.split_once(section)?;
        value_of(rest.split("\n[").next()?, "path")
    })
}

/// swaybg has no config: its picture is on its command line.
fn from_processes() -> Option<String> {
    std::fs::read_dir("/proc").ok()?.flatten().find_map(|entry| {
        let mut line = Vec::new();
        std::fs::File::open(entry.path().join("cmdline")).ok()?.read_to_end(&mut line).ok()?;
        let args: Vec<_> = line.split(|b| *b == 0).map(String::from_utf8_lossy).collect();
        if !args.first()?.ends_with("swaybg") {
            return None;
        }
        let at = args.iter().position(|a| a == "-i" || a == "--image")?;
        args.get(at + 1).map(|a| a.to_string())
    })
}

fn output(program: &str, args: &[&str]) -> Option<String> {
    let out = Command::new(program).args(args).stdin(Stdio::null()).stderr(Stdio::null()).output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn brings_any_wallpaper_to_the_dark_themes_brightness() {
        for colour in [[1., 1., 1.], [0., 0., 0.], [1., 0., 0.], [0.1, 0.4, 1.]] {
            for (kind, most) in [(MICA, 65), (MICA_ALT, 92)] {
                let out = mix(&Rgb32FImage::from_pixel(8, 4, Rgb(colour)), kind);
                assert_eq!(out.dimensions(), (OUT, OUT / 2));
                assert!(out.pixels().all(|p| p.0[..3].iter().all(|v| *v <= most) && p.0[3] == 255), "{colour:?}");
            }
        }
        // The hue stays: a blue wallpaper gives a bluish ground.
        let blue = mix(&Rgb32FImage::from_pixel(8, 8, Rgb([0.1, 0.2, 0.9])), MICA_ALT);
        let sum = |i: usize| blue.pixels().map(|p| p.0[i] as u64).sum::<u64>();
        assert!(sum(2) > sum(0) * 2);
    }

    #[test]
    fn finds_the_picture_in_shell_configs() {
        let toml = "[theme]\nsource = \"wallpaper\"\n\n[wallpaper.default]\npath = \"/a.png\"\n\n[wallpaper.last]\npath = \"/b c.png\"\n\n[widget]\npath = \"/no\"\n";
        assert_eq!(noctalia(toml).and_then(|p| as_path(&p, Path::new("/h"))), Some("/b c.png".into()));
        assert_eq!(noctalia("[wallpaper]\nx = 1\n"), None);
        assert_eq!(as_path("'file:///x/%D0%96%20y.jpg'\n", Path::new("/h")), Some("/x/Ж y.jpg".into()));
        assert_eq!(as_path("~/p.jpg", Path::new("/h")), Some("/h/p.jpg".into()));
        assert_eq!(as_path("", Path::new("/h")), None);
    }
}
