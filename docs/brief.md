# AdoVinci Premature Devolve
## Functional Specification and Development Brief

## 1. Project Overview

AdoVinci Premature Devolve is a lightweight, cross-platform, non-linear video editor designed for both manual and AI-assisted video editing.

The application should provide a streamlined editing experience inspired by Adobe Premiere Pro, with a deliberately limited feature set, excellent performance and comprehensive programmatic control.

The primary use case is editing travel, bikepacking, adventure, lifestyle and commentary-based videos using footage from multiple cameras, including traditional and 360-degree cameras.

The application should be equally capable of supporting a human editor and an AI agent such as Codex operating independently or collaboratively.

The objective is to create a practical, performant video editor that contains the functionality required for this particular workflow without introducing unnecessary complexity.

## 2. Development Principles

- Rust is the preferred primary development language.
- Support Windows and macOS from the outset.
- Maintain a single shared codebase wherever practical.
- Prioritise performance, stability and responsiveness.
- Keep the application lightweight and focused.
- Support hardware acceleration wherever available.
- Prefer established libraries over reinventing existing technology.
- C and C++ dependencies are acceptable where advantageous.
- All editing operations must be non-destructive.
- Manual and programmatic editing must operate on the same project state.
- Avoid unnecessary abstractions and speculative functionality.
- Avoid dependencies on paid cloud infrastructure.
- Support local compilation, testing and distribution.
- The application must remain fully functional without an AI connection.

This is a functional specification. Determine the most appropriate architecture, libraries, frameworks, storage formats and implementation strategies based on the requirements.

Do not assume that a particular technical solution is mandatory unless explicitly stated.

## 3. Supported Platforms

### Windows

- Native 64-bit Windows application.
- Support common NVIDIA, AMD and Intel graphics hardware.
- Hardware-accelerated video processing where supported.

### macOS

- Native Apple Silicon application.
- Target modern MacBook Air hardware, including the M4.
- Utilise available Apple hardware acceleration.
- Account for unified memory, battery consumption and sustained thermal limitations.

### Development and distribution

The repository will be shared between development machines.

Both platforms must support local compilation and packaging without requiring GitHub Actions, hosted build services or paid CI infrastructure.

Provide straightforward build scripts and documentation for each platform.

Cross-platform compatibility must be considered throughout development rather than introduced as a subsequent porting exercise.

## 4. User Interface

The interface should take inspiration from the straightforward, track-based editing workflow of Adobe Premiere Pro.

Use a modern, clean, dark interface with a strong emphasis on efficient use of screen space.

### Primary workspace

The main application window should contain:

- Media library.
- Effects library.
- Selected clip properties and effect controls.
- Multitrack timeline.
- Playback and transport controls.
- Access to project and export settings.

Use a sensible, predetermined workspace layout.

A comprehensive docking system, custom workspace designer and multiple specialised editing workspaces are unnecessary.

### Video preview

The video preview must support:

- Embedded playback within the main application window.
- Detaching into an independent window.
- Full-screen playback on a secondary monitor.
- Remembering its previous position and display.
- Automatically recovering when a previously connected monitor is unavailable.

The preferred desktop configuration is to display all editing controls on the primary monitor and video playback on a dedicated secondary monitor.

The application must also remain comfortable to use on a single laptop display.

### General usability

- Familiar video editing keyboard shortcuts.
- Drag-and-drop interactions.
- Responsive timeline navigation.
- Context-sensitive controls.
- Clear visual feedback.
- Undo and redo.
- Keyboard-based editing wherever practical.

## 5. Project Management

Support creating, opening, saving and managing video editing projects.

Projects must retain:

- Media references.
- Timeline structure.
- Clip positions and durations.
- Source in and out points.
- Effects and adjustments.
- Keyframes.
- Audio settings.
- Colour grading.
- Text and image overlays.
- 360-degree reframing information.
- Relevant media analysis and indexing information.
- Project-specific settings.

### Project portability

Projects must be portable between Windows and macOS.

Support:

- Relative media references where appropriate.
- Automatic media relinking.
- Manual identification of missing media.
- Moving projects between computers.
- External storage devices.
- Proxy-only editing.
- Reconnecting original media for final export.
- Preservation of editing decisions regardless of platform.

A user should be able to prepare a project on a Windows desktop, transfer it to a MacBook with only its proxies, edit it while travelling and return it to the desktop for full-resolution export.

