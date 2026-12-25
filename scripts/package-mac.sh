#!/usr/bin/env bash
# Builds NabyTune and packages it as a macOS application bundle at ./NabyTune.app.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"

VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)"
APP="$ROOT/NabyTune.app"

cargo build --release --bin nabytune-gpui-proto --bin naby-login "$@"

rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"

cp target/release/nabytune-gpui-proto "$APP/Contents/MacOS/NabyTune"
cp target/release/naby-login "$APP/Contents/MacOS/naby-login"

ICONSET="$(mktemp -d "${TMPDIR:-/tmp}/nabytune-iconset.XXXXXX")"
trap 'rm -rf "$ICONSET"' EXIT
mkdir -p "$ICONSET/NabyTune.iconset"
SRC_ICON="$ROOT/assets/nabytune.png"
for size in 16 32 128 256 512; do
    sips -z "$size" "$size" "$SRC_ICON" --out "$ICONSET/NabyTune.iconset/icon_${size}x${size}.png" >/dev/null
    double=$((size * 2))
    sips -z "$double" "$double" "$SRC_ICON" --out "$ICONSET/NabyTune.iconset/icon_${size}x${size}@2x.png" >/dev/null
done
iconutil -c icns "$ICONSET/NabyTune.iconset" -o "$APP/Contents/Resources/NabyTune.icns"

cat > "$APP/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleDevelopmentRegion</key>
    <string>en</string>
    <key>CFBundleDisplayName</key>
    <string>NabyTune</string>
    <key>CFBundleExecutable</key>
    <string>NabyTune</string>
    <key>CFBundleIconFile</key>
    <string>NabyTune</string>
    <key>CFBundleIdentifier</key>
    <string>com.nabytune.player</string>
    <key>CFBundleInfoDictionaryVersion</key>
    <string>6.0</string>
    <key>CFBundleName</key>
    <string>NabyTune</string>
    <key>CFBundlePackageType</key>
    <string>APPL</string>
    <key>CFBundleShortVersionString</key>
    <string>${VERSION}</string>
    <key>CFBundleVersion</key>
    <string>${VERSION}</string>
    <key>LSApplicationCategoryType</key>
    <string>public.app-category.music</string>
    <key>LSMinimumSystemVersion</key>
    <string>11.0</string>
    <key>NSHighResolutionCapable</key>
    <true/>
    <key>NSHumanReadableCopyright</key>
    <string>NabyTune · GPL-3.0</string>
    <key>NSPrincipalClass</key>
    <string>NSApplication</string>
</dict>
</plist>
EOF
plutil -lint "$APP/Contents/Info.plist" >/dev/null

# Ad-hoc signature so Finder/LaunchServices and Gatekeeper treat the bundle cleanly.
codesign --force --deep --sign - "$APP" >/dev/null

echo "Built $APP"
