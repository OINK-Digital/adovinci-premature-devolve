# Monitor playback

## Experimental branch

There are two independent switches in **Settings → Playback**. Both default
to on when their libraries are available. Selecting **Full** in the monitor
uses original media. Switching both off restores the standard preview path.

* **Direct media playback with libmpv** handles forward playback of an ordinary
  unedited library video. It opens the selected file, controls audio and timing,
  and renders to an OpenGL texture owned by the monitor. Look for **Original · mpv**
  or **Proxy · mpv**. Hover to see the decoder reported by mpv. Its audio does
  not pass through the sequence meter. On pause or scrub the editor resolves the
  timeline frame, so scaling and tone mapping can change on the handoff. Scopes,
  reverse playback, grouped takes and spherical clips use the editor path.
* **Native FFmpeg timeline and libplacebo scaling** uses a dynamically loaded
  module built from native/video.cpp. The editor supplies the same filter graph
  to libavfilter for preview and experimental export. Each bounded run has one
  decoder per input, up to eight inputs, with a shared hardware device where
  available. Hover the source badge for the selected path. Eligible SDR
  downscales use libplacebo through FFmpeg. At full size there may be no scaling.
  Compositing, masks and grading still use existing FFmpeg filters. The decoder
  can transfer surfaces back to RAM before filtering. Timeline frames still
  use the RGB cache and audio is still mixed through the FFmpeg command.
* **Export → Advanced settings → Experimental native video renderer** is off
  by default. Compatible video sections use native decoding and filtering, then
  pass raw YUV through a pipe to the existing encoder. Audio, final muxing and
  publication stay unchanged. Failed sections retry at a separate temporary
  path using the standard renderer. Completion reports section counts. A failed
  preview run retries from the first unpublished block. Stills, masked video,
  reverse clips and unsupported graphs keep the compatibility path.

For a comparison, use the same clip and monitor size, first in Source with
Full, then in Program at Half. Compare motion, seek response, audio drift and
CPU/GPU load with each switch on and off. Check a short experimental export
against a standard export for cut positions, duration, grades and overlay
alignment. No performance or image-parity results are assumed.

### Runtime

On Windows the script scripts/native-windows.ps1 stages checksum-pinned
libraries and compiles the x64 module with Visual Studio C++ tools. The local
preview uses the contents of target/native/runtime under dist/AdoVinci/native.
The system FFmpeg and FFprobe remain required. The normal distribution archive
does not bundle these experimental binaries. Set ADOVINCI_CPU_PREVIEW=1 before
launch to disable both native preview paths.

On Apple Silicon, install the Homebrew mpv and ffmpeg-full formulae before
building the experimental Mac package. The app looks for libmpv.2.dylib in
Contents/Frameworks or Homebrew. The packaging script builds the renderer
against ffmpeg-full when its headers are present. This is a development setup
with external dependencies. Verify VideoToolbox, OpenGL and the installed Vulkan
implementation on Mac hardware before relying on it.

## Standard preview architecture

The monitor previously launched one FFmpeg process per RGB cache block. Each
process sought each active input, decoded from a keyframe, ran the complete
filter graph and wrote an audio file. Playback waited for process exit before
receiving any frames. At 1280 × 720 a 32 MiB RGB block holds 12 frames. At
60 fps that meant five process launches and potentially five seeks per layer
per second. The export hardware decode switch did not enable monitor decoding.

Forward playback now groups adjacent misses into runs of roughly three
seconds, capped at 12 blocks. Each lane publishes blocks in order through a
bounded channel. The first seek block is separate. Cached blocks, clip boundaries
and reverse footage limit grouping. Audio is mixed once per run through a
separate pipe and split at absolute sample boundaries. The player reads scopes
directly from the displayed cache block. This retains one block while paused.
Short filter graphs use command arguments. FFmpeg error capture, long graphs,
animation commands, masks and other effect assets can still use temporary files.

## Device selection

Hover over the monitor input label for each source path and decoding policy.
A named backend means FFmpeg was asked to decode and resize on that device.
Auto allows FFmpeg to select software or hardware. CPU means explicit software
decoding. Set ADOVINCI_CPU_PREVIEW=1 before launching for a software comparison.

Eligible originals are progressive, matching-aspect, uncropped SDR 4:2:0
H.264, HEVC, AV1 or VP9 inputs without source rotation, masks or spherical
projection. CUDA, Quick Sync, VAAPI and VideoToolbox scalers are conditional on
the FFmpeg build and device. At 3840 × 2160 to 1280 × 720, the downloaded
NV12 surface is 1/9 the size of the original surface, excluding padding.
This is a size calculation, not a performance measurement. Scaler kernels
and chroma rounding can differ between drivers and software.

On device failure playback retries from the first unpublished block. Failed
scalers are skipped for the session. Generic auto decoding and finally CPU
decoding remain available. Proxies use the existing source resolution rules.
Export and offline analysis continue using their own render entry points.

## wgpu assessment

The desktop uses eframe with Glow. A wgpu renderer could sample YUV planes,
apply transform and scale in a render pass, implement colour matrices or LUTs
in WGSL and composite layers into an offscreen texture. egui-wgpu can display
that texture via register_native_texture. The existing FFmpeg subprocess sends
already composited RGB bytes, with no shared device handles or synchronization
primitives. A renderer swap alone would still require a host upload and would
provide no access to the individual layers.

For a GPU compositor, first introduce an in-process decoder or platform
surface sharing with explicit lifetime and fence management. Map the decode
and render devices to the same adapter. Keep a software graph for unsupported
filters and compare output for colour range, transfer functions, alpha,
transitions, animation timing, text, masks and HDR before enabling a new
compositor. Today those operations remain in the existing FFmpeg graph.

References include the [FFmpeg hardware options](https://ffmpeg.org/ffmpeg.html),
[filter reference](https://ffmpeg.org/ffmpeg-filters.html) and
[egui-wgpu renderer API](https://docs.rs/egui-wgpu/latest/egui_wgpu/struct.Renderer.html).
