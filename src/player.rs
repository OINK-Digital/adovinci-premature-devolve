use crate::sound::Speaker;
use adovinci::cache::FrameCache;
use std::{path::PathBuf, sync::Arc, time::Duration};

#[derive(PartialEq)]
struct ViewKey {
    path: PathBuf,
    revision: u64,
    source: Option<String>,
    size: [u32; 2],
    proxy: bool,
}
struct Snapshot {
    key: ViewKey,
    project: Arc<Project>,
    cache: FrameCache,
}

use adovinci::{media::Cancel, model::*, render::*, store::*};
use eframe::egui::*;
use std::{collections::VecDeque, sync::mpsc, thread, time::Instant};
#[derive(Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum Quality {
    Full,
    Reduced,
    Half,
    Quarter,
    Eighth,
    Fixed,
}

impl PlaybackSettings {
    pub fn proxies(self) -> bool {
        self.proxy && self.quality != Quality::Full
    }

    pub fn dimensions(self, p: &Project, source: bool) -> [u32; 2] {
        let (mut w, mut h) = (p.settings.width, p.settings.height);
        // Multi-camera recordings and reframed spheres use the composition canvas.
        if source
            && let [m] = p.media.as_slice()
            && !m.spherical
            && !m.raw
            && m.width > 0
            && m.height > 0
        {
            w = m.width;
            h = m.height;
            if m.metadata["streams"]
                .as_array()
                .and_then(|a| a.iter().find(|v| v["codec_type"] == "video"))
                .and_then(|v| v["side_data_list"].as_array())
                .and_then(|a| a.iter().find_map(|v| v["rotation"].as_i64()))
                .is_some_and(|r| r.rem_euclid(180) == 90)
            {
                std::mem::swap(&mut w, &mut h);
            }
        }
        let scale = match self.quality {
            Quality::Full => 1.,
            Quality::Reduced => 0.75,
            Quality::Half => 0.5,
            Quality::Quarter => 0.25,
            Quality::Eighth => 0.125,
            Quality::Fixed => self.width as f64 / w.max(h).max(1) as f64,
        };
        let edge = |v: u32| ((v as f64 * scale / 2.).round() as u32).clamp(8, 8192) * 2;
        [edge(w), edge(h)]
    }
}

