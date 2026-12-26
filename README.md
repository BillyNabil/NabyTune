<div align="center">

<img src="assets/nabytune.png" width="96" alt="NabyTune logo">

# NabyTune

### YouTube Music, your way, on Windows.

A native music player built in Rust: synced lyrics that sing along word by word, a full-screen
stage that takes its colours from every cover, lyrics floating on your desktop, and a Wrapped
of your own whenever you want it.

![Windows 11](https://img.shields.io/badge/Windows-11-0078D4?style=flat-square&logo=windows11&logoColor=white)
![Rust](https://img.shields.io/badge/Built%20with-Rust-B7410E?style=flat-square&logo=rust&logoColor=white)
![GPUI](https://img.shields.io/badge/UI-GPUI-1F6FEB?style=flat-square)
![License](https://img.shields.io/badge/License-GPL--3.0-2EA44F?style=flat-square)

[**Download**](../../releases/latest) · [Interactive website](https://nabytune.vercel.app/) · [Features](#what-it-does) · [Screenshots](#a-closer-look) · [Support](#-support-nabytune)

<img src="docs/screenshots/fullscreen-cover.jpg" alt="NabyTune's full-screen player, Full cover layout, with synced lyrics and romaji">

</div>

> [!TIP]
> **NabyTune is free, with no ads and no analytics, made by one developer.** If it becomes part of your day,
> a coffee keeps it going: **[Saweria](https://saweria.co/billynabil)** · **[Ko-fi](https://ko-fi.com/billynabil)** 💛

---

## Why NabyTune

- **It's a real app, not a web page in a window.** NabyTune draws every frame itself on the GPU,
  plays audio through its own engine, and uses about **150 MB of memory**.
- **Lyrics are the main event.** Lines are synced to the music and light up word by word. Japanese,
  Chinese, Korean, Russian, Greek, Hindi, Thai and Arabic can show in Latin letters below or in place of the original.
- **Every song gets its own look.** The accent colour, the glow behind the app and the full-screen
  background all come from the cover that's playing.
- **Your listening, kept on your PC.** Stats and 18 Wrapped card designs work from your own
  listening history. You can hide what you'd rather not see, or clear it all.

## What it does

| | |
|---|---|
| 🎤 **Synced lyrics** | Word-by-word karaoke, six lyric looks, blur-to-focus, a click on a line jumps to it, and `[` / `]` move the timing when a source is off. Lyrics come from lrc.red, BiniLyrics, BetterLyrics, LyricsPlus, Unison, KuGou, LRCLIB and YouTube Music, with a limited number of requests running at once. Retry a lookup, correct the title and artist, import LRC or TTML, copy a line, or tap along to set timings. |
| 🔤 **Lyrics in Latin letters** | Choose Latin only or Original + Latin for Japanese, Korean, Chinese, Cyrillic, Greek, Devanagari, Thai, Arabic and more. Readings are generated offline. |
| 🖥️ **Full-screen stage** | Use the right-hand icons for volume, eight layouts, five backgrounds, lyric language, appearance and timing. |
| 🪟 **Lyrics on the desktop** | The overlay shows the current line with a translation, Latin reading or the next line. Hover to show the controls. Lock it to let clicks pass through. Choose Subtitle, Sleeve, Paper or Book. Each style takes its colours from the current cover. Each preset remembers its backdrop and border. |
| 📻 **Mini player** | Drag the artwork, title, lyrics or background to move the window. Keep Classic or choose one of four cover-based styles in Settings or from the player. Lyrics can show Latin letters or an English translation when available. |
| 📊 **Stats and Wrapped** | Minutes, top songs and artists, when you listen, and new discoveries. Choose from 18 designs and save the card as a picture. |
| ♾️ **Endless radio** | Start a radio from any song or artist and steer it toward *Popular*, *Discover*, *Deep cuts* and more. |
| 🎧 **Listen along** | Host a session and share its code: friends hear the same song at the same moment, each on their own PC, and can send songs to your queue. |
| 🫶 **Blend** | Mix your taste with a friend's into one playlist (songs you both love first, then turns from each of you) and see how alike you are. |
| ❤️ **Likes, both ways** | A heart in NabyTune is a like on YouTube Music, and the other way round. Likes made while offline go once you're back. |
| 🔗 **Share a song** | Copy any song's YouTube Music link from its menu or the dock; paste a link into search to open it. |
| 💿 **Your own files too** | Add music folders (MP3, FLAC, M4A, OGG, WAV) and they play beside YouTube Music, in search as well. |
| 🎚️ **Sound** | Five-band equalizer with presets, volume normalisation, crossfade, and lossless audio from addons. |
| 🎨 **Make it yours** | Accent colour from the album cover (or any colour you like), Mica, Mica Alt, Acrylic or Solid, and the whole app in English, Bahasa Indonesia, Russian or Ukrainian. |
| 🧩 **Fits into Windows** | Media keys and the Windows media flyout, a tray icon, Discord "Listening to", a sleep timer, and keyboard shortcuts for everything. |

### Home, search and listening

- **Refresh mixes** updates one mix shelf. **Refresh Home** or `F5` refreshes the full feed while you listen. You can keep playing the old picks while the request runs. YouTube Music sometimes returns the same recommendations.
- **More picks** uses your recent online plays. **Customize Home** controls the order and visibility of these picks, **Played lately**, album shortcuts and playlists.
- Type a song or artist in search. Click a song to play it, or an artist to open their page. Use the arrow keys and Enter to choose a row. Press Enter without a selection for all results.
- In **Library → On this PC**, choose **Search on this PC** before typing to skip online suggestions and search. Regular search also shows local matches when offline. Use the filters to find songs, artists, albums or playlists.
- In **Up Next**, drag an upcoming song by the row or its grip, or choose **Move up** or **Move down** from its menu. The current song stays put. Undo a removal, clear upcoming songs or save the queue as a playlist.
- A matching `.lrc` or `.ttml` beside a local track takes precedence. Choose **Settings → Privacy** to opt into online lyric lookup or showing local tracks in Discord. Both are off by default.
- **Export library** writes a separate copy. If NabyTune cannot read your library it pauses writes and likes sync. Export temporary changes before restoring the last valid backup. The original file is preserved for recovery.
- Wrapped saves a 960 × 1200 PNG from a separate card window. If Windows cannot capture that window, the export stops.

## A closer look

### The full-screen stage

Choose Side by side, Center, Full cover, Lyrics only, Card, Vinyl, Panorama or Cinema.
The Card layout places the record sleeve next to the player and the current lyric.

| Right-side control | Action |
|---|---|
| Speaker | Scroll for volume or click to open the slider and mute button. |
| View | Choose a layout and background, or open the mini player and desktop lyrics. |
| Lyric language | Choose Original, Original + Latin, Latin only or English translation. Missing readings fall back to the original line. |
| Aa | Set lyric style, blur, source and timing. |

Ambient, Blurred cover, Cover, Dark and Fluid are the available backgrounds. Full cover
always displays the cover. Fluid gently moves colours from a blurred thumbnail while music
is playing. Pausing the song, minimising the window or enabling **Reduce motion** pauses it.

| Card | Lyric language |
|---|---|
| <img src="docs/screenshots/player-card.png" alt="Album sleeve with playback controls and lyrics"> | <img src="docs/screenshots/player-language.png" alt="The four lyric language options"> |

### Home, coloured by what's playing

YouTube Music's own shelves (*Quick picks*, *Mixed for you*, your playlists and new releases), plus
what you played lately and songs like it.

<img src="docs/screenshots/home.jpg" alt="Home">

### Fix a lyric match or timing

- In **Aa → Find lyrics**, try the recording's title and artist. A successful correction is saved for this track and leaves its library tags intact. **Use original** restores the automatic search.
- In **Aa → Sync lyrics**, choose a line and press T when it begins. To correct gradual drift, mark another line at least 15 seconds later. **Reset** removes the timing adjustment for this track and source.
- Choose **Edit timing** to mark every line, including lyrics that only have text. Apply the marks, then export an LRC to keep your work. Sources may lack precise timing or lyrics for a particular release.

### Lyrics on your desktop, and a mini player

Hover over the words to reveal the controls. Lock lets clicks pass through to the
window behind the lyrics. The mini player keeps Classic and offers Paper, Wide, Type
and Frame. The four new layouts use the current cover for their text and controls.

<p align="center"><img src="docs/screenshots/player-wide.png" width="420" alt="Wide mini player"></p>

### Stats that read like a story

<img src="docs/screenshots/stats.jpg" alt="Stats: a headline summary and your numbers">

<details>
<summary><b>Top songs, top artists and when you listen</b></summary>
<br>
<img src="docs/screenshots/stats-top.jpg" alt="Top songs and artists">
</details>

### Wrapped, 18 ways

Choose an album print, a ticket, a track list or a chart of your favourite listening
hours. The preview and PNG export use the selected period. Use the privacy controls
on top songs and artists to leave specific items off a shared card.

<img src="docs/screenshots/print-picker.png" alt="Index print and all eighteen designs with sample listening data">

### Settings that stay simple

<img src="docs/screenshots/settings.jpg" alt="Settings: colour from the album cover, accent, window material, language">

## Get started

1. Download **`NabyTune-Setup.exe`** from the [latest release](../../releases/latest) and run it.
   It installs for your user only, no admin rights needed.
2. Open NabyTune and sign in to YouTube Music from **Settings › Account** to get your library,
   playlists and likes. You can also skip signing in and just search and play.
3. Press **F** for the full-screen stage, **Ctrl + D** for lyrics on the desktop, or **Ctrl + M** for the mini player.

**No installer?** Download **`NabyTune-portable.zip`** from the same release instead, extract it
anywhere (keep the files together), and open `NabyTune.exe`.

### Profiles and connection settings

In **Settings › Account**, confirm the YouTube channel you want to use, including a Brand Account.
Pending likes and unlikes stay with that profile when you switch channels.

To use a SOCKS5 proxy, open **Settings › Privacy › SOCKS5** and turn on **Use SOCKS5**.
Enter a hostname or IP address and port. Leave both credentials blank for an open proxy.
Select **Test connection** to check YouTube Music, then **Save** to apply the settings.
Online playback reconnects. Requests already in progress may finish on the previous route.

Playback, artwork, lyrics, updates and Listen Along use the saved proxy, including remote DNS
for destination hosts. If the proxy fails, requests fail without switching to a direct connection.
Credentials are encrypted on disk for your Windows account. Use a trusted proxy because
SOCKS5 alone does not encrypt its authentication exchange. WebView2 sign-in only works
with an unauthenticated proxy or with the proxy disabled. An existing session can use
a proxy with a username and password.

### If YouTube declines playback

Right-click a track and choose **Open in YouTube Music** to use your browser's account
and complete any sign-in or confirmation there. The browser uses its own network settings.
NabyTune's native player uses a guest session even when your library is signed in.
Opening the official player requires a click. It does not send your library cookies to the player.

When a stream link expires, the player can request a new link and resume at the same byte
if YouTube provides the same recording and audio format. A restriction or sign-in requirement
stops playback. A rate limit means you should wait before retrying.

For a playback report, right-click the current track in the bottom bar and choose
**Copy playback details**. This copies the app version, OS, CPU architecture, playback
stage and reason code. Include whether the track started and whether it plays on the
official site. Never post cookies, private links or raw logs.

### Updates

**Coming from 0.4.1?** Open **Settings › About › Check for updates** and choose
**Update to 0.4.5**, or run the new installer over your current installation.

Starting with 0.4.2, the installed app checks for new releases daily, downloads and verifies
the installer in the background, and applies it when you quit the app completely. You can
restart to update sooner or turn off **Automatic updates** in **Settings › About**.
If you use the portable version, quit NabyTune and extract the new ZIP to update manually.

> [!NOTE]
> NabyTune is not code-signed yet. Windows or your browser may show a warning.
> Download from the [official releases](https://github.com/BillyNabil/NabyTune/releases)
> and compare the SHA-256 of your download with the matching entry in `SHA256SUMS.txt`.
> If the hashes differ, do not run the file.

### Keyboard shortcuts

| Keys | Does | Keys | Does |
|---|---|---|---|
| `Space` | Play or pause | `← / →` | Back or ahead 5 seconds |
| `↑ / ↓` | Volume up or down | `Ctrl + → / ←` | Next or previous song |
| `M` | Mute | `L` | Like the song |
| `S` | Shuffle | `R` | Repeat |
| `F` | Full screen | `Esc` | Close a menu or leave full screen |
| `[ / ]` | Lyrics earlier or later | `Ctrl + M` | Mini player |
| `Ctrl + D` | Lyrics on the desktop | `Ctrl + F` | Search |
| `Ctrl + ,` | Settings | `Alt + ←` / mouse back | Back |
| `T` | Mark a line in Sync lyrics | `Enter` | Confirm a search result |
| `F5` | Refresh Home | `Tab` / `Shift + Tab` | Move focus |

## Under the hood

- **Rust**, with **[GPUI](https://github.com/zed-industries/zed/tree/main/crates/gpui)** for the
  interface (DirectX 11 and DirectWrite), so animations run on the GPU and the window stays light.
- **Its own audio engine**: decoding with [symphonia](https://github.com/pdeljanov/Symphonia)
  (AAC, FLAC, ALAC, MP3, Vorbis, WAV), output through WASAPI, with an equalizer and crossfade.
- **Romaji worked out on your PC**: Japanese readings from a built-in dictionary
  ([lindera](https://github.com/lindera/lindera) with IPADIC), the other scripts by rule. No lyrics
  are sent anywhere to be romanised.
- **Sound that holds up on a busy PC**: songs are decoded seconds ahead on a thread of their own,
  the output runs at Windows' real-time audio priority (MMCSS), and NabyTune opts out of Windows'
  power throttling, so dragging the window or a heavy app on a laptop doesn't make it stutter.
- **Your data stays on your PC**: settings, library, listening history and stats live in
  `%APPDATA%\NabyTune`. Your YouTube Music sign-in is encrypted for your Windows user (DPAPI).
- **Listen along and Blend** go through a relay, [ntfy](https://ntfy.sh) (ntfy.sh unless you set
  your own server in Settings). Review the Blend preview before sharing. You can choose whether to
  include likes or your first name in Privacy. Blend excludes hidden songs, hidden artists and local files.

### Linux and Android previews

The [Windows release](../../releases/latest) includes the installer and portable ZIP.
Linux and Android are available as source previews. See the [Linux build instructions](docs/linux.md)
for Wayland, X11, keyring requirements and limitations, or the [Android guide](nabytune_flutter/README.md)
for Flutter setup and device checks.

### Build it yourself

Use stable Rust with the MSVC toolchain and the Windows SDK. The Cargo package is named `nabytune`.
The executable name is unchanged for compatibility with existing scripts.

```powershell
cargo build --locked --release --bins
cargo run --locked --release --bin nabytune-gpui-proto
.\package.ps1 -SkipAppBuild
.\scripts\check-package.ps1
```

Local release outputs go to `target\package`. Pass `-SigningThumbprint` to the packager to sign
the staged applications and installer with a trusted code signing certificate in `CurrentUser\My`.
The [Windows test guide](docs/windows-testing.md) covers debug builds and verification without installing.

## 💛 Support NabyTune

NabyTune is free and always will be, with no ads, no paywalls and no analytics. It's built and kept up
by one developer, between everything else. If it plays in the background of your day, you can help
keep it going:

<p align="center">
  <a href="https://saweria.co/billynabil"><img src="https://img.shields.io/badge/Saweria-Dukung%20NabyTune-FAAE2B?style=for-the-badge" alt="Support on Saweria"></a>
  &nbsp;
  <a href="https://ko-fi.com/billynabil"><img src="https://img.shields.io/badge/Ko--fi-Buy%20me%20a%20coffee-FF5E5B?style=for-the-badge&logo=ko-fi&logoColor=white" alt="Support on Ko-fi"></a>
</p>

- **Saweria** works best from Indonesia (QRIS, e-wallets, bank transfer).
- **Ko-fi** works from anywhere (card, PayPal).

Not in a position to donate? Starring the repo, sharing a screenshot of your Wrapped, or
reporting a bug helps just as much. Thank you! 🙏

<p align="center"><sub>The Support buttons are in the app too, at the top of <b>Settings</b>.</sub></p>

## Credits and license

NabyTune is inspired by and built on **[BitChord](https://github.com/kushagrasinghx/BitChord)**,
© Kushagra Singh and its contributors. It was turned into NabyTune by BillyNabil in 2026. See
[CREDITS.md](CREDITS.md).

NabyTune is free software under the **GNU General Public License v3** (see [LICENSE](LICENSE)).
It comes with no warranty of any kind.

<sub>NabyTune is an unofficial app and isn't affiliated with, endorsed by or connected to YouTube
or Google. YouTube Music is a trademark of Google LLC. Lyrics belong to their writers and are shown
from public lyrics sources.</sub>
