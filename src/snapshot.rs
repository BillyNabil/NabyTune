//! PNG export from a dedicated Wrapped window. Windows Graphics Capture targets
//! just that DirectComposition surface, even when another app covers it.
use anyhow::{ensure, Context};
use image::GenericImageView;
use std::path::{Path, PathBuf};
#[cfg(windows)]
use std::sync::mpsc;
#[cfg(windows)]
use std::time::Duration;
#[cfg(windows)]
use windows_capture::{
    capture::{self, GraphicsCaptureApiHandler},
    frame::Frame,
    graphics_capture_api::InternalCaptureControl,
    settings::*,
    window::Window,
};

#[cfg(windows)]
struct Picture(mpsc::Sender<anyhow::Result<image::RgbaImage>>);

#[cfg(windows)]
impl GraphicsCaptureApiHandler for Picture {
    type Flags = mpsc::Sender<anyhow::Result<image::RgbaImage>>;
    type Error = String;

    fn new(ctx: capture::Context<Self::Flags>) -> Result<Self, Self::Error> {
        Ok(Self(ctx.flags))
    }

    fn on_frame_arrived(&mut self, frame: &mut Frame, stop: InternalCaptureControl) -> Result<(), String> {
        let result = (|| {
            let (w, h) = (frame.width(), frame.height());
            ensure!(w > 0 && h > 0 && w <= 4096 && h <= 5120, "unexpected preview size");
            let mut buffer = frame.buffer().map_err(|e| anyhow::anyhow!("{e}"))?;
            let bytes = buffer.as_nopadding_buffer().map_err(|e| anyhow::anyhow!("{e}"))?;
            image::RgbaImage::from_raw(w, h, bytes.to_vec()).context("invalid preview pixels")
        })();
        let _ = self.0.send(result);
        stop.stop();
        Ok(())
    }
}

#[cfg(windows)]
pub fn capture_preview(hwnd: isize) -> anyhow::Result<image::RgbaImage> {
    use windows_sys::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId;
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(hwnd as _, &mut pid) };
    ensure!(pid == std::process::id(), "preview closed");
    let (tx, rx) = mpsc::channel();
    let opts = Settings::new(
        Window::from_raw_hwnd(hwnd as _),
        CursorCaptureSettings::WithoutCursor,
        DrawBorderSettings::Default,
        SecondaryWindowSettings::Default,
        MinimumUpdateIntervalSettings::Default,
        DirtyRegionSettings::Default,
        ColorFormat::Rgba8,
        tx,
    );
    let control = Picture::start_free_threaded(opts).map_err(|e| anyhow::anyhow!("{e:?}"))?;
    let frame = rx.recv_timeout(Duration::from_secs(4));
    let _ = control.stop();
    frame.context("preview unavailable")?
}