#[derive(Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct PlaybackSettings {
    pub width: u32,
    pub quality: Quality,
    pub native_source: bool,
    pub native_graph: bool,
    pub proxy: bool,
    pub scrub_audio: bool,
    pub startup: usize,
    pub memory: usize,
    pub seconds: usize,
    pub parallel: bool,
}
impl Default for PlaybackSettings {
    fn default() -> Self {
        Self {
            width: 640,
            quality: Quality::Fixed,
            native_source: true,
            native_graph: true,
            proxy: true,
            scrub_audio: true,
            startup: 1,
            memory: 384,
            seconds: 4,
            parallel: thread::available_parallelism().is_ok_and(|n| n.get() >= 8),
        }
    }
}
type Blocks = mpsc::Receiver<Result<(Arc<Frames>, bool), String>>;
struct SequencePosition {
    frame: i64,
    rate: f64,
    repeat: bool,
}
pub struct Player {
    sequence: Option<SequencePosition>,
    pub prefs: PlaybackSettings,
    queue_limit: usize,
    reserve: usize,
    refilling: bool,
    stalls: u64,
    buffered_seconds: f64,
    pub speaker: Option<Speaker>,
    pub audio_error: String,
    pub scrub_info: String,
    scrub_count: u64,
    scrub_hits: u64,
    scrub: Option<Scrub>,
    workers: Vec<thread::JoinHandle<()>>,
    pub frame: i64,
    pub rate: f64,
    pub repeat: bool,
    pub native_picture: Option<(TextureId, [u32; 2])>,
    pub native_status: String,
    pub texture: Option<TextureHandle>,
    picture: Option<(Arc<Frames>, usize)>,
    pub size: [usize; 2],
    pub error: String,
    pub input_label: &'static str,
    pub original_ids: Vec<String>,
    pub input_paths: String,
    rx: Option<VecDeque<Blocks>>,
    cancel: Cancel,
    queue: VecDeque<Arc<Frames>>,
    snapshot: Option<Snapshot>,
    base: i64,
    until: i64,
    pub dirty: bool,
    pub playing: bool,
    pub preroll: bool,
    last: Option<i64>,
    started: Option<Instant>,
    pub source: Option<Project>,
    pub level: f32,
}
impl Default for Player {
    fn default() -> Self {
        let speaker = Speaker::open();
        let error = speaker
            .as_ref()
            .err()
            .map(|e| e.to_string())
            .unwrap_or_default();
        Self::new(speaker.ok(), error)
    }
}
impl Player {
    fn new(speaker: Option<Speaker>, error: String) -> Self {
        Self {
            speaker,
            prefs: Default::default(),
            queue_limit: 2,
            reserve: 2,
            refilling: false,
            stalls: 0,
            buffered_seconds: 0.,
            audio_error: error,
            scrub_info: String::new(),
            scrub_count: 0,
            scrub_hits: 0,
            scrub: None,
            workers: vec![],
            frame: 0,
            rate: 1.,
            repeat: false,
            texture: None,
            native_picture: None,
            native_status: String::new(),
            picture: None,
            size: [0; 2],
            error: String::new(),
            input_label: "",
            original_ids: Vec::new(),
            input_paths: String::new(),
            rx: None,
            cancel: Default::default(),
            queue: VecDeque::new(),
            snapshot: None,
            base: 0,
            until: 0,
            dirty: false,
            playing: false,
            preroll: false,
            last: None,
            started: None,
            source: None,
            sequence: None,
            level: 0.,
        }
    }
}
impl Drop for Player {
    fn drop(&mut self) {
        self.shutdown()
    }
}
impl Player {
    pub fn sequence_frame(&self) -> i64 {
        self.sequence
            .as_ref()
            .map_or(self.frame, |saved| saved.frame)
    }
    pub fn view_source(&mut self, source: Project) {
        if self.source.is_none() {
            self.sequence = Some(SequencePosition {
                frame: self.frame,
                rate: self.rate,
                repeat: self.repeat,
            });
            self.rate = 1.;
            self.repeat = false;
        }
        self.stop();
        self.source = Some(source);
        self.invalidate();
    }
    pub fn return_to_sequence(&mut self) {
        if self.source.take().is_none() {
            return;
        }
        if let Some(saved) = self.sequence.take() {
            self.rate = saved.rate;
            self.repeat = saved.repeat;
            self.frame = saved.frame;
        }
        self.invalidate();
        self.seek(self.frame);
    }
    pub fn keep_sequence_cache(&mut self, revision: u64) {
        if let Some(snapshot) = &mut self.snapshot
            && snapshot.key.source.is_none()
        {
            snapshot.key.revision = revision;
        }
    }
    pub fn clear_cache(&mut self) {
        self.stop();
        self.snapshot = None;
        self.dirty = false;
        self.stalls = 0;
        self.scrub_info.clear();
    }
    pub fn cache_status(&self) -> String {
        let (bytes, limit, hits, misses) = self
            .snapshot
            .as_ref()
            .map(|s| s.cache.usage())
            .unwrap_or((0, self.prefs.memory.clamp(96, 1024) * 1024 * 1024, 0, 0));
        format!(
            "{:.1} s ready · {} / {} MiB in RAM · {hits} hits · {misses} misses · {} refills",
            self.buffered_seconds,
            bytes / 1048576,
            limit / 1048576,
            self.stalls
        )
    }
    pub fn clear_picture(&mut self) {
        self.native_picture = None;
        self.texture = None;
        self.picture = None;
        self.size = [0; 2];
        self.last = None;
        self.input_paths.clear();
        self.input_label = "";
        self.original_ids.clear();
    }
    pub fn pending(&self) -> bool {
        self.dirty
            || self.refilling
            || self.rx.is_some() && self.started.is_none() && (self.playing || self.last.is_none())
    }
    pub fn invalidate(&mut self) {
        if self.scrub.is_some() {
            self.stop()
        }
        self.snapshot = None;
        self.last = None;
        self.dirty = true;
    }
    pub fn stop(&mut self) {
        self.cancel.cancel();
        self.scrub = None;
        self.rx = None;
        self.queue.clear();
        self.refilling = false;
        self.buffered_seconds = 0.;
        if let Some(s) = &self.speaker {
            s.clear()
        }
        self.started = None;
        self.playing = false;
        self.level = 0.;
    }
    pub fn seek(&mut self, f: i64) {
        self.stop();
        self.frame = f.max(0);
        self.dirty = true;
    }
    pub fn start_clock(&mut self) {
        if self.started.is_some() {
            self.started = Some(Instant::now())
        }
    }
    pub fn buffered(&self) -> bool {
        self.started.is_some()
    }
    pub fn reconnect_audio(&mut self) {
        match Speaker::open() {
            Ok(speaker) => {
                self.speaker = Some(speaker);
                self.audio_error.clear();
                if self.playing {
                    self.dirty = true;
                }
            }
            Err(e) => self.audio_error = e.to_string(),
        }
    }
    pub fn pause(&mut self) {
        self.stop();
        // Pausing during prebuffer or a seek must still resolve the playhead.
        if self.last != Some(self.frame) {
            self.dirty = true;
        }
    }
    pub fn toggle(&mut self) {
        if self.playing {
            self.pause()
        } else {
            self.dirty = true;
            self.playing = true
        }
    }
    pub fn tick(&mut self, ctx: &Context, s: &Store, p: &Project, draft: Option<&Clip>) {
        self.workers.retain(|h| !h.is_finished());
        if self.speaker.as_ref().is_some_and(Speaker::failed) {
            // A disconnected device stops consuming PCM permanently. Rebase
            // the transport at the last displayed frame on the wall clock.
            self.speaker = None;
            self.audio_error =
                "Audio device disconnected. Click to reconnect to the default output.".into();
            if self.playing {
                self.dirty = true;
            }
        }
        if self.scrub.is_some() {
            if ctx.input(|i| i.pointer.primary_down()) && !self.dirty {
                self.update_scrub(ctx);
                ctx.request_repaint_after(Duration::from_millis(10));
                return;
            }
            self.seek(self.frame)
        }
        let q = self.source.as_ref().unwrap_or(p);
        let fps = q.settings.fps;
        let end = q.end();
        let [a, b] = if self.repeat {
            q.range.unwrap_or([0, end])
        } else {
            [0, end]
        };
        if self.dirty {
            let play = self.playing;
            let key = ViewKey {
                path: s.0.clone(),
                revision: p.revision,
                source: self
                    .source
                    .as_ref()
                    .and_then(|v| v.media.first())
                    .map(|m| m.id.clone()),
                size: self.prefs.dimensions(q, self.source.is_some()),
                proxy: self.prefs.proxies(),
            };
            if self.snapshot.as_ref().is_none_or(|view| view.key != key) {
                let budget = self
                    .prefs
                    .memory
                    .clamp(96, 1024)
                    .min(if q.settings.battery { 96 } else { 1024 });
                let mut project = q.clone();
                if let Some(clip) = draft
                    && let Ok(index) = project.index(&clip.id)
                {
                    project.clips[index] = clip.clone();
                }
                self.snapshot = Some(Snapshot {
                    key,
                    project: Arc::new(project),
                    cache: FrameCache::new(budget * 1024 * 1024),
                });
            }
            let snapshot = self.snapshot.as_ref().unwrap();
            let size = snapshot.key.size;
            let cache = snapshot.cache.clone();
            let q = snapshot.project.clone();
            self.stop();
            self.dirty = false;
            self.error.clear();
            self.last = None;
            if end == 0 {
                self.clear_picture();
                return;
            }
            self.playing = play;
            if !play {
                self.frame = self.frame.clamp(0, end - 1);
            }
            let reverse = self.rate < 0.;
            if play && (self.frame < a || self.frame >= b || reverse && self.frame == a) {
                self.frame = if reverse { b - 1 } else { a }
            }
            self.base = self.frame;
            self.until = if reverse { a } else { b };
            let at = self.frame;
            let proxy = self.prefs.proxies();
            let use_native = self.prefs.native_graph;
            let chunk = if play { monitor_chunk(&q, size) } else { 1 };
            let [w, h] = size;
            let bytes =
                chunk as usize * (w as usize * h as usize * 3 + (384000. / fps).ceil() as usize);
            let capacity = cache.usage().1 / bytes.max(1);
            let lanes = if play && self.prefs.parallel && !q.settings.battery && capacity >= 6 {
                2
            } else {
                1
            };
            let blocks_per_second = fps * self.rate.abs() / chunk as f64;
            self.queue_limit = ((self.prefs.seconds.clamp(1, 10) as f64 * blocks_per_second).ceil()
                as usize)
                .clamp(2, capacity.saturating_sub(lanes * 2).max(2));
            self.reserve = ((self.prefs.startup.clamp(1, 10) as f64 * blocks_per_second).ceil()
                as usize)
                .clamp(2, self.queue_limit);
            self.cancel = Cancel::default();
            if !play && let Some(hit) = cache.lookup(at, 1, false) {
                self.queue.push_back(hit);
            } else {
                // Align to a common frame grid so seeking into a cached block reuses its tail.
                // Each lane has a bounded mailbox. Consume strictly in timeline order.
                let initial = if reverse {
                    at.rem_euclid(chunk) + 1
                } else {
                    chunk - at.rem_euclid(chunk)
                };
                let sign = if reverse { -1 } else { 1 };
                let mut channels = VecDeque::new();
                for lane in 0..lanes {
                    let (tx, rx) = mpsc::sync_channel(1);
                    channels.push_back(rx);
                    let (q, cache, store, cancel, context) = (
                        q.clone(),
                        cache.clone(),
                        s.clone(),
                        self.cancel.clone(),
                        ctx.clone(),
                    );
                    let mut at = if lane == 0 { at } else { at + sign * initial };
                    // The first partial block is a run by itself. Subsequent
                    // runs alternate between lanes, each with a one-block mailbox.
                    let group = if play && !reverse {
                        ((fps * 3.0 / chunk as f64).ceil() as i64).clamp(2, 12)
                    } else {
                        1
                    };
                    let mut leading = lane == 0;
                    self.workers.push(thread::spawn(move || {
                        while !cancel.cancelled() {
                            let span = if leading { initial } else { group * chunk };
                            let count = if !play {
                                1
                            } else if reverse {
                                span.min(at - a + 1)
                            } else {
                                span.min(b - at)
                            };
                            if count <= 0 {
                                break;
                            }
                            let first = if play && reverse { at - count + 1 } else { at };
                            let end = first + count;
                            let mut cursor = first;
                            while cursor < end && !cancel.cancelled() {
                                let n = chunk.min(end - cursor);
                                let publish = |data: Arc<Frames>| {
                                    let last = data.first + data.count as i64 == end;
                                    let sent = tx.send(Ok((data, last))).is_ok();
                                    context.request_repaint();
                                    sent
                                };
                                if play && let Some(hit) = cache.playback(cursor, n, fps) {
                                    if !publish(hit) {
                                        return;
                                    }
                                    cursor += n;
                                    continue;
                                }
                                let mut counts = vec![n];
                                let mut next = cursor + n;
                                // Do not open future shots early or enlarge reverse buffers.
                                let limit = q
                                    .clips
                                    .iter()
                                    .filter(|x| !x.disabled && x.start < end && x.end() > cursor)
                                    .map(|x| {
                                        if x.start > cursor {
                                            x.start
                                        } else if x.speed < 0. {
                                            next
                                        } else {
                                            x.end()
                                        }
                                    })
                                    .min()
                                    .unwrap_or(end)
                                    .min(end);
                                while next < limit {
                                    let len = chunk.min(end - next);
                                    if next + len > limit || cache.contains_playback(next, len) {
                                        break;
                                    }
                                    counts.push(len);
                                    next += len;
                                }
                                let result = stream_blocks(
                                    &store,
                                    &q,
                                    cursor,
                                    &counts,
                                    size,
                                    proxy,
                                    play,
                                    use_native,
                                    &cancel,
                                    |data| {
                                        if cancel.cancelled() {
                                            return false;
                                        }
                                        let data = Arc::new(data);
                                        cache.insert(data.clone());
                                        publish(data)
                                    },
                                );
                                if let Err(e) = result {
                                    if !cancel.cancelled() {
                                        let _ = tx.send(Err(format!("{e:#}")));
                                        context.request_repaint();
                                    }
                                    return;
                                }
                                cursor = next;
                            }
                            if !play {
                                break;
                            }
                            at += sign * (span + (lanes as i64 - 1) * group * chunk);
                            leading = false;
                        }
                    }));
                }
                self.rx = Some(channels);
            }
        }
        while self.queue.len() < self.queue_limit {
            let Some(rx) = &mut self.rx else { break };
            match rx.front().unwrap().try_recv() {
                Ok(Ok((data, last))) => {
                    if last {
                        rx.rotate_left(1);
                    }
                    if self.playing {
                        if let Some(speaker) = &self.speaker {
                            // Prepare rate changes before taking the callback lock.
                            let adjusted;
                            let pcm = if self.rate == 1. {
                                data.samples.as_slice()
                            } else {
                                let len = sample_span(
                                    data.first,
                                    data.first + data.count as i64,
                                    fps,
                                    48000. / self.rate.abs(),
                                ) as usize;
                                adjusted = (0..len)
                                    .flat_map(|i| {
                                        let j = (i as f64 * self.rate.abs()) as usize;
                                        let j = if self.rate < 0. {
                                            (data.samples.len() / 2).saturating_sub(j + 1)
                                        } else {
                                            j
                                        };
                                        [
                                            data.samples.get(j * 2).copied().unwrap_or(0.),
                                            data.samples.get(j * 2 + 1).copied().unwrap_or(0.),
                                        ]
                                    })
                                    .collect::<Vec<_>>();
                                adjusted.as_slice()
                            };
                            let mut state = speaker.queue.lock().unwrap();
                            state.paused = self.preroll || self.started.is_none() || self.refilling;
                            state.pcm.extend(pcm.iter().copied());
                        }
                    }

                    self.queue.push_back(data);
                }
                Ok(Err(e)) => {
                    self.error = e;
                    self.stop();
                    return;
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.rx = None;
                    if self.queue.is_empty() && self.started.is_none() && self.last.is_none() {
                        self.error = "Preview worker stopped before returning a frame".into();
                        self.stop();
                        return;
                    }
                }
                Err(mpsc::TryRecvError::Empty) => break,
            }
        }
        if self.playing && (self.started.is_none() || self.refilling || self.speaker.is_none()) {
            self.buffered_seconds = self.queue.iter().map(|block| block.count).sum::<usize>()
                as f64
                / (fps * self.rate.abs());
        }
        // Start the audio clock and picture together with a block in reserve.
        // A short tail can exhaust the worker before the second block arrives.
        if self.playing
            && self.started.is_none()
            && !self.queue.is_empty()
            && (self.queue.len() >= self.reserve || self.rx.is_none())
        {
            self.started = Some(Instant::now());
            if let Some(speaker) = &self.speaker {
                speaker.queue.lock().unwrap().paused = self.preroll;
            }
        }
        if let Some(t) = self.started {
            let elapsed = if self.preroll {
                0.
            } else if let Some(s) = &self.speaker {
                let mut state = s.queue.lock().unwrap();
                self.buffered_seconds = state.pcm.len() as f64 / 96000.;
                if !self.refilling && self.rx.is_some() && state.pcm.is_empty() {
                    self.stalls += 1;
                    // After an underrun, build a larger cushion for the next cut.
                    self.reserve = (self.reserve + 1).min(self.queue_limit);
                    self.refilling = true;
                    state.paused = true;
                }
                if self.refilling && (self.rx.is_none() || self.queue.len() >= self.reserve) {
                    state.paused = false;
                    self.refilling = false;
                }
                self.level = state.peak;
                if self.rx.is_none() && state.pcm.is_empty() {
                    (self.until - self.base).abs() as f64 / fps / self.rate.abs() + 1.
                } else {
                    state.played as f64 / 48000.
                }
            } else {
                t.elapsed().as_secs_f64()
            };
            self.frame = self.base + (elapsed * fps * self.rate).trunc() as i64;
            if self.rate > 0. && self.frame >= self.until
                || self.rate < 0. && self.frame < self.until
            {
                let again = self.repeat;
                self.stop();
                self.frame = if self.rate < 0. { a } else { b - 1 };
                if !again && self.last != Some(self.frame) {
                    self.dirty = true;
                }
                if again {
                    self.frame = if self.rate < 0. { b - 1 } else { a };
                    self.toggle()
                }
                return;
            }
        }
        while let Some(data) = self.queue.front() {
            let i = self.frame - data.first;
            // A sample boundary can round to just before the new
            // frame. Keep future blocks until the clock reaches them.
            if self.playing && (self.rate > 0. && i < 0 || self.rate < 0. && i >= data.count as i64)
            {
                break;
            }
            if i < 0 || i >= data.count as i64 {
                self.queue.pop_front();
                continue;
            }
            if self.last != Some(self.frame) {
                let data = data.clone();
                self.show_frame(ctx, &data, i as usize);
                self.last = Some(self.frame)
            }
            break;
        }
        if self.playing {
            ctx.request_repaint_after(std::time::Duration::from_millis(10))
        }
    }
    pub fn monitor(&self, ui: &mut Ui, size: Vec2) -> Response {
        let (rect, response) =
            ui.allocate_exact_size(size.max(vec2(1., 1.)), Sense::click_and_drag());
        ui.painter().rect_filled(rect, 4., Color32::BLACK);
        if let Some((id, [w, h])) = self.native_picture {
            let pixels = vec2(w as f32, h as f32);
            let fit = pixels * (rect.width() / pixels.x).min(rect.height() / pixels.y);
            ui.painter().image(
                id,
                Rect::from_center_size(rect.center(), fit),
                Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
                Color32::WHITE,
            );
        } else if let Some(t) = &self.texture {
            let fit = t.size_vec2()
                * (rect.width() / t.size_vec2().x).min(rect.height() / t.size_vec2().y);
            ui.painter().image(
                t.id(),
                Rect::from_center_size(rect.center(), fit),
                Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
                Color32::WHITE,
            );
        } else {
            ui.painter().text(
                rect.center(),
                Align2::CENTER_CENTER,
                if !self.error.is_empty() {
                    "Preview unavailable"
                } else if self.pending() || self.scrubbing() {
                    "Loading preview..."
                } else {
                    "No picture"
                },
                FontId::proportional(15.),
                Color32::GRAY,
            );
        }
        response
    }
}

