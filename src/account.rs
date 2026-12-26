//! The YouTube Music account: signing in through naby-login.exe (Google's own page), and
//! the session it hands back, kept encrypted for this Windows user (DPAPI) in
//! %APPDATA%\NabyTune\account.bin (on Linux, with a key from the system keyring: see
//! secrets_linux.rs). Requests are signed as music.youtube.com signs its own:
//! the cookies, and `Authorization: SAPISIDHASH <time>_<sha1(time SAPISID origin)>`.

use std::io::Read;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use std::process::{Command, Stdio};

use anyhow::{bail, Context as _, Result};

const ORIGIN: &str = "https://music.youtube.com";

fn path() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("APPDATA")?).join("NabyTune").join("account.bin"))
}

/// naby-login.exe, beside NabyTune's own exe.
fn helper() -> Result<PathBuf> {
    let me = std::env::current_exe()?;
    let helper = me.with_file_name(if cfg!(windows) { "naby-login.exe" } else { "naby-login" });
    if !helper.exists() {
        bail!("the sign-in helper is missing beside {}", me.display());
    }
    Ok(helper)
}

#[derive(Debug)]
pub enum SignInIssue {
    Timeout,
    WebView,
    MissingSession,
    Proxy,
}

impl SignInIssue {
    pub fn message(&self) -> &'static str {
        match self {
            Self::Timeout => "Sign-in timed out. Please try again.",
            #[cfg(not(windows))]
            Self::WebView => "Couldn't open the sign-in window. Check that WebKitGTK (webkit2gtk-4.1) is installed, then try again.",
            #[cfg(windows)]
            Self::WebView => "Couldn't open the sign-in window. Check that Microsoft Edge WebView2 is installed, then try again.",
            Self::Proxy => "Check your proxy settings. WebView2 sign-in requires a SOCKS5 proxy without authentication.",
            Self::MissingSession => "YouTube Music did not return a session. Please try again.",
        }
    }
}

impl std::fmt::Display for SignInIssue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.message())
    }
}

impl std::error::Error for SignInIssue {}

/// Opens the sign-in window and waits for it: the session's cookies, or None if the
/// window was closed first.
pub fn sign_in(cancel: &AtomicBool, language: &str) -> Result<Option<String>> {
    let mut child = Command::new(helper()?).arg(language).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().context("starting the sign-in window")?;
    let mut stdout = child.stdout.take().context("opening the sign-in response")?;
    let reader = std::thread::spawn(move || {
        let mut response = String::new();
        stdout.read_to_string(&mut response)?;
        Ok::<_, std::io::Error>(response)
    });
    let started = Instant::now();
    let status = loop {
        let cancelled = cancel.load(Ordering::Relaxed);
        if cancelled || started.elapsed() >= Duration::from_secs(300) {
            let _ = child.kill();
            let _ = child.wait();
            return if cancelled {
                Ok(None)
            } else {
                Err(SignInIssue::Timeout.into())
            };
        }
        if let Some(status) = child.try_wait()? {
            break status;
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    anyhow::ensure!(status.code() != Some(3), SignInIssue::Proxy);
    anyhow::ensure!(status.success(), SignInIssue::WebView);
    let response = reader.join().map_err(|_| anyhow::anyhow!("reading the sign-in response"))??;
    let cookie = response.trim();
    if cookie.is_empty() || cancel.load(Ordering::Relaxed) {
        return Ok(None);
    }
    let profile = nabytune::profile::Profile::parse(cookie).context(SignInIssue::MissingSession)?;
    anyhow::ensure!(!profile.key.is_empty() && authorization(&profile.cookie, 0).is_some(), SignInIssue::MissingSession);
    let client = crate::youtube::YouTube::new();
    client.set_account(Some(profile));
    client.account_info().map_err(|_| SignInIssue::MissingSession)?;
    Ok(Some(cookie.to_owned()))
}

/// Removes the saved session before the app returns to guest mode.
pub fn sign_out() -> Result<()> {
    let path = path().context("no %APPDATA%")?;
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e).context("removing the saved YouTube Music session"),
    }
}

pub fn clear_legacy_browser_data() {
    if let Ok(helper) = helper() {
        let _ = Command::new(helper).arg("--sign-out").status();
    }
}

pub fn save(cookie: &str) -> Result<()> {
    let path = path().context("no %APPDATA%")?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    nabytune::writer::atomic_write(&path, &protect(cookie.as_bytes(), true)?)?;
    Ok(())
}

pub fn load() -> Option<nabytune::profile::Profile> {
    let sealed = std::fs::read(path()?).ok()?;
    nabytune::profile::Profile::parse(&String::from_utf8(protect(&sealed, false).ok()?).ok()?)
}

/// Whether the saved session waits for the system keyring, which may ask its owner first.
/// `load` would hold the window up; `unlock` is for a background thread.
#[cfg(not(windows))]
pub fn locked() -> bool {
    path().and_then(|path| std::fs::read(path).ok()).is_some_and(|data| nabytune::secrets::sealed(&data))
}

/// The session behind the keyring, or why it stays there.
#[cfg(not(windows))]
pub fn unlock() -> Result<nabytune::profile::Profile> {
    let session = protect(&std::fs::read(path().context("no %APPDATA%")?)?, false)?;
    nabytune::profile::Profile::parse(&String::from_utf8(session)?).context(SignInIssue::MissingSession)
}

/// Keeps saved secrets with the keyring's key, or in files only their permissions guard, and
/// writes those there are again that way.
#[cfg(not(windows))]
pub fn keep_in_files(on: bool) -> Result<()> {
    nabytune::secrets::keep_in_files(on);
    let account = path().context("no %APPDATA%")?;
    nabytune::secrets::rewrite(&account.with_file_name("proxy.bin"))?;
    nabytune::secrets::rewrite(&account)
}

use nabytune::secrets::protect;

/// The value of cookie `name` in a `Cookie` header.
fn cookie_value<'a>(cookie: &'a str, name: &str) -> Option<&'a str> {
    cookie.split(';').filter_map(|pair| pair.trim().split_once('=')).find(|(k, _)| *k == name).map(|(_, v)| v)
}

/// The `Authorization` header for a request at unix time `now`, signed with the session's
/// SAPISID (or its secure twins).
pub fn authorization(cookie: &str, now: u64) -> Option<String> {
    let secret = ["SAPISID", "__Secure-3PAPISID", "__Secure-1PAPISID"].iter().find_map(|name| cookie_value(cookie, name).filter(|value| !value.is_empty()))?;
    let digest = sha1_smol::Sha1::from(format!("{now} {secret} {ORIGIN}")).digest().to_string();
    Some(format!("SAPISIDHASH {now}_{digest}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signs_with_sapisid() {
        let cookie = "PREF=x; SAPISID=abc123/def; __Secure-3PAPISID=zzz";
        // sha1("1700000000 abc123/def https://music.youtube.com")
        let expected = sha1_smol::Sha1::from("1700000000 abc123/def https://music.youtube.com").digest().to_string();
        assert_eq!(authorization(cookie, 1_700_000_000), Some(format!("SAPISIDHASH 1700000000_{expected}")));
        assert_eq!(authorization("PREF=x", 1), None);
        assert_eq!(cookie_value("a=1; b=2", "b"), Some("2"));
    }

    #[cfg(windows)]
    #[test]
    fn seals_and_opens() {
        let sealed = protect(b"SAPISID=secret", true).unwrap();
        assert_ne!(sealed.as_slice(), b"SAPISID=secret");
        assert_eq!(protect(&sealed, false).unwrap(), b"SAPISID=secret");
    }
}