#[cfg(target_os = "macos")]
pub fn capture_preview(hwnd: isize) -> anyhow::Result<image::RgbaImage> {
    let number = crate::floating_window::window_number(hwnd).context("preview closed")?;
    let path = std::env::temp_dir().join(format!("nabytune-wrapped-{}-{number}.png", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let status = std::process::Command::new("/usr/sbin/screencapture")
        .arg("-x")
        .arg("-o")
        .arg(format!("-l{number}"))
        .arg(&path)
        .status()
        .context("starting the screen capture")?;
    ensure!(status.success(), "preview unavailable");
    let image = image::open(&path).context("reading the preview")?.to_rgba8();
    let _ = std::fs::remove_file(&path);
    ensure!(image.width() > 0 && image.height() > 0, "preview unavailable");
    Ok(image)
}

#[cfg(not(any(windows, target_os = "macos")))]
pub fn capture_preview(_hwnd: isize) -> anyhow::Result<image::RgbaImage> {
    anyhow::bail!("preview capture is not supported on this platform")
}

fn card_region(source: &image::RgbaImage) -> anyhow::Result<image::SubImage<&image::RgbaImage>> {
    let (w, h) = source.dimensions();
    let width = w.min(h * 4 / 5);
    let height = width * 5 / 4;
    ensure!(width >= 320 && w - width <= 32 && h - height <= 32, "preview resized");
    let area = image::imageops::crop_imm(source, (w - width) / 2, (h - height) / 2, width, height);
    let first = area.get_pixel(0, 0);
    ensure!(area.pixels().any(|(_, _, p)| p != first), "preview is blank");
    Ok(area)
}

pub fn save_card(source: &image::RgbaImage, path: &Path) -> anyhow::Result<()> {
    let area = card_region(source)?;
    let card = image::imageops::resize(&*area, 960, 1200, image::imageops::FilterType::Lanczos3);
    let mut file = std::fs::File::create_new(path)?;
    card.write_to(&mut file, image::ImageFormat::Png)?;
    file.sync_all()?;
    Ok(())
}

#[test]
fn export_rejects_a_blank_or_incorrectly_sized_preview() {
    let empty = image::RgbaImage::new(480, 600);
    assert!(card_region(&empty).is_err());
    let wrong = image::RgbaImage::new(600, 480);
    assert!(card_region(&wrong).is_err());
}

#[test]
fn card_region_accepts_windows_scaling_and_excludes_padding() {
    for dpi in [100, 125, 150, 200] {
        let (width, height) = (480 * dpi / 100, 600 * dpi / 100);
        let mut frame = image::RgbaImage::new(width + 8, height);
        let color = image::Rgba([40, 80, 120, 255]);
        frame.put_pixel(5, 0, color);
        let card = card_region(&frame).unwrap();
        assert_eq!(card.dimensions(), (width, height));
        assert_eq!(card.get_pixel(1, 0), color);
    }
}

/// The listener's Pictures folder (wherever Windows keeps it, OneDrive included), else
/// %USERPROFILE%\Pictures, else the temp folder.
pub fn pictures_dir() -> PathBuf {
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::Shell::{SHGetFolderPathW, CSIDL_MYPICTURES};
        let mut buf = [0u16; 260];
        let found = unsafe {
            SHGetFolderPathW(
                std::ptr::null_mut(),
                CSIDL_MYPICTURES as i32,
                std::ptr::null_mut(),
                0,
                buf.as_mut_ptr(),
            )
        };
        if found == 0 {
            let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
            let dir = PathBuf::from(String::from_utf16_lossy(&buf[..len]));
            if dir.is_dir() {
                return dir;
            }
        }
        if let Some(profile) = std::env::var_os("USERPROFILE") {
            let dir = PathBuf::from(profile).join("Pictures");
            if dir.is_dir() {
                return dir;
            }
        }
        return std::env::temp_dir();
    }
    #[cfg(not(windows))]
    {
        if let Some(home) = std::env::var_os("HOME") {
            let dir = PathBuf::from(home).join("Pictures");
            if dir.is_dir() {
                return dir;
            }
        }
        std::env::temp_dir()
    }
}

/// A PNG path in `dir` named after `stem` ("NabyTune Wrapped 2026-11.png") that isn't
/// taken yet, adding " (2)", " (3)" and so on if it is. Characters Windows doesn't allow
/// in file names become "-".
pub fn unique_name(dir: &Path, stem: &str) -> PathBuf {
    let stem: String = stem
        .chars()
        .map(|c| if c.is_control() || r#"<>:"/\|?*"#.contains(c) { '-' } else { c })
        .collect();
    let stem = stem.trim().trim_end_matches('.');
    let stem = if stem.is_empty() { "NabyTune" } else { stem };
    let first = dir.join(format!("{stem}.png"));
    if !first.exists() {
        return first;
    }
    (2..)
        .map(|n| dir.join(format!("{stem} ({n}).png")))
        .find(|p| !p.exists())
        .unwrap_or(first)
}
