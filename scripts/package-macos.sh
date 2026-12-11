#!/bin/bash
# Builds a universal "AI Studio.app" and a .dmg in dist/. Run on a Mac.
set -euo pipefail
cd "$(dirname "$0")/.."

VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
APP="dist/AI Studio.app"

rustup target add aarch64-apple-darwin x86_64-apple-darwin
cargo build --release --target aarch64-apple-darwin
cargo build --release --target x86_64-apple-darwin

rm -rf dist && mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
lipo -create -output "$APP/Contents/MacOS/ai-studio" \
  target/aarch64-apple-darwin/release/aistudio \
  target/x86_64-apple-darwin/release/aistudio
cp assets/icon.icns "$APP/Contents/Resources/AppIcon.icns"
cp LICENSE-MIT LICENSE-APACHE "$APP/Contents/Resources/"

cat > "$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>AI Studio</string>
  <key>CFBundleDisplayName</key><string>AI Studio</string>
  <key>CFBundleIdentifier</key><string>com.opendesignercloud.aistudio</string>
  <key>CFBundleExecutable</key><string>ai-studio</string>
  <key>CFBundleIconFile</key><string>AppIcon</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$VERSION</string>
  <key>CFBundleVersion</key><string>$VERSION</string>
  <key>LSMinimumSystemVersion</key><string>11.0</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>NSHumanReadableCopyright</key><string>Copyright 2026 Open Designer Cloud</string>
</dict>
</plist>
PLIST

# Ad-hoc signature: no Apple Developer ID, so the app is not notarized.
codesign --force --deep --sign - "$APP"

STAGE=$(mktemp -d)
cp -R "$APP" "$STAGE/"
ln -s /Applications "$STAGE/Applications"
hdiutil create -volname "AI Studio" -srcfolder "$STAGE" -ov -format UDZO "dist/AI-Studio-$VERSION-macos.dmg"
rm -rf "$STAGE"
echo "Built dist/AI-Studio-$VERSION-macos.dmg"
