# Development build 0.1.0

**macOS is untested.** The [Apple Silicon guide](MACOS.md) lists build requirements and remaining checks. The evidence below records the Windows milestone of 14 December 2026. It does not verify later changes.

This is a Windows development milestone. It does not establish all release criteria in the [brief](brief.md). The repository includes a cross-platform design and local packaging scripts. No frontend, interaction, visual, browser or upload tests were run.

## Recording Studio and playback update

The Windows x64 release compiled and the portable executable matched its SHA-256 hash. A synthetic 30-second recording with a pause produced 900 frames each for the screen, webcam and mask. The worker closed about 0.25 seconds after Stop in that run. This timing excludes the library save step. A separate synthetic project kept an empty sequence until placement, then produced four linked clips. Masked, trimmed and unmasked exports succeeded, including proxy preview and a Travel round trip with the mask.

Live webcam edges, microphone levels, long-session sync, shortcut behaviour and playback under load still need hands-on verification. See [Recording Studio](../README.md#recording-studio) and [Playback and cache](../README.md#playback-and-cache) for setup and controls.

## Acceptance evidence

| Brief §29 | Current evidence | Remaining verification or work |
| --- | --- | --- |
| Native Windows and Apple Silicon | Windows x64 MSVC release executable and local zip built | Launch on Windows, compile and run on Apple Silicon |
| Local compilation | Cargo.lock and scripts/package-windows.ps1, scripts/package-macos.sh | Clean-machine Mac build, signing, FFmpeg capabilities and permissions |
| Transfer between platforms | Synthetic Windows travel test packs and moves a folder, edits camera keys, brings back new WAV and analysis, disconnects travel media and renders with desktop sources. Separate test rejects conflicting desktop edits. | Physical Windows to Mac round trip with an external drive |
| Original protection | Backend WAV test rejects overwrite and compares bytes, cache test excludes active media | Simulate interruptions and changes to external storage. Fingerprints sample three regions and file size. |
| Responsive editing | Separate workers for scanning, proxies and rendering. Bounded playback chunks and automatic frame eviction. | Profile large libraries and 8K projects. Uncached seeks still launch FFmpeg. The playback cache defaults to 384 MiB and caps at 96 MiB in reduced CPU mode. In-flight frames, scrub buffers and textures use additional memory. |
| High-resolution proxy editing | Backend proxy creation and export on a small synthetic MP4 | Measure actual DJI/X4 throughput, battery and memory on both machines |
| Proxy-only and reconnect | Backend checks proxy-only output, missing-original refusal, reconnection, return undo and redo | Verify an actual away-and-back session. The output pipe pause, resume and cancellation test passed. A synthetic interrupted proxy reused a verified segment and both analysis blocks. Verify closing and reopening in the desktop app. |
| Native Insta360 | INSV recognition, two-lens synthetic stream projection, LRV lookup, external SDK adapter | Obtain approved MediaSDKTest, test X4 including 8K, verify calibration, metadata, seam quality, horizon and FlowState. Draft projection lacks gyro processing. |
| Editable spherical framing | A seek into an animated clip checked the first yaw command, FFmpeg command replies and a muxed synthetic clip | Compare camera directions, smoothness and time alignment on actual recordings |
| Multitrack audio and video | Synthetic container with video, audio, adjustment and title. WAV delay test. | Review simultaneous tracks, playback, transitions and controls |
| Adjustment order | Ordered graph splits lower composite and reapplies effects before higher tracks | Visual checks of stacked grades, alpha and titles |
| Audio synchronisation | All 15 markers in an eight-minute 30000/1001 fps export at 44.1 kHz landed on their exact samples. A 92.2922 s range exported to 2,215 frames at 24 fps with the AAC marker within 1 ms. Four synthetic speed and reverse cases measured within 0.2 ms in varispeed mode. A 400 ms camera offset survived three seeks with originals and proxies. | Measure hardware latency, discontinuities, long variable-rate camera recordings, time stretching and effects across audio block boundaries |
| Narration | CPAL capture to independent WAV, monitoring, preroll and placement logic | Microphone permission, device selection, retakes and loopback calibration on real hardware |
| Monitor configurations | Separate egui viewport, position persistence and display enumeration | Verify mixed DPI, unplug, fullscreen, closing and restoring |
| Recovery | Atomic saves, restore, undo and redo. Corrupt and missing project tests verified recovery skips invalid snapshots and preserves source references. | Abrupt shutdown and recovery on both filesystems. History currently grows without a retention limit. |
| Structured control | Rust API and documented JSON-lines client in main.rs and agent.rs | Exercise external process protocol during manual editing |
| Large batches | 150 operations validate, apply and undo as one. Two concurrent writers produce one winner. | Run a large real mixed-media draft while the desktop is open |
| Manual revisions | All changes use same edit operations and version history | Review external edits and undo in the UI |
| Reusable analysis | Windows whisper.cpp and base.en recognised a synthetic sentence, reused its cache and placed an undoable caption on frames [115, 197). Synthetic cutaways preserved the original tracks and blocked repeated ranges. | Real speech, scene accuracy, multi-hour recordings, manual caption review, Apple Silicon setup |
| Original-quality export | Synthetic original MP4, WAV, proxy-only fallback with explicit permission | Validate production codecs, quality, hardware encoders, HDR, colour and long renders |
| Offline | No cloud client, external local FFmpeg and optional local whisper.cpp | Verify an offline clean installation with local tools |

## Timeline and review workflow

Backend cases cover one-track extraction across linked and grouped media, a locked neighbour, undo, split, gap closure, forward and reverse edge bounds, and rebuilding a detailed waveform cache. A synthetic audio fixture verified the sound onset in a proposed MP4 and confirmed that the project remained unchanged. Separate tests cover observation search, review coverage, spherical view retention, undo and stale revisions. Ruler placement, drag behaviour, dark theme, shortcuts and Codex inspection of real footage still need hands-on review.

## Other constraints

* Core rendering is SDR. The conversion path recognises explicitly tagged BT.2020 PQ and HLG sources with zscale and tonemap. Grade stages use higher precision where supported. Some FFmpeg filters and compositing reduce precision. There is no calibrated end-to-end HDR workflow. Use a suitable input LUT for camera log.
* Transform, crop, typography, orientation, pan, volume, EQ and effect keyframes use frame expressions or timed commands. A non-visual null-output FFmpeg test checks command acceptance following a seek. Animated crop uses a fixed-size perspective mapping and aspect correction. Review appearance and interpolation on real clips, especially variable-resolution or rotated sources. Crossfades require overlap. Some transition and effect combinations require further validation.
* Audio checks detected 4,800 full-scale samples on the overloaded channel of a synthetic mix. A 960 Hz marker retained pitch in the optional stretch mode. This mode moved the onset of a half-speed fixture by about 61 ms. The range report and sampled picture measurements still need desktop and real-footage review.
* Playback uses bounded cached blocks and temporary raw chunks and a CPAL sample clock. It may buffer under load. Encoded exports use temporary segments and need additional free space. Hardware encoding is selectable, with manual software fallback. No GPU-specific profiling has been performed.
* Timestamp offsets, predecessor constraints, tags, transcript data, frame requests and batch operations are available to an external agent. Camera identification depends on metadata. Onsets, scene cuts and reference grading are heuristic estimates. There is no built-in semantic search model, automatic subject tracking or stand-alone AI director.
* See [Insta360's recording layout](https://onlinemanual.insta360.com/onex/en-us/operating-tutorials/storage/fileformat) and [desktop SDK details](https://github.com/Insta360Develop/Insta360-Developer_Docs/blob/main/docs/en/sdk/x-ace-go/desktop/media.md). Public SDK redistribution is unresolved. The current movie exporter produces rectilinear output. Full spherical delivery still needs projection tagging and validation in a spherical player.
* No user footage, microphone input, vendor binaries or model weights are included. The editor has not yet been exercised through the complete §27 journey.

Linked ripple, gap closure, locking, undo, sync offsets, scrub audio, queue restoration and proxy-only transcription have backend coverage. Verify pointer behaviour, monitor latency, sound during scrubbing and close prompts in the desktop app.
