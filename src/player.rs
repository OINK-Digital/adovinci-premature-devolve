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
        self.stop()
    }
}
impl Player {
    pub fn invalidate(&mut self) {
        self.snapshot = None;
        self.last = None;
        self.dirty = true;
    }
    pub fn stop(&mut self) {
        self.cancel.cancel();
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
                let budget = if q.settings.battery { 32 } else { 96 };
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
                thread::spawn(move || {
                    if !play {
                        // Coalesce rapid scrub events before launching an external decoder.
                        thread::sleep(Duration::from_millis(24));
                        if cancel.cancelled() {
                            return;
                        }
                    }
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
                });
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
                let n = data.size[0] * data.size[1] * 3;
                let from = i as usize * n;
                self.rgb.clear();
                self.rgb.extend_from_slice(&data.rgb[from..from + n]);
                self.size = data.size;
                let img = ColorImage::from_rgb(data.size, &self.rgb);
                if let Some(t) = &mut self.texture {
                    t.set(img, TextureOptions::LINEAR)
                } else {
                    self.texture = Some(ctx.load_texture("program", img, TextureOptions::LINEAR))
                }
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
