#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:/opt/homebrew/opt/ffmpeg-full/bin:/opt/homebrew/bin:/usr/local/bin:$PATH"
for tool in cargo ffmpeg ffprobe codesign; do command -v "$tool" >/dev/null; done
case "${1:-}" in
    "") ;;
    --with-studio-model) bash scripts/install-studio-macos.sh --model-only ;;
    *) echo "Usage: bash $0 [--with-studio-model]" >&2; exit 2 ;;
esac
target=aarch64-apple-darwin
cargo build --release --locked --target "$target"
app="${ADOVINCI_APP_PATH:-dist/AdoVinci.app}"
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
cp scripts/install-{transcription,studio}-macos.sh "$app/Contents/Resources/scripts/"
if [[ "${1:-}" == --with-studio-model ]]; then
    mkdir -p "$app/Contents/Resources/models"
    install -m 644 "$HOME/.adovinci/models/rvm_mobilenetv3_fp32.onnx" "$app/Contents/Resources/models/"
fi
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
helper="$app/Contents/MacOS/ado-screen"
clang -O2 -fobjc-arc -mmacosx-version-min=14.0 native/screen-macos.m \
    -framework AppKit -framework AVFoundation -framework ScreenCaptureKit -framework CoreMedia -framework CoreVideo -o "$helper"
codesign --force --sign - "$helper"
# Optional native playback libraries use Homebrew on the experimental Mac build.
if command -v brew >/dev/null && sdk=$(brew --prefix ffmpeg-full) && [[ -f "$sdk/include/libavfilter/avfilter.h" ]]; then
    mkdir -p "$app/Contents/Frameworks"
    clang++ -std=c++17 -O2 -dynamiclib -fvisibility=hidden native/video.cpp \
        -I"$sdk/include" -L"$sdk/lib" -lavformat -lavcodec -lavfilter -lavutil \
        -o "$app/Contents/Frameworks/ado-video.dylib"
    codesign --force --sign - "$app/Contents/Frameworks/ado-video.dylib"
fi
codesign --force --sign - "$app"
codesign --verify --deep --strict "$app"
if [[ -z "${ADOVINCI_APP_PATH:-}" ]]; then
    ditto -c -k --keepParent "$app" dist/AdoVinci-macos-arm64.zip
fi
echo "$app"
