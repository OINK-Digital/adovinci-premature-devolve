# Third-party components

The AdoVinci licence applies to the project's own work. Dependencies, fonts, models, footage and LUTs retain their separate terms.

## What the editor uses

- The [Windows notices](WINDOWS-NOTICES.txt) list 180 packages from the locked Windows x64 Cargo dependency graph, including build dependencies and the fonts supplied by epaint. The list is broader than the code linked into the executable.
- Install [FFmpeg and FFprobe](https://ffmpeg.org/download.html) separately. Codec and filter availability varies by build. Check [FFmpeg's distribution guidance](https://ffmpeg.org/legal.html) before bundling any binaries.
- Recording Studio embeds the project's Python worker. It uses separately installed [Python](https://www.python.org/), [NumPy](https://numpy.org/) and [OpenCV](https://opencv.org/). Optional background removal uses [ONNX Runtime](https://onnxruntime.ai/) and the [Robust Video Matting MobileNetV3 model](https://github.com/PeterL1n/RobustVideoMatting/releases/tag/v1.0.0). Windows can use the DirectML execution provider. The repository contains no model weights or Python runtime packages. The optional Mac packaging flag `--with-studio-model` copies the model into the app. The upstream RVM repository lists GPL-3.0. Review redistribution terms for the weights and other components before shipping.
- Optional local transcription uses [whisper.cpp](https://github.com/ggml-org/whisper.cpp) and an [English Whisper model](https://huggingface.co/ggerganov/whisper.cpp). The installation scripts download these separately and verify the model checksum.
- Optional Windows graphics use Node.js, React, Remotion and a local Chromium browser. Check [Remotion's licence and eligibility rules](https://www.remotion.dev/pricing) before installing. Some organisations need a paid licence. The editor's licence does not cover this runtime.
- Obtain the [Insta360 Media SDK](https://www.insta360.com/sdk/apply) directly from the vendor if needed. No SDK, camera profiles, third-party LUT collection or user footage is included.

## Experimental native video dependencies

The optional Windows runtime is staged locally by scripts/native-windows.ps1.
It uses [libmpv 0.42.0](https://github.com/mpv-player/mpv/releases/tag/v0.42.0)
and the [FFmpeg 8.1.4 shared build](https://github.com/FFmpeg-Builds/FFmpeg-Builds/releases/tag/autobuild-2026-12-21-12-44)
with libplacebo. The script selects the upstream LGPL variants and copies their
licence files alongside the DLLs. The repository contains the source of the
AdoVinci bridge. Review upstream notices, corresponding sources and the
specific linked dependencies before any redistribution.

## Before publishing a binary

1. Review the exact target's locked dependencies, embedded fonts, Rust runtime and any native libraries. Refresh notices when versions or targets change. Apple Silicon needs its own inventory.
2. Check the archive contents against the intended file list. Exclude private projects, recordings, LUTs, caches, downloaded tools and credentials. Include the AdoVinci licence and applicable third-party notices.
3. Verify the packaged executable against the release build, check startup and a short export on a clean machine, and record the OS, tool versions and limitations. For a public Mac build, complete Developer ID signing and notarisation.
4. Publish the archive checksum with the release notes. Keep the source tag aligned with the binary.
