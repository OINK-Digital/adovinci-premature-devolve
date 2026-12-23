use super::masking::{Brush, Tune};
use super::*;

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
struct Mix {
    gain: f32,
    mute: bool,
    limit: bool,
    compress: bool,
    gate: bool,
}
impl Default for Mix {
    fn default() -> Self {
        Self {
            gain: 0.,
            mute: false,
            limit: true,
            compress: false,
            gate: false,
        }
    }
}
impl Mix {
    fn apply(&self, m: &Recorder) {
        let mut state = m.state.lock().unwrap();
        state.gain = self.gain.clamp(-36., 36.);
        state.limit = self.limit;
        state.mute = self.mute;
        state.compress = self.compress;
        state.gate = self.gate;
    }
    fn ui(&mut self, ui: &mut Ui, m: &Recorder, caption: &str) {
        let level = m.state.lock().unwrap().peak;
        let db = 20. * level.max(0.00001).log10();
        ui.horizontal(|ui| {
            label(ui, caption);
            ui.colored_label(if db >= 0. { CORAL } else { MINT }, format!("{db:.1} dBFS"));
            if db >= 0. {
                ui.small(if self.limit { "LIMIT" } else { "CLIP" });
            }
        });
        ui.add(
            ProgressBar::new(((60. + db) / 60.).clamp(0., 1.)).fill(if db >= 0. {
                CORAL
            } else {
                MINT
            }),
        );
        ui.add(
            Slider::new(&mut self.gain, -36.0..=36.)
                .text("Gain")
                .suffix(" dB"),
        );
        ui.horizontal_wrapped(|ui| {
            ui.checkbox(&mut self.mute, "Mute");
            ui.checkbox(&mut self.limit, "Limiter");
            if caption == "Mic" {
                ui.checkbox(&mut self.compress, "Compress");
                ui.checkbox(&mut self.gate, "Noise gate");
            }
        });
        self.apply(m);
    }
}
use serde::{Deserialize, Serialize};
use std::{
    io::{Read, Write},
    process::{ChildStdin, Command, Stdio},
    sync::{Arc, Mutex},
};

type Source = (String, Vec<String>);