#[derive(Clone, Copy)]
struct Request {
    frame: i64,
    reverse: bool,
    generation: u64,
    sound: bool,
    sent: Instant,
}
struct Scrub {
    video: Option<mpsc::Sender<Request>>,
    sound: Option<mpsc::Sender<Request>>,
    pictures: mpsc::Receiver<(Request, Result<Arc<Frames>, String>, Duration, bool)>,
    snippets: mpsc::Receiver<(Request, Vec<f32>)>,
    last: Request,
}
impl Scrub {
    fn submit(&self) {
        if let Some(tx) = &self.video {
            let _ = tx.send(self.last);
        }
        if self.last.sound
            && let Some(tx) = &self.sound
        {
            let _ = tx.send(self.last);
        }
    }
}
impl Player {
    pub fn shutdown(&mut self) {
        self.stop();
        for handle in self.workers.drain(..) {
            let _ = handle.join();
        }
    }
    pub fn scrubbing(&self) -> bool {
        self.scrub.is_some()
    }
    pub fn direct_scrub(&self) -> bool {
        self.scrub
            .as_ref()
            .is_some_and(|scrub| scrub.video.is_none())
    }
    pub fn scrub_to(&mut self, ctx: &Context, s: &Store, p: &Project, frame: i64, direct: bool) {
        let end = self.source.as_ref().unwrap_or(p).end();
        if end <= 0 {
            return;
        }
        let frame = frame.clamp(0, end - 1);
        let sound = self.prefs.scrub_audio && self.speaker.is_some();
        let reverse = frame < self.frame;
        if let Some(state) = &mut self.scrub {
            if state.last.frame == frame {
                return;
            }
            let changed = state.last.reverse != reverse;
            state.last = Request {
                frame,
                reverse,
                sound,
                sent: Instant::now(),
                generation: state.last.generation + u64::from(changed),
            };
            if changed && let Some(s) = &self.speaker {
                s.clear()
            }
            state.submit();
            self.frame = frame;
            return;
        }
        self.stop();
        self.error.clear();
        self.frame = frame;
        self.dirty = false;
        self.cancel = Cancel::default();
        let token = self.cancel.clone();
        let project = Arc::new(self.source.as_ref().unwrap_or(p).clone());
        let s = s.clone();
        let ctx = ctx.clone();
        let size = self.prefs.dimensions(&project, self.source.is_some());
        let proxy = self.prefs.proxies();
        let use_native = self.prefs.native_graph;
        let (tx, requests) = mpsc::channel::<Request>();
        let (result, rx) = mpsc::sync_channel(1);
        let last = Request {
            frame,
            reverse,
            generation: 0,
            sound,
            sent: Instant::now(),
        };
        let (audio_tx, audio_requests) = mpsc::channel::<Request>();
        let (samples, snippets) = mpsc::sync_channel(1);
        let state = Scrub {
            video: (!direct).then_some(tx),
            sound: sound.then_some(audio_tx),
            pictures: rx,
            snippets,
            last,
        };
        state.submit();
        self.scrub = Some(state);
        // Audio decoding must never hold up a seek or a video repaint.
        if sound {
            let (s, project, token, ctx) = (s.clone(), project.clone(), token.clone(), ctx.clone());
            self.workers.push(thread::spawn(move || {
                let span = (project.settings.fps * 0.145).ceil().clamp(2., 12.) as i64;
                while let Ok(mut req) = audio_requests.recv() {
                    for newer in audio_requests.try_iter() {
                        req = newer;
                    }
                    if token.cancelled() {
                        break;
                    }
                    let first = if req.reverse {
                        (req.frame + 1 - span).max(0)
                    } else {
                        req.frame
                    };
                    let count = (end - first).min(span);
                    if let Ok(pcm) = scrub_samples(&s, &project, first, count, proxy, &token) {
                        let snippet = adovinci::cache::snippet(
                            &pcm,
                            (req.frame - first) as usize,
                            count as usize,
                            req.reverse,
                        );
                        if samples.send((req, snippet)).is_err() {
                            break;
                        }
                        ctx.request_repaint();
                    }
                }
            }));
        }
        if direct {
            return;
        }
        let cache = if project.settings.battery { 8 } else { 24 };
        self.workers.push(thread::spawn(move || {
            let cache = FrameCache::new(cache * 1024 * 1024);
            while let Ok(mut request) = requests.recv() {
                // Coalesce pending pointer moves without starving the in-flight decoder.
                for newer in requests.try_iter() {
                    request = newer
                }
                if token.cancelled() {
                    break;
                }
                let began = Instant::now();
                let frame = request.frame;
                let first = frame;
                let count = 1;
                let hit = cache.lookup(frame, 1, false);
                let cached = hit.is_some();
                let data = if let Some(block) = hit {
                    Ok(block)
                } else {
                    monitor_frames(
                        &s, &project, first, count, size, proxy, false, use_native, &token,
                    )
                    .map(|block| {
                        let block = Arc::new(block);
                        cache.insert(block.clone());
                        block
                    })
                    .map_err(|e| format!("{e:#}"))
                };
                if token.cancelled()
                    || result
                        .send((request, data, began.elapsed(), cached))
                        .is_err()
                {
                    break;
                }
                ctx.request_repaint();
            }
        }));
    }
    fn update_scrub(&mut self, ctx: &Context) {
        let Some(state) = self.scrub.as_mut() else {
            return;
        };
        if let Ok((req, pcm)) = state.snippets.try_recv()
            && req.generation == state.last.generation
            && self.prefs.scrub_audio
            && let Some(device) = &self.speaker
        {
            let mut queue = device.queue.lock().unwrap();
            queue.pcm.clear();
            queue.pcm.extend(pcm);
        }
        let Ok((request, result, decode, cached)) = state.pictures.try_recv() else {
            return;
        };
        if request.generation != state.last.generation {
            return;
        }
        let block = match result {
            Ok(data) => data,
            Err(e) => {
                self.error = e;
                return;
            }
        };
        let index = (state.last.frame - block.first).clamp(0, block.count as i64 - 1) as usize;
        let at = block.first + index as i64;
        self.show_frame(ctx, &block, index);
        self.scrub_count += 1;
        self.scrub_hits += u64::from(cached);
        self.scrub_info = format!(
            "Last scrub   {} ms age   {} ms decode   {} frames behind   {} / {} cache hits",
            request.sent.elapsed().as_millis(),
            decode.as_millis(),
            at.abs_diff(self.frame),
            self.scrub_hits,
            self.scrub_count
        );
    }
    pub fn rgb(&self) -> &[u8] {
        let Some((block, index)) = &self.picture else {
            return &[];
        };
        let n = block.size[0] * block.size[1] * 3;
        &block.rgb[index * n..index * n + n]
    }
    fn show_frame(&mut self, ctx: &Context, data: &Arc<Frames>, index: usize) {
        let frame = data.first + index as i64;
        self.input_paths.clear();
        let (mut proxy, mut original) = (false, false);
        self.original_ids.clear();
        for input in data
            .inputs
            .iter()
            .filter(|i| !i.still && i.start <= frame && frame < i.stop)
        {
            proxy |= input.proxy;
            original |= !input.proxy;
            if !input.proxy {
                self.original_ids.push(input.media.clone());
            }
            if !self.input_paths.is_empty() {
                self.input_paths.push('\n');
            }
            self.input_paths.push_str(if input.proxy {
                "Proxy   "
            } else {
                "Original   "
            });
            self.input_paths.push_str(input.decode);
            self.input_paths.push_str("   ");
            self.input_paths.push_str(&input.path.to_string_lossy());
        }
        self.input_label = match (proxy, original) {
            (true, true) => "Proxy + original",
            (true, false) => "Proxy",
            (false, true) => "Original",
            _ => "",
        };
        self.picture = Some((data.clone(), index));
        self.size = data.size;
        let img = ColorImage::from_rgb(data.size, self.rgb());
        if let Some(t) = &mut self.texture {
            t.set(img, TextureOptions::LINEAR)
        } else {
            self.texture = Some(ctx.load_texture("program", img, TextureOptions::LINEAR))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn portrait_and_landscape_have_the_same_preview_budget() {
        let mut project = Project::default();
        for (w, h, expected) in [
            (1920, 1080, [640, 360]),
            (1080, 1920, [360, 640]),
            (1080, 1080, [640, 640]),
        ] {
            project.settings.width = w;
            project.settings.height = h;
            assert_eq!(
                preview_size(&project, monitor_width(&project, 640)),
                expected
            );
        }
    }

    #[test]
    #[ignore = "read-only real-time player benchmark, set ADOVINCI_BENCH_PROJECT"]
    fn clock_benchmark() -> anyhow::Result<()> {
        benchmark(None)
    }

    #[test]
    #[ignore = "read-only audio-clock benchmark, set ADOVINCI_BENCH_PROJECT"]
    fn audio_clock_benchmark() -> anyhow::Result<()> {
        benchmark(Some(Speaker::simulated()))
    }

    fn benchmark(speaker: Option<Speaker>) -> anyhow::Result<()> {
        let store = Store::new(std::env::var("ADOVINCI_BENCH_PROJECT")?)?;
        let project = store.read()?;
        let ctx = Context::default();
        let mut player = Player::new(speaker, String::new());
        let began = Instant::now();
        player.seek(0);
        while player.last.is_none() {
            player.tick(&ctx, &store, &project, None);
            anyhow::ensure!(player.error.is_empty(), "{}", player.error);
            anyhow::ensure!(began.elapsed().as_secs() < 10, "first frame timeout");
            thread::sleep(Duration::from_millis(4));
        }
        println!("Initial frame {:?} {}", began.elapsed(), player.input_label);
        let began = Instant::now();
        player.toggle();
        let mut start = None;
        let mut misses = 0;
        let mut displayed = 0;
        let mut previous = None;
        let mut last_change = began;
        let mut largest_gap = Duration::ZERO;
        let mut consumed = 0;
        let mut underruns = 0;
        let mut callbacks = 0;
        let expected = sample_span(0, project.end(), project.settings.fps, 48000.) as usize;
        while player.playing {
            if let (Some(t), Some(speaker)) = (player.started, &player.speaker) {
                let mut queue = speaker.queue.lock().unwrap();
                while callbacks < t.elapsed().as_millis() / 10 && consumed < expected {
                    // Each 10 ms device callback at 44.1 kHz consumes 480 mix samples.
                    queue.fill(&mut [0.; 882], 2, 44100);
                    if queue.played < (consumed + 480).min(expected) {
                        underruns += 1;
                    }
                    consumed = queue.played;
                    callbacks += 1;
                }
            }
            player.tick(&ctx, &store, &project, None);
            drop(ctx.tex_manager().write().take_delta());
            anyhow::ensure!(player.error.is_empty(), "{}", player.error);
            if player.buffered() {
                start.get_or_insert_with(Instant::now);
                if player.last != Some(player.frame) {
                    misses += 1;
                }
                if player.last != previous {
                    if previous.is_some() {
                        largest_gap = largest_gap.max(last_change.elapsed());
                    }
                    previous = player.last;
                    last_change = Instant::now();
                    displayed += 1;
                }
            }
            anyhow::ensure!(
                began.elapsed().as_secs_f64() < 10. + project.end() as f64 / project.settings.fps,
                "playback timeout"
            );
            thread::sleep(Duration::from_millis(5));
        }
        let start = start.unwrap();
        println!(
            "Startup {:?}, playback {:?}, displayed {displayed} of {}, misses {misses}, longest gap {largest_gap:?}",
            start - began,
            start.elapsed(),
            project.end()
        );
        if player.speaker.is_some() {
            println!("Audio pairs consumed {consumed} of {expected}, underruns {underruns}");
            assert_eq!(consumed, expected);
            assert_eq!(underruns, 0);
        }
        assert_eq!(misses, 0);
        assert_eq!(player.frame, project.end() - 1);
        Ok(())
    }
}
