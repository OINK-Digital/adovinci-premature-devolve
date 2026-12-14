#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:/opt/homebrew/bin:/usr/local/bin:$PATH"
for tool in cargo ffmpeg ffprobe codesign; do command -v "$tool" >/dev/null; done
target=aarch64-apple-darwin
cargo build --release --locked --target "$target"
app=dist/AdoVinci.app
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources/docs"
cp docs/API.md "$app/Contents/Resources/docs/"
cp "target/$target/release/adovinci" "$app/Contents/MacOS/adovinci"
cat >"$app/Contents/Info.plist" <<'PLIST'
<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
<key>CFBundleIdentifier</key><string>digital.oink.adovinci</string>
<key>CFBundleName</key><string>AdoVinci</string>
<key>CFBundleExecutable</key><string>adovinci</string>
<key>CFBundleVersion</key><string>1</string>
<key>CFBundleShortVersionString</key><string>0.1.0</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>NSHighResolutionCapable</key><true/>
<key>NSMicrophoneUsageDescription</key><string>Record commentary into your current editing project.</string>
</dict></plist>
PLIST
codesign --force --sign - "$app"
ditto -c -k --keepParent "$app" dist/AdoVinci-macos-arm64.zip
echo "$app"