#[derive(Default, Deserialize)]
struct Devices {
    cameras: Vec<Source>,
    screens: Vec<Source>,
    model: bool,
    #[serde(skip)]
    mics: Vec<String>,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Layout {
    screen: bool,
    camera: bool,
    mic: bool,
    desktop: bool,
    display: String,
    webcam: String,
    input: String,
    matte: bool,
    feather: f32,
    tune: Tune,
    smooth: f32,
    quality: u32,
    mic_mix: Mix,
    desktop_mix: Mix,
    flip: bool,
    crop: f32,
    vertical: f32,
    x: f32,
    y: f32,
    scale: f32,
    side: bool,
    countdown: u32,
    limit720: bool,
}
impl Default for Layout {
    fn default() -> Self {
        Self {
            screen: true,
            camera: true,
            mic: true,
            desktop: false,
            display: String::new(),
            webcam: String::new(),
            input: String::new(),
            matte: false,
            feather: 0.,
            tune: Tune::default(),
            smooth: 0.08,
            quality: 384,
            mic_mix: Mix::default(),
            desktop_mix: Mix::default(),
            flip: false,
            crop: 0.,
            vertical: 0.,
            x: 0.81,
            y: 0.81,
            scale: 0.34,
            side: false,
            countdown: 3,
            limit720: false,
        }
    }
}

fn python(mode: &str) -> Command {
    #[cfg(target_os = "macos")]
    let mut c = std::env::var_os("HOME")
        .map(|home| PathBuf::from(home).join(".adovinci/studio/bin/python3"))
        .filter(|path| path.is_file())
        .map(Command::new)
        .unwrap_or_else(|| command("python3"));
    #[cfg(not(target_os = "macos"))]
    let mut c = command(if cfg!(windows) { "python" } else { "python3" });
    c.args(["-I", "-X", "utf8", "-c", include_str!("studio.py"), mode]);
    #[cfg(target_os = "macos")]
    if let Ok(exe) = std::env::current_exe() {
        let helper = exe.with_file_name("ado-screen");
        if helper.is_file() {
            c.env("ADOVINCI_SCREEN_HELPER", helper);
        }
        if let Some(contents) = exe.parent().and_then(|dir| dir.parent()) {
            let models = contents.join("Resources/models");
            if models.is_dir() {
                c.env("ADOVINCI_BUNDLED_MODELS", models);
            }
        }
    }
    #[cfg(target_os = "macos")]
    if let Some(path) = std::env::var_os("PATH") {
        c.env(
            "PATH",
            format!(
                "/opt/homebrew/opt/ffmpeg-full/bin:/opt/homebrew/bin:/usr/local/bin:{}",
                path.to_string_lossy()
            ),
        );
    }
    c
}

fn list() -> Result<Devices> {
    let output = python("list")
        .output()
        .context("Recording Studio needs Python 3")?;
    ensure!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let mut devices: Devices = serde_json::from_slice(&output.stdout)?;
    devices.mics = inputs();
    #[cfg(windows)]
    {
        let mut monitors = display_info::DisplayInfo::all().map_err(|e| anyhow::anyhow!("{e}"))?;
        monitors.sort_by_key(|d| !d.is_primary);
        for (i, d) in monitors.iter().enumerate().rev() {
            let size = format!("{}x{}", d.width, d.height);
            devices.screens.insert(
                0,
                (
                    format!("Display {} · {size} ({}, {})", i + 1, d.x, d.y),
                    [
                        "-f",
                        "gdigrab",
                        "-framerate",
                        "30",
                        "-offset_x",
                        &d.x.to_string(),
                        "-offset_y",
                        &d.y.to_string(),
                        "-video_size",
                        &size,
                        "-i",
                        "desktop",
                    ]
                    .map(String::from)
                    .to_vec(),
                ),
            );
        }
    }
    Ok(devices)
}

// Latest frames replace stale previews. An idle UI cannot back up capture or encoding.
#[derive(Default)]
struct Preview {
    screen_ended: Option<String>,
    screen: Option<ColorImage>,
    camera: Option<(::image::RgbaImage, bool)>,
    keys: Vec<u8>,
    registered: Vec<u8>,
    percent: u8,
}
struct Worker {
    pipe: Option<ChildStdin>,
    frames: Arc<Mutex<Preview>>,
    result: mpsc::Receiver<Result<()>>,
}
impl Worker {
    fn spawn(mut cmd: Command) -> Result<Self> {
        let mut child = cmd
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        let pipe = child.stdin.take();
        let mut stdout = child.stdout.take().unwrap();
        let mut stderr = child.stderr.take().unwrap();
        let frames = Arc::new(Mutex::new(Preview::default()));
        let latest = frames.clone();
        let (tx, result) = mpsc::channel();
        thread::spawn(move || {
            let errors = thread::spawn(move || {
                let mut bytes = vec![];
                let mut block = [0; 4096];
                while let Ok(n @ 1..) = stderr.read(&mut block) {
                    bytes.extend_from_slice(&block[..n]);
                    if bytes.len() > 16384 {
                        bytes.drain(..8192);
                    }
                }
                bytes
            });
            let read = (|| -> Result<()> {
                loop {
                    let mut header = [0u8; 5];
                    stdout.read_exact(&mut header)?;
                    let len = u32::from_le_bytes(header[1..].try_into()?) as usize;
                    ensure!(len <= 8_000_000, "Invalid preview packet");
                    let mut data = vec![0; len];
                    stdout.read_exact(&mut data)?;
                    match header[0] {
                        b'D' => return Ok(()),
                        b'W' => {
                            let mut slot = latest.lock().unwrap();
                            slot.screen = None;
                            slot.screen_ended = Some(String::from_utf8(data)?);
                        }
                        b'H' => latest.lock().unwrap().registered = data,
                        b'K' => latest.lock().unwrap().keys.extend(data),
                        b'P' => {
                            latest.lock().unwrap().percent = std::str::from_utf8(&data)?.parse()?
                        }
                        tag => {
                            let rgba = ::image::load_from_memory(&data)?.into_rgba8();
                            let mut slot = latest.lock().unwrap();
                            if tag == b'S' {
                                if slot.screen_ended.is_some() {
                                    continue;
                                }
                                slot.screen = Some(ColorImage::from_rgba_unmultiplied(
                                    [rgba.width() as _, rgba.height() as _],
                                    &rgba,
                                ))
                            } else {
                                slot.camera = Some((rgba, tag == b'M'))
                            }
                        }
                    }
                }
            })();
            if read.is_err() {
                let _ = child.kill();
            }
            let status = child.wait();
            let bytes = errors.join().unwrap_or_default();
            let message = String::from_utf8_lossy(&bytes);
            // Show the stream failure without unrelated AVFoundation warnings.
            let message = message.lines().last()
                .and_then(|line| line.strip_prefix("RuntimeError: "))
                .filter(|line| line.starts_with("Screen ") || line.starts_with("Webcam "))
                .unwrap_or(&message);
            let _ = tx.send(match status {
                Ok(s) if s.success() => read,
                _ => Err(anyhow::anyhow!("Recording worker stopped. {message}")),
            });
        });
        Ok(Self {
            pipe,
            frames,
            result,
        })
    }
    fn send(&mut self, data: Value) -> Result<()> {
        writeln!(self.pipe.as_mut().context("Source closed")?, "{data}")?;
        Ok(())
    }
    fn stop(&mut self) {
        let _ = self.send(json!({"quit":true}));
        self.pipe.take();
    }
}

struct Mask {
    media: String,
    clip: String,
    path: PathBuf,
}
struct Take {
    layout: Layout,
    dir: PathBuf,
    start: Instant,
    audio: Vec<PathBuf>,
    pause: Option<Instant>,
}
#[derive(Default)]
pub(super) struct Studio {
    pub open: bool,
    brush: Brush,
    monitor: Option<Speaker>,
    calibration: Option<Instant>,
    pub gains: Map<f32>,
    pending: Option<Take>,
    name: String,
    hotkeys: Vec<u8>,
    pressed: Vec<u8>,
    masked: bool,
    pub layout: Layout,
    pub saved: Option<Layout>,
    devices: Devices,
    loading: Option<thread::JoinHandle<Result<Devices>>>,
    worker: Option<Worker>,
    mic: Option<Recorder>,
    desktop: Option<Recorder>,
    screen: Option<TextureHandle>,
    camera: Option<TextureHandle>,
    countdown: Option<Instant>,
    take: Option<Take>,
    mask: Option<Mask>,
    stopping: bool,
    message: String,
    drag: Option<(Layout, Pos2, Vec2)>,
}

fn source(list: &[Source], name: &str, on: bool) -> Result<Vec<String>> {
    if !on {
        return Ok(vec![]);
    }
    Ok(list
        .iter()
        .find(|s| s.0 == name)
        .context("Select a connected source first")?
        .1
        .clone())
}
impl Studio {
    pub fn restore(storage: Option<&dyn eframe::Storage>) -> Self {
        Self {
            gains: storage
                .and_then(|s| eframe::get_value(s, "studio_gains"))
                .unwrap_or_default(),
            layout: storage
                .and_then(|s| eframe::get_value(s, "studio_layout"))
                .unwrap_or_default(),
            saved: storage.and_then(|s| eframe::get_value(s, "studio_saved")),
            ..Default::default()
        }
    }
    pub fn busy(&self) -> bool {
        self.countdown.is_some()
            || self.take.is_some()
            || self.pending.is_some()
            || self.mask.is_some()
            || self.stopping
    }
    pub fn background(&self) -> bool {
        self.countdown.is_some() || self.take.is_some() || self.stopping
    }
    pub fn bar(&mut self, ui: &mut Ui) {
        if self.stopping {
            ui.label("Finishing…");
            return;
        }
        if let Some(deadline) = self.countdown {
            ui.label(format!(
                "Starting in {:.1}",
                deadline
                    .saturating_duration_since(Instant::now())
                    .as_secs_f32()
            ));
            if ui.button("Cancel").clicked() {
                self.countdown = None;
                self.set_open(true)
            }
        } else if let Some(t) = &self.take {
            let sec = (t.pause.unwrap_or_else(Instant::now) - t.start).as_secs();
            ui.colored_label(CORAL, format!("● {:02}:{:02}", sec / 60, sec % 60));
            if ui
                .button(if t.pause.is_some() { "Resume" } else { "Pause" })
                .on_hover_text("F10")
                .clicked()
            {
                self.toggle_pause()
            }
            if ui.button("Stop").on_hover_text("F9").clicked() {
                self.stop()
            }
            if ui.button("Studio").on_hover_text("F11").clicked() {
                self.set_open(true)
            }
        }
    }
    fn refresh(&mut self) {
        self.loading = Some(thread::spawn(list));
        self.message = "Looking for sources…".into();
    }
    fn connect(&mut self, settings: &Settings) -> Result<()> {
        let l = &self.layout;
        ensure!(l.screen || l.camera, "Enable a screen or webcam");
        let screen = source(&self.devices.screens, &l.display, l.screen)?;
        let camera = source(&self.devices.cameras, &l.webcam, l.camera)?;
        let mic = if l.mic {
            Some(Recorder::open(&l.input)?)
        } else {
            None
        };
        let desktop = if l.desktop && cfg!(windows) {
            Some(Recorder::device("", true)?)
        } else {
            None
        };
        let mut worker = Worker::spawn(python("capture"))?;
        let limit = if l.limit720 { 1280.0 } else { 1920.0 };
        let factor = (limit / settings.width.max(settings.height) as f64).min(1.);
        let dim = |v: u32| ((v as f64 * factor / 2.).round() as u32).max(1) * 2;
        worker.send(
            json!({"screen":screen,"camera":camera,"matte":l.camera && l.matte,"smooth":l.smooth,"quality":l.quality,"hotkeys":true,
            "size":[dim(settings.width),dim(settings.height)]}),
        )?;
        if let Some(m) = &mic {
            l.mic_mix.apply(m)
        }
        if let Some(d) = &desktop {
            l.desktop_mix.apply(d)
        }
        self.hotkeys.clear();
        self.worker = Some(worker);
        self.mic = mic;
        self.desktop = desktop;
        self.message = "Opening sources…".into();
        Ok(())
    }
    fn ready(&self) -> bool {
        self.worker.is_some()
            && !self.stopping
            && self.mask.is_none()
            && (!self.layout.screen || self.screen.is_some())
            && (!self.layout.camera || (self.camera.is_some() && self.masked == self.layout.matte))
    }
    fn begin(&mut self, store: &Store) -> Result<()> {
        let dir = store
            .data()
            .join("Recordings")
            .join(format!("Studio-{}", uid()));
        fs::create_dir_all(&dir)?;
        fs::write(
            dir.join("layout.json"),
            serde_json::to_vec_pretty(&self.layout)?,
        )?;
        self.monitor = None;
        if let Some(m) = &self.mic {
            m.state.lock().unwrap().monitor = None
        }
        self.calibration = None;
        let start = Instant::now();
        self.take = Some(Take {
            layout: self.layout.clone(),
            dir: dir.clone(),
            start,
            audio: vec![],
            pause: None,
        });
        for (name, r) in [("Mic", &mut self.mic), ("Desktop", &mut self.desktop)] {
            if let Some(r) = r {
                r.start_file(&dir, name, Some(start))?;
            }
        }
        self.worker
            .as_mut()
            .context("No capture")?
            .send(json!({"record":dir}))?;
        self.message.clear();
        self.set_open(false);
        Ok(())
    }
    fn set_open(&mut self, on: bool) {
        self.open = on;
        if let Some(w) = &mut self.worker {
            let _ = w.send(json!({"preview":on}));
        }
    }
    fn toggle_pause(&mut self) {
        if self.stopping {
            return;
        }
        if let Some(t) = &mut self.take {
            let now = Instant::now();
            if let Some(p) = t.pause.take() {
                t.start += now - p
            } else {
                t.pause = Some(now)
            }
            let paused = t.pause.is_some();
            for m in [&self.mic, &self.desktop].into_iter().flatten() {
                m.pause_capture(paused, now)
            }
            if let Some(w) = &mut self.worker {
                let _ = w.send(json!({"pause":paused}));
            }
        }
    }
    fn stop(&mut self) {
        self.countdown = None;
        self.monitor = None;
        self.calibration = None;
        if let Some(w) = &mut self.worker {
            w.stop();
            self.stopping = true;
        }
        for mut r in [self.mic.take(), self.desktop.take()].into_iter().flatten() {
            if r.path.is_some() {
                match r.finish() {
                    Ok(path) => {
                        if let Some(t) = &mut self.take {
                            t.audio.push(path)
                        }
                    }
                    Err(e) => self.message = format!("Audio error • {e:#}"),
                }
            }
        }
    }
    fn update_frames(&mut self, ctx: &Context) -> Option<Result<()>> {
        let worker = self.worker.as_ref()?;
        let mut latest = worker.frames.lock().unwrap();
        self.hotkeys.clone_from(&latest.registered);
        self.pressed.append(&mut latest.keys);
        let camera = latest.camera.take();
        let screen = latest.screen.take();
        if let Some(reason) = &latest.screen_ended {
            self.screen = None;
            self.message.clone_from(reason);
            if self.countdown.take().is_some() {
                self.open = true;
            }
        }
        drop(latest);
        let camera = camera.map(|(rgba, masked)| {
            self.masked = masked;
            if masked {
                self.layout.tune.process(rgba, &self.brush)
            } else {
                ColorImage::from_rgba_unmultiplied([rgba.width() as _, rgba.height() as _], &rgba)
            }
        });
        for (slot, frame, name) in [
            (&mut self.camera, camera, "webcam"),
            (&mut self.screen, screen, "display"),
        ] {
            if let Some(frame) = frame {
                if let Some(tex) = slot {
                    tex.set(frame, TextureOptions::LINEAR)
                } else {
                    *slot = Some(ctx.load_texture(name, frame, TextureOptions::LINEAR))
                }
            }
        }
        match worker.result.try_recv() {
            Ok(result) => Some(result),
            Err(mpsc::TryRecvError::Empty) => None,
            _ => Some(Err(anyhow::anyhow!("Capture worker disconnected"))),
        }
    }
}

impl Editor {
    pub(super) fn open_studio(&mut self) {
        if self.studio.worker.is_some() {
            self.studio.set_open(true);
            return;
        }
        self.player.stop();
        self.voice.mic = None;
        self.dialog.clear();
        self.studio.open = true;
        self.studio.refresh();
    }
    pub(super) fn mask_clip(&mut self, id: &str) -> Result<()> {
        ensure!(!self.studio.busy(), "Finish the recording first");
        let c = &self.p.clips[self.p.index(id)?];
        let m = self.p.asset(&c.media)?;
        let s = self.store.as_ref().context("Open a project")?;
        let original = s.locate(m, false)?;
        let dir = s.data().join("Recordings").join("Masks");
        fs::create_dir_all(&dir)?;
        let path = dir.join(format!("{}.mkv", uid()));
        let mut cmd = python("mask");
        cmd.arg(original).arg(&path);
        let worker = Worker::spawn(cmd)?;
        self.player.stop();
        self.studio.worker = Some(worker);
        self.studio.mask = Some(Mask {
            media: m.id.clone(),
            clip: id.into(),
            path,
        });
        self.studio.open = true;
        self.studio.message.clear();
        Ok(())
    }
    fn recover_take(&mut self, dir: PathBuf) -> Result<()> {
        let mut layout: Layout = serde_json::from_slice(&fs::read(dir.join("layout.json"))?)?;
        layout.screen &= dir.join("Screen.mkv").is_file();
        layout.camera &= dir.join("Webcam.mkv").is_file();
        ensure!(
            layout.screen || layout.camera,
            "No recorded video in this folder"
        );
        let mut audio = vec![];
        for (prefix, enabled) in [("Mic-", &mut layout.mic), ("Desktop-", &mut layout.desktop)] {
            let wav = fs::read_dir(&dir)?.flatten().map(|e| e.path()).find(|p| {
                p.file_name()
                    .and_then(|s| s.to_str())
                    .is_some_and(|s| s.starts_with(prefix) && s.ends_with(".wav"))
            });
            *enabled = wav.is_some();
            if let Some(path) = wav {
                audio.push(path)
            }
        }
        self.studio.name = "Recovered recording".into();
        self.studio.pending = Some(Take {
            layout,
            dir,
            audio,
            start: Instant::now(),
            pause: None,
        });
        Ok(())
    }
    fn save_recording(&mut self) -> Result<()> {
        let t = self.studio.pending.as_ref().context("No recording")?;
        let l = &t.layout;
        let name = self.studio.name.trim().to_owned();
        ensure!(!name.is_empty(), "Enter a recording name");
        let store = self.store.as_ref().context("No project")?;
        let mut files = vec![];
        if l.screen {
            files.push(("Screen", t.dir.join("Screen.mkv")))
        }
        if l.camera {
            files.push(("Webcam", t.dir.join("Webcam.mkv")))
        }
        ensure!(
            t.audio.len() == usize::from(l.mic) + usize::from(l.desktop),
            "Audio recording incomplete"
        );
        for (i, path) in t.audio.iter().enumerate() {
            files.push((
                if i == 0 && l.mic {
                    "Microphone"
                } else {
                    "Desktop"
                },
                path.clone(),
            ))
        }
        let link = uid();
        let mut ops = vec![];
        let mut tasks = vec![];
        let mut first = None;
        for (role, path) in files {
            let mut m = probe(store, &path)?;
            ensure!(
                m.duration * self.p.settings.fps >= 1.,
                "Recording is too short"
            );
            m.name = format!("{name} · {role}");
            m.studio_take = link.clone();
            m.bin = self.assets.bin.clone().unwrap_or_default();
            let mut part = RecordingPart {
                name: name.clone(),
                role: role.into(),
                ..Default::default()
            };
            if role == "Webcam" {
                part.params = l.params();
                l.tune.store(&mut part.params);
                part.paint = l.tune.strokes.clone();
                let mask = t.dir.join("Mask.mkv");
                if l.matte && mask.is_file() {
                    let info = probe(store, &mask)?;
                    ensure!(
                        (info.duration - m.duration).abs() < 0.05,
                        "Mask duration differs from the webcam. Originals kept."
                    );
                    m.matte = store.relative(&mask);
                    part.params.insert("remove_background".into(), 1.);
                }
            } else if role == "Screen" && l.camera && l.side {
                part.params.insert("x".into(), -0.16);
                part.params.insert("scale".into(), 0.68);
            }
            if m.audio {
                tasks.push(Task::Process(m.id.clone(), "Index".into()));
                if role == "Microphone" && self.p.settings.auto_transcribe {
                    tasks.push(Task::Process(m.id.clone(), "Auto speech".into()));
                }
            }
            first.get_or_insert(m.id.clone());
            m.recording = Some(part);
            ops.push(json!({"op":"add_media","value":m}));
        }
        let first = first.context("Empty recording")?;
        self.change("apply", ops);
        ensure!(self.p.asset(&first).is_ok(), "{}", self.status);
        self.jobs.extend(tasks);
        self.assets.query.clear();
        self.assets.filter = "All".into();
        self.assets.select(first);
        self.status = format!("Saved {name} in the media library");
        self.studio.pending = None;
        self.studio.open = false;
        Ok(())
    }
    fn finish_studio(&mut self, result: Result<()>) {
        let cancelled = self.studio.stopping;
        self.studio.worker = None;
        self.studio.hotkeys.clear();
        self.studio.pressed.clear();
        self.studio.stop();
        self.studio.stopping = false;
        self.studio.screen = None;
        self.studio.camera = None;
        self.studio.drag = None;
        if let Some(mask) = self.studio.mask.take() {
            self.studio.open = false;
            if cancelled {
                self.status = "Background removal cancelled. Original retained.".into();
                return;
            }
            if let Err(e) = result {
                self.status = format!("Original retained • background removal failed: {e:#}");
                return;
            }
            let s = self.store.as_ref().unwrap();
            if !self
                .p
                .clips
                .iter()
                .any(|c| c.id == mask.clip && c.media == mask.media)
            {
                return;
            }
            let mut params = self
                .p
                .clips
                .iter()
                .find(|c| c.id == mask.clip)
                .unwrap()
                .params
                .clone();
            params.insert("remove_background".into(), 1.);
            self.change(
                "apply",
                vec![
                    json!({"op":"media","id":mask.media,"value":{"matte":s.relative(&mask.path)}}),
                    json!({"op":"clip","id":mask.clip,"value":{"params":params}}),
                ],
            );
            return;
        }
        if let Some(t) = self.studio.take.take() {
            self.studio.open = true;
            if let Err(e) = result {
                self.studio.message =
                    format!("{e:#} • Recover readable files from {}", t.dir.display());
            } else {
                self.studio.name = chrono::Local::now()
                    .format("Recording %Y-%m-%d %H-%M")
                    .to_string();
                self.studio.pending = Some(t);
            }
        } else if let Err(e) = result {
            self.studio.open = true;
            self.studio.message = format!("{e:#}");
        }
    }
    pub(super) fn recording_ui(&mut self, ctx: &Context) {
        ctx.request_repaint_after(Duration::from_millis(32));
        if let Some(result) = self.studio.update_frames(ctx) {
            self.finish_studio(result);
            if !self.studio.open {
                return;
            }
        }
        if self.studio.pending.is_some() {
            let mut save = false;
            let mut leave = false;
            let st = &mut self.studio;
            CentralPanel::default().show(ctx, |ui| {
                ui.vertical_centered(|ui| {
                    ui.add_space(ui.available_height() * 0.23);
                    ui.heading("Save recording");
                    ui.small(
                        "One library item. Drag it to the timeline for linked, editable tracks.",
                    );
                    ui.add_space(12.);
                    let r = ui.add(TextEdit::singleline(&mut st.name).desired_width(380.));
                    ui.label(&st.message);
                    save = ui
                        .add_enabled(
                            !st.name.trim().is_empty(),
                            Button::new("Save to media library"),
                        )
                        .clicked()
                        || r.lost_focus() && ui.input(|i| i.key_pressed(eframe::egui::Key::Enter));
                    leave = ui
                        .button("Keep files only")
                        .on_hover_text("Skip the library. Recover this folder later in Studio.")
                        .clicked();
                    ui.small(st.pending.as_ref().unwrap().dir.display().to_string());
                });
            });
            if save && let Err(e) = self.save_recording() {
                self.studio.message = format!("{e:#}")
            }
            if leave {
                self.studio.pending = None;
                self.studio.open = false;
            }
            return;
        }
        let st = &mut self.studio;
        if st.loading.as_ref().is_some_and(|j| j.is_finished()) {
            match st
                .loading
                .take()
                .unwrap()
                .join()
                .unwrap_or_else(|_| Err(anyhow::anyhow!("Source discovery failed")))
            {
                Ok(d) => {
                    st.devices = d;
                    st.message.clear();
                    for (key, choices) in [
                        (&mut st.layout.display, &st.devices.screens),
                        (&mut st.layout.webcam, &st.devices.cameras),
                    ] {
                        if let Some(first) = choices.first()
                            && (key.is_empty() || first.1.first().is_some_and(|arg| arg == "mac-picker"))
                        {
                            key.clone_from(&first.0)
                        }
                    }
                }
                Err(e) => st.message = format!("{e:#}"),
            }
        }
        if st.ready() && st.message == "Opening sources…" {
            st.message.clear()
        }
        let error = [&st.mic, &st.desktop]
            .into_iter()
            .flatten()
            .find_map(|m| m.state.lock().unwrap().error.clone());
        if let Some(e) = error {
            st.stop();
            st.message = e;
        }
        if st
            .countdown
            .is_some_and(|deadline| Instant::now() >= deadline)
        {
            st.countdown = None;
            if let Err(e) = st.begin(self.store.as_ref().unwrap()) {
                st.stop();
                st.message = format!("{e:#}")
            }
        }
        if st.mask.is_some() {
            CentralPanel::default().show(ctx, |ui| {
                ui.vertical_centered(|ui| {
                    ui.add_space(ui.available_height() * 0.35);
                    ui.heading("Removing webcam background");
                    ui.label("The original recording is saved. Preparing a reusable mask locally.");
                    let percent = st.worker.as_ref().unwrap().frames.lock().unwrap().percent;
                    ui.add(
                        ProgressBar::new(percent as f32 / 100.)
                            .desired_width(320.)
                            .show_percentage(),
                    );
                    if ui
                        .add_enabled(!st.stopping, Button::new("Keep original and cancel"))
                        .clicked()
                    {
                        st.stop()
                    }
                });
            });
            return;
        }
        let mut recover = false;
        let pressed = std::mem::take(&mut st.pressed);
        let key = |n, k| {
            pressed.contains(&n) || (!st.hotkeys.contains(&n) && ctx.input(|i| i.key_pressed(k)))
        };
        let hotkey = key(9, eframe::egui::Key::F9);
        let pause = key(10, eframe::egui::Key::F10);
        let toggle = key(11, eframe::egui::Key::F11);
        if pause && st.take.is_some() {
            st.toggle_pause()
        }
        if toggle && st.take.is_some() {
            st.set_open(!st.open)
        }
        if !st.open {
            if hotkey && !st.stopping {
                if st.take.is_some() {
                    st.stop()
                } else {
                    st.countdown = None;
                    st.set_open(true)
                }
            }
            return;
        }
        TopBottomPanel::top("studio_bar").show(ctx, |ui| {
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(!st.busy(), Button::new("← Editor"))
                    .clicked()
                {
                    st.stop();
                    st.open = false;
                    st.worker = None;
                    st.stopping = false;
                    st.camera = None;
                    st.screen = None;
                }
                ui.heading("Recording Studio");
                if st.worker.is_none() && ui.button("Recover take…").clicked() {
                    recover = true;
                }
                ui.separator();
                if st.stopping {
                    ui.spinner();
                    ui.label("Finishing…");
                } else if let Some(t) = &st.take {
                    ui.colored_label(
                        CORAL,
                        format!(
                            "● REC  {}s",
                            (t.pause.unwrap_or_else(Instant::now) - t.start).as_secs()
                        ),
                    );
                    if ui
                        .button(if t.pause.is_some() { "Resume" } else { "Pause" })
                        .clicked()
                    {
                        st.toggle_pause()
                    }
                    if ui.button("Editor   F11").clicked() {
                        st.set_open(false)
                    }
                    if ui.button("Stop   F9").clicked() || hotkey {
                        st.stop()
                    }
                } else if let Some(deadline) = st.countdown {
                    ui.heading(format!(
                        "Starting in {:.0}",
                        deadline
                            .saturating_duration_since(Instant::now())
                            .as_secs_f32()
                            .ceil()
                    ));
                    if ui.button("Cancel").clicked() || hotkey {
                        st.countdown = None
                    }
                } else if st.ready()
                    && (ui
                        .add(Button::new(RichText::new("● Record   F9").color(BASE)).fill(CORAL))
                        .clicked()
                        || hotkey)
                {
                    st.countdown =
                        Some(Instant::now() + Duration::from_secs(st.layout.countdown.into()));
                    st.set_open(false);
                }
            });
        });
        if !st.open {
            return;
        }
        TopBottomPanel::bottom("studio_status").show(ctx,|ui|{
            if st.message.is_empty() {ui.small("30 fps   ·   Separate originals   ·   Stop saves a named recording in the library.");}
            else {ui.colored_label(CORAL,&st.message);}
        });
        SidePanel::left("studio_sources")
            .default_width(280.)
            .show(ctx, |ui| {
                ScrollArea::vertical().show(ui, |ui| st.controls(ui, &self.p.settings));
            });
        CentralPanel::default().show(ctx, |ui| {
            st.canvas(
                ui,
                self.p.settings.width as f32 / self.p.settings.height as f32,
            );
        });
        if recover
            && let Some(dir) = dialog()
                .set_directory(self.store.as_ref().unwrap().data().join("Recordings"))
                .pick_folder()
            && let Err(e) = self.recover_take(dir)
        {
            self.studio.message = format!("Could not recover take • {e:#}");
        }
    }
}

