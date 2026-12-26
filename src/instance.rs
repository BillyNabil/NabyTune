//! One NabyTune at a time: started again, it asks the running one to show its window (which may
//! be closed to the tray) and leaves. Two would write the same library and session.

use std::io::{Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

/// Asked since the last look, each with the desktop's leave to take the focus, if it gave one.
static ASKED: Mutex<Vec<Option<String>>> = Mutex::new(Vec::new());

/// True when another NabyTune answered, and is showing itself.
pub(crate) fn already_running() -> bool {
    // Private to the user and gone at log-out. Without it, no check.
    let Some(folder) = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).filter(|p| p.is_absolute()) else { return false };
    let token = std::env::var("XDG_ACTIVATION_TOKEN").unwrap_or_default();
    take(&folder.join("nabytune.sock"), &token)
}

fn take(at: &Path, token: &str) -> bool {
    if let Ok(mut other) = UnixStream::connect(at) {
        let _ = other.set_write_timeout(Some(Duration::from_secs(2)));
        return other.write_all(token.as_bytes()).is_ok();
    }
    // Nobody listens: left behind by one that was killed, or not there at all.
    let _ = std::fs::remove_file(at);
    let Ok(listener) = UnixListener::bind(at) else { return false };
    let _ = std::thread::Builder::new().name("naby-instance".into()).spawn(move || {
        for mut other in listener.incoming().flatten() {
            let _ = other.set_read_timeout(Some(Duration::from_secs(2)));
            let mut token = String::new();
            let _ = (&mut other).take(4096).read_to_string(&mut token);
            ASKED.lock().unwrap_or_else(PoisonError::into_inner).push(Some(token).filter(|t| !t.is_empty()));
        }
    });
    false
}

pub(crate) fn asked() -> Vec<Option<String>> {
    std::mem::take(&mut *ASKED.lock().unwrap_or_else(PoisonError::into_inner))
}

#[test]
fn a_second_start_hands_over_and_a_dead_socket_does_not_block() {
    let at = std::env::temp_dir().join(format!("naby-instance-{}.sock", std::process::id()));
    // Bound and dropped: the file stays, nobody listens.
    drop(UnixListener::bind(&at).unwrap());
    assert!(!take(&at, "first"));
    assert!(take(&at, "token"));
    assert!(take(&at, ""));
    let mut got = Vec::new();
    for _ in 0..200 {
        got.extend(asked());
        if got.len() == 2 {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    std::fs::remove_file(&at).unwrap();
    assert_eq!(got, [Some("token".to_owned()), None]);
}
