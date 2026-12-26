# NabyTune

A modern music player built with **Flutter** for Android, featuring background playback, lock screen & notification media controls, synced lyrics with Romaji, resilient audio caching, and optional lossless FLAC/Hi-Res addon support.

## Features

- **Music Streaming & Discovery** — Browse Home recommendations, Search tracks, and organize your Library.
- **Background Playback & Media Controls** — Full Android `MediaSession` integration (`audio_service`) with lock screen and notification shade controls:
  - Album art, title, artist, and interactive seekbar
  - **Repeat** toggle (Off / All / One), **Previous**, **Play/Pause**, **Next**, and **Forward 10s**
- **Optional Lossless Audio (FLAC / Hi-Res)** — Add your own lossless addon URL in Settings for up to 24-bit/192 kHz playback, with automatic fallback to standard audio.
- **Resilient Audio Caching & Recovery** — Local file caching for tracks up to 25 MB, loopback streaming proxy for larger tracks, next-track prefetching, and automatic stream recovery on network/buffering stalls.
- **Synced Lyrics & Romaji** — Time-synced lyrics with adjustable timing offset and optional Romaji / Latin subtitles for Japanese & Korean tracks (`kuromoji`).
- **Queue & Auto-Play Radio** — Play next, add to queue, reorder, remove, clear upcoming tracks, shuffle, repeat modes, and automatic radio queueing.
- **Playlists & History** — Create and manage custom local playlists and view playback history.
- **Sleep Timer** — Stop playback after a set duration or at the end of the current track.
- **Dynamic Theming** — Accent color automatically adapts to the current track's cover art, with preset accent options.
- **System Shortcuts** — Built-in Settings shortcuts for Notification and Battery Optimization settings.

## Tech Stack

- **Flutter** / Dart
- [`just_audio`](https://pub.dev/packages/just_audio) — audio playback engine
- [`audio_service`](https://pub.dev/packages/audio_service) — background playback & Android `MediaSession`
- [`audio_session`](https://pub.dev/packages/audio_session) — audio focus & interruption handling
- [`cached_network_image`](https://pub.dev/packages/cached_network_image) — artwork caching
- [`shared_preferences`](https://pub.dev/packages/shared_preferences) — local settings, playlists & history
- [`kuromoji`](https://pub.dev/packages/kuromoji) — Japanese morphological analysis for Romaji lyrics

## Installation (Android)

1. Download the latest `app-release.apk` from the **Releases** page.
2. Enable **Install from unknown sources** if prompted, then install the APK.
3. Grant **Notification permission** so playback controls appear on the status bar and lock screen.
4. On **MIUI / HyperOS** (or similar OEM skins), set **Battery saver** to *No restrictions* / *Unrestricted* and enable **Lock screen notifications** for uninterrupted background playback.

## Building from Source

### Prerequisites
- Flutter SDK (Dart `^3.14.4`)
- Android SDK & JDK 17+

### Steps
```bash
git clone <your-repo-url>
cd nabytune_flutter
flutter pub get
flutter analyze
flutter test
flutter build apk --release
```

The release APK will be generated at:
```
build/app/outputs/flutter-apk/app-release.apk
```

## Notes

- No lossless addon is built in. You can paste your own compatible addon URL under **Settings → Lossless**.
- On Windows builds, `kotlin.incremental=false` is set in `android/gradle.properties` to avoid Kotlin incremental cache lock errors.
