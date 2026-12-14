# AdoVinci improvement list

Desktop implementation checklist. Backend coverage and outstanding hands-on checks are in STATUS.md.

## 1. Keep picture and sound together

- Link a recording’s video and audio by default when placing it on the timeline. Keep silent B-roll available as an explicit choice.
- Show the linked pair clearly. Ctrl+L on Windows or Cmd+L on Mac unlinks the selected pair or links selected clips at their current offsets. Keep plain L for shuttle playback.
- Split, trim, cut, delete and ripple linked material together. Q, W and Shift+Delete must close the same time interval on the linked lanes, once per lane. Leave unrelated tracks untouched. Unlinked edits stay on the target.
- If a locked lane or unrelated overlapping clip prevents a safe linked edit, explain the conflict and leave the edit unchanged. Undo should restore the entire operation.
- Flag existing sync discrepancies where a shared source makes them measurable. Offer a deliberate resync action. Preserve intentional offsets and never silently repair old timelines.

## 2. Select several clips predictably

- Keep Shift-click. Add drag-box selection from empty timeline space, additive selection and a clear indication of every clip and lane a ripple will affect.
- Treat linked pairs as a unit unless explicitly isolated. Merge overlapping selected intervals before closing time, preserve unselected gaps and support one-step undo.

## 3. Keep the monitor current while scrubbing

- Investigate cancellation of uncached frame requests during continuous playhead movement. Measure frame age, decode time and cache hits before increasing memory limits.
- Keep showing fresh frames while dragging in either direction. Prioritise nearby proxy frames and show the exact requested frame on release. Discard stale responses after direction changes.

## 4. Hear audio while scrubbing

- Add a scrub-audio toggle. Play short snippets of the audible mix at the playhead, in the direction of movement. Honour mute and solo, prevent queued sound from trailing the pointer and stop when the drag ends.

## 5. Transcribe during media preparation

- Add a project option for automatic local transcription. Queue it after proxy generation and indexing for recordings with sound. Handle audio-only imports, existing proxies and imports with proxy generation disabled.
- Keep timestamped transcript.json beside the per-source analysis and generated proxy. Make it available in Dialogue, Codex search and travel copies. Reuse valid results when only proxy resolution changes.
- Offer backfill for existing media. Show pending, finished, skipped and failed states. Missing speech tools should leave proxy creation and editing available. Give interactive playback priority.

## 6. Pause on close and resume automatically on reopen

- When closing the editor or switching projects, ask whether to save only if there are unsaved edits. Skip the prompt when autosave has already saved everything. Keep the project open if saving fails or the user cancels closing.
- On close, automatically pause all processing and save the queue and progress with the project. Do not offer processing choices. Stop the editor’s workers and child processes before exit so nothing continues running after the editor closes.
- Save verified proxy segments, completed transcript chunks and indexing progress. Preserve completed files and original recordings independently of the save prompt.
- When that project reopens, check the saved progress and automatically continue unfinished work from the last valid checkpoint. Skip completed jobs and avoid duplicate work.
- Keep the existing Pause and Resume controls at the bottom of the editor for use while the project is open.