impl Layout {
    fn params(&self) -> Map<f64> {
        [
            ("x", self.x - 0.5),
            ("y", self.y - 0.5),
            ("scale", self.scale),
            ("mask_feather", self.feather),
            ("left", self.crop),
            ("right", self.crop),
            ("top", self.vertical),
            ("bottom", self.vertical),
            ("flip_x", if self.flip { 1. } else { 0. }),
        ]
        .into_iter()
        .map(|(k, v)| (k.into(), v as f64))
        .collect()
    }
    fn camera_size(&self, canvas: Vec2) -> Vec2 {
        let aspect = (16. / 9.) * (1. - 2. * self.crop) / (1. - 2. * self.vertical);
        vec2(
            canvas.x.min(canvas.y * aspect),
            canvas.y.min(canvas.x / aspect),
        ) * self.scale
    }
}

fn choose(ui: &mut Ui, id: &str, value: &mut String, choices: &[Source]) {
    // Keep FFmpeg's original names as keys for saved layouts.
    let label = |name: &str| {
        if cfg!(target_os = "macos") && id == "display"
            && let Some(n) = name.strip_prefix("Capture screen ")
                .and_then(|index| index.parse::<u32>().ok())
        {
            return format!("Display {}", n + 1);
        }
        name.to_owned()
    };
    ComboBox::from_id_salt(id)
        .width(ui.available_width() - 12.)
        .selected_text(if value.is_empty() {
            "Choose source".to_owned()
        } else {
            label(value)
        })
        .show_ui(ui, |ui| {
            for (name, _) in choices {
                ui.selectable_value(value, name.clone(), label(name));
            }
        });
}
impl Studio {
    fn controls(&mut self, ui: &mut Ui, settings: &Settings) {
        let idle = !self.busy() && self.countdown.is_none();
        label(ui, "SOURCES");
        let connected = self.worker.is_some();
        ui.add_enabled_ui(!connected && self.loading.is_none(), |ui| {
            let l = &mut self.layout;
            let old_input = l.input.clone();
            let screen_label = if cfg!(target_os = "macos") { "Screen" } else { "Screen or window" };
            if ui.checkbox(&mut l.screen, screen_label).changed() && !l.screen {
                l.side = false;
                if l.camera {
                    l.x = 0.5;
                    l.y = 0.5;
                    l.scale = 1.;
                    l.crop = 0.;
                    l.vertical = 0.;
                }
            }
            if l.screen {
                if self.devices.screens.first().and_then(|s| s.1.first()).is_some_and(|a| a == "mac-picker") {
                    ui.small("Choose a display in the macOS picker when you start preview.");
                } else {
                    choose(ui, "display", &mut l.display, &self.devices.screens);
                }
            }
            ui.checkbox(&mut l.camera, "Webcam");
            if l.camera {
                choose(ui, "camera", &mut l.webcam, &self.devices.cameras);
            }
            ui.checkbox(&mut l.mic, "Microphone");
            if l.mic {
                ComboBox::from_id_salt("mic")
                    .width(ui.available_width() - 12.)
                    .selected_text(if l.input.is_empty() {
                        "System default"
                    } else {
                        &l.input
                    })
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut l.input, String::new(), "System default");
                        for name in &self.devices.mics {
                            ui.selectable_value(&mut l.input, name.clone(), name);
                        }
                    });
            }
            if old_input != l.input {
                l.mic_mix.gain = *self.gains.get(&l.input).unwrap_or(&0.);
            }
            if cfg!(windows) {
                ui.checkbox(&mut l.desktop, "Desktop audio · default output");
            } else {
                l.desktop = false;
            }
            ui.checkbox(&mut l.limit720, "Limit screen to 720p");
            if ui.button("Refresh sources").clicked() {
                self.refresh()
            }
        });
        if let Some(m) = &self.mic {
            self.layout.mic_mix.ui(ui, m, "Mic");
            self.gains
                .insert(self.layout.input.clone(), self.layout.mic_mix.gain);
            if idle {
                if let Some(end) = self.calibration {
                    ui.label("Speak normally for 4 seconds…");
                    if Instant::now() >= end {
                        let peak = m.state.lock().unwrap().input_peak;
                        if peak > 0.0001 {
                            self.layout.mic_mix.gain = (-9. - 20. * peak.log10()).clamp(-36., 36.);
                            self.layout.mic_mix.apply(m);
                            self.message = "Mic gain set for a −9 dBFS peak".into();
                        } else {
                            self.message = "No usable signal. Check the input.".into()
                        }
                        self.calibration = None;
                    }
                } else if ui.button("Calibrate mic · 4 s").clicked() {
                    m.state.lock().unwrap().input_peak = 0.;
                    self.calibration = Some(Instant::now() + Duration::from_secs(4));
                }
                let mut monitor = self.monitor.is_some();
                if ui
                    .checkbox(&mut monitor, "Monitor until recording · headphones")
                    .changed()
                {
                    self.monitor = if monitor {
                        Speaker::open()
                            .map_err(|e| self.message = e.to_string())
                            .ok()
                    } else {
                        None
                    };
                    m.state.lock().unwrap().monitor =
                        self.monitor.as_ref().map(|s| s.queue.clone());
                }
            }
        }
        if let Some(d) = &self.desktop {
            self.layout.desktop_mix.ui(ui, d, "Desktop");
        }
        if connected {
            ui.small(format!(
                "Global keys: {}",
                self.hotkeys
                    .iter()
                    .map(|k| format!("F{k}"))
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
            if ui
                .add_enabled(idle, Button::new("Disconnect sources"))
                .clicked()
            {
                self.stop()
            }
        } else if ui
            .add_enabled(
                self.loading.is_none(),
                Button::new(RichText::new("Start preview").color(BASE)).fill(MINT),
            )
            .clicked()
            && let Err(e) = self.connect(settings)
        {
            self.message = format!("{e:#}")
        }
        ui.separator();
        ui.add_enabled_ui(idle, |ui| {
            let l = &mut self.layout;
            ui.add(Slider::new(&mut l.countdown, 0..=10).text("Countdown"));
            if l.camera {
                label(ui, "WEBCAM FRAMING");
                let before = (l.matte, l.smooth, l.quality);
                ui.horizontal_wrapped(|ui| {
                    for (name, x, y, scale, crop, side) in [
                        ("Picture in picture", 0.81, 0.81, 0.34, 0., false),
                        ("Presenter", 0.77, 0.53, 0.94, 0.22, false),
                        ("Side by side", 0.84, 0.5, 0.92, 0.33, true),
                        ("Full frame", 0.5, 0.5, 1., 0., false),
                    ] {
                        if ui.button(name).clicked() {
                            l.x = x;
                            l.y = y;
                            l.scale = scale;
                            l.crop = crop;
                            l.vertical = 0.;
                            l.side = side && l.screen;
                            if name == "Presenter" && self.devices.model {
                                l.matte = true
                            }
                        }
                    }
                });
                ui.checkbox(&mut l.matte, "Remove background");
                if l.matte && !self.devices.model {
                    ui.colored_label(
                        CORAL,
                        "Missing ~/.adovinci/models/rvm_mobilenetv3_fp32.onnx",
                    );
                }
                if l.matte {
                    ui.horizontal_wrapped(|ui| {
                        for (n, label) in [(256, "Fast"), (384, "Balanced"), (512, "Detail")] {
                            ui.selectable_value(&mut l.quality, n, label);
                        }
                    });
                    ui.add(Slider::new(&mut l.smooth, 0.0..=0.7).text("Smoothing"));
                    l.tune.controls(ui);
                    self.brush.controls(ui, &mut l.tune);
                }
                if (l.matte, l.smooth, l.quality) != before
                    && let Some(w) = &mut self.worker
                {
                    let _ = w.send(json!({"matte":l.matte,"smooth":l.smooth,"quality":l.quality}));
                }
                ui.checkbox(&mut l.flip, "Mirror webcam");
                ui.add(Slider::new(&mut l.scale, 0.08..=2.).text("Size"));
                ui.add(Slider::new(&mut l.crop, 0.0..=0.44).text("Crop sides"));
                ui.add(Slider::new(&mut l.vertical, 0.0..=0.44).text("Crop height"));
                ui.small("Drag the picture to move it. Drag any corner to resize.");
            }
            ui.separator();
            if ui.button("Save layout").clicked() {
                self.saved = Some(l.clone());
            }
            if ui
                .add_enabled(
                    !connected && self.saved.is_some(),
                    Button::new("Recall saved layout"),
                )
                .clicked()
            {
                *l = self.saved.clone().unwrap();
            }
            ui.small("Record returns to the editor. F9 stops, F10 pauses and F11 shows Studio.");
        });
    }
    fn canvas(&mut self, ui: &mut Ui, aspect: f32) {
        let area = ui.available_rect_before_wrap().shrink(18.);
        let size = vec2(
            area.width().min(area.height() * aspect),
            area.height().min(area.width() / aspect),
        )
        .max(Vec2::splat(2.));
        let rect = Rect::from_center_size(area.center(), size);
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0., Color32::BLACK);
        let l = &self.layout;
        let full = Rect::from_min_max(Pos2::ZERO, pos2(1., 1.));
        if l.matte
            && l.camera
            && (self.brush.active || self.brush.mask)
            && !self.busy()
            && let Some(cam) = &self.camera
        {
            let w = area.width().min(area.height() * 16. / 9.);
            let r = Rect::from_center_size(area.center(), vec2(w, w * 9. / 16.));
            ui.painter().image(cam.id(), r, full, Color32::WHITE);
            self.brush.draw(ui, r, &mut self.layout.tune);
            return;
        }
        if let Some(screen) = &self.screen {
            let target = if l.side && l.camera {
                Rect::from_center_size(rect.center() - vec2(size.x * 0.16, 0.), size * 0.68)
            } else {
                rect
            };
            painter.image(screen.id(), target, full, Color32::WHITE);
        }
        if self.screen.is_none() && self.camera.is_none() {
            painter.text(
                rect.center(),
                Align2::CENTER_CENTER,
                "Select sources and start preview",
                FontId::proportional(18.),
                DIM,
            );
        }
        let Some(cam) = &self.camera else { return };
        let center = rect.min + size * vec2(l.x, l.y);
        let r = Rect::from_center_size(center, l.camera_size(size));
        let mut uv =
            Rect::from_min_max(pos2(l.crop, l.vertical), pos2(1. - l.crop, 1. - l.vertical));
        if l.flip {
            std::mem::swap(&mut uv.min.x, &mut uv.max.x)
        }
        painter.image(cam.id(), r, uv, Color32::WHITE);
        if self.busy() || self.countdown.is_some() {
            return;
        }
        let response = ui.interact(
            r.expand(8.).intersect(rect.expand(8.)),
            ui.id().with("frame"),
            Sense::drag(),
        );
        ui.painter()
            .rect_stroke(r, 0., Stroke::new(1_f32, MINT), StrokeKind::Inside);
        let mut edge = Vec2::ZERO;
        let pointer = ui.input(|i| i.pointer.press_origin().or(i.pointer.hover_pos()));
        for x in [-1., 1.] {
            for y in [-1., 1.] {
                let corner = vec2(x, y);
                let p = center + r.size() * corner * 0.5;
                ui.painter().circle_filled(p, 5., MINT);
                if pointer.is_some_and(|v| v.distance(p) < 14.) {
                    edge = corner;
                }
            }
        }
        if response.hovered() {
            ui.ctx().set_cursor_icon(if edge == Vec2::ZERO {
                CursorIcon::Grab
            } else if edge.x == edge.y {
                CursorIcon::ResizeNwSe
            } else {
                CursorIcon::ResizeNeSw
            });
        }
        if response.drag_started()
            && let Some(p) = pointer
        {
            self.drag = Some((l.clone(), p, edge));
        }
        if response.dragged()
            && let Some((orig, p, dir)) = &self.drag
            && let Some(now) = response.interact_pointer_pos()
        {
            let mut delta = now - *p;
            if *dir != Vec2::ZERO {
                let diagonal = orig.camera_size(size) * *dir;
                let scale = (orig.scale * (1. + delta.dot(diagonal) / diagonal.length_sq()))
                    .clamp(0.08, 2.);
                delta = diagonal * (scale / orig.scale - 1.) * 0.5;
                self.layout.scale = scale;
            }
            self.layout.x = (orig.x + delta.x / size.x).clamp(0., 1.);
            self.layout.y = (orig.y + delta.y / size.y).clamp(0., 1.);
        }
        if response.drag_stopped() {
            self.drag = None
        }
    }
}
