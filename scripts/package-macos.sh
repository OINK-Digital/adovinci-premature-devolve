#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:/opt/homebrew/opt/ffmpeg-full/bin:/opt/homebrew/bin:/usr/local/bin:$PATH"
for tool in cargo ffmpeg ffprobe codesign; do command -v "$tool" >/dev/null; done
target=aarch64-apple-darwin
cargo build --release --locked --target "$target"
app=dist/AdoVinci.app
if [[ -e "$app" ]]; then
    echo "Move the previous $app out of dist before packaging to avoid including old files." >&2
    exit 1
fi
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources/"{docs/images,scripts,skills/adovinci-video-editing/agents}
cp skills/adovinci-video-editing/SKILL.md "$app/Contents/Resources/skills/adovinci-video-editing/"
cp skills/adovinci-video-editing/agents/openai.yaml "$app/Contents/Resources/skills/adovinci-video-editing/agents/"
cp docs/AGENT-GUIDE.md "$app/Contents/Resources/docs/"
cp docs/images/{open-project,codex-button,editing-brief}.png "$app/Contents/Resources/docs/images/"
cp LICENSE README.md "$app/Contents/Resources/"
cp docs/{API,EDITORIAL,MACOS,STATUS,THIRD_PARTY,PLAN,brief}.md docs/WINDOWS-NOTICES.txt "$app/Contents/Resources/docs/"
cp scripts/install-transcription-macos.sh "$app/Contents/Resources/scripts/"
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
<key>NSCameraUsageDescription</key><string>Preview and record the webcam you select in Recording Studio.</string>
<key>NSMicrophoneUsageDescription</key><string>Record commentary into your current editing project.</string>
</dict></plist>
PLIST
# Optional native playback libraries use Homebrew on the experimental Mac build.
if command -v brew >/dev/null && sdk=$(brew --prefix ffmpeg-full) && [[ -f "$sdk/include/libavfilter/avfilter.h" ]]; then
    mkdir -p "$app/Contents/Frameworks"
    clang++ -std=c++17 -O2 -dynamiclib -fvisibility=hidden native/video.cpp \
        -I"$sdk/include" -L"$sdk/lib" -lavformat -lavcodec -lavfilter -lavutil \
        -o "$app/Contents/Frameworks/ado-video.dylib"
    codesign --force --sign - "$app/Contents/Frameworks/ado-video.dylib"
fi
codesign --force --sign - "$app"
ditto -c -k --keepParent "$app" dist/AdoVinci-macos-arm64.zip
echo "$app"
