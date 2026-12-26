//! Use Secret Service for the key that protects account and proxy data.
//! If the service is missing, locked or unavailable, fail before writing any file.
use std::sync::Mutex;

use anyhow::{anyhow, ensure, Context as _, Result};
use ring::aead::{Aad, LessSafeKey, Nonce, UnboundKey, AES_256_GCM, NONCE_LEN};
use ring::rand::{SecureRandom, SystemRandom};

/// File format marker authenticated with each encrypted record.
const SEALED: &[u8] = b"NabyTune sealed 1\n";

type Key = [u8; 32];

pub fn protect(data: &[u8], seal: bool) -> Result<Vec<u8>> {
    if seal {
        seal_with(&key(true)?, data)
    } else {
        ensure!(
            data.starts_with(SEALED),
            "Unknown secret format. Please sign in or save your settings again."
        );
        open_with(&key(false)?, data)
    }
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

/// Cache a successfully loaded key, but allow another attempt after a failed prompt.
fn key(create: bool) -> Result<Key> {
    static KEY: Mutex<Option<Key>> = Mutex::new(None);
    let mut known = KEY.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(key) = *known {
        return Ok(key);
    }
    let key = from_keyring(create).context("Could not open the system keyring. Unlock Secret Service and try again.")?;
    *known = Some(key);
    Ok(key)
}

#[cfg(test)]
fn from_keyring(_create: bool) -> Result<Key> {
    Ok([7; 32])
}

#[cfg(not(test))]
fn from_keyring(create: bool) -> Result<Key> {
    zbus::block_on(async {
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
            return Key::try_from(secret.as_bytes()).context("the key in the keyring is damaged");
        }
        ensure!(create, "NabyTune's key is no longer in it");
        let mut key = [0; 32];
        SystemRandom::new().fill(&mut key).map_err(|_| anyhow!("no random numbers"))?;
        keyring
            .create_item("NabyTune storage key", &named, oo7::Secret::blob(key), true, None)
            .await?;
        Ok(key)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seals_and_opens() {
        let file = protect(b"SAPISID=secret", true).unwrap();
        assert!(file.starts_with(SEALED) && !String::from_utf8_lossy(&file).contains("secret"));
        assert_eq!(protect(&file, false).unwrap(), b"SAPISID=secret");
        assert_ne!(file, protect(b"SAPISID=secret", true).unwrap());
    }

    #[test]
    fn rejects_unsealed_files() {
        assert!(protect(b"unprotected legacy data", false).is_err());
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
