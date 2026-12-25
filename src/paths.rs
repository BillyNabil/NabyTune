//! Where NabyTune keeps its files on each platform.
//!
//! Windows keeps data in `%APPDATA%\NabyTune` and caches in `%LOCALAPPDATA%\NabyTune`;
//! macOS uses `~/Library/Application Support/NabyTune` and `~/Library/Caches/NabyTune`.

use std::path::PathBuf;

/// Settings, library, account, statistics and listening history.
pub fn data_dir() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        Some(PathBuf::from(std::env::var_os("APPDATA")?).join("NabyTune"))
    }
    #[cfg(target_os = "macos")]
    {
        Some(PathBuf::from(std::env::var_os("HOME")?).join("Library").join("Application Support").join("NabyTune"))
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let base = std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| Some(PathBuf::from(std::env::var_os("HOME")?).join(".config")))?;
        Some(base.join("NabyTune"))
    }
}

/// Transient caches: local-file index, lyric cache, updates and error logs.
pub fn cache_dir() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        Some(PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("NabyTune"))
    }
    #[cfg(target_os = "macos")]
    {
        Some(PathBuf::from(std::env::var_os("HOME")?).join("Library").join("Caches").join("NabyTune"))
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let base = std::env::var_os("XDG_CACHE_HOME")
            .map(PathBuf::from)
            .or_else(|| Some(PathBuf::from(std::env::var_os("HOME")?).join(".cache")))?;
        Some(base.join("NabyTune"))
    }
}