### Project protection

- Automatic saving.
- Crash recovery.
- Project backups or recoverable versions.
- Protection against accidental source media modification.
- Reliable recovery from interrupted operations.

## 6. Media Library

Support importing individual files, multiple files and entire directories.

### Media types

- Standard video files.
- Audio files.
- Still images.
- Transparent image assets.
- Insta360 footage.
- Proxy media.

Prioritise common contemporary recording and delivery formats, including MP4, MOV, H.264, H.265/HEVC, WAV, MP3, AAC, PNG and JPEG.

### Media library functionality

- Thumbnail and list views.
- Video preview and scrubbing.
- Audio waveform generation.
- Media metadata.
- Search and filtering.
- Folders, bins or equivalent organisation.
- Sorting by recording date, duration, camera and filename.
- Identification of duplicate media.
- Identification of unavailable media.
- Clear proxy and processing status.
- Marking favourites and rejected footage.

Background media processing must not prevent the user from continuing to edit.

## 7. Camera Compatibility

The primary cameras currently used are:

- DJI Osmo Pocket 3.
- Insta360 X4.

The application must also accommodate footage from other conventional cameras, smartphones and screen recordings.

Support mixed media resolutions, orientations, aspect ratios, frame rates and recording formats within a single project.

Respect source colour information and recording metadata wherever available.

## 8. Native Insta360 Support

Native Insta360 X4 support is a core requirement.

The objective is to eliminate the need to prepare or reframe footage manually in Insta360 Studio before importing it into the editor.

### Import and processing

Support:

- Direct import of original `.insv` files.
- Recognition of Insta360 X4 media.
- Understanding the camera's dual-lens recording structure.
- Panorama stitching.
- Camera stabilisation.
- Horizon levelling.
- Preservation of relevant camera metadata.
- High-resolution source footage, including 8K recordings.

### Reframing

Provide interactive control over the virtual camera within the preview.

Support:

- Horizontal rotation.
- Vertical rotation.
- Roll.
- Field of view.
- Zoom.
- Perspective adjustment.
- Keyframed camera movement.
- Smooth interpolation between camera positions.
- Reframing after the footage has been added to the timeline.

Reframing must remain editable throughout the project.

The original spherical footage must remain available so that alternative viewing directions can be selected at any time.

### Insta360 proxies

Support both existing and future media collections.

Existing footage may contain only original `.insv` files.

Future footage may include camera-generated `.lrv` proxy files.

The application should:

- Automatically associate compatible proxy files with their originals.
- Reuse camera-generated proxies where suitable.
- Generate its own proxies when necessary.
- Preserve spherical editing capabilities when using proxies.
- Avoid requiring the user to retain camera-generated proxies.
- Use the original recording for final-quality rendering.

### Cross-platform considerations

Investigate the official Insta360 Media SDK and alternative processing options.

The official desktop SDK currently documents Windows and Linux support. Native macOS processing requires early investigation.

Determine the feasibility of equivalent native functionality across both platforms, including any licensing or distribution restrictions.

If full native processing is unavailable on macOS, the application must still support editing previously prepared spherical proxies and preserving all reframing decisions for subsequent rendering on Windows.

Treat this as an early technical feasibility milestone.

## 9. Timeline Editing

Provide a conventional, track-based, non-linear editing timeline.

### Track types

- Video tracks.
- Audio tracks.
- Text and graphic overlays.
- Adjustment layers.

### Core editing operations

- Insert.
- Append.
- Overwrite.
- Split.
- Trim.
- Delete.
- Ripple delete.
- Move.
- Duplicate.
- Copy and paste.
- Multi-select.
- Group and ungroup.
- Link and unlink audio and video.
- Adjust playback speed.
- Reverse playback.
- Freeze frame.
- Enable and disable clips.
- Move clips between tracks.

### Timeline functionality

- Multiple simultaneous video and audio tracks.
- Timeline zoom and scrolling.
- Frame-accurate navigation.
- Playhead positioning.
- Snapping.
- In and out points.
- Timeline markers.
- Audio waveform display.
- Video thumbnails.
- Track locking.
- Track visibility.
- Audio mute and solo.
- Adjustable track heights.
- Accurate synchronisation of audio and video.
- Support for overlapping media.

Video tracks should composite according to their stacking order.

