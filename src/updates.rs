//! Check at startup and while open. Only official installed copies can stage an
//! update. A verified installer can wait for normal exit without interrupting audio.

use std::time::{SystemTime, UNIX_EPOCH};

use gpui::{div, prelude::*, px, rgb, rgba, Context, FontWeight, SharedString};

use crate::appearance::{accent, on_accent};
use crate::i18n::{t, tf};
use crate::{settings, updater, NabyTune, icon_font, SECONDARY, STROKE, SUBTLE_STRONG};

/// Where NabyTune's releases are published ("owner/name" on GitHub). Settings' `update_repo`
/// takes over when set; empty means updates aren't set up yet.
const REPO: &str = updater::OFFICIAL_REPO;

/// How long between quiet checks.
const EVERY: u64 = 24 * 3600;
fn check_delay(now: u64, last: u64, attempt: u64) -> u64 {
    let remaining = |time: u64, interval: u64| {
        if time == 0 || time > now { 0 } else { interval.saturating_sub(now - time) }
    };
    remaining(last, EVERY).max(remaining(attempt, 300))
}

#[test]
fn quiet_checks_continue_across_midnight_and_after_restarts() {
    assert_eq!(check_delay(100_000, 0, 99_700), 0);
    assert_eq!(check_delay(100_000, 0, 99_950), 250);
    assert_eq!(check_delay(100_000, 99_000, 99_000), EVERY - 1_000);
    assert_eq!(check_delay(100_000, 100_001, 100_001), 0);
    assert_eq!(check_delay(100_000, 100_000 - EVERY, 0), 0);
}

pub(crate) enum Update {
    Idle,
    Checking,
    Latest,
    Available(updater::Release),
    Downloading { done: u64, total: u64 },
    Ready(updater::Staged),
    Failed(String),
}

fn repo() -> String {
    settings::get("update_repo").filter(|r| r.contains('/')).unwrap_or_else(|| REPO.into())
}

pub(crate) fn can_install() -> bool {
    updater::is_installed() && repo() == REPO
}

fn automatic() -> bool {
    can_install() && settings::get("auto_update").is_none_or(|s| s != "0")
}

fn unix_now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

impl NabyTune {
    /// At start: last time's download is cleared away, and once a day the releases are asked.
    pub(crate) fn check_updates_quietly(&mut self, cx: &mut Context<Self>) {
        updater::clean_downloads();
        let last = settings::get("update_checked").and_then(|v| v.parse::<u64>().ok()).unwrap_or(0);
        let attempt = settings::get("update_attempt").and_then(|s| s.parse::<u64>().ok()).unwrap_or(0);
        let delay = check_delay(unix_now(), last, attempt);
        if delay == 0 {
            self.check_updates(true, cx);
        } else {
            self.schedule_check(delay);
        }
    }

    fn schedule_check(&mut self, seconds: u64) {
        self.retry_update = Some(std::time::Instant::now() + std::time::Duration::from_secs(seconds));
    }

    fn update_failure(&mut self, error: anyhow::Error, quiet: bool) {
        self.schedule_check(300u64 << self.update_failures.min(4));
        self.update_failures = self.update_failures.saturating_add(1);
        // A signed asset URL or a private staging path must not reach the status row.
        crate::audio::log(format!("update failed: {}", if error.is::<reqwest::Error>() { "network" } else { "validation or installer" }));
        self.update = if quiet { Update::Idle } else { Update::Failed(t("Update failed. Try again later.").into()) };
    }

    pub(crate) fn check_updates(&mut self, quiet: bool, cx: &mut Context<Self>) {
        if matches!(self.update, Update::Checking | Update::Downloading { .. } | Update::Ready(_)) {
            return;
        }
        let source = repo();
        self.retry_update = None;
        self.update = Update::Checking;
        settings::set("update_attempt", &unix_now().to_string());
        let http = self.youtube.client();
        cx.spawn(async move |this, cx| {
            let result = cx.background_executor().spawn(async move {
                updater::check(&http, &source, env!("CARGO_PKG_VERSION"))
            }).await;
            let _ = this.update(cx, |app, cx| {
                match result {
                    Ok(Some(release)) => {
                        // A pending update should be rediscovered after an interrupted download.
                        settings::remove("update_checked");
                        app.update = Update::Available(release);
                        if automatic() {
                            app.download_update(true, cx);
                        } else {
                            app.schedule_check(EVERY);
                            app.note(t("New version available in Settings → About"), cx);
                        }
                    }
                    Ok(None) => {
                        app.update_failures = 0;
                        settings::set("update_checked", &unix_now().to_string());
                        app.schedule_check(EVERY);
                        app.update = if quiet { Update::Idle } else { Update::Latest };
                    }
                    Err(e) => app.update_failure(e, quiet),
                }
                cx.notify();
            });
        }).detach();
        cx.notify();
    }

