NabyTune (nabytune_flutter)

===========================



A Flutter music player application built with Dart SDK ^3.14.4, featuring background audio playback, session management, network image caching, local preference storage, and Japanese morphological text processing.



Note: This README is generated from pubspec.yaml and repository metadata (arsharsene/NabyTune, branch arsh, path nabyandroid/nabytune_flutter). Update endpoint, permission, and UI details to match your implementation.





KEY DEPENDENCIES & CAPABILITIES

-------------------------------

- Audio Playback & Background Service: just_audio, just_audio_background, and audio_session for playback controls, audio focus handling, and background/notification integration.

- Networking & Media Caching: http for API/stream requests and cached_network_image for cover art and thumbnails.

- Persistence: shared_preferences for storing user settings and lightweight state.

- Japanese Text Processing: kuromoji for tokenization (e.g., lyric parsing, furigana, or romaji workflows).

- UI: Material Design (uses-material-design: true), cupertino_icons, and material_ui.





PREREQUISITES

-------------

- Flutter SDK compatible with Dart ^3.14.4

- Platform toolchains as needed (Android SDK / Xcode / desktop SDKs)





GETTING STARTED

---------------

1. Navigate to the project directory:

   cd nabyandroid/nabytune_flutter



2. Install dependencies:

   flutter pub get



3. Run static analysis:

   flutter analyze



4. Run tests:

   flutter test



5. Launch the app:

   flutter run





PLATFORM & CONFIGURATION NOTES

------------------------------

- Background Audio (just_audio_background): Verify Android manifest service/permission entries and iOS background audio modes before release builds.

- Version: 1.0.0+1 (publish_to: none).

- Assets & Fonts: No bundled asset directories or custom font families are currently declared in pubspec.yaml.





PROJECT STATUS

--------------

Initial Flutter project setup ("A new Flutter project."). Add architecture notes, API/data source docs, screenshots, and release signing instructions as the codebase evolves.