The timeline must remain responsive when working with large media libraries and long projects.

## 10. Playback and Preview

Provide responsive playback throughout the editing process.

Support:

- Play and pause.
- Frame-by-frame navigation.
- Forward and reverse navigation.
- Variable playback speeds.
- Timeline scrubbing.
- Looping a selected range.
- Full-screen playback.
- Playback quality selection.
- Proxy and original media switching.
- Previewing applied effects and adjustments.

Maintain accurate audio synchronisation during playback.

Where hardware limitations prevent full-quality real-time playback, prioritise smooth interaction and provide appropriate reduced-quality preview options.

Preview quality must remain independent of final export quality.

## 11. Proxy Management and Performance

Proxy management is a fundamental feature of the application.

The editor must be capable of handling high-resolution recordings, including 4K and 8K footage, on both desktop and laptop hardware.

### Proxy functionality

- Automatic proxy generation.
- Manual proxy generation.
- Configurable proxy resolution and quality.
- Automatic association with original media.
- Background generation.
- Pause and resume processing.
- Persistent proxy caching.
- Proxy regeneration.
- Proxy-only editing.
- Automatic switching between proxies and originals where appropriate.
- Removal of unnecessary cached media.

Editing decisions must translate accurately between proxies and originals.

### Performance management

Prioritise:

- Smooth timeline scrubbing.
- Responsive user interaction.
- Efficient memory consumption.
- Hardware-accelerated media processing.
- Efficient frame caching.
- Background processing prioritisation.
- Avoidance of unnecessary decoding and rendering.
- Efficient handling of large projects.
- Reduced processing load when operating on battery power.

Background operations should yield resources to active playback and editing.

Avoid loading entire source recordings into memory unnecessarily.

## 12. Video Effects and Transformations

Provide a focused collection of frequently used video effects.

### Transformations

- Position.
- Scale.
- Rotation.
- Crop.
- Opacity.
- Anchor point.
- Horizontal and vertical flipping.
- Aspect ratio preservation.

### Basic effects

- Blur.
- Sharpening.
- Vignette.
- Basic stabilisation where practical.
- Common blending modes.

### Transitions

- Cross dissolve.
- Fade to black.
- Fade to white.
- Basic wipe and slide transitions.
- Adjustable transition duration.

Effects should be individually configurable, reorderable, removable and temporarily disabled.

Avoid unnecessary collections of novelty effects.

## 13. Keyframe Animation

Provide a consistent keyframe system across suitable editing properties.

This should include:

- Video transformations.
- Opacity.
- Effect parameters.
- Colour adjustments.
- Audio volume.
- Text and graphic positioning.
- 360-degree camera orientation and field of view.

Support:

- Adding and removing keyframes.
- Moving keyframes.
- Linear interpolation.
- Smooth interpolation.
- Ease-in and ease-out behaviour.
- Copying keyframes between compatible properties.

All keyframes must remain accessible through both the user interface and programmatic controls.

## 14. Adjustment Layers

Adjustment layers are a core feature of the editing workflow.

Allow users to place an adjustment layer above existing video tracks and apply effects or colour adjustments across the underlying footage.

Support:

- Adjustable start and end positions.
- Multiple stacked adjustment layers.
- Colour correction.
- Colour grading.
- LUTs.
- Video effects.
- Opacity.
- Keyframes.
- Independent enabling and disabling.
- Reusable adjustment configurations.

Adjustment layers should affect underlying footage without modifying individual source clips.

A common workflow would involve individual clip corrections followed by a consistent creative colour grade applied across an entire sequence.

Titles and graphics placed above the adjustment layer should remain unaffected.

## 15. Colour Correction and Grading

Provide accessible, high-quality colour correction and grading suitable for footage captured across multiple cameras.

### Basic correction

- Exposure.
- Brightness.
- Contrast.
- White balance.
- Temperature.
- Tint.
- Highlights.
- Shadows.
- Whites.
- Blacks.
- Saturation.
- Vibrance.

### Grading controls

- Lift, gamma and gain.
- Colour wheels.
- RGB curves.
- Individual colour channel adjustments.
- Hue, saturation and luminance adjustments.
- LUT import and application.
- Adjustable LUT intensity.
- Reusable grading presets.

### Colour management

