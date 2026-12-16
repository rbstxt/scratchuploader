#!/usr/bin/env bash
# Bundle the release binary into ScratchUploader.app and zip it.
# Usage: scripts/bundle-macos.sh [zip-name]
# Run from the repository root on macOS after `cargo build --release`.
set -euo pipefail

ZIP="${1:-ScratchUploader-macos-arm64.zip}"
BIN="${BIN:-target/release/scratchuploader}"
VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n1)"

APP=dist/ScratchUploader.app
rm -rf dist
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"

cp "$BIN" "$APP/Contents/MacOS/ScratchUploader"
chmod +x "$APP/Contents/MacOS/ScratchUploader"

ICONSET=dist/AppIcon.iconset
mkdir -p "$ICONSET"
src=assets/icon-1024.png
for spec in \
  "16 icon_16x16.png" \
  "32 icon_16x16@2x.png" \
  "32 icon_32x32.png" \
  "64 icon_32x32@2x.png" \
  "128 icon_128x128.png" \
  "256 icon_128x128@2x.png" \
  "256 icon_256x256.png" \
  "512 icon_256x256@2x.png" \
  "512 icon_512x512.png" \
  "1024 icon_512x512@2x.png"; do
  size="${spec%% *}"
  name="${spec##* }"
  sips -z "$size" "$size" "$src" --out "$ICONSET/$name" >/dev/null
done
iconutil -c icns "$ICONSET" -o "$APP/Contents/Resources/AppIcon.icns"
cp "$src" "$APP/Contents/Resources/icon-1024.png"

cat > "$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key>
  <string>ScratchUploader</string>
  <key>CFBundleDisplayName</key>
  <string>ScratchUploader</string>
  <key>CFBundleIdentifier</key>
  <string>com.scratchuploader.app</string>
  <key>CFBundleExecutable</key>
  <string>ScratchUploader</string>
  <key>CFBundleIconFile</key>
  <string>AppIcon</string>
  <key>CFBundlePackageType</key>
  <string>APPL</string>
  <key>CFBundleShortVersionString</key>
  <string>${VERSION}</string>
  <key>CFBundleVersion</key>
  <string>${VERSION}</string>
  <key>CFBundleInfoDictionaryVersion</key>
  <string>6.0</string>
  <key>CFBundleDevelopmentRegion</key>
  <string>ja</string>
  <key>LSMinimumSystemVersion</key>
  <string>13.0</string>
  <key>NSHighResolutionCapable</key>
  <true/>
  <key>NSPrincipalClass</key>
  <string>NSApplication</string>
  <key>LSApplicationCategoryType</key>
  <string>public.app-category.productivity</string>
  <key>NSHumanReadableCopyright</key>
  <string>MIT License</string>
</dict>
</plist>
PLIST

plutil -lint "$APP/Contents/Info.plist"

codesign --force --deep --sign - "$APP"
codesign --verify --deep --strict --verbose=2 "$APP"
file "$APP/Contents/MacOS/ScratchUploader"

ditto -c -k --keepParent "$APP" "dist/$ZIP"
ls -lh dist
