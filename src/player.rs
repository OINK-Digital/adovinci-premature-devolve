use crate::sound::Speaker;
use adovinci::cache::FrameCache;
use std::{path::PathBuf, sync::Arc, time::Duration};

#[derive(PartialEq)]
struct ViewKey {
    path: PathBuf,
    revision: u64,
    source: Option<String>,
    width: u32,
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
pub struct Player {
    pub speaker: Option<Speaker>,
    pub scrub_audio: bool,
    pub scrub_info: String,
    scrub_count: u64,
    scrub_hits: u64,
    scrub: Option<Scrub>,
    workers: Vec<thread::JoinHandle<()>>,
    pub frame: i64,
    pub rate: f64,
    pub width: u32,
    pub proxy: bool,
    pub repeat: bool,
    pub texture: Option<TextureHandle>,
    pub rgb: Vec<u8>,
    pub size: [usize; 2],
    pub error: String,
    rx: Option<mpsc::Receiver<Result<Arc<Frames>, String>>>,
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
        Self {
            speaker: speaker.ok(),
            scrub_audio: true,
            scrub_info: String::new(),
            scrub_count: 0,
            scrub_hits: 0,
            scrub: None,
            workers: vec![],
            frame: 0,
            rate: 1.,
            width: 640,
            proxy: true,
            repeat: false,
            texture: None,
            rgb: vec![],
            size: [0; 2],
            error,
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
    pub fn toggle(&mut self) {
        if self.playing {
            self.stop()
        } else {
            self.dirty = true;
            self.playing = true
        }
    }
    pub fn tick(&mut self, ctx: &Context, s: &Store, p: &Project) {
        self.workers.retain(|h| !h.is_finished());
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
                width: self.width,
                proxy: self.proxy,
            };
            if self.snapshot.as_ref().is_none_or(|view| view.key != key) {
                let budget = if q.settings.battery { 24 } else { 72 };
                self.snapshot = Some(Snapshot {
                    key,
                    project: Arc::new(q.clone()),
                    cache: FrameCache::new(budget * 1024 * 1024),
                });
            }
            let snapshot = self.snapshot.as_ref().unwrap();
            let cache = snapshot.cache.clone();
            let q = snapshot.project.clone();
            self.stop();
            self.dirty = false;
            self.error.clear();
            self.last = None;
            if end == 0 {
                self.texture = None;
                return;
            }
            self.playing = play;
            let reverse = self.rate < 0.;
            if play && (self.frame < a || self.frame >= b || reverse && self.frame == a) {
                self.frame = if reverse { b - 1 } else { a }
            }
            self.base = self.frame;
            self.until = if reverse { a } else { b };
            let (mut at, width, proxy) = (self.frame, self.width, self.proxy);
            let store = s.clone();
            let (tx, rx) = mpsc::sync_channel(1);
            self.rx = Some(rx);
            self.cancel = Cancel::default();
            let cancel = self.cancel.clone();
            let context = ctx.clone();
            if !play && let Some(hit) = cache.lookup(at, 1, false) {
                self.rx = None;
                self.queue.push_back(hit);
            } else {
                self.workers.push(thread::spawn(move || {
                    let [w, h] = preview_size(&q, width);
                    let bytes_per_frame = w as i64 * h as i64 * 3;
                    let cap = if q.settings.battery { 12 } else { 32 } * 1024 * 1024;
                    let chunk = if play {
                        ((fps * 0.8).ceil().clamp(4., 48.) as i64)
                            .min((cap / bytes_per_frame).max(1))
                    } else {
                        1
                    };
                    loop {
                        if cancel.cancelled() {
                            break;
                        }
                        let count = if !play {
                            1
                        } else if reverse {
                            chunk.min(at - a + 1)
                        } else {
                            chunk.min(b - at)
                        };
                        if count <= 0 {
                            break;
                        }
                        let first = if play && reverse { at - count + 1 } else { at };
                        let result = if let Some(hit) = cache.lookup(first, count, play) {
                            Ok(hit)
                        } else {
                            frames(&store, &q, first, count, width, proxy, play, &cancel)
                                .map(|data| {
                                    let data = Arc::new(data);
                                    if !cancel.cancelled() {
                                        cache.insert(data.clone())
                                    }
                                    data
                                })
                                .map_err(|e| format!("{e:#}"))
                        };
                        let failed = result.is_err();
                        if tx.send(result).is_err() {
                            break;
                        }
                        context.request_repaint();
                        if !play || failed {
                            break;
                        }
                        at += if reverse { -count } else { count };
                    }
                }));
            }
        }
        if self.queue.len() < 2 {
            if let Some(rx) = &self.rx {
                match rx.try_recv() {
                    Ok(Ok(data)) => {
                        if self.playing {
                            if let Some(speaker) = &self.speaker {
                                let mut state = speaker.queue.lock().unwrap();
                                state.paused = self.preroll;
                                let len = sample_span(
                                    data.first,
                                    data.first + data.count as i64,
                                    fps,
                                    48000. / self.rate.abs(),
                                ) as usize;
                                for i in 0..len {
                                    let j = (i as f64 * self.rate.abs()) as usize;
                                    let j = if self.rate < 0. {
                                        data.samples.len().saturating_div(2).saturating_sub(j + 1)
                                    } else {
                                        j
                                    };
                                    for k in 0..2 {
                                        state.pcm.push_back(
                                            data.samples.get(j * 2 + k).copied().unwrap_or(0.),
                                        )
                                    }
                                }
                            }
                            self.started.get_or_insert_with(Instant::now);
                        }

                        self.queue.push_back(data);
                    }
                    Ok(Err(e)) => {
                        self.error = e;
                        self.stop();
                        return;
                    }
                    Err(mpsc::TryRecvError::Disconnected) => self.rx = None,
                    _ => {}
                }
            }
        }
        if let Some(t) = self.started {
            let elapsed = if self.preroll {
                0.
            } else if let Some(s) = &self.speaker {
                let state = s.queue.lock().unwrap();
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
        if let Some(t) = &self.texture {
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
                "No picture",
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
    tx: mpsc::Sender<Request>,
    rx: mpsc::Receiver<(Request, Result<Arc<Frames>, String>, Duration, bool)>,
    last: Request,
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
    pub fn scrub_to(&mut self, ctx: &Context, s: &Store, p: &Project, frame: i64) {
        let end = self.source.as_ref().unwrap_or(p).end();
        if end <= 0 {
            return;
        }
        let frame = frame.clamp(0, end - 1);
        let sound = self.scrub_audio && self.speaker.is_some();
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
            let _ = state.tx.send(state.last);
            self.frame = frame;
            return;
        }
        self.stop();
        self.error.clear();
        self.frame = frame;
        self.dirty = false;
        self.cancel = Cancel::default();
        let token = self.cancel.clone();
        let project = self.source.as_ref().unwrap_or(p).clone();
        let s = s.clone();
        let ctx = ctx.clone();
        let width = self
            .width
            .min(if project.settings.battery { 320 } else { 480 });
        let proxy = self.proxy;
        let (tx, requests) = mpsc::channel::<Request>();
        let (result, rx) = mpsc::sync_channel(1);
        let last = Request {
            frame,
            reverse,
            generation: 0,
            sound,
            sent: Instant::now(),
        };
        let _ = tx.send(last);
        self.scrub = Some(Scrub { tx, rx, last });
        let cache = if project.settings.battery { 8 } else { 24 };
        self.workers.push(thread::spawn(move || {
            let cache = FrameCache::new(cache * 1024 * 1024);
            let fps = project.settings.fps;
            let span = (fps * 0.145).ceil().clamp(2., 12.) as i64;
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
                let first = if request.reverse {
                    (frame + 1 - span).max(0)
                } else {
                    frame
                };
                let count = (end - first).min(span);
                let hit = cache
                    .lookup(frame, 1, false)
                    .filter(|block| !request.sound || !block.samples.is_empty());
                let cached = hit.is_some();
                let data = if let Some(block) = hit {
                    Ok(block)
                } else {
                    frames(
                        &s,
                        &project,
                        first,
                        count,
                        width,
                        proxy,
                        request.sound,
                        &token,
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
        let Ok((request, result, decode, cached)) = state.rx.try_recv() else {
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
        if request.sound
            && self.scrub_audio
            && let Some(device) = &self.speaker
        {
            let pcm = adovinci::cache::snippet(&block.samples, index, block.count, request.reverse);
            let mut queue = device.queue.lock().unwrap();
            queue.pcm.clear();
            queue.pcm.extend(pcm);
        }
    }
    fn show_frame(&mut self, ctx: &Context, data: &Frames, index: usize) {
        let n = data.size[0] * data.size[1] * 3;
        let from = index * n;
        self.rgb.clear();
        self.rgb.extend_from_slice(&data.rgb[from..from + n]);
        self.size = data.size;
        let img = ColorImage::from_rgb(data.size, &self.rgb);
        if let Some(t) = &mut self.texture {
            t.set(img, TextureOptions::LINEAR)
        } else {
            self.texture = Some(ctx.load_texture("program", img, TextureOptions::LINEAR))
        }
    }
}