- Support high-precision internal colour processing.
- Respect source colour spaces and transfer characteristics.
- Support common camera log profiles where practical.
- Provide appropriate conversion to standard output colour spaces.
- Minimise unnecessary clipping, banding and colour degradation.
- Maintain consistent colour between preview and export.

### Monitoring

Provide access to:

- Histogram.
- Waveform.
- RGB parade.
- Vectorscope.

### Automated colour correction

Support programmatic analysis and adjustment of colour characteristics.

The application should facilitate:

- Matching footage from different cameras.
- Consistent exposure across related shots.
- White balance correction.
- Reference-based colour matching.
- Applying a consistent creative grade across a sequence.

AI-generated adjustments must remain editable using the same controls available to the user.

A complex node-based grading environment is unnecessary.

## 16. Text and Graphic Overlays

Support adding and editing text directly within a project.

### Text properties

- Font selection.
- Font size.
- Weight and style.
- Colour.
- Alignment.
- Position.
- Opacity.
- Background.
- Outline.
- Shadow.
- Basic animation through keyframes.

### Graphic overlays

- Import image files.
- Preserve transparency.
- Resize and reposition.
- Animate supported properties.
- Control duration and stacking order.

Support common uses such as titles, lower thirds, location labels, annotations, subtitles and simple graphics.

An advanced motion graphics application is outside the intended scope.

## 17. Audio Editing and Mixing

Audio must be independently editable from video.

Support:

- Multiple audio tracks.
- Audio-only media.
- Linked and unlinked audio.
- Clip gain.
- Track volume.
- Panning.
- Mute and solo.
- Audio fades.
- Crossfades.
- Volume keyframes.
- Waveform visualisation.
- Audio level meters.
- Clipping indicators.
- Basic equalisation.
- Compression.
- Limiting.
- Normalisation.
- Background music ducking.

The application should support mixing dialogue, ambient sound, music, sound effects and recorded narration.

### Voiceover and overdubbing

Provide native audio recording directly into the timeline.

Support:

- Audio input device selection.
- Input level monitoring.
- Recording to a selected audio track.
- Recording from a specified playhead position.
- Playback of existing timeline media while recording.
- Configurable recording countdown.
- Accurate placement of recorded audio.
- Recording latency compensation.
- Retaking and replacing sections.
- Preserving recorded audio as independent project media.

Users must be able to record commentary while watching their edited footage without requiring external recording software.

## 18. Media Analysis and Indexing

The application should prepare imported media for efficient manual and AI-assisted editing.

Where practical, perform routine analysis locally and persist the results for reuse.

Potential analysis includes:

- Recording metadata extraction.
- Camera identification.
- Duration and resolution.
- Recording timestamps.
- Scene and shot boundary detection.
- Representative frame extraction.
- Audio waveform analysis.
- Speech detection.
- Timestamped transcription.
- Silence detection.
- Audio level analysis.
- Music beat detection.
- Exposure and colour analysis.
- Camera movement assessment.
- Identification of potentially unusable footage.
- Identification of visually similar or duplicate material.

The application should distinguish between information extracted directly from media and information inferred through analysis.

Avoid repeating expensive analysis when the source media has not changed.

The resulting media index should be accessible to both the user interface and external AI agents.

## 19. Multi-Camera Chronological Reconstruction

The application must support footage recorded across multiple independent cameras.

Do not assume that camera clocks are synchronised.

Do not assume that cameras record simultaneously, capture matching locations or contain overlapping audio.

Existing media collections must be supported without requiring additional recordings or preparation at the time of filming.

### Typical recording scenario

A user may:

- Record an introduction at home using a DJI Pocket 3.
- Record the journey using an Insta360 X4.
- Stop recording while travelling.
- Record commentary at a destination using the Pocket 3.
- Resume recording on the Insta360.
- Record retrospective commentary at home several days later.

The application must accommodate irregular switching between cameras and substantial gaps between recordings.

### Ordering requirements

- Preserve reliable recording order within each camera's media collection.
- Extract original timestamps wherever available.
- Retain original filenames and sequence information.
- Support independent time corrections for each camera or recording session.
- Provide a unified chronological media view.
- Allow manual correction of recording order.
- Retain chronological adjustments between sessions.
- Support reference points that constrain the relative order of footage from different cameras.

Where information is available, AI may assist with reconstructing chronology using dialogue, scenery, activities, lighting and narrative context.

Overlapping recordings and matching audio may be used opportunistically but must never be required.

