# AdoVinci Premature Devolve | engineering plan

The full product contract is in [brief.md](brief.md). Each stage below has an independent acceptance exercise. These are release gates, not claims about test results.

## Architecture decision

Use stable Rust on x86_64-pc-windows-msvc and aarch64-apple-darwin. One core owns a versioned JSON edit list, integer frame positions, relative paths, validation, revision checks and reversible transactions. A local JSON CLI and native UI invoke that core. Atomic replacement under an advisory lock, durable snapshots and revision polling allow offline collaboration without a server. Copy projects while idle. Keep cache files beside the project, put bulky measurements outside edit history. Avoid absolute paths for portable assets. Never render to an existing file.

Use [eframe](https://github.com/emilk/egui) for native viewports and an immediate-mode timeline, [CPAL](https://github.com/RustAudio/cpal) for CoreAudio/WASAPI, and local [FFmpeg tools](https://ffmpeg.org/ffmpeg-filters.html) for decode, probe, analysis, proxies, audio and composite rendering. This avoids maintaining separate browser codec paths or binding a particular libav ABI. Process startup, filter memory and repeated seeking are risks. Limit graph scope to intersecting clips, stream bounded chunks, cancel stale requests and measure scrub latency and drift before considering in-process libav. Prefer small proxies on battery. Keep preview and output recipes shared. Evaluate NVENC, AMF, QSV and VideoToolbox on actual hardware, retain software fallback. SDR first. Preserve source colour tags, require explicit camera transforms for log and validate HDR conversion before promising fidelity.

## X4 feasibility and licensing

The [desktop matrix](https://github.com/Insta360Develop/Insta360-Developer_Docs/blob/main/docs/en/sdk/x-ace-go/desktop/guide.md) lists X4, Windows x64 and Linux, and requires discrete graphics for SDK 3.x. No supported Apple Silicon desktop SDK is listed. The [media example](https://github.com/Insta360Develop/Insta360-Developer_Docs/blob/main/docs/en/sdk/x-ace-go/desktop/media.md) exposes optical flow, FlowState and spherical output. Use the vendor sample out of process on Windows when available. The [FFmpeg perspective filter](https://ffmpeg.org/ffmpeg-filters.html#perspective) supports moving source coordinates on a fixed frame, used for animated crop to avoid changing the input size of downstream filters. Inspect stream layout, original siblings and LRV metadata. Do not mistake two circular lens images for a stitched sphere. FFmpeg v360 can project a prepared sphere or approximate dual fisheye geometry, but cannot guarantee camera-specific calibration, gyro levelling or optical seams. Retain originals, produce full-sphere proxies on Windows, carry them to Mac, then reconnect and render from original-quality stitches. Evaluate spherical delivery separately using a 2:1 master and verified projection metadata in a 360 player.

[SDK access](https://onlinemanual.insta360.com/developer/en-us/resource/sdk) requires an application by the owner. Verify granted redistribution and commercial terms before shipping any binaries. Keep it external. Confirm sample command and horizon behaviour against the approved release and real X4 clips with and without LRV before certification. Do not submit customer information or accept vendor terms on their behalf. FFmpeg builds vary between LGPL, GPL and nonredistributable configurations. Follow the [licence checklist](https://ffmpeg.org/legal.html), review codec patents in target markets and audit Cargo notices before public distribution. Use separately installed tools for local development. egui uses MIT/Apache-2.0 and CPAL Apache-2.0. No paid service or account required for editing.

## Milestones and exit checks

1. Toolchains, project core and CLI. Round-trip a portable project, reject stale and invalid batches, recover a previous version and undo 150 edits as one.
2. Desktop, import and playback. Exercise mixed photos, HEVC, rotated phone clips and audio. Scrub, detach, fullscreen and unplug a display on each OS.
3. X4 spike. Inspect a real 8K file and LRV, validate seams, orientation, stabilisation, level horizon and frame alignment on Windows. Transfer just spherical proxies to M4 and animate the camera.
4. Timeline and proxies. Verify trims, linked audio, insert/overwrite, ripple, locks and snapping, restart an interrupted cache job, relink originals after moving volumes.
5. Playback, mix and render. Compare impulses and frame counters after seeks, rate changes, overlaps and long renders. Check alpha, titles, stacked adjustments, animated grades, scopes, transitions, range export and missing-original refusal.
6. Narration and analysis. Measure loopback latency and retake placement, inspect transcript timestamps, waveform, beats, scenes, camera corrections and cache invalidation.
7. Agent workflow. Run the bikepacking scenario in section 27 including silent B-roll, subsequent commentary and batch reversal while the desktop stays open.
8. Release. Profile hour-scale libraries, battery, memory and thermal load on M4 and Windows GPU families. Package locally, run offline on clean hosts, verify every section 29 criterion and document outstanding exceptions.

Open decisions before release include the SDK grant, representative camera fixtures, acceptable cache size and target HDR/log workflows. Default to local SDR, 1080p30 and explicit full-quality export. None prevents starting the shared editor.
