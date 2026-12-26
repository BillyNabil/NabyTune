# NabyTune for Android

This is an experimental Flutter client contributed in [#6](https://github.com/BillyNabil/NabyTune/pull/6). The Windows app and website build independently.

## Development

Use Flutter 3.50.4, JDK 21 and the Android SDK. From this directory run

~~~sh
flutter pub get --enforce-lockfile
flutter analyze --no-fatal-infos --no-pub
flutter test --no-pub
flutter build apk --debug --target-platform android-arm64 --no-pub
~~~

The audio proxy uses HTTP on loopback. External connections require HTTPS. The range tests use synthetic bytes and a local HTTP server.

## Distribution

Local release builds are unsigned. Keep production signing material outside this repository. Do not publish debug APKs as releases.

Before distributing a preview, verify play, pause, seeking, next and previous, headset controls, audio focus and interruption recovery on a real device. Check notification and lock-screen controls after backgrounding and after resuming the app. Record the OS and device model, especially on MIUI.
