#!/usr/bin/env bash
# Builds dist/NabyTune-<version>-x86_64.AppImage.
#
#   APPIMAGETOOL=/path/to/appimagetool [APPIMAGE_RUNTIME=/path/to/runtime-x86_64] ./package-linux.sh
#
# Nothing is bundled but NabyTune: the libraries it uses (Vulkan or GL driver, ALSA, D-Bus,
# xkbcommon, xcb) belong to the system, and so does WebKitGTK 4.1, which only signing in needs.
# The result runs on the glibc it was built with or newer: build on the oldest system to support.
set -euo pipefail
cd "$(dirname "$0")"
tool=${APPIMAGETOOL:-appimagetool}
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
cargo build --release --locked --bins

app=$(mktemp -d)
trap 'rm -r "$app"' EXIT
chmod 755 "$app" # mktemp makes it private, and the image would keep that
install -Dm755 target/release/nabytune-gpui-proto "$app/usr/bin/nabytune"
install -Dm755 target/release/naby-login "$app/usr/bin/naby-login"
install -Dm644 assets/nabytune.png "$app/nabytune.png"
install -Dm644 assets/nabytune.desktop "$app/nabytune.desktop"
install -Dm644 -t "$app/usr/share/licenses/nabytune" LICENSE CREDITS.md assets/fonts/Inter-OFL.txt assets/fonts/uno-fluent-LICENSE.md
ln -s usr/bin/nabytune "$app/AppRun"
ln -s nabytune.png "$app/.DirIcon"

mkdir -p dist
out=dist/NabyTune-$version-x86_64.AppImage
runtime=()
[ -n "${APPIMAGE_RUNTIME:-}" ] && runtime=(--runtime-file "$APPIMAGE_RUNTIME")
ARCH=x86_64 VERSION=$version "$tool" "${runtime[@]}" "$app" "$out.new"
mv "$out.new" "$out" # in one step: the old one may be running
echo "$out"
