//! Draft fields stay separate from the active route until Save succeeds.
use super::{row, section, switch};
use crate::{i18n::t, library_page::button, search_box::SearchBox, NabyTune};
use gpui::{div, prelude::*, Context, Entity};
use nabytune::network::Config;

pub(crate) struct ProxyForm {
    enabled: bool,
    host: Entity<SearchBox>,
    port: Entity<SearchBox>,
    username: Entity<SearchBox>,
    password: Entity<SearchBox>,
    busy: bool,
    status: &'static str,
}

impl ProxyForm {
    pub(crate) fn new(cx: &mut Context<NabyTune>) -> Self {
        #[cfg(target_os = "linux")]
        {
            let mut form = Self::from_saved(Ok(Config::default()), cx);
            if Config::needs_unlock() {
                form.status = "Waiting for the system keyring to open your sign-in…";
                form.busy = true;
            }
            form
        }
        #[cfg(not(target_os = "linux"))]
        Self::from_saved(Config::load(), cx)
    }

    pub(crate) fn loading(&self) -> bool {
        self.busy
    }

    fn from_saved(saved: anyhow::Result<Config>, cx: &mut Context<NabyTune>) -> Self {
        let status = if saved.is_err() {
            "Network blocked. Save your proxy settings again."
        } else {
            ""
        };
        let cfg = saved.unwrap_or_default();
        let mut field = |name, text: &str, width| {
            cx.new(|cx| {
                let mut field = if name == "Password" {
                    SearchBox::password(width, cx)
                } else {
                    SearchBox::field(name, width, cx)
                };
                field.set_text(text);
                field
            })
        };
        Self {
            enabled: cfg.enabled,
            host: field("Proxy host", &cfg.host, 212.),
            port: field("Port", &cfg.port.to_string(), 105.),
            username: field("Username", &cfg.username, 235.),
            password: field("Password", &cfg.password, 235.),
            busy: false,
            status,
        }
    }

    fn draft(&self, cx: &Context<NabyTune>) -> Option<Config> {
        let host = self.host.read(cx).text().trim();
        let host = host
            .strip_prefix('[')
            .and_then(|s| s.strip_suffix(']'))
            .filter(|ip| ip.contains(':'))
            .unwrap_or(host);
        let config = Config {
            enabled: self.enabled,
            host: host.to_owned(),
            port: self.port.read(cx).text().trim().parse().ok()?,
            username: self.username.read(cx).text().to_owned(),
            password: self.password.read(cx).text().to_owned(),
        };
        config.validate().ok()?;
        Some(config)
    }
}

impl NabyTune {
    #[cfg(target_os = "linux")]
    pub(crate) fn restore_proxy(&mut self, cx: &mut Context<Self>) {
        self.proxy.busy = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let saved = cx.background_executor().spawn(async { Config::restore() }).await;
            let _ = this.update(cx, |app, cx| {
                let ready = saved.is_ok();
                app.proxy = ProxyForm::from_saved(saved, cx);
                if ready {
                    app.connect_addons(cx);
                    app.resume_blend();
                    app.load_feed(cx);
                    app.reload_network_audio(cx);
                    app.unlock_account(cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn apply_proxy(&mut self, test: bool, cx: &mut Context<Self>) {
        if self.proxy.busy {
            return;
        }
        let Some(config) = self
            .proxy
            .draft(cx)
            .or_else(|| (!self.proxy.enabled && !test).then(Config::default))
        else {
            self.proxy.status = "Check the host, port and both credential fields.";
            cx.notify();
            return;
        };
        self.proxy.busy = true;
        self.proxy.status = if test { "Testing connection…" } else { "Saving…" };
        cx.notify();
        cx.spawn(async move |this, cx| {
            let (config, ok) = cx
                .background_executor()
                .spawn(async move {
                    let ok = if test { config.check_connection() } else { config.apply() }.is_ok();
                    (config, ok)
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.proxy.busy = false;
                app.proxy.status = match (test, ok) {
                    (true, true) => "YouTube Music is reachable through the proxy.",
                    (true, false) => "Proxy connection failed.",
                    (false, true) => "Network settings saved.",
                    (false, false) => "Could not save network settings.",
                };
                if !test && ok {
                    app.cancel_sign_in(cx);
                    app.youtube.reset_connection();
                    app.reload_network_audio(cx);
                    app.load_feed(cx);
                }
                if app.proxy.draft(cx).as_ref() != Some(&config) {
                    app.proxy.status = "Unsaved changes";
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn proxy_section(&self, cx: &mut Context<Self>) -> gpui::Div {
        let form = &self.proxy;
        let mut rows = vec![row(
            "Use SOCKS5",
            t("Routes requests and DNS through your proxy. Save to apply."),
            switch("use-socks5", form.enabled).on_click(cx.listener(|app, _, _, cx| {
                if !app.proxy.busy {
                    app.proxy.enabled = !app.proxy.enabled;
                    app.proxy.status = "Unsaved changes";
                    cx.notify();
                }
            })),
        )];
        if form.enabled {
            rows.push(row("Proxy host", t("Hostname or IP address"), form.host.clone()));
            rows.push(row("Port", "1–65535", form.port.clone()));
            rows.push(row(
                "Username",
                t("Optional. Leave both fields empty for no authentication."),
                form.username.clone(),
            ));
            rows.push(row(
                "Password",
                t(if cfg!(windows) {
                    "Encrypted for your Windows account."
                } else {
                    "Kept the same way as your sign-in."
                }),
                form.password.clone(),
            ));
        }
        #[cfg(target_os = "linux")]
        if form.status == "Network blocked. Save your proxy settings again." && !form.enabled {
            rows.push(row(
                "Network",
                t(form.status),
                button("proxy-retry", "\u{E72C}", t("Try again"), true).on_click(cx.listener(|app, _, _, cx| {
                    if !app.proxy.busy {
                        app.restore_proxy(cx);
                    }
                })),
            ));
        }
        let buttons = div()
            .flex()
            .items_center()
            .gap_2()
            .when(form.enabled, |d| {
                d.child(
                    button("proxy-test", "\u{E968}", t("Test connection"), false)
                        .on_click(cx.listener(|app, _, _, cx| app.apply_proxy(true, cx))),
                )
            })
            .child(button("proxy-save", "\u{E74E}", t("Save"), true).on_click(cx.listener(|app, _, _, cx| app.apply_proxy(false, cx))))
            .when(form.busy, |d| d.opacity(0.55));
        let hint = if !form.status.is_empty() {
            form.status
        } else if form.enabled && !form.username.read(cx).text().is_empty() {
            if cfg!(windows) {
                "WebView2 sign-in requires a proxy without authentication."
            } else {
                "Sign-in requires a proxy without authentication."
            }
        } else {
            "Changing the route reconnects online playback."
        };
        rows.push(row("Network", t(hint), buttons));
        section("SOCKS5", rows)
    }
}
