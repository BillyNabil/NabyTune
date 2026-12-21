//! NabyTune's settings, kept in %APPDATA%\NabyTune\gpui-proto.ini as `key=value` lines.
//!
//! The file is read once and held in memory: some settings are read every frame (the
//! desktop lyrics' look, for one), and reading the file each time cost a disk read per value.
//! Changes are written atomically. Slider changes coalesce until idle or exit.

use std::path::PathBuf;
use std::sync::Mutex;

fn path() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("APPDATA")?).join("NabyTune").join("gpui-proto.ini"))
}

/// A line's key and value, past a byte-order mark an editor may have put at the file's start.
fn parse(line: &str) -> Option<(String, String)> {
    let (key, value) = line.split_once('=')?;
    let key = key.trim_start_matches('\u{feff}').trim();
    (!key.is_empty()).then(|| (key.to_string(), value.trim().to_string()))
}

/// The file as last read or written: where it is, and its lines in order.
struct Loaded {
    dirty: Option<std::time::Instant>,
    unreadable: bool,
    failed: bool,
    path: PathBuf,
    lines: Vec<(String, String)>,
}

static LOADED: Mutex<Option<Loaded>> = Mutex::new(None);

/// Runs `f` on the settings, read from the file first if they aren't in memory yet (or the
/// file has moved, as it does in tests).
fn with<T>(f: impl FnOnce(&mut Loaded) -> T) -> Option<T> {
    let path = path()?;
    let mut loaded = LOADED.lock().unwrap_or_else(|e| e.into_inner());
    if loaded.as_ref().is_none_or(|l| l.path != path) {
        let (text, unreadable) = match std::fs::read_to_string(&path) {
            Ok(s) => (s, false),
            Err(e) => (String::new(), e.kind() != std::io::ErrorKind::NotFound),
        };
        let mut lines: Vec<_> = text.lines().filter_map(parse).collect();
        let unreadable = unreadable || lines.iter().any(|(k, v)| k == "settings_version" && v != "1");
        if !unreadable && !lines.iter().any(|(k, _)| k == "settings_version") {
            lines.push(("settings_version".to_string(), "1".to_string()));
        }
        *loaded = Some(Loaded { path, lines, unreadable, failed: unreadable, dirty: None });
    }
    loaded.as_mut().map(f)
}

fn save(loaded: &mut Loaded) {
    if loaded.unreadable { return; }
    if let Some(dir) = loaded.path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let text: String = loaded.lines.iter().map(|(k, v)| format!("{k}={v}\n")).collect();
    loaded.failed = crate::library::atomic_write(&loaded.path, text.as_bytes()).is_err();
    loaded.dirty = loaded.failed.then(std::time::Instant::now);
}

pub fn save_failed() -> bool {
    with(|l| l.failed).unwrap_or(true)
}

pub fn flush(force: bool) {
    with(|l| {
        let delay = if l.failed { 5000 } else { 400 };
        if l.dirty.is_some_and(|at| force || at.elapsed() >= std::time::Duration::from_millis(delay)) {
            save(l);
        }
    });
}

/// Preserve existing per-song keys. Windows filenames can contain the INI
/// separator, so isolate and escape just those filenames.
pub(crate) fn song_key(prefix: &str, id: &str) -> String {
    if id.contains('=') {
        format!("{prefix}.escaped:{}", id.replace('%', "%25").replace('=', "%3D"))
    } else {
        format!("{prefix}.{id}")
    }
}

pub fn get(key: &str) -> Option<String> {
    with(|l| l.lines.iter().find(|(k, _)| k == key).map(|(_, v)| v.clone())).flatten()
}

pub fn set(key: &str, value: &str) {
    if key.contains(['\r', '\n', '=']) || value.contains(['\r', '\n']) { return; }
    with(|l| {
        if l.lines.iter().any(|(k, v)| k == key && v == value) {
            if l.failed {
                save(l);
            }
            return;
        }
        l.lines.retain(|(k, _)| k != key);
        l.lines.push((key.to_string(), value.to_string()));
        if matches!(key, "volume" | "eq_gains" | "accent") {
            l.dirty = Some(std::time::Instant::now());
        } else {
            save(l);
        }
    });
}

/// How many keys start with `prefix`.
pub fn count_prefixed(prefix: &str) -> usize {
    with(|l| l.lines.iter().filter(|(k, _)| k.starts_with(prefix)).count()).unwrap_or(0)
}

pub fn remove(key: &str) {
    with(|l| {
        let before = l.lines.len();
        l.lines.retain(|(k, _)| k != key);
        if l.lines.len() != before { save(l); }
    });
}

/// Drops every key that starts with `prefix`.
pub fn remove_prefixed(prefix: &str) {
    with(|l| {
        let before = l.lines.len();
        l.lines.retain(|(k, _)| !k.starts_with(prefix));
        if l.lines.len() != before {
            save(l);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn song_settings_accept_local_names_with_equals_and_keep_legacy_keys() {
        assert_eq!(song_key("lyrics_source", "abc"), "lyrics_source.abc");
        let path = r"file:C:\Music\A=B.mp3";
        let key = song_key("lyrics_offset", path);
        assert!(key.starts_with("lyrics_offset.") && !key.contains('='));
        assert_ne!(key, song_key("lyrics_offset", r"file:C:\Music\A%3DB.mp3"));
        assert_eq!(parse(&format!("{key}=500")), Some((key, "500".into())));
    }

    #[test]
    fn transient_error_is_retried_without_a_different_setting() {
        let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("nabytune-settings-test-{}-{stamp}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let path = dir.join("test.ini");
        let mut value = Loaded {
            dirty: None,
            unreadable: false,
            failed: false,
            path: path.clone(),
            lines: vec![("volume".into(), "0.74".into())],
        };
        std::fs::create_dir(&path).unwrap();
        save(&mut value);
        assert!(value.failed && value.dirty.is_some());
        std::fs::remove_dir(&path).unwrap();
        save(&mut value);
        assert!(!value.failed && value.dirty.is_none());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "volume=0.74\n");
        std::fs::remove_file(path).unwrap();
        std::fs::remove_dir(dir).unwrap();
    }
    #[test]
    fn reads_keys_past_a_byte_order_mark() {
        assert_eq!(parse("\u{feff}volume=0.5"), Some(("volume".into(), "0.5".into())));
        assert_eq!(parse(" key = value "), Some(("key".into(), "value".into())));
        assert_eq!(parse("no equals sign"), None);
        assert_eq!(parse("=orphan"), None);
    }
}