Uncertain chronological relationships should remain identifiable and correctable.

Recording chronology and final narrative order must remain independent concepts.

## 20. AI-Assisted Editing

AI-assisted editing is a primary design objective.

The application must provide a practical means for an external AI agent, particularly Codex, to inspect media, understand a project and perform editing operations without relying on graphical computer control.

AI integration should support everything from individual editing instructions to constructing an entire first draft.

### Example capabilities

- Review imported footage.
- Identify highlights.
- Identify unsuitable footage.
- Organise recordings.
- Reconstruct recording chronology where possible.
- Create an initial sequence.
- Remove unnecessary pauses and repeated dialogue.
- Select alternative takes.
- Assemble a coherent narrative.
- Insert contextual B-roll.
- Synchronise edits to music.
- Adjust audio levels.
- Apply colour correction.
- Generate adjustment layers.
- Create titles and captions.
- Reframe 360-degree footage.
- Generate and modify keyframes.
- Render previews.
- Revise existing edits.
- Export completed projects.

AI-assisted editing must produce standard editable timeline operations.

The user must retain complete control over the result.

## 21. Narrative and Contextual B-Roll Editing

The application must accommodate different approaches to recording commentary.

A project may contain:

- Commentary recorded during the original activity.
- Talking-head footage recorded before or after a trip.
- Retrospective narration.
- Voiceovers recorded directly into the editor.
- Natural sound sequences.
- Music-only sequences.
- A combination of all the above.

Do not assume that a project follows a single narration or recording style.

### Contextual B-roll

An AI agent should be able to use dialogue or narration as the narrative foundation of a sequence.

It should be able to search the entire media library for relevant visual footage and place it above the original video while preserving the underlying dialogue.

For example:

- Dialogue about leaving home may be accompanied by footage of setting off.
- Dialogue about a difficult climb may be accompanied by cycling footage.
- Commentary about a destination may be accompanied by landscape footage.
- Discussion of camping equipment may be accompanied by footage of setting up camp.

The application must enable the agent to:

- Identify the relevant dialogue timestamps.
- Locate candidate footage.
- Select appropriate source ranges.
- Overlay footage on higher video tracks.
- Preserve uninterrupted narration.
- Adjust or remove the overlay's original audio.
- Retain ambient sound where appropriate.
- Return to the original speaker naturally.
- Avoid unnecessary repetition of footage.

The AI should also be able to identify narrative gaps where additional commentary may be beneficial.

The user must be free to record additional commentary after reviewing an initial edit.

## 22. AI-Assisted 360-Degree Reframing

Programmatic editing must include full access to 360-degree reframing functionality.

An AI agent should be able to:

- Inspect different viewing directions within spherical footage.
- Select suitable camera orientations.
- Change the field of view.
- Create virtual camera movements.
- Animate transitions between viewing directions.
- Follow relevant subjects where supported.
- Reframe existing footage without generating a permanently flattened intermediate recording.

Example instruction:

"Keep the camera facing forward during the descent, rotate towards me when I start talking and gradually pan across the valley as I approach the lookout."

The resulting camera movements must remain editable as ordinary timeline keyframes.

## 23. Programmatic Control and Codex Integration

Comprehensive programmatic control is a fundamental application requirement.

Provide a documented, structured interface through which Codex or another authorised external application can interact with the editor.

Consider MCP, native APIs or another suitable mechanism.

Select an approach that minimises unnecessary communication, supports reliable automation and does not require simulated mouse or keyboard interaction.

### Required programmatic capabilities

#### Project management

- Create, open and save projects.
- Retrieve project information.
- Inspect project settings.
- Identify unsaved changes.
- Create recoverable project versions.

#### Media management

- Import media.
- List and search media.
- Retrieve metadata.
- Retrieve transcripts.
- Retrieve analysis results.
- Retrieve representative frames.
- Request specific media segments.
- Inspect proxy status.

#### Timeline management

- Retrieve timeline structure.
- Create and modify tracks.
- Insert, trim, split, move and remove clips.
- Modify source ranges.
- Create and modify transitions.
- Manage audio and video relationships.
- Create markers.
- Modify multiple clips.

#### Effects and adjustments

- Inspect and modify clip properties.
- Apply and remove effects.
- Create adjustment layers.
- Modify colour grading.
- Create and modify text overlays.
- Modify audio settings.
- Manage keyframes.
- Control 360-degree reframing.

