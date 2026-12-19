# macOS on Apple Silicon

**Experimental and untested.** There is no verified Mac release. The source targets Apple Silicon (arm64). Compilation, Finder launch, playback, recording, export and project transfer still need verification on a real Mac. Keep independent backups. Use a copy of a project for the first round trip.

## Build locally

Start in a native Apple Silicon Terminal. Install the Xcode Command Line Tools with `xcode-select --install` if needed. Install [Homebrew](https://brew.sh/) and stable Rust through [rustup](https://rustup.rs/). From the root of the source checkout, run these commands.

```sh
uname -m
rustup target add aarch64-apple-darwin
brew install ffmpeg-full
export PATH="/opt/homebrew/opt/ffmpeg-full/bin:$PATH"
ffmpeg -version
ffprobe -version
ffmpeg -hide_banner -filters | grep -E 'drawtext|v360|zscale'
ffmpeg -hide_banner -encoders | grep -E 'libx264|libx265|videotoolbox'
bash scripts/package-macos.sh
open dist/AdoVinci.app
```

Expect `arm64` from the first command. The standard Homebrew location is assumed. Check for drawtext, v360, zscale and both software encoders. The app looks in the [ffmpeg-full](https://formulae.brew.sh/formula/ffmpeg-full) directory before the general Homebrew bin directory because Finder may not inherit Terminal's PATH.

The script creates a locally signed app and a ZIP in `dist`. Move any previous app out of that folder before repackaging. If Finder launch fails, run `dist/AdoVinci.app/Contents/MacOS/adovinci` from Terminal to see errors. The ad hoc signature is for local development. Public distribution still needs a dependency review, Developer ID signing with the hardened runtime, [Apple notarisation](https://developer.apple.com/documentation/security/notarizing-macos-software-before-distribution) and ticket stapling.

## Recording Studio

The experimental Mac capture path uses FFmpeg's AVFoundation inputs for cameras and displays. Allow camera, microphone and screen recording access when prompted. Individual window capture and playback audio recording are currently Windows-only.

For live capture, Studio looks for a dedicated Python environment in your home folder before using the system interpreter. To prepare it on an Apple Silicon Mac with Python 3 installed, run

```sh
python3 -m venv "$HOME/.adovinci/studio"
"$HOME/.adovinci/studio/bin/python3" -m pip install numpy opencv-python-headless onnxruntime
```

For background removal, copy the [Robust Video Matting model](https://github.com/PeterL1n/RobustVideoMatting/releases/tag/v1.0.0) to `~/.adovinci/models/rvm_mobilenetv3_fp32.onnx`. The Windows setup uses the same file. Its SHA-256 is `88d4531297118f595bf2fd60f6f566aec2e559393802d1f436c380f0cbbd2828`. Start with Fast on CPU. Global shortcuts and DirectML are Windows-only.

Existing Travel projects that include a webcam mask can preview it using FFmpeg alone. Generate masks before packing a trip because the full-resolution originals stay on the desktop. Keep the entire travel folder together and use preview mode until you return the edits.

## Feature gaps

- Start with CPU H.264. Apple H.264 and HEVC VideoToolbox options exist in the source. Hardware encoding quality, availability and rate control are unverified.
- Optional transcription uses `bash scripts/install-transcription-macos.sh` from the checkout. It installs whisper.cpp if needed and downloads the English model to `~/.local/share/adovinci/speech`. Allow microphone access when recording narration.
- The embedded graphic templates currently require the Windows runtime. For Mac editing, render cards on Windows and bring the generated clips. Native rendering would need a Mac runtime location, installer and browser discovery.
- For Insta360 work, prepare stitched 2:1 media or proxies first. Plan to reconnect full-quality stitches on Windows for finishing. The vendor calibration workflow has no verified Mac setup here.
- The local LUT library uses `~/Library/Application Support/AdoVinci/LUTs`. Fonts and attached media paths may differ between computers.

## First verification on a Mac

1. Launch from Finder, import a short clip, create a proxy, scrub, trim and play with sound. Check Retina scaling, keyboard shortcuts and the detached monitor.
2. Add a title and a LUT, record a voiceover, then save, close and reopen. Check fonts, microphone permissions, audio sync and relinking.
3. Export a short CPU H.264 file from originals. Compare picture, timing and sound, then repeat with Apple hardware encoding if available.
4. Take a copy of a Windows travel project to the Mac, edit it, return it to Windows, reconnect originals and check the export. Record the macOS version, chip and FFmpeg version with the results.
