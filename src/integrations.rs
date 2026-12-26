//! What NabyTune does around playback: picking up the last session where it left off, the
//! tray icon, Discord's "Listening to", the equalizer, and each song's lyric timing nudge.

use std::time::{Duration, Instant};

use gpui::{Context, Window};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

use crate::{discord, library, settings, tray, youtube, NabyTune, Repeat, Track};

/// NabyTune's Discord application (its name is what Discord shows after "Listening to").
const DISCORD_APP: &str = "1571674595331670026";

impl NabyTune {
    /// A new song started: everything that follows the playing song catches up.
    pub(crate) fn on_track_changed(&mut self, cx: &mut Context<Self>) {
        self.listen_start();
        self.update_home_history(cx);
        // Give the current stream a head start. A skip during this grace period
        // must not open a speculative transfer for the previous queue.
        let generation = self.generation;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(1500)).await;
            let _ = this.update(cx, |app, cx| {
                if app.generation == generation && app.playing && !app.loading && !app.retryable_error() {
                    app.prefetch_next(cx);
                }
            });
        }).detach();
        self.radio_top_up(cx);
        self.save_session();
        self.update_tray();
    }

    /// Every tick (a few times a second).
    pub(crate) fn tick_integrations(&mut self, cx: &mut Context<Self>) {
        #[cfg(not(windows))]
        if crate::window_frame::asked_to_end() {
            self.save_session();
            self.finish();
            crate::window_frame::quit(cx);
            return;
        }
        #[cfg(not(windows))]
        for token in crate::instance::asked() {
            crate::main_window::show(token, cx);
        }
        for event in self.tray.as_ref().map(|t| t.events()).unwrap_or_default() {
            match event {
                #[cfg(windows)]
                tray::TrayEvent::Show => show_window(self.hwnd),
                #[cfg(not(windows))]
                tray::TrayEvent::Show(token) => crate::main_window::show(token, cx),
                tray::TrayEvent::PlayPause => self.toggle(cx),
                tray::TrayEvent::Next => self.skip(1, cx),
                tray::TrayEvent::Previous => self.skip(-1, cx),
                tray::TrayEvent::Quit => {
                    self.save_session();
                    self.listen_flush();
                    self.retry_listens(true);
                    crate::writer::disk().flush();
                    self.install_on_exit();
                    crate::window_frame::quit(cx);
                }
            }
            cx.notify();
        }
        settings::flush(false);
        if self.library.poll_save() {
            cx.notify();
        }
        if let Some(Err(kind)) = crate::writer::disk().result(crate::writer::SESSION) {
            crate::audio::log(format!("Session save failed: {kind:?}"));
            self.note(crate::i18n::t("Session could not be saved"), cx);
        }
        if self.retry_update.is_some_and(|at| Instant::now() >= at) {
            self.retry_update = None;
            self.check_updates(true, cx);
        }
        self.retry_listens(false);
        self.listen_tick();
        let active = self.playback_active();
        if self.tray_playing != active {
            self.tray_playing = active;
            if let Some(tray) = &self.tray { tray.set_playing(active); }
        }
        self.update_presence();
        if self.playing && self.session_saved.elapsed() > Duration::from_secs(10) {
            self.save_session();
        }
    }

    // ---- Session -------------------------------------------------------------------

    /// Writes the queue, the song and where in it, for next time.
    pub(crate) fn save_session(&mut self) {
        settings::flush(true);
        self.session_saved = Instant::now();
        let Some(index) = self.index.filter(|i| *i < self.queue.len()) else { return };
        library::Session {
            queue: self.queue.iter().map(library::Saved::from).collect(),
            index,
            position_ms: if self.loading { self.resume_at.unwrap_or_default().as_millis() as u64 } else { self.now().as_millis() as u64 },
            shuffle: self.shuffle,
            repeat: match self.repeat {
                Repeat::Off => "off",
                Repeat::All => "all",
                Repeat::One => "one",
            }
            .into(),
        }
        .save(self.library.scope.clone());
    }

    /// Picks up what played last time: the queue, paused on its song where it was.
    pub(crate) fn restore_session(&mut self, cx: &mut Context<Self>) {
        if settings::get("resume").is_some_and(|v| v == "0") {
            return;
        }
        let Some(session) = library::Session::load(&self.library.scope) else { return };
        self.queue = session.queue.iter().map(Track::from).collect();
        self.index = Some(session.index);
        self.shuffle = session.shuffle;
        self.repeat = match session.repeat.as_str() {
            "all" => Repeat::All,
            "one" => Repeat::One,
            _ => Repeat::Off,
        };
        self.playing = false;
        self.resume_at = Some(Duration::from_millis(session.position_ms));
        if let Some(track) = self.current().cloned() {
            self.fetch_art(&track, cx);
        }
        self.start(cx);
    }

    // ---- Tray and window -----------------------------------------------------------

    /// The tray icon, and the window's own handle (for showing it again from the tray).
    pub(crate) fn set_up_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Ok(handle) = HasWindowHandle::window_handle(window) {
            if let RawWindowHandle::Win32(h) = handle.as_raw() {
                self.hwnd = h.hwnd.get();
            }
        }
        self.tray = tray::Tray::new(include_bytes!("../assets/nabytune.ico"));
        self.update_tray();
        self.watch_close(window, cx);
        #[cfg(not(windows))]
        {
            // The page's own close button (window_frame.rs): the compositor isn't asked.
            let this = cx.weak_entity();
            gpui::App::on_action(cx, move |_: &crate::CloseWindow, cx: &mut gpui::App| {
                let hide = this.update(cx, |app, _| {
                    app.save_session();
                    if !app.hides_to_tray() {
                        app.finish();
                    }
                    app.hides_to_tray()
                });
                if hide.unwrap_or(false) {
                    crate::main_window::close_to_tray(cx);
                } else {
                    crate::window_frame::quit(cx);
                }
            });
            // The wallpaper behind Mica, looked at again now and then: it may change.
            cx.spawn(async move |this, cx| loop {
                let wanted = this.read_with(cx, |app, _| matches!(app.material, crate::Material::Mica | crate::Material::MicaAlt));
                let Ok(wanted) = wanted else { break };
                if wanted && cx.background_executor().spawn(async { crate::mica::refresh() }).await {
                    let _ = this.update(cx, |_, cx| cx.notify());
                }
                cx.background_executor().timer(Duration::from_secs(if wanted { 10 } else { 1 })).await;
            })
            .detach();
        }
        self.audio.eq().set(self.eq_on, self.eq_gains);
        // The music folders, read again (new files show).
        self.scan_local(cx);
        self.check_updates_quietly(cx);
        // The floating lyrics come back if they were up when NabyTune closed.
        if settings::get("desk_lyrics").is_some_and(|v| v == "1") {
            self.open_desktop_lyrics(cx);
        }
    }

    /// The close button: to the tray when asked to (and there is one), else quit.
    pub(crate) fn watch_close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let this = cx.weak_entity();
        window.on_window_should_close(cx, move |window, cx| {
            let hide = this.update(cx, |app, _| {
                app.save_session();
                app.hides_to_tray()
            });
            match hide {
                #[cfg(not(windows))]
                Ok(true) => {
                    crate::main_window::hiding(window);
                    true
                }
                #[cfg(windows)]
                Ok(true) => {
                    let _ = window;
                    if let Ok(hwnd) = this.read_with(cx, |app, _| app.hwnd) {
                        hide_window(hwnd);
                    }
                    false
                }
                // Closing the main window ends NabyTune, the mini player with it.
                _ => {
                    let _ = this.update(cx, |app, _| app.finish());
                    crate::window_frame::quit(cx);
                    true
                }
            }
        });
    }

    fn hides_to_tray(&self) -> bool {
        self.close_to_tray && self.tray.as_ref().is_some_and(|t| t.available())
    }

    /// What has to be on disk before NabyTune ends.
    fn finish(&mut self) {
        self.listen_flush();
        self.retry_listens(true);
        self.install_on_exit();
        crate::writer::disk().flush();
    }

    pub(crate) fn update_tray(&self) {
        let Some(tray) = &self.tray else { return };
        match self.current() {
            Some(t) => tray.set_tooltip(&format!("{} — {}", t.title, t.artist)),
            None => tray.set_tooltip("NabyTune"),
        }
        tray.set_playing(self.playback_active());
    }

    // ---- Discord -------------------------------------------------------------------

    /// Shows the playing song on Discord ("Listening to"), when that's on.
    fn update_presence(&mut self) {
        if !self.discord_on {
            if let Some(d) = &self.discord {
                d.set(None);
            }
            return;
        }
        let presence = self.current().filter(|track| !self.loading && !self.length.is_zero() && (!crate::local::is_local(&track.video_id) || self.local_presence)).map(|t| discord::Presence {
            title: t.title.to_string(),
            artist: t.artist.to_string(),
            album: crate::youtube::VideoId::parse(&t.video_id).and_then(|_| t.detail.split(" • ").nth(1).map(str::to_string)),
            cover_url: t.thumbnail.as_ref().filter(|_| crate::youtube::VideoId::parse(&t.video_id).is_some()).map(|url| if url.contains("ytimg.com") { url.clone() } else { youtube::sized(url, 544) }),
            position: self.now(),
            length: Some(self.length),
            playing: self.playback_active(),
            url: crate::youtube::VideoId::parse(&t.video_id).map(|id| crate::share::song_link(id.get())),
        });
        if presence.is_none() && self.discord.is_none() {
            return;
        }
        let id = settings::get("discord_app_id").unwrap_or_else(|| DISCORD_APP.to_string());
        self.discord.get_or_insert_with(|| discord::Discord::start(&id)).set(presence);
    }

    // ---- Equalizer -----------------------------------------------------------------

    pub(crate) fn set_eq(&mut self, on: bool, gains: [f32; 5]) {
        self.eq_on = on;
        self.eq_gains = gains;
        self.audio.eq().set(on, gains);
        settings::set("eq", if on { "1" } else { "0" });
        settings::set("eq_gains", &crate::eq::format(&gains));
    }


}

#[cfg(windows)]
pub(crate) fn show_window(hwnd: isize) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{IsIconic, SetForegroundWindow, ShowWindow, SW_RESTORE, SW_SHOW};
    if hwnd == 0 {
        return;
    }
    unsafe {
        let hwnd = hwnd as _;
        ShowWindow(hwnd, if IsIconic(hwnd) != 0 { SW_RESTORE } else { SW_SHOW });
        SetForegroundWindow(hwnd);
    }
}

#[cfg(not(windows))]
pub(crate) fn minimize_window(_hwnd: isize) {}

#[cfg(windows)]
pub(crate) fn minimize_window(hwnd: isize) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{ShowWindow, SW_MINIMIZE};
    if hwnd != 0 {
        unsafe {
            ShowWindow(hwnd as _, SW_MINIMIZE);
        }
    }
}

#[cfg(windows)]
pub(crate) fn hide_window(hwnd: isize) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{ShowWindow, SW_HIDE};
    if hwnd != 0 {
        unsafe {
            ShowWindow(hwnd as _, SW_HIDE);
        }
    }
}
