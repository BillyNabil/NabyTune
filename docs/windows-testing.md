# Windows verification

Run from the repository root with stable Rust, Clippy, rustfmt and the MSVC build tools.
These checks use a separate debug package and leave installed applications alone.

```powershell
$env:CARGO_PROFILE_DEV_DEBUG = "0"
$env:CARGO_PROFILE_TEST_DEBUG = "0"
rustfmt --edition 2021 --config max_width=140,skip_children=true --check src/controls.rs src/discovery.rs src/lyric_tools.rs src/queue.rs src/search.rs src/snapshot.rs src/streaming.rs src/wrapped.rs src/lyric_layout.rs src/lyric_match.rs src/lyric_sync.rs src/wrapped_edition.rs src/fluid.rs src/sleeve.rs src/stage.rs src/desktop_lyrics.rs src/mini.rs
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked --all-targets --no-fail-fast
cargo build --locked --bins
.\package.ps1 -DebugBuild -SkipAppBuild
.\scripts\check-package.ps1 -DebugBuild
$env:NABY_PAYLOAD_DIR = (Resolve-Path -LiteralPath target\package-debug\payload).Path
cargo clippy --locked --manifest-path installer/Cargo.toml --all-targets -- -D warnings
cargo test --locked --manifest-path installer/Cargo.toml
```

The package check recomputes the installer digest and compares every ZIP entry with the staged file.
Installer tests unpack the embedded archive, compare its bytes and exercise rollback in a temporary
directory. Several command-line examples reuse the application's Rust modules, so some tests run
in more than one target. The workflow checks the new and rewritten modules with rustfmt to keep
legacy formatting changes separate.

## Interactive checks

Use a disposable Windows profile and test library. Use dedicated test accounts for online checks.

| Scenario | Expected result |
|---|---|
| Start a mix track, change its queue, refresh its shelf twice rapidly, then try `F5` | One in-flight feed request. The queue and elapsed playback continue. Other shelves survive a targeted refresh. |
| Go offline during refresh, then reconnect and retry | Previous items remain available with an explanation. Identical results have their own message. |
| Change accounts during refresh or likes sync | Late results cannot replace the new account's data. |
| Pause, switch output device, reconnect it and seek during playback | Pause is preserved. Position recovers, and silent intervals do not increase listening time. |
| Skip while radio loads, toggle autoplay and change quality | Stale replies and prefetched tracks do not alter the new queue or quality. |
| Search on this PC offline, then remove a folder during a scan | Only current folders contribute results. No online search requests originate from local-only search. |
| Click a quick song result, then open an artist result | The song plays without discarding the queue. The artist opens a page. Enter with no selection still searches. |
| Drag a queued track by its grip, title and right edge, then drag toward the last visible row | The list scrolls during the drag. The current track and history remain in place. |
| Import LRC and TTML, tap line timings with T, undo a mark, export and reimport | Timing order is preserved. A held key does not stamp multiple lines. The source file is intact. |
| Correct a search, then mark two lines at least 15 seconds apart | The library tags do not change. Corrections persist per song and source. A lyric seek, display and export agree. |
| Change layouts, font, window size and language during a long song. Seek back and forward. | The active line stays visible after the transition. Wrapped and translated lines keep their measured heights. |
| Open the four right-hand menus in quick succession. Switch to English with no translation, then Original. | Only the most recent menu is open. A fallback note keeps the four choices in place. Escape closes the menu first. |
| Select Fluid in Side by side and switch tracks, pause, minimise, then enable Reduce motion | The new cover appears. Motion stops while paused, minimised or reduced. A retired background falls back to Ambient. |
| Switch between light, dark, neutral and saturated covers with desktop lyrics open | The companion line, active word and background adapt. The words remain legible on the light Paper style. |
| Drag each mini preset from the cover, title, lyrics and empty space | The window follows the pointer. The player buttons remain clickable. |
| Move desktop lyrics across screens, reveal the style controls and lock | The bar follows the words. Only Unlock accepts clicks while locked. |
| Navigate with Tab in English and Indonesian at 100%, 125%, 150% and 200% DPI | Focus is visible and controls fit. Check large text, reduced motion and increased contrast. |
| Save each Wrapped style with another window covering the preview | The PNG contains just the card, or an explicit capture error is shown. |
| Preview Blend and cancel, then try a custom relay invite | Cancel sends no Blend. A custom relay requires confirmation. |

For a release candidate, run `.\package.ps1` followed by `.\scripts\check-package.ps1`.
Test upgrade and uninstall in a disposable Windows VM with an unrelated executable alongside
NabyTune. Verify that the unrelated process, profile and library survive the upgrade.
