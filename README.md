# AdoVinci Premature Devolve

AdoVinci is a desktop video editor for cutting footage, mixing sound and reframing 360° video. It can prepare smaller copies of your footage for smoother editing, transcribe dialogue locally and export from the originals. You can edit in the desktop app or automate edits through the [local JSON API](docs/API.md).

**Early preview.** Keep independent backups of your footage and projects. Open only projects and media you trust. See [known limitations](docs/STATUS.md) before relying on it for a deadline.

| Platform | Status |
| --- | --- |
| Windows x64 | Primary development platform. See the setup below. |
| macOS on Apple Silicon | **Untested.** Compilation, launch and export are unverified. See the [Mac setup guide](docs/MACOS.md) for the experimental build and feature gaps. |
| Intel Mac and Linux | No supported package. |

## Getting started on Windows

1. Install FFmpeg and FFprobe and add their folder to PATH. Use a build with libx264, libx265, drawtext, FreeType, v360 and zscale. Open a new PowerShell window and check that `ffmpeg -version` and `ffprobe -version` both work.
2. Check [Releases](https://github.com/OINK-Digital/adovinci-premature-devolve/releases) for a Windows x64 ZIP. If available, extract it to a writable folder and launch `adovinci.exe`. Keep the accompanying files together.
3. If there is no Windows package yet, follow the [source build instructions](#local-development-and-packaging). GitHub's **Download ZIP** contains source code only.
4. For optional webcam and screen recording, follow [Recording Studio setup](#recording-studio-setup). To locate a take, see [Where recordings are saved](#where-recordings-are-saved).

**Want help editing?** Follow the [illustrated guide to your first editing brief](docs/AGENT-GUIDE.md). It shows where to type, why you copy the brief and how to ask for feedback without saving changes.

## Licence and contributions

You can use AdoVinci free of charge, including for paid editing and monetised videos. You can inspect the source and make private changes. The [source-available licence](LICENSE) prohibits resale, rebranding and unauthorised redistribution. Share the official link with others. [Third-party terms](docs/THIRD_PARTY.md) apply separately.

Development is independently managed. We do not accept pull requests, issue reports or feature requests. There is no support commitment.

[Editing guide](docs/EDITORIAL.md) · [Roadmap](docs/PLAN.md) · [Design brief](docs/brief.md)

## First edit

On Windows, a console accompanies the desktop so the same executable can serve local JSON requests. Leave FFmpeg and FFprobe on PATH. No account or paid AI service is required for basic editing.

1. Create a project in its own folder. Choose resolution and frame rate under Project before adding clips. The default is 1080p30.
2. Import files or folders using Media or drag them into the workspace. Select an item for metadata, bin, tags, analysis, proxies and clock correction. Double-click for source preview. Sequence returns to the timeline.
3. Drag onto a track or select a lane and use Add. Place permits overlap, insert opens a gap, overwrite replaces the covered interval and append uses the track end. Picture and sound are linked by default. Choose **Silent drop** for silent B-roll.
4. Select a clip for timing, transitions, effects and keyframes. Position uses fractions of frame size. Click a diamond to add a key at the playhead. Expand the list for timing and easing. Right-click a property name to copy, paste or reset keys. Overlap the next clip with a fade-in for a dissolve. Use corresponding fades on overlapping audio clips.
5. Default video order is V1, V2, FX, T1 from bottom to top. Place adjustment clips on FX and titles on T1. Add a grade in Effects and park the playhead inside the adjustment clip. Click the **eye** on the left of the FX track to compare. A crossed-out eye hides that track in the monitor and export. Audio headers have **M** for mute and **S** for solo. Multiple soloed tracks play together. Mute still applies to a soloed track. **Compact tracks** reduces row height without changing the saved project. Use Raise and Lower to reorder tracks. Select a spherical clip and drag the embedded picture to set orientation. Use yaw, pitch, roll and FOV keys for animated views.
6. Open the sliders icon above the picture and click **Smooth playback** to prepare lighter editing copies for visible video clips in the current sequence or source. The monitor shows which files are playing. Orange means an original is still in use while proxies are enabled. Hover for file paths. For originals only, turn off **Use available proxies** in **Settings > Playback**. Raw INSV requires a full spherical stitch in this mode. Detach opens an independent monitor. Move it to a second display and double-click for full screen. Escape returns to windowed mode. Turn off Detach to embed it again.
7. Voiceover lets you monitor a microphone and choose an audio track, countdown and latency. Stop and insert creates an independent WAV. Replace covers the recorded section while retaining older takes.
8. Choose an export location. The desktop editor locks editing while rendering and replaces an existing output only after a successful render. Project media is protected. Use H.264 or HEVC for MP4, ProRes for MOV, WAV for sound or PNG for one frame. Choose **Sequence** and **Match FPS** to inherit project settings. When the NVIDIA encoder initializes, the desktop editor defaults to NVIDIA GPU / H.264 with a 6 Mbps VBR target. Choose CPU / H.264 if hardware encoding fails. The preview resolution limits the long edge in either orientation and does not change export size. Final export ignores proxies unless preview use is explicitly selected.

### Recording Studio

Open **Record**, select a display or window, webcam and microphone, and click **Start preview**. Windows can also capture stereo sound from the default playback device. For a demonstration of AdoVinci itself, select the display containing the editor. Some hardware-accelerated or minimised windows can appear black with GDI capture.

- **Mic** has input gain, a dBFS meter, mute, compression, noise gate and limiter. Speak normally during **Calibrate mic** for four seconds. It sets the gain to aim for peaks around −9 dBFS. Headphone monitoring stops when the take begins. Gain and audio processing are recorded into the WAV. The clip inspector provides additional playback gain.
- **Presenter** places the camera over the screen. Drag it or resize with its corners. **Remove background** uses live recurrent video matting with Fast, Balanced and Detail modes. Adjust threshold, edge transition, shrink or grow, edge softness and smoothing. Lower threshold to retain more foreground.
- **Paint fixed areas** opens the uncropped camera. Protect keeps your shirt or microphone visible, Remove hides a patch and Erase restores AI decisions. Painted areas stay in camera coordinates even when you lean away. Turn off painting and the black-and-white mask to return to the layout. **Save layout** stores the framing and brush strokes. Disconnect before recalling it.
- **Record** returns to the normal editor for the countdown. Continue editing and playing the sequence. F9 starts or stops, F10 pauses or resumes and F11 shows or hides Studio during recording. Windows global shortcuts are listed while connected. Unavailable keys work only in the focused app.
- Stop, name the take and choose **Save to media library**. The sequence stays unchanged. Double-click the recording to preview it. Drag it to a video lane to place linked sources, or expand the arrow to select individual parts. Ctrl-click parts for a subset. Silent drop omits sound from video placements. Select a placed webcam clip and open **Paint and adjust mask** for reversible corrections. The recorded mask stays separate from the original webcam. There is no automatic second pass.
- Keep the project’s `.ado.data/Recordings` folder with the project. It contains the original room footage, audio and masks. **Keep files only** skips library registration. **Recover take** reopens a Studio folder with a layout and readable media. Recording uses 30 fps with a screen long edge up to 1920 pixels and a 1280 × 720 camera canvas.

On macOS, run `bash scripts/install-studio-macos.sh` from the checkout to install the Python packages and verified background removal model. See [Mac setup](docs/MACOS.md#recording-studio) for prerequisites and packaging.

Studio uses Python 3, NumPy, OpenCV and FFmpeg. Background removal uses [Robust Video Matting](https://github.com/PeterL1n/RobustVideoMatting) with `~/.adovinci/models/rvm_mobilenetv3_fp32.onnx` and ONNX Runtime. Windows checks `~/.adovinci/studio-dml` for DirectML before using the default runtime. The app does not fetch models automatically. On macOS 14 and later, the packaged app uses the system sharing picker for displays and AVFoundation for webcams. Window selection and desktop audio are Windows-only.

#### Where recordings are saved

In the media library, hover over the recording to see its path. Expand the arrow and hover over a component to identify its file. Resolve a relative path from the folder containing your `.ado` file.

For example, if you saved `Tutorial.ado` in Documents, open **Documents → Tutorial.ado.data → Recordings** in File Explorer or Finder. Sort by date modified to find the latest take. Each recording gets a unique folder. The name you give it in the library does not rename that folder.

```text
Tutorial.ado
Tutorial.ado.data/
  Recordings/
    Studio-<id>/
      layout.json
      Screen.mkv
      Webcam.mkv
      Mask.mkv
      Mic-<id>.wav
      Desktop-<id>.wav
```

Only enabled sources produce files. `Webcam.mkv` contains the full camera image, including the room. `Mask.mkv` stores the live transparency mask. Masks generated later in the inspector live under `Recordings/Masks`. Share an exported video if you want to keep the original room footage private.

For a take saved with **Keep files only**, open **Record → Recover take**, choose its `Studio-<id>` folder, then name it and save it to the library. Recovery needs readable media and `layout.json`. Keep the entire project data folder together when moving or backing up your project.

#### Recording Studio setup

On Windows, use FFmpeg with DirectShow and GDI capture. The editor runs the worker with `python -I`. Use a Python environment where the following imports succeed in isolated mode.

```powershell
python -I -c "import cv2, numpy"
ffmpeg -hide_banner -devices
```

If the imports fail, install NumPy and OpenCV in the Python environment the editor uses. For example, run `python -m pip install numpy opencv-python-headless` in a writable environment without another OpenCV package. For background removal, install `onnxruntime` in the same environment or install `onnxruntime-directml` in the dedicated Windows directory with `python -m pip install --target "$HOME/.adovinci/studio-dml" onnxruntime-directml`.

Download [the MobileNetV3 FP32 model](https://github.com/PeterL1n/RobustVideoMatting/releases/download/v1.0.0/rvm_mobilenetv3_fp32.onnx) into `%USERPROFILE%\.adovinci\models\`. The [Mac setup guide](docs/MACOS.md#recording-studio) includes the same model's checksum. Existing recordings with a saved mask can play without running the model again.

### Playback and cache

Open **Settings** in the top bar. **Playback** opens first and saves your preferences on this computer. With a project open, use **Settings > Project** for project dimensions, import options and proxy generation.

The quality menu next to **SOURCE** or **PROGRAM** applies to the library, timeline, scrubbing and detached monitor. **Full** uses originals at the source or sequence dimensions. **Reduced** (75%), **Half**, **Quarter** and **Eighth** scale each dimension and respect your proxy preference. Fixed sizes set the long edge in pixels. Full can require substantially more memory and processing time.

**Smooth playback** queues missing proxies starting at the playhead, then covers earlier clips. Leave playback stopped while they process. Check **Jobs** for progress or errors. The preset selects a 320 px preview, uses available proxies, reads up to eight seconds ahead and aims to buffer three seconds before starting. After each audio underrun the player waits for one more block before resuming, up to the read-ahead limit. These choices leave export quality unchanged.

**Read ahead** controls how much playback prepares while running. **Start and refill** trades a longer wait for more protection against short slowdowns. Defaults are four seconds ahead, one second to start and a 384 MiB frame cache. The player prepares whole blocks. Preview resolution, speed and memory limit the actual buffer. Check **Playback status** for buffered seconds, cache use and refills. Parallel decoding defaults on with eight or more available logical processors. **Reduce background CPU** in the Project tab uses one decoder and caps the frame cache at 96 MiB.

Playback evicts least recently used frames automatically. **Clear playback RAM** pauses and releases cached blocks. The limit applies to cached frames and audio, not the entire application or decoder processes. Playback uses temporary working files and keeps no persistent disk cache. **Clear superseded proxies** is separate and only removes verified old generated proxies. Older revisions may need to regenerate those proxies.

### Bitrate and file size

Choose **VBR** to set a target in Mbps and adjust the maximum bitrate. NVIDIA also offers **CBR** for a constant bitrate target. Adjust the video slider, type a value or pick a quick target. The estimate uses the selected duration and the combined video and AAC rates. The peak does not set the average. Container overhead and encoder behaviour can change the final size.

The desktop editor defaults to a 6 Mbps VBR target. The **VBR 6 Mbps** shortcut restores that target on NVIDIA and CPU encoders and sets the maximum to 9 Mbps. Size estimates are calculated immediately without rendering. Quality mode, ProRes and PNG have no fixed target. WAV size uses the audio sample count.

### Check sound before export

In **Export**, choose the entire sequence or set an in/out range. Open **Check audio levels**. **Measure audio range** checks the stereo mix before encoding. Review each channel’s peak and RMS. Select the timecode to jump to the first sample at or above full scale. Lower clip or track gain as needed and measure again. A report becomes stale if the project revision, range, sample rate or proxy setting changes.

Audio follows clip speed and direction. By default changing speed changes pitch too, including for retimed clips from earlier builds. Select the audio clip and enable **Preserve pitch at changed speed** to stretch speech or music instead. Stretching may move short sounds by tens of milliseconds. Leave it off for tight sync.

Exports mix audio into temporary 24-bit stereo WAV files independently of video processing. Allow roughly 1.04 GB per hour of 48 kHz audio in addition to the video intermediates and final output. Projects with existing proxies, analysis or transcripts made before the audio timing update may need those regenerated if their camera streams start at different times.

## Timeline editing

Click a clip or track name to choose the highlighted **TARGET**. Edits include linked partners by default. Shift-click or drag a box from empty space to select several clips. Shift adds to the selection. A ripple closes each selected interval once per affected lane. Closing a gap follows the next linked clip. Locked lanes and conflicting material can block edits. Red frame offsets flag possible sync issues. Select the audio and use the inspector to resync if appropriate.

Drag the fixed ruler to scrub. Toggle **Scrub audio** for short snippets in either direction. Hover over the control for frame and cache statistics. Release to seek the exact frame. Drag the overview bar above it to pan horizontally. Use **Fit** to see the sequence. Drag either end of a clip to shorten it or reveal available source material. The adjacent clip limits extension. Drag the middle to move a clip. Watch the outlined destination before releasing. Mint indicates a compatible lane and orange indicates an unavailable lane. Hold Alt while starting the drag to isolate one clip or Shift to bypass snapping. Escape cancels a clip drag. Imported clips use the placement mode in the media panel. Existing clips can overlap for transitions.

The audio display uses positive and negative peaks every 2.5 ms, with quiet details enlarged for visibility. The editor generates missing waveform data in the background. For more room, select the track name and raise **Height** in the inspector.

| Keys | Action |
| --- | --- |
| Space, J / K / L | Play or pause, shuttle back / stop / forward |
| Left / Right, Shift + arrow | Step 1 or 10 frames |
| Home / End | Start or last frame |
| I / O, M | Mark a range, add marker |
| Ctrl K or B | Split the target and its linked partners at the playhead |
| Ctrl L (Cmd L on Mac) | Link selected clips at their current offsets or unlink a pair |
| Q / W | Remove from the previous edit to the playhead / playhead to the next edit, closing the gap |
| Up / Down | Jump to the previous / next edit on this track |
| + / − | Zoom in / out near the playhead |
| Delete / Shift Delete | Leave a gap / close the gap on affected tracks. Shift Delete inside a gap with no selection closes that gap. |
| Shift click, Ctrl G / Shift Ctrl G | Multi-select, group / ungroup |
| Ctrl X / C / V / D | Cut on target / copy / paste / duplicate |
| S, F | Snap, detached full screen |
| Ctrl S / Z / Shift Z | Checkpoint / undo / redo |

Use Command for Ctrl on Mac. Editing text or opening a dialog suspends shortcuts.

## Local LUT library

Select a video clip and open **+ Add 3D LUT** in the inspector. Search by name or folder, or browse for a separate Cube file. **Replace LUT…** changes the table in place. Selected tables are copied to the project by content hash. Supply your own tables. On Windows, keep the **LUTs** folder with the executable when moving the app. On macOS, the library lives in `~/Library/Application Support/AdoVinci/LUTs`.

To add a collection, run `adovinci.exe install-luts "FOLDER"` and reopen the app. This indexes unpacked 3D Cube files and converts Panasonic 17-point VLT tables to Cube. Matching relative names update the library while existing project copies stay unchanged. Other entries remain available. The original folder is no longer required.

## Work with an editing agent

Click **Codex** between **Voiceover** and **Settings**. Write your request, tick **Review only** for feedback and click **Copy Codex brief**. Paste the whole brief into an agent chat that can run local commands and access the project. [See the steps with screenshots](docs/AGENT-GUIDE.md).

The button is labelled **Codex**, but the local API also works with other capable agents. For a reusable workflow, point the agent to the [editing skill](skills/adovinci-video-editing/SKILL.md). The [editorial guide](docs/EDITORIAL.md) covers footage searches, review and timeline edits.

The project stores notes. Local review clips accumulate in `Project.ado.data/reviews` and can contain private media. Keep the rest of the data folder intact, especially voice recordings.

## Travel and recovery

Edits save immediately. Trip.ado contains the current JSON project, Trip.ado.history holds previous revisions and undo stacks and Trip.ado.lock coordinates writers. History restores an older revision as a new edit. If a project fails to open, choose **Recover a copy**. If the main file is missing, choose **Recover from history folder** on the start screen and select Trip.ado.history. Recovery uses the newest valid snapshot and creates a new sibling project with fresh history. It leaves the original files untouched. Retain the old data directory because recovered references still point there. Regenerate analysis indexes for the new project as needed.

**Trip.ado.data includes original voice recordings.** Keep this directory with the project. For proxy travel bring active proxies, stills, LUTs, audio, history and recordings. Include externally referenced proxies. Leave large video originals and full-quality stitches at home. Preserve relative paths. Relink by filename and sampled fingerprint searches the project folder and its Media subfolder. Use Relink for other locations. Project → Clear superseded proxies removes old generated previews. Restoring an old revision may then require regenerating a proxy. Copy back with both editors closed and include new commentary.

### Prepare a proxy-only trip

1. Finish processing. Every motion clip in the library needs an attached or generated proxy. With the original project open, use **Project → Prepare travel folder** and choose a destination. The editor creates a unique AdoVinci-Travel folder containing Travel.ado, video proxies, original audio and stills, LUTs and cached analysis. Full video originals and full-resolution stitches stay on the desktop.
2. Move that entire folder to the other machine. Keep Proxy enabled. The offline status of full video originals is expected. Preserve Travel.ado.data/travel.json and the original desktop project. Changes to the desktop revision, including checkpoints, prevent automatic import.
3. Edit Travel.ado and record narration normally. If you import additional files on the road, put them inside the folder before importing so they remain available on return. Close the travel editor and bring the whole folder back.
4. Open the unchanged original desktop project. Use **Project → Import travel edits** and choose the returned Travel.ado. The editor reconnects known source paths, copies new media, preserves available index files and imports the timeline as one undoable revision. Keep both projects if a conflict is reported. The editor does not merge independent revisions.

**Processing controls** — Use Pause and Resume at the bottom. Playback and scrubbing take priority over preparation. The editor automatically saves edits and asks about unsaved work on close. Closing or switching projects saves the queue in the project data folder and stops processing. Reopening resumes unfinished jobs. Ordinary long proxies reuse verified 15-second segments, indexing reuses completed analysis blocks and speech reuses completed chunks. The current incomplete section can repeat. External stitching, exports and transfers can restart their current job.

## Insta360 and transcription

Drag the picture to look around a 360° shot and scroll up to zoom in or down to zoom out. This also works in the detached monitor. In **Program**, the top visible video at the playhead must be an unlocked 360° clip. Each drag or burst of scrolling pauses playback and saves one undoable edit. Animated controls update at the current frame. In **Source**, these changes only affect the temporary preview.

Import the VID recording. Keep LRV files alongside when available. The X4 stores both lenses in one VID. Older paired names are also recognised. A known stitched 2:1 proxy can use the same stem followed by .proxy.mp4. A raw LRV is only used for compatible projections.

For Windows calibration obtain the [Media SDK](https://www.insta360.com/sdk/apply), set INSTA360_SDK_CLI to the full MediaSDKTest path, keep the vendor DLLs beside it, restart the editor and select Rebuild. The adapter requests optical flow and FlowState. SDK compatibility and horizon levelling need verification. Attach sphere accepts an existing full-quality 2:1 stitch.

Without the SDK, Draft 360 attempts a geometric dual-fisheye projection. Expect orientation, seam and stabilisation errors. Final export requires a separate full-quality sphere. On Mac, edit a prepared proxy and reconnect the full sphere on Windows.

### Find spoken lines and cover them with B-roll
New imports with sound queue local transcription after media preparation when **Transcribe new recordings locally** is enabled. For an older project, open **Dialogue → Sources → Queue transcription** once. This queues missing or invalid transcripts and reuses existing proxies. Opening the project alone does not start a batch.

1. Install the optional local engine once. On Windows run `powershell -File .\scripts\install-transcription.ps1`. On macOS run `bash scripts/install-transcription-macos.sh` from the checkout with Homebrew available. Setup downloads [whisper.cpp](https://github.com/ggml-org/whisper.cpp/releases/tag/v1.9.2) and an [English model](https://huggingface.co/ggerganov/whisper.cpp/blob/main/ggml-base.en.bin). The Mac script uses the Homebrew version. Audio stays on the computer.
2. Choose **Dialogue → Sources** to search all recordings or **Timeline** to search audible edits. Queue transcription for missing recordings, or use **Transcribe** on one library item. Choose an audio track to isolate the narration. Refresh after an external transcription.
3. Search for a phrase. Select its timecode to jump to it. **Caption** adds editable titles for complete matches in one undo step. Check for overlapping lines and existing titles first. Captions are snapshots, so review them after changing the cut.
4. Select **B-roll** beside a timeline line. Enter descriptive tags or words, or leave it blank to browse available footage. Select a source time to preview the shot. **Add silent** inserts it on the chosen video track for the duration of the line. Use a track above the underlying picture. The original audio stays in place.

The engine reads up to five minutes at a time. It prefers nearby silence when analysis is available. The cache stores local timestamps and text alongside the project. Protect these files like the recordings, including in travel copies. Use `WHISPER_CLI`, `WHISPER_MODEL` and `WHISPER_LANGUAGE` to override the executable, model and language. Use a multilingual model for languages other than English and request a fresh transcription after switching.

Developers can run `powershell -File .\scripts\test-speech.ps1` on Windows to exercise the speech backend using synthetic narration.

## Local development and packaging

Install stable Rust via rustup. Supply FFmpeg and FFprobe with libx264, libx265, drawtext, freetype, v360 and zscale. Desktop and CLI both use external binaries. Keep versions consistent across machines. Cargo.lock pins Rust dependencies. No hosted CI is required.

Windows needs MSVC C++ Build Tools and a Windows SDK. From PowerShell use `cargo run --locked` for development or `.\scripts\package-windows.ps1` for a local package.

For the untested Apple Silicon target, follow the [macOS guide](docs/MACOS.md).

Both scripts write to dist. External tools, models and vendor binaries are separate. See the [distribution checklist](docs/THIRD_PARTY.md) before publishing binaries. Backend tests use `cargo test --lib --locked` and local FFmpeg.
