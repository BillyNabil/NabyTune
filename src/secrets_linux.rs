//! What secrets.rs does with DPAPI, on Linux: the session and the proxy's password are
//! encrypted with a key kept in the system's keyring (the Secret Service: GNOME Keyring,
//! KWallet, KeePassXC, pass). Only a system without one, or a listener who asked for it
//! (`keep_in_files`), gets files that nothing but their permissions guards. A keyring that is
//! there but stays locked is an error, never a reason to write a secret in the open.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use anyhow::{anyhow, ensure, Context as _, Result};
use ring::aead::{Aad, LessSafeKey, Nonce, UnboundKey, AES_256_GCM, NONCE_LEN};
use ring::rand::{SecureRandom, SystemRandom};

/// Starts a file encrypted with the keyring's key. One without it is as it was written.
const SEALED: &[u8] = b"NabyTune sealed 1\n";

type Key = [u8; 32];

static IN_FILES: AtomicBool = AtomicBool::new(false);

/// The listener's choice to leave the keyring alone. What is sealed already still opens.
pub fn keep_in_files(on: bool) {
    IN_FILES.store(on, Ordering::Relaxed);
}

/// Whether opening `data` takes the keyring, which may ask for a password or a card and
/// so is not for the thread that draws.
pub fn sealed(data: &[u8]) -> bool {
    data.starts_with(SEALED)
}

/// Seals bytes so only this user's keyring can open them (`seal` false opens them).
pub fn protect(data: &[u8], seal: bool) -> Result<Vec<u8>> {
    if !seal {
        return if sealed(data) {
            open_with(&key(false)?.context("there is no keyring")?, data)
        } else {
            Ok(data.to_vec())
        };
    }
    if IN_FILES.load(Ordering::Relaxed) {
        return Ok(data.to_vec());
    }
    match key(true)? {
        Some(key) => seal_with(&key, data),
        None => Ok(data.to_vec()),
    }
}

/// Writes a file again the way new ones are written now, after `keep_in_files` changed.
pub fn rewrite(path: &std::path::Path) -> Result<()> {
    let old = match std::fs::read(path) {
        Ok(old) => old,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e.into()),
    };
    crate::writer::atomic_write(path, &protect(&protect(&old, false)?, true)?)?;
    Ok(())
}

fn cipher(key: &Key) -> Result<LessSafeKey> {
    Ok(LessSafeKey::new(
        UnboundKey::new(&AES_256_GCM, key).map_err(|_| anyhow!("the keyring's key is not usable"))?,
    ))
}

fn seal_with(key: &Key, data: &[u8]) -> Result<Vec<u8>> {
    let mut nonce = [0; NONCE_LEN];
    SystemRandom::new().fill(&mut nonce).map_err(|_| anyhow!("no random numbers"))?;
    let mut body = data.to_vec();
    cipher(key)?
        .seal_in_place_append_tag(Nonce::assume_unique_for_key(nonce), Aad::from(SEALED), &mut body)
        .map_err(|_| anyhow!("couldn't encrypt"))?;
    Ok([SEALED, &nonce, &body].concat())
}

fn open_with(key: &Key, data: &[u8]) -> Result<Vec<u8>> {
    let rest = &data[SEALED.len()..];
    ensure!(rest.len() > NONCE_LEN, "the file is cut short");
    let (nonce, body) = rest.split_at(NONCE_LEN);
    let mut body = body.to_vec();
    let nonce = Nonce::try_assume_unique_for_key(nonce).map_err(|_| anyhow!("the file is cut short"))?;
    let length = cipher(key)?
        .open_in_place(nonce, Aad::from(SEALED), &mut body)
        .map_err(|_| anyhow!("the file doesn't match the keyring's key"))?
        .len();
    body.truncate(length);
    Ok(body)
}

/// The key, asked for once a run. None: this system has no keyring. `create` makes one
/// when the keyring has none yet.
fn key(create: bool) -> Result<Option<Key>> {
    static KEY: Mutex<Option<Key>> = Mutex::new(None);
    let mut known = KEY.lock().unwrap_or_else(|e| e.into_inner());
    if known.is_none() {
        *known = from_keyring(create).context("the system keyring didn't open")?;
    }
    Ok(*known)
}

/// Tests must not reach the keyring of whoever runs them.
#[cfg(test)]
fn from_keyring(_create: bool) -> Result<Option<Key>> {
    Ok(Some([7; 32]))
}

#[cfg(not(test))]
fn from_keyring(create: bool) -> Result<Option<Key>> {
    zbus::block_on(async {
        if !has_keyring().await {
            return Ok(None);
        }
        let named = [("application", "NabyTune"), ("purpose", "storage key")];
        let service = oo7::dbus::Service::new().await?;
        let keyring = service.default_collection().await?;
        if keyring.is_locked().await? {
            keyring.unlock(None).await?;
        }
        if let Some(item) = keyring.search_items(&named).await?.first() {
            if item.is_locked().await? {
                item.unlock(None).await?;
            }
            let secret = item.secret().await?;
            return Ok(Some(Key::try_from(secret.as_bytes()).context("the key in the keyring is damaged")?));
        }
        ensure!(create, "NabyTune's key is no longer in it");
        let mut key = [0; 32];
        SystemRandom::new().fill(&mut key).map_err(|_| anyhow!("no random numbers"))?;
        keyring
            .create_item("NabyTune storage key", &named, oo7::Secret::blob(key), true, None)
            .await?;
        Ok(Some(key))
    })
}

/// Whether something answers, or would be started to answer, for the Secret Service.
#[cfg(not(test))]
async fn has_keyring() -> bool {
    const NAME: &str = "org.freedesktop.secrets";
    let Ok(bus) = zbus::Connection::session().await else { return false };
    let Ok(bus) = zbus::fdo::DBusProxy::new(&bus).await else {
        return false;
    };
    let running = bus.list_names().await.unwrap_or_default();
    let startable = bus.list_activatable_names().await.unwrap_or_default();
    running.iter().chain(&startable).any(|name| name.as_str() == NAME)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seals_and_opens() {
        let file = protect(b"SAPISID=secret", true).unwrap();
        assert!(sealed(&file) && !String::from_utf8_lossy(&file).contains("secret"));
        assert_eq!(protect(&file, false).unwrap(), b"SAPISID=secret");
        assert_ne!(file, protect(b"SAPISID=secret", true).unwrap());
    }

    #[test]
    fn a_file_from_a_system_without_a_keyring_opens() {
        assert_eq!(protect(b"SAPISID=secret", false).unwrap(), b"SAPISID=secret");
    }

    #[test]
    fn changed_cut_and_foreign_files_do_not_open() {
        let mut file = seal_with(&[1; 32], b"SAPISID=secret").unwrap();
        assert!(open_with(&[2; 32], &file).is_err());
        for length in SEALED.len()..file.len() {
            assert!(open_with(&[1; 32], &file[..length]).is_err());
        }
        *file.last_mut().unwrap() ^= 1;
        assert!(open_with(&[1; 32], &file).is_err());
    }
}