#### Review and output

- Retrieve individual rendered frames.
- Render selected timeline ranges.
- Generate low-resolution previews.
- Retrieve audio and video measurements.
- Initiate exports.
- Monitor background operations.
- Retrieve errors and processing results.

### Batch operations

An AI agent must be able to submit substantial collections of editing operations efficiently.

For example, constructing a sequence containing 150 edits should not require 150 independent conversations or graphical interactions.

Support:

- Batch editing.
- Validation before application.
- Clear reporting of failed operations.
- Consistent project state.
- Recoverable changes.
- Undoing an AI-generated edit as a logical operation.
- Detection of conflicting changes made by the user.

Programmatic operations must be reflected in the graphical interface without requiring the project to be reopened.

## 24. Minimising AI Usage

A primary motivation for this application is reducing the computational and subscription usage associated with controlling conventional video editors through AI computer-use tools.

Design the application to minimise unnecessary model interaction.

### Local processing

Perform deterministic and computationally intensive operations locally wherever practical.

Examples include:

- Media decoding.
- Proxy generation.
- Rendering.
- Thumbnail generation.
- Waveform generation.
- Metadata extraction.
- Scene detection.
- Audio measurements.
- Transcription where suitable local functionality is available.
- Colour measurements.
- Timeline calculations.

### Efficient AI interaction

Provide compact, structured access to:

- Media summaries.
- Clip identifiers.
- Recording information.
- Available scenes.
- Timestamped transcripts.
- Timeline state.
- Existing editing decisions.
- Relevant analysis results.

Allow an AI agent to request additional detail selectively.

The agent should be able to inspect a particular frame, audio segment, scene or timeline range without repeatedly receiving the entire media collection or project.

Support:

- Persistent analysis results.
- Incremental updates.
- Selective media retrieval.
- Batch operations.
- Compact responses.
- Targeted preview generation.
- Reuse of previously completed work.

AI should primarily be used for interpretation, contextual understanding, creative decisions and instructions that require reasoning.

The application should execute the resulting editing operations locally.

The editor must not require a separate paid AI API subscription for its fundamental functionality or for local programmatic control.

## 25. Export and Rendering

Support exporting completed projects and selected timeline ranges.

### Export functionality

- Configurable output resolution.
- Configurable frame rate.
- Configurable bitrate and quality.
- Configurable audio settings.
- Hardware-accelerated encoding where supported.
- Software encoding where required.
- Export presets.
- Estimated completion time.
- Progress reporting.
- Cancellation.
- Clear error reporting.

### Priority output formats

- H.264 MP4.
- H.265/HEVC MP4.
- High-quality intermediate formats where supported.
- Audio-only export.
- Still frame export.

### Output requirements

Support common delivery resolutions and orientations, including:

- 1080p.
- 1440p.
- 4K.
- Landscape.
- Portrait.
- Square.
- Custom dimensions.

Final exports must use original source media wherever available.

If required originals are missing, clearly identify the issue before commencing a full-quality export.

Support explicitly requested proxy-quality preview exports independently of final rendering.

Support high-quality reframed output from Insta360 recordings.

Investigate spherical 360-degree export as an additional capability.

## 26. Scope Boundaries

The application is intended to be a streamlined, highly capable video editor for a specific workflow.

The following are outside the initial scope:

- Professional visual effects compositing.
- Advanced 3D animation.
- Node-based compositing environments.
- Full digital audio workstation functionality.
- Comprehensive third-party plugin ecosystems.
- Broadcast production systems.
- Live streaming.
- Cloud-based collaboration.
- Multi-user project servers.
- Programmable workspace layouts.
- Comprehensive docking frameworks.
- Multiple specialised editing workspaces.
- Cloud rendering infrastructure.
- Mandatory user accounts.
- Subscription management.
- Integrated stock media marketplaces.
- Training proprietary AI models.

Avoid introducing functionality solely because it exists in established professional editing applications.

## 27. Representative End-to-End Workflow

The following scenario should guide development and usability decisions.

1. The user imports several hours of DJI Pocket 3 and Insta360 X4 footage.

2. Some Insta360 recordings include camera-generated proxies and others contain only original recordings.

3. The application identifies the media, extracts available metadata and begins background processing.

4. The user can inspect and edit available footage while processing continues.

5. The application creates or associates appropriate proxies.