    pub(crate) fn download_update(&mut self, background: bool, cx: &mut Context<Self>) {
        let Update::Available(release) = &self.update else { return };
        let release = release.clone();
        if !can_install() {
            if !background {
                #[cfg(windows)]
                let open = std::process::Command::new("explorer").arg(&release.page).spawn();
                #[cfg(target_os = "macos")]
                let open = std::process::Command::new("open").arg(&release.page).spawn();
                #[cfg(not(any(windows, target_os = "macos")))]
                let open = std::process::Command::new("xdg-open").arg(&release.page).spawn();
                let _ = open;
            }
            return;
        }
        self.update = Update::Downloading { done: 0, total: release.size };
        self.retry_update = None;
        cx.notify();
        let http = self.youtube.client();
        let progress = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
        let seen = progress.clone();
        cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(std::time::Duration::from_millis(300)).await;
            let going = this.update(cx, |app, cx| match &mut app.update {
                Update::Downloading { done, .. } => {
                    let new = seen.load(std::sync::atomic::Ordering::Relaxed);
                    if *done != new {
                        *done = new;
                        cx.notify();
                    }
                    true
                }
                _ => false,
            }).unwrap_or(false);
            if !going { break; }
        }).detach();
        cx.spawn(async move |this, cx| {
            let result = cx.background_executor().spawn(async move {
                let path = updater::download(&http, &release, |done, _| progress.store(done, std::sync::atomic::Ordering::Relaxed))?;
                updater::stage(path, &release)
            }).await;
            let _ = this.update(cx, |app, cx| {
                match result {
                    Ok(staged) => {
                        app.update_failures = 0;
                        app.update = Update::Ready(staged);
                        if background {
                            app.note(t("Update ready in Settings → About"), cx);
                        } else {
                            app.restart_for_update(cx);
                        }
                    }
                    Err(e) => app.update_failure(e, false),
                }
                cx.notify();
            });
        }).detach();
    }

    fn restart_for_update(&mut self, cx: &mut Context<Self>) {
        let Update::Ready(staged) = &self.update else { return };
        match updater::install(staged, true) {
            Ok(()) => {
                self.update = Update::Idle;
                self.save_session();
                self.listen_flush();
                self.retry_listens(true);
                crate::writer::disk().flush();
                cx.quit();
            }
            Err(e) => self.update_failure(e, false),
        }
    }

    /// Called only on an explicit quit, never on minimize-to-tray or song changes.
    pub(crate) fn install_on_exit(&mut self) {
        if automatic() {
            if let Update::Ready(staged) = &self.update {
                if let Err(e) = updater::install(staged, false) {
                    crate::audio::log(format!("could not start update: {e}"));
                }
                self.update = Update::Idle;
            }
        }
    }

    pub(crate) fn update_badge(&self) -> bool {
        matches!(self.update, Update::Available(_) | Update::Ready(_))
    }

    /// Settings › About's row for updates: what's known, and the button for the next step.
    pub(crate) fn update_control(&self, cx: &mut Context<Self>) -> (SharedString, gpui::AnyElement) {
        let button = |id: &'static str, glyph: &'static str, label: SharedString, primary: bool| {
            div()
                .id(id)
                .h(px(32.0))
                .px(px(14.0))
                .flex()
                .items_center()
                .gap_2()
                .rounded(px(6.0))
                .cursor_pointer()
                .text_size(crate::controls::text(13.0))
                .map(|d| match primary {
                    true => d.bg(rgb(accent())).text_color(rgb(on_accent())).font_weight(FontWeight::SEMIBOLD).hover(|s| s.opacity(0.9)),
                    false => d.border_1().border_color(rgba(STROKE)).bg(rgba(SUBTLE_STRONG)).hover(|s| s.bg(rgba(0xffffff26))),
                })
                .child(div().font_family(icon_font()).text_size(crate::controls::text(12.0)).child(glyph))
                .child(label)
        };
        let check = || button("update-check", "\u{E72C}", t("Check for updates").into(), false).on_click(cx.listener(|this, _, _, cx| this.check_updates(false, cx)));
        match &self.update {
            Update::Idle => (t("Updates come from NabyTune's releases on GitHub").into(), check().into_any_element()),
            Update::Checking => (t("Checking…").into(), div().text_size(crate::controls::text(12.0)).text_color(rgba(SECONDARY)).child("…").into_any_element()),
            Update::Latest => (t("You have the newest version").into(), check().into_any_element()),
            Update::Failed(e) => (e.clone().into(), check().into_any_element()),
            Update::Available(r) => {
                let label: SharedString = if can_install() { tf("Update to {}", &[&r.version]).into() } else { t("Open the release").into() };
                (
                    format!("{}{}", tf("Version {} is out", &[&r.version]), if r.notes.is_empty() { String::new() } else { format!(": {}", first_line(&r.notes)) }).into(),
                    button("update-install", "\u{E896}", label, true).on_click(cx.listener(|this, _, _, cx| this.download_update(false, cx))).into_any_element(),
                )
            }
            Update::Ready(staged) => {
                let hint = if automatic() { "Version {} will install on exit" } else { "Version {} is ready" };
                (
                    tf(hint, &[&staged.version]).into(),
                    button("update-restart", "\u{E72C}", t("Restart and update").into(), true)
                        .on_click(cx.listener(|app, _, _, cx| app.restart_for_update(cx))).into_any_element(),
                )
            }
            Update::Downloading { done, total } => {
                let part = if *total > 0 { (*done as f32 / *total as f32).clamp(0.0, 1.0) } else { 0.0 };
                (
                    tf("Downloading… {} of {} MB", &[&format!("{:.1}", *done as f32 / 1_048_576.0), &format!("{:.1}", *total as f32 / 1_048_576.0)]).into(),
                    div().w(px(160.0)).h(px(6.0)).rounded_full().bg(rgba(SUBTLE_STRONG)).child(div().h_full().rounded_full().w(gpui::relative(part)).bg(rgb(accent()))).into_any_element(),
                )
            }
        }
    }
}

fn first_line(notes: &str) -> String {
    let line = notes.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("");
    let line = line.trim_start_matches(['#', '*', '-', ' ']);
    if line.chars().count() > 90 { format!("{}…", line.chars().take(90).collect::<String>()) } else { line.to_string() }
}
