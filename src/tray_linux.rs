//! The tray icon on Linux: a StatusNotifierItem on the session bus (KDE, Noctalia, Waybar, GNOME
//! with its AppIndicator extension...). The same face as the Windows one in tray.rs.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};

use ksni::blocking::{Handle, TrayMethods};
use ksni::menu::{MenuItem, StandardItem};

use crate::i18n::t;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TrayEvent {
    /// With the desktop's leave to take the focus, when it gives one.
    Show(Option<String>),
    PlayPause,
    Next,
    Previous,
    Quit,
}

pub struct Tray {
    item: Handle<Item>,
    events: Mutex<Receiver<TrayEvent>>,
    seen: Arc<AtomicBool>,
}

struct Item {
    events: Sender<TrayEvent>,
    icons: Vec<ksni::Icon>,
    tooltip: String,
    playing: bool,
    seen: Arc<AtomicBool>,
}

impl Tray {
    /// None without a session bus. A desktop with no tray (yet) is waited for: see `available`.
    pub fn new(_icon_ico: &'static [u8]) -> Option<Tray> {
        let (sender, events) = mpsc::channel();
        let seen = Arc::new(AtomicBool::new(true));
        let icons = icons(include_bytes!("../assets/nabytune.png"));
        let item = || Item { events: sender.clone(), icons: icons.clone(), tooltip: "NabyTune".into(), playing: false, seen: seen.clone() };
        let item = match item().spawn() {
            Ok(handle) => handle,
            Err(ksni::Error::NoWatcher | ksni::Error::NoHost) => {
                seen.store(false, Ordering::Relaxed);
                item().assume_sni_available(true).spawn().ok()?
            }
            Err(e) => {
                crate::audio::log(format!("no tray icon: {e}"));
                return None;
            }
        };
        Some(Tray { item, events: Mutex::new(events), seen })
    }

    /// Whether some panel shows the icon now. Without one, a window closed to the tray would
    /// be out of reach.
    pub fn available(&self) -> bool {
        self.seen.load(Ordering::Relaxed)
    }

    /// Everything the user did since the last call, oldest first. Never blocks.
    pub fn events(&self) -> Vec<TrayEvent> {
        self.events.lock().unwrap_or_else(|e| e.into_inner()).try_iter().collect()
    }

    pub fn set_tooltip(&self, text: &str) {
        let text = if text.trim().is_empty() { "NabyTune" } else { text }.to_owned();
        self.item.update(|item| item.tooltip = text);
    }

    /// Whether the menu offers "Pause" (playing) or "Play".
    pub fn set_playing(&self, playing: bool) {
        self.item.update(|item| item.playing = playing);
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        // Not waited for: the bus takes the icon away with the connection in any case.
        let _ = self.item.shutdown();
    }
}

impl Item {
    fn send(&self, event: TrayEvent) {
        let _ = self.events.send(event);
    }
}

impl ksni::Tray for Item {
    fn id(&self) -> String {
        "nabytune".into()
    }
    fn title(&self) -> String {
        "NabyTune".into()
    }
    fn icon_pixmap(&self) -> Vec<ksni::Icon> {
        self.icons.clone()
    }
    fn tool_tip(&self) -> ksni::ToolTip {
        ksni::ToolTip { title: self.tooltip.clone(), ..Default::default() }
    }
    fn activate(&mut self, _: i32, _: i32, xdg_token: Option<String>) {
        self.send(TrayEvent::Show(xdg_token));
    }
    /// The middle button.
    fn secondary_activate(&mut self, _: i32, _: i32, _: Option<String>) {
        self.send(TrayEvent::PlayPause);
    }
    fn menu(&self) -> Vec<MenuItem<Self>> {
        fn item(label: &str, event: fn(Option<String>) -> TrayEvent) -> MenuItem<Item> {
            StandardItem {
                label: label.into(),
                activate: Box::new(move |this: &mut Item, token| this.send(event(token))),
                ..Default::default()
            }
            .into()
        }
        vec![
            item(t("Show NabyTune"), TrayEvent::Show),
            MenuItem::Separator,
            item(if self.playing { t("Pause") } else { t("Play") }, |_| TrayEvent::PlayPause),
            item(t("Next"), |_| TrayEvent::Next),
            item(t("Previous"), |_| TrayEvent::Previous),
            MenuItem::Separator,
            item(t("Quit NabyTune"), |_| TrayEvent::Quit),
        ]
    }
    fn tray_available(&self) {
        self.seen.store(true, Ordering::Relaxed);
    }
    fn tray_unavailable(&self, _: ksni::Error) -> bool {
        self.seen.store(false, Ordering::Relaxed);
        true
    }
}

/// The icon in the sizes panels ask for, as ARGB.
fn icons(png: &[u8]) -> Vec<ksni::Icon> {
    let Ok(image) = image::load_from_memory(png) else { return Vec::new() };
    [22, 24, 32, 48, 64]
        .into_iter()
        .map(|size| {
            let mut data = image.resize_exact(size, size, image::imageops::FilterType::Lanczos3).into_rgba8().into_vec();
            for pixel in data.as_chunks_mut::<4>().0 {
                pixel.rotate_right(1);
            }
            ksni::Icon { width: size as i32, height: size as i32, data }
        })
        .collect()
}

#[test]
fn icons_are_argb_in_every_size() {
    let icons = icons(include_bytes!("../assets/nabytune.png"));
    assert_eq!(icons.len(), 5);
    for icon in &icons {
        assert_eq!(icon.data.len(), (icon.width * icon.height * 4) as usize);
        // Alpha comes first: opaque somewhere, and clear in the corner or not, but never noise.
        assert!(icon.data.as_chunks::<4>().0.iter().any(|p| p[0] == 255));
    }
}