6. Media is organised into a searchable library with recording information, thumbnails, transcripts and available analysis.

7. The user corrects any significant camera ordering discrepancies where necessary.

8. The user instructs Codex:

   "Create an eight-minute video of this bikepacking trip. Use the interesting commentary, establish the journey, include the difficult climbs, retain some natural riding sounds and finish with the campsite setup. Avoid excessive cutting."

9. Codex retrieves the relevant media information and selectively inspects footage.

10. Codex constructs an editable timeline through programmatic operations.

11. Insta360 footage is reframed using editable virtual camera keyframes.

12. Relevant B-roll is inserted over existing commentary.

13. Colour correction and grading are applied through individual adjustments and adjustment layers.

14. The user reviews the draft using the detached preview monitor.

15. The user records additional narration directly into the timeline.

16. Codex is instructed:

    "Use the new narration to tighten the introduction, bring the first riding footage in earlier and reduce the background music during spoken sections."

17. Codex updates the existing timeline without unnecessarily reanalysing the entire project.

18. The user manually adjusts selected edits.

19. The project is saved and exported using the original full-resolution media.

## 28. Development Priorities

Treat the requirements in this document as the intended overall product scope.

Deliver the application incrementally through functional, testable milestones.

Prioritise establishing a reliable editing foundation before introducing sophisticated automation.

Suggested development priorities:

1. Technical feasibility and dependency assessment.
2. Cross-platform application foundation.
3. Media import, decoding and playback.
4. Native Insta360 feasibility testing.
5. Timeline editing and project persistence.
6. Proxy generation and performance management.
7. Audio playback, editing and synchronisation.
8. Video compositing and transformations.
9. Export and rendering.
10. Effects, adjustment layers and colour grading.
11. Native voiceover recording.
12. Complete 360-degree editing and reframing.
13. Media indexing and analysis.
14. Advanced AI-assisted editing workflows.
15. Performance optimisation and release testing.

Programmatic control, project portability and non-destructive editing must be considered from the beginning, even where individual capabilities are implemented later.

The programmatic interface should evolve alongside the editing functionality.

Adjust the implementation sequence where justified by technical dependencies.

## 29. Acceptance Criteria

The application should ultimately demonstrate that:

- It compiles and runs natively on Windows and Apple Silicon macOS.
- It can be compiled locally on both platforms.
- Projects can be transferred between platforms without losing editing decisions.
- Source media remains unmodified.
- Ordinary video editing is responsive and reliable.
- High-resolution footage can be edited efficiently through proxies.
- Proxy-only projects can be edited and subsequently reconnected to originals.
- Insta360 X4 footage can be incorporated into the editing workflow without manually committing to a viewing direction.
- 360-degree reframing remains editable.
- Multiple video and audio tracks function correctly.
- Adjustment layers affect the intended underlying footage.
- Audio remains synchronised throughout editing and export.
- Voiceovers can be recorded directly into the timeline.
- The preview works in embedded, detached and full-screen configurations.
- Projects can be saved, recovered and reopened reliably.
- Codex can inspect and manipulate projects through structured programmatic operations.
- Substantial AI-generated edits can be applied efficiently in batches.
- AI-generated edits can be reviewed, modified and undone manually.
- Existing analysis can be reused between editing sessions.
- The application can export finished videos using original source quality.
- Core application functionality remains available entirely offline.

## 30. Initial Instructions to Codex

Before implementing the application:

1. Review this functional specification in full.
2. Identify technical constraints, dependencies and significant feasibility risks.
3. Investigate suitable cross-platform technologies and existing libraries.
4. Consider licensing, redistribution and hardware compatibility.
5. Assess native Insta360 X4 processing support on both target platforms.
6. Recommend an architecture appropriate to the defined scope.
7. Propose an incremental implementation roadmap with independently testable milestones.
8. Identify any material decisions that require clarification.
9. Avoid introducing unnecessary infrastructure, dependencies or features.
10. Document the resulting development plan within the repository.

Exercise independent engineering judgement when selecting implementations.

Challenge requirements where genuine technical limitations exist, explain any material compromises and propose practical solutions.

Prioritise working software, maintainability, performance and efficient AI interaction over architectural complexity.

The intended result is a video editor that is enjoyable to use manually, efficient to operate programmatically and sufficiently streamlined to remain practical for an individual developer to maintain.