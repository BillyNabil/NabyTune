//! NabyTune's sign-in window: Google's own sign-in page in WebView2, as YouTube Music's
//! website shows it. The listener types their password into Google's page, never into
//! NabyTune. After explicit confirmation, the selected profile and cookies
//! pass to the parent through its private pipe.
//!
//! `naby-login --sign-out` forgets the session this window keeps between sign-ins.

#![cfg_attr(windows, windows_subsystem = "windows")]

use std::path::PathBuf;
use std::time::{Duration, Instant};

use tao::dpi::LogicalSize;
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoop};
use tao::window::WindowBuilder;
use wry::{WebContext, WebViewBuilder};

const SIGN_IN: &str = "https://accounts.google.com/ServiceLogin?ltmpl=music&service=youtube&continue=https%3A%2F%2Fmusic.youtube.com%2F";

/// Where the sign-in window keeps its browser data (cookies), apart from everything else.
fn data_dir() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("NabyTune").join("SignIn"))
}

fn main() {
    if std::env::args().any(|a| a == "--sign-out") {
        if let Some(dir) = data_dir() {
            let _ = std::fs::remove_dir_all(dir);
        }
        return;
    }

    // Chromium has no SOCKS username/password support. Never silently sign in directly.
    let Ok(proxy) = nabytune::network::Config::load() else { std::process::exit(3) };
    if proxy.enabled && !proxy.username.is_empty() {
        std::process::exit(3);
    }
    let (title, hint, confirm) = match std::env::args().nth(1).as_deref() {
        Some("ru") => ("Вход в YouTube Music", "Откройте меню профиля и выберите канал", "Подтвердить"),
        Some("uk") => ("Вхід до YouTube Music", "Відкрийте меню профілю й виберіть канал", "Підтвердити"),
        Some("id") => ("Masuk ke YouTube Music", "Buka menu profil dan pilih channel", "Konfirmasi"),
        _ => ("Sign in to YouTube Music", "Open the profile menu and choose a channel", "Confirm"),
    };
    let script = include_str!("confirm.js").replace("LABELS", &serde_json::json!([hint, confirm]).to_string());
    let (tx, rx) = std::sync::mpsc::channel();
    let event_loop = EventLoop::new();
    let window = WindowBuilder::new()
        .with_title(format!("{title} · NabyTune"))
        .with_inner_size(LogicalSize::new(480.0, 720.0))
        .build(&event_loop);
    let Ok(window) = window else { std::process::exit(2) };
    let mut context = WebContext::new(data_dir().map(|dir| dir.with_file_name("SignInPrivate")));
    let webview = WebViewBuilder::new_with_web_context(&mut context)
        .with_incognito(true);
    let webview = if proxy.enabled {
        webview.with_proxy_config(wry::ProxyConfig::Socks5(wry::ProxyEndpoint {
            host: proxy.authority_host(),
            port: proxy.port.to_string(),
        }))
    } else {
        webview
    };
    let webview = webview.with_url(SIGN_IN);
    #[cfg(windows)]
    let webview = webview.build(&window);
    // Wayland has no child windows: the page goes into the window's own GTK box.
    #[cfg(not(windows))]
    let webview = {
        use tao::platform::unix::WindowExtUnix;
        use wry::WebViewBuilderExtUnix;
        let Some(place) = window.default_vbox() else { std::process::exit(2) };
        webview.build_gtk(place)
    };
    let Ok(webview) = webview else { std::process::exit(2) };

    let mut next_check = Instant::now();
    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::WaitUntil(next_check);
        match event {
            // Navigation can finish before the authenticated cookies are available.
            Event::MainEventsCleared if Instant::now() >= next_check => {
                next_check = Instant::now() + Duration::from_millis(750);
                *control_flow = ControlFlow::WaitUntil(next_check);
                if !webview.url().is_ok_and(|url| url == "https://music.youtube.com" || url.starts_with("https://music.youtube.com/")) {
                    return;
                }
                let Ok(cookies) = webview.cookies_for_url("https://music.youtube.com") else { return };
                if !cookies.iter().any(|c| {
                    !c.value().is_empty() && matches!(c.name(), "SAPISID" | "__Secure-3PAPISID" | "__Secure-1PAPISID")
                }) { return; }
                let header = cookies.iter().map(|c| format!("{}={}", c.name(), c.value())).collect::<Vec<_>>().join("; ");
                if let Ok(mut value) = rx.try_recv() {
                    let profile: &mut serde_json::Value = &mut value;
                    profile["cookie"] = header.into();
                    println!("{profile}");
                    *control_flow = ControlFlow::Exit;
                    return;
                }
                let sender = tx.clone();
                let _ = webview.evaluate_script_with_callback(&script, move |raw| {
                    if let Ok(value @ serde_json::Value::Object(_)) = serde_json::from_str(&raw) {
                        let _ = sender.send(value);
                    }
                });
            }
            Event::WindowEvent { event: WindowEvent::CloseRequested, .. } => *control_flow = ControlFlow::Exit,
            _ => {}
        }
    });
}
