mod camera;
mod dialogs;
mod dialogue;
mod export;
mod inspector;
mod library;
mod masking;
mod studio;
mod timeline;
mod titles;
mod transport;
use crate::{player::Player, sound::*};
use adovinci::{api, media::*, model::*, render::*, store::*};
use anyhow::{Context as _, Result, ensure};
use eframe::egui::*;
use rfd::FileDialog;
use serde_json::{Value, json};
use std::{
    collections::{HashMap, VecDeque},
    fs,
    path::PathBuf,
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};
const MINT: Color32 = Color32::from_rgb(100, 223, 192);
const DIM: Color32 = Color32::from_rgb(187, 198, 213);
const BASE: Color32 = Color32::from_rgb(13, 15, 19);
const PANEL: Color32 = Color32::from_rgb(24, 27, 33);
const CORAL: Color32 = Color32::from_rgb(255, 131, 100);
fn label(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).strong().size(12.).color(DIM));
}
fn combo(ui: &mut Ui, id: &str, v: &mut String, options: &[&str]) {
    ComboBox::from_id_salt(id)
        .selected_text(v.as_str())
        .show_ui(ui, |ui| {
            for &s in options {
                ui.selectable_value(v, s.to_string(), s);
            }
        });
}
fn dialog() -> FileDialog {
    FileDialog::new().add_filter("AdoVinci", &["ado"])
}
fn tc(frame: i64, fps: f64) -> String {
    let secs = (frame as f64 / fps).floor() as i64;
    format!(
        "{:02}:{:02}:{:02}.{:02}",
        secs / 3600,
        secs / 60 % 60,
        secs % 60,
        frame - (secs as f64 * fps).round() as i64
    )
}
use adovinci::processing::{Queue, Task};
enum Msg {
    Scanned(Vec<Task>),
    Added(Media),
    Ready(String, Value, String),
    Done(String),
    Measured(Value),
    Progress(f64),
    Error(String),
}
struct Job {
    task: Task,
    worker: Option<thread::JoinHandle<()>>,
    rx: mpsc::Receiver<Msg>,
    cancel: Cancel,
    background: bool,
    name: String,
    indexing: Option<String>,
    start: Instant,
    progress: f64,
    last_progress: Instant,
}
impl Drop for Job {
    fn drop(&mut self) {
        self.cancel.cancel();
        if let Some(t) = self.worker.take() {
            let _ = t.join();
        }
    }
}
#[derive(Default)]
struct Assets {
    expanded: std::collections::HashSet<String>,
    textures: HashMap<String, TextureHandle>,
    sheet: Option<(PathBuf, TextureHandle)>,
    sheet_index: Option<(PathBuf, std::time::SystemTime, Vec<Value>, usize)>,
    waves: HashMap<String, timeline::Wave>,
    requested: std::collections::HashSet<String>,
    query: String,
    sort: String,
    list: bool,
    filter: String,
    selected: String,
    selection: std::collections::BTreeSet<String>,
    anchor: String,
    bin: Option<String>,
    new_bin: Option<String>,
    remove: Option<library::Removal>,
    next_load: Option<Instant>,
}
#[derive(Default)]
struct Voice {
    mic: Option<Recorder>,
    device: String,
    count: u32,
    latency: i64,
    at: i64,
    arm: Option<Instant>,
    replace: bool,
    track: String,
}
pub struct Editor {
    store: Option<Store>,
    recovery: Option<Store>,
    p: Project,
    player: Player,
    native: Option<crate::native::Native>,
    assets: Assets,
    voice: Voice,
    studio: studio::Studio,
    mask_editor:Option<masking::Edit>,
    camera: Option<camera::Gesture>,
    last_poll: Instant,
    modified: Option<std::time::SystemTime>,
    status: String,
    selected: Vec<String>,
    clipboard: Vec<Clip>,
    keys: Vec<Key>,
    track: String,
    zoom: f32,
    compact_tracks: bool,
    drag: Option<timeline::Drag>,
    scroll_x: Option<f32>,
    snap: bool,
    linked: bool,
    isolated: bool,
    silent: bool,
    box_select: Option<(Pos2, Vec<String>)>,
    mode: String,
    dialogue: dialogue::Dialogue,
    jobs: VecDeque<Task>,
    finished: std::collections::BTreeMap<String, String>,
    last_queue: Option<(usize, usize, Option<Instant>)>,
    queued_hash: Option<blake3::Hash>,
    pending_save: Option<(u64, Vec<Value>)>,
    job: Option<Job>,
    paused: bool,
    dialog: String,
    project_settings: bool,
    codex_brief: String,
    codex_review_only: bool,
    output: Output,
    last_target: f64,
    gpu_probe: Option<thread::JoinHandle<bool>>,
    nvenc: bool,
    mix_report: Option<Value>,
    format: String,
    detach: bool,
    full: bool,
    position: Option<Pos2>,
    display_poll: Instant,
    scope: String,
    preset: String,
    font_picker: titles::FontPicker,
    inspector_selection: String,
    inspector_tab: inspector::Tab,
    ease: String,
    mark: i64,
}
impl Editor {
    pub fn new(cc: &eframe::CreationContext<'_>, file: Option<PathBuf>) -> Self {
        cc.egui_ctx.set_theme(ThemePreference::Dark);
        let mut v = Visuals::dark();
        v.override_text_color = Some(Color32::from_rgb(232, 236, 242));
        v.panel_fill = PANEL;
        v.window_fill = PANEL;
        v.extreme_bg_color = BASE;
        v.selection.bg_fill = Color32::from_rgb(33, 94, 90);
        v.selection.stroke = Stroke::new(1_f32, MINT);
        v.widgets.inactive.bg_fill = Color32::from_rgb(44, 50, 61);
        v.widgets.inactive.weak_bg_fill = v.widgets.inactive.bg_fill;
        cc.egui_ctx.set_visuals(v);
        cc.egui_ctx.style_mut(|s| {
            s.spacing.button_padding = vec2(8., 5.);
            s.spacing.item_spacing = vec2(6., 6.);
        });
        let position = cc.storage.and_then(|s| eframe::get_value(s, "monitor"));
        let mut e = Self {
            store: None,
            recovery: None,
            p: Project::default(),
            player: Player::default(),
            native: None,
            assets: Assets::default(),
            studio: studio::Studio::restore(cc.storage),
            mask_editor:None,
            camera: None,
            voice: Voice {
                count: 3,
                track: "A2".into(),
                ..Default::default()
            },
            last_poll: Instant::now(),
            modified: None,
            status: String::new(),
            selected: vec![],
            clipboard: vec![],
            keys: vec![],
            track: "V1".into(),
            zoom: 3.,
            drag: None,
            scroll_x: Some(0.),
            compact_tracks: false,
            snap: true,
            linked: true,
            isolated: false,
            silent: false,
            box_select: None,
            mode: "place".into(),
            dialogue: Default::default(),
            jobs: VecDeque::new(),
            finished: Default::default(),
            last_queue: None,
            queued_hash: None,
            pending_save: None,
            job: None,
            paused: false,
            dialog: String::new(),
            project_settings: false,
            codex_brief: String::new(),
            codex_review_only: false,
            output: export::defaults(false),
            last_target: 6.,
            gpu_probe: Some(thread::spawn(export::nvenc_available)),
            nvenc: false,
            mix_report: None,
            format: "mp4".into(),
            detach: false,
            full: false,
            position,
            display_poll: Instant::now() - Duration::from_secs(5),
            scope: "Picture".into(),
            preset: "Travel".into(),
            font_picker: Default::default(),
            inspector_selection: String::new(),
            inspector_tab: Default::default(),
            ease: "smooth".into(),
            mark: 0,
        };
        e.player.prefs=cc.storage.and_then(|s|eframe::get_value(s,"playback_settings")).unwrap_or_default();
        match crate::native::Native::new(cc) {
            Ok(native) => {
                e.native=Some(native);
                e.player.native_status="libmpv ready".into();
            }
            Err(err) => e.player.native_status=format!("FFmpeg fallback · {err}"),
        }
        if let Some(file) = file {
            e.open(file, false)
        }
        e
    }
    fn open(&mut self, path: PathBuf, new: bool) {
        if self.studio.busy() {self.status="Finish this recording before changing projects".into();return}
        if !self.leave() {
            return;
        }
        self.recovery = None;
        let res = Store::new(&path).and_then(|s| {
            let p = if new { s.create()? } else { s.read()? };
            Ok((s, p))
        });
        match res {
            Err(e) => {
                self.status = format!("{e:#}");
                if let Ok(s) = Store::new(path)
                    && s.history().is_dir()
                    && s.read().is_err()
                {
                    self.recovery = Some(s)
                }
            }
            Ok((s, p)) => {
                self.job = None;
                self.jobs.clear();
                self.finished.clear();
                self.last_queue = None;
                self.queued_hash = None;
                let queue = Queue::load(&s, &p);
                let mut warning = None;
                match queue {
                    Ok(q) => {
                        self.jobs = q.tasks;
                        self.finished = q.finished;
                    }
                    Err(e) => warning = Some(format!("Could not load saved queue: {e:#}")),
                }
                self.dialogue = Default::default();
                self.codex_brief.clear();
                self.codex_review_only = false;
                self.drag = None;
                self.box_select = None;
                self.isolated = false;
                self.linked = true;
                self.silent = false;
                self.scroll_x = Some(0.);
                self.track = p
                    .tracks
                    .iter()
                    .find(|t| t.kind == "video")
                    .map(|t| t.id.clone())
                    .unwrap_or_default();
                self.mix_report = None;
                self.output = export::defaults(self.nvenc);
                self.format = "mp4".into();
                self.paused = false;
                self.assets = Default::default();
                self.voice = Voice {
                    count: 3,
                    track: "A2".into(),
                    ..Default::default()
                };
                self.player.return_to_sequence();
                self.camera = None;
                self.player.clear_picture();
                self.player.rate = 1.;
                self.player.repeat = false;
                self.player.preroll = false;
                self.scope = "Picture".into();
                self.player.invalidate();
                self.player.seek(0);
                self.selected.clear();
                self.clipboard.clear();
                self.modified = fs::metadata(&s.0).and_then(|m| m.modified()).ok();
                self.store = Some(s);
                self.p = p;
                self.status = warning.unwrap_or_else(|| {
                    if self.jobs.is_empty() {
                        "Project ready".into()
                    } else {
                        format!("Resuming {} jobs", self.jobs.len())
                    }
                });
                self.dialog.clear();
                self.mark = 0;
            }
        }
    }
    fn change(&mut self, action: &str, ops: Vec<Value>) {
        let Some(s) = &self.store else { return };
        if self.pending_save.is_some() {
            self.status = "Resolve the unsaved edit before continuing".into();
            return;
        }
        match s.change(self.p.revision, action, &ops) {
            Ok(q) => {
                self.p = q;
                self.modified = fs::metadata(&s.0).and_then(|m| m.modified()).ok();
                self.selected.retain(|id| self.p.index(id).is_ok());
                if let Some(id) = self
                    .player
                    .source
                    .as_ref()
                    .and_then(|p| p.media.first())
                    .map(|m| m.id.clone())
                {
                    if action != "apply"
                        || ops
                            .iter()
                            .any(|op| op["op"] == "settings" || self.player.source.as_ref()
                                .is_some_and(|source| source.media.iter().any(|m| op["id"] == m.id)))
                    {
                        if let Ok(source)=self.p.asset(&id).and_then(|m| self.library_source(m)) {
                            self.player.source=Some(source);
                            self.player.invalidate();
                        } else {
                            self.player.return_to_sequence();
                        }
                    }
                } else if action != "apply" || ops.iter().any(|op| match op["op"].as_str(){
                    Some("add_media"|"add_bin"|"title"|"note")=>false,
                    Some("media")=> self.p.clips.iter().any(|c|op["id"]==c.media),
                    _=>true,
                }) {
                    self.player.invalidate();
                } else {
                    self.player.keep_sequence_cache(self.p.revision);
                }
                self.status = format!("Saved   /   Revision {}", self.p.revision)
            }
            Err(e) => {
                if action == "apply"
                    && self.p.apply(&ops).is_ok()
                    && !e.to_string().contains("conflict")
                {
                    self.pending_save = Some((self.p.revision, ops))
                }
                self.status = format!("{e:#}")
            }
        }
    }
    fn edit(&mut self, op: Value) {
        self.change("apply", vec![op])
    }
    fn poll(&mut self) {
        if self
            .gpu_probe
            .as_ref()
            .is_some_and(|probe| probe.is_finished())
        {
            self.nvenc = self.gpu_probe.take().unwrap().join().unwrap_or(false);
            if self.output == export::defaults(false) {
                self.output = export::defaults(self.nvenc);
            }
        }
        if self.last_poll.elapsed() < Duration::from_millis(350) {
            return;
        }
        self.last_poll = Instant::now();
        let Some(s) = &self.store else { return };
        let stamp = fs::metadata(&s.0).and_then(|m| m.modified()).ok();
        if stamp != self.modified {
            match s.read() {
                Ok(q) => {
                    self.modified = stamp;
                    if q.revision != self.p.revision {
                        self.p = q;
                        self.selected.clear();
                        self.player.return_to_sequence();
                        self.player.dirty = true;
                        self.status =
                            format!("Loaded external edit   /   Revision {}", self.p.revision)
                    }
                }
                Err(e) => {
                    self.status = e.to_string();
                    self.modified = stamp;
                    self.recovery = Some(s.clone())
                }
            }
        }
    }
    fn jobs(&mut self, ctx: &Context) {
        if let Some(j) = &mut self.job {
            j.cancel.pause(
                self.paused || j.background && (self.player.playing || self.player.scrubbing()),
            );
            let progress = j.cancel.progress();
            if progress > 0. && progress != j.progress {
                j.progress = progress;
                j.last_progress = Instant::now();
            }
            match j.rx.try_recv() {
                Ok(Msg::Progress(v)) => j.progress = v,
                Ok(msg) => {
                    if let Task::Process(id, k) = &j.task {
                        self.finished.insert(
                            format!("{id}/{}", Task::label(k)),
                            match &msg {
                                Msg::Error(e) => format!("Failed • {e}"),
                                _ => "Finished".into(),
                            },
                        );
                    }
                    if let Some(id) = &j.indexing {
                        self.assets.waves.remove(id);
                    }
                    self.job = None;
                    match msg {
                        Msg::Scanned(tasks) => self.jobs.extend(tasks),
                        Msg::Added(m) => {
                            if self.p.media.iter().any(|x| x.fingerprint == m.fingerprint) {
                                self.status = format!("Duplicate skipped   /   {}", m.name)
                            } else {
                                let id = m.id.clone();
                                let mut ops = vec![json!({"op":"add_media","value":m})];
                                if !m.bin.is_empty() && !self.p.bins.contains(&m.bin) {
                                    ops.push(json!({"op":"add_bin","value":m.bin}));
                                }
                                self.change("apply", ops);
                                if self.p.asset(&id).is_err() {
                                    return;
                                }
                                if self.assets.selection.is_empty()
                                    && self.selected.is_empty()
                                    && self.assets.bin.as_ref().is_none_or(|bin| bin == &m.bin)
                                {
                                    self.assets.selected = id.clone();
                                }
                                if (self.p.settings.auto_proxy || m.raw)
                                    && m.width > 0
                                    && !m.still
                                    && m.proxy.is_empty()
                                {
                                    self.jobs
                                        .push_back(Task::Process(id.clone(), "Proxy".into()))
                                }
                                self.jobs
                                    .push_back(Task::Process(id.clone(), "Index".into()));
                                if self.p.settings.auto_transcribe && m.audio {
                                    self.jobs.push_back(Task::Process(id, "Auto speech".into()))
                                }
                            }
                        }
                        Msg::Ready(id, v, hash) => {
                            if self.p.asset(&id).is_ok_and(|m| m.fingerprint == hash) {
                                self.edit(json!({"op":"media","id":id,"value":v}));
                                if !self
                                    .jobs
                                    .iter()
                                    .any(|t| matches!(t,Task::Process(i,k) if i==&id&&k=="Index"))
                                {
                                    self.jobs
                                        .push_back(Task::Process(id.clone(), "Index".into()))
                                }
                            }
                        }
                        Msg::Measured(report) => {
                            self.mix_report = Some(report);
                            self.status = "Audio report ready in Export".into();
                        }
                        Msg::Done(s) => {
                            self.dialogue.invalidate();
                            self.status = s;
                            self.assets.next_load = None
                        }
                        Msg::Error(e) => self.status = e,
                        _ => {}
                    }
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.job = None;
                    self.status = "Worker stopped".into()
                }
                _ => {}
            }
        }
        if self.job.is_some() || self.paused || self.player.playing || self.player.scrubbing() {
            return;
        }
        let Some(task) = self.jobs.pop_front() else {
            return;
        };
        let Some(s) = self.store.clone() else { return };
        let name = match &task {
            Task::Transfer { pack, .. } => if *pack {
                "Preparing travel copy"
            } else {
                "Importing travel edits"
            }
            .into(),
            Task::Scan(_) | Task::ScanInto(..) => "Scanning folders".into(),
            Task::Import(f) | Task::ImportInto(f, _) => format!(
                "Import {}",
                f.file_name().unwrap_or_default().to_string_lossy()
            ),
            Task::Process(id, k) => format!(
                "{k} {}",
                self.p.asset(id).map(|m| m.name.as_str()).unwrap_or("")
            ),
            Task::Measure(..) => "Measuring audio".into(),
            Task::Export(o, path, _) => match path.extension().and_then(|ext| ext.to_str()) {
                Some("png") => "Export PNG".into(),
                Some("wav") => "Export WAV".into(),
                _ => format!("Export / {}", export::encoder_name(&o.codec)),
            },
        };
        let (tx, rx) = mpsc::channel();
        let cancel = Cancel::default();
        self.job = Some(Job {
            task: task.clone(),
            worker: None,
            rx,
            cancel: cancel.clone(),
            background: matches!(
                &task,
                Task::Process(_, _) | Task::Measure(..)
            ),
            name,
            indexing: match &task {
                Task::Process(id, k) if k == "Index" || k == "Waveform" => Some(id.clone()),
                _ => None,
            },
            start: Instant::now(),
            progress: 0.,
            last_progress: Instant::now(),
        });
        let p = self.p.clone();
        let ctx = ctx.clone();
        let worker = thread::spawn(move || {
            let res = (|| -> Result<Msg> {
                match task {
                    Task::Transfer {
                        pack,
                        revision,
                        path,
                    } => {
                        let progress = |v| {
                            let _ = tx.send(Msg::Progress(v));
                            ctx.request_repaint();
                        };
                        if pack {
                            let path =
                                adovinci::travel::pack(&s, revision, &path, &cancel, progress)?;
                            Ok(Msg::Done(format!(
                                "Travel copy ready   /   {}",
                                path.display()
                            )))
                        } else {
                            let project = adovinci::travel::bring_back(
                                &s, revision, &path, &cancel, progress,
                            )?;
                            Ok(Msg::Done(format!(
                                "Travel edits saved   /   Revision {}",
                                project.revision
                            )))
                        }
                    }
                    Task::Scan(list) => Ok(Msg::Scanned(files(&list).into_iter().map(Task::Import).collect())),
                    Task::ScanInto(list, bin) => Ok(Msg::Scanned(library::scan_into(&list, &bin))),
                    Task::Import(f) => Ok(Msg::Added(probe(&s, &f)?)),
                    Task::ImportInto(f, bin) => {
                        let mut media = probe(&s, &f)?;
                        media.bin = bin;
                        Ok(Msg::Added(media))
                    }
                    Task::Process(id, k) => {
                        let m = p.asset(&id)?;
                        match k.as_str() {
                            "Waveform" => waveform(&s, m, &cancel)?,
                            "Index" => {
                                analyze(&s, m, &cancel)?;
                            }
                            "Transcribe" | "Auto speech" => {
                                transcript(&s, m, &cancel)?;
                            }
                            _ => {
                                return Ok(Msg::Ready(
                                    id,
                                    if k == "Draft 360"
                                        || (matches!(k.as_str(), "Proxy" | "Rebuild")
                                            && m.raw
                                            && std::env::var_os("INSTA360_SDK_CLI").is_none()
                                            && !s.resolve(&m.sphere).is_file())
                                    {
                                        draft_sphere(&s, m, &p.settings, &cancel)?
                                    } else {
                                        prepare(&s, m, &p.settings, &cancel, k == "Rebuild")?
                                    },
                                    m.fingerprint.clone(),
                                ));
                            }
                        }
                        Ok(Msg::Done(format!("{k} ready   /   {}", m.name)))
                    }
                    Task::Measure(o, revision) => {
                        ensure!(
                            revision == p.revision,
                            "Project changed. Measure the current revision again."
                        );
                        let result =
                            adovinci::measure::measure(&s, &p, o, &json!({}), &cancel, |v| {
                                cancel.set_progress(v)
                            })?;
                        Ok(Msg::Measured(result))
                    }
                    Task::Export(o, path, revision) => {
                        ensure!(
                            revision == p.revision,
                            "Project changed before export started. Review and export the current revision."
                        );
                        export::render_file(&s, &p, o, &path, &cancel, &ctx)?;
                        let size = fs::metadata(&path)
                            .map(|m| format!("  /  {}", export::file_size(m.len() as f64)))
                            .unwrap_or_default();
                        Ok(Msg::Done(format!(
                            "Export complete 100%{}{}  /  {}",
                            size, cancel.video_runs(),
                            path.display()
                        )))
                    }
                }
            })();
            let _ = tx.send(res.unwrap_or_else(|e| Msg::Error(format!("{e:#}"))));
            ctx.request_repaint();
        });
        self.job.as_mut().unwrap().worker = Some(worker);
    }
    fn settings_button(&mut self, ui: &mut Ui) {
        if ui.button("Settings").on_hover_text("Playback and project settings").clicked() {
            self.project_settings = false;
            self.dialog = "Settings".into();
        }
    }
    fn header(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.label(RichText::new("◩  AdoVinci").strong().color(MINT).size(18.));
            ui.separator();
            if self.voice.arm.is_some() || self.voice.mic.as_ref().is_some_and(|m| m.path.is_some())
            {
                ui.colored_label(CORAL, "Voiceover armed");
                return;
            }
            if ui.button("New").clicked() {
                if let Some(f) = dialog().set_file_name("Journey.ado").save_file() {
                    self.open(f, true)
                }
            }
            if ui.button("Open").clicked() {
                if let Some(f) = dialog().pick_file() {
                    self.open(f, false)
                }
            }
            if self.store.is_none() {
                self.settings_button(ui);
                return;
            }
            if ui
                .button("Save")
                .on_hover_text("Create a checkpoint   Ctrl S")
                .clicked()
            {
                self.change("checkpoint", vec![])
            }
            if ui.button("↶").clicked() {
                self.change("undo", vec![])
            }
            if ui.button("↷").clicked() {
                self.change("redo", vec![])
            }
            ui.separator();
            if self.studio.background() {
                self.studio.bar(ui);
            } else if ui.button(RichText::new("● Record").color(CORAL)).clicked() {
                self.open_studio()
            }
            let space = (ui.available_width() - 502.).max(0.);
            if space > 65. {
                ui.add_sized(
                    [space.min(190.), 22.],
                    Label::new(RichText::new(&self.p.title).strong()).truncate(),
                )
                .on_hover_text(&self.p.title);
            }
            if space > 380. {
                ui.small(format!(
                    "{} × {}   {} fps",
                    self.p.settings.width, self.p.settings.height, self.p.settings.fps
                ));
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .add(Button::new(RichText::new("Export  ↗").color(BASE).strong()).fill(MINT))
                    .clicked()
                {
                    self.dialog = "Export".into()
                }
                self.settings_button(ui);
                for d in ["Codex", "Voiceover", "Dialogue", "History"] {
                    if d=="Voiceover" && self.studio.busy(){continue}
                    if ui.button(d).clicked() {
                        self.dialog = d.into()
                    }
                }
            });
        });
    }
    fn footer(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            if self.store.is_some() && ui.button("Jobs").clicked() {
                self.dialog = "Processing".into()
            }
            if let Some(j) = &self.job {
                ui.label(&j.name);
                if j.progress > 0. {
                    ui.add(
                        ProgressBar::new(j.progress as f32)
                            .desired_width(110.)
                            .show_percentage(),
                    );
                    ui.label(format!(
                        "{:.0}s left",
                        j.start.elapsed().as_secs_f64() * (1. - j.progress) / j.progress
                    ));
                }
                if ui.button("Cancel").clicked() {
                    if let Task::Process(id, k) = &j.task {
                        self.finished
                            .insert(format!("{id}/{}", Task::label(k)), "Cancelled".into());
                    }
                    self.job = None
                }
            }
            if self.job.is_some() || self.paused || !self.jobs.is_empty() {
                if ui
                    .button(if self.paused { "Resume" } else { "Pause" })
                    .clicked()
                {
                    self.paused = !self.paused;
                    if let Some(j) = &self.job {
                        j.cancel.pause(
                            self.paused
                                || j.background && (self.player.playing || self.player.scrubbing()),
                        )
                    }
                }
                ui.small(format!("{} queued", self.jobs.len()));
            }
            let msg = if !self.player.error.is_empty() {
                &self.player.error
            } else {
                &self.status
            };
            ui.add(Label::new(RichText::new(msg).color(DIM)).truncate())
                .on_hover_text(msg);
        });
    }
}
impl eframe::App for Editor {
    fn save(&mut self, s: &mut dyn eframe::Storage) {
        eframe::set_value(s,"playback_settings",&self.player.prefs);
        eframe::set_value(s, "studio_layout", &self.studio.layout);
        eframe::set_value(s,"studio_gains",&self.studio.gains);
        if let Some(layout) = &self.studio.saved {
            eframe::set_value(s, "studio_saved", layout);
        }
        if let Some(p) = self.position {
            eframe::set_value(s, "monitor", &p)
        }
    }
    fn on_exit(&mut self, _: Option<&eframe::glow::Context>) {
        self.native.take();
    }
    fn update(&mut self, ctx: &Context, frame: &mut eframe::Frame) {
        if !self.player.playing && !self.player.direct_scrub() && let Some(native)=self.native.as_mut() && native.active() {
            native.stop();
            self.player.native_picture=None;
            if !self.player.scrubbing() { self.player.dirty=true; }
        }
        ctx.request_repaint_after(Duration::from_millis(200));
        if ctx.input(|i| i.viewport().close_requested()) {
            if self.studio.busy() {
                ctx.send_viewport_cmd(ViewportCommand::CancelClose);
                return;
            }
            if !self.leave() {
                ctx.send_viewport_cmd(ViewportCommand::CancelClose)
            }
            return;
        }
        if self.pending_save.is_some() {
            CentralPanel::default().show(ctx, |ui| {
                ui.heading("An edit could not be saved");
                ui.label(&self.status);
                if ui.button("Review unsaved edit").clicked() {
                    self.resolve_save();
                }
            });
            return;
        }
        self.poll();
        if self.studio.open || self.studio.background() {
            let was_open=self.studio.open;
            self.recording_ui(ctx);
            if was_open || self.studio.open {return}
        }
        if self.mask_editor.is_some(){self.mask_ui(ctx);return}
        self.jobs(ctx);
        let state = (
            self.jobs.len(),
            self.finished.len(),
            self.job.as_ref().map(|j| j.start),
        );
        if self.last_queue != Some(state) {
            match self.persist() {
                Ok(()) => self.last_queue = Some(state),
                Err(e) => self.status = format!("Queue save failed • {e:#}"),
            }
        }
        if let Some(job) = &self.job && matches!(job.task, Task::Export(..)) {
            self.rendering(ctx, job);
            return;
        }
        TopBottomPanel::top("header").show(ctx, |ui| self.header(ui));
        TopBottomPanel::bottom("status").show(ctx, |ui| self.footer(ui));
        if let Some(s) = self.recovery.clone() {
            Window::new("Recover project").collapsible(false).show(ctx,|ui|{
                ui.label(s.0.display().to_string());
                ui.label("Open the latest valid snapshot in a new project beside the original. Keep the original media and data folder.");
                ui.horizontal(|ui|{
                    if ui.button("Recover a copy").clicked(){
                        match s.recover(None){
                            Ok((copy,n))=>{self.open(copy.0,false);self.status=format!("Opened recovered copy from revision {n}")},
                            Err(e)=>self.status=format!("{e:#}")
                        }
                    }
                    if ui.button("Dismiss").clicked(){self.recovery=None}
                });
            });
        }
        if self.store.is_none() {
            CentralPanel::default().show(ctx, |ui| {
                ui.vertical_centered(|ui| {
                    ui.add_space(ui.available_height() * 0.32);
                    ui.label(RichText::new("AdoVinci").size(38.).strong().color(MINT));
                    ui.heading("Premature Devolve");
                    ui.add_space(20.);
                    if ui
                        .add_sized([210., 36.], Button::new("Create project"))
                        .clicked()
                    {
                        if let Some(f) = dialog().set_file_name("Journey.ado").save_file() {
                            self.open(f, true)
                        }
                    }
                    if ui.button("Recover from history folder").clicked() {
                        if let Some(folder) = FileDialog::new().pick_folder() {
                            if folder
                                .file_name()
                                .is_some_and(|v| v.to_string_lossy().ends_with(".ado.history"))
                            {
                                self.recovery = Store::new(folder.with_extension("")).ok();
                            } else {
                                self.status = "Select a folder ending in .ado.history".into()
                            }
                        }
                    }
                    if ui
                        .add_sized([210., 36.], Button::new("Open project"))
                        .clicked()
                    {
                        if let Some(f) = dialog().pick_file() {
                            self.open(f, false)
                        }
                    }
                });
            });
            self.dialogs(ctx);
            return;
        }
        let drops: Vec<_> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .filter_map(|f| f.path.clone())
                .collect()
        });
        if !drops.is_empty() {
            self.import(drops)
        }
        self.update_camera(ctx);
        self.shortcuts(ctx);
        self.record_tick(ctx);
        let store=self.store.as_ref().unwrap();
        let direct = self.native.as_mut().map(|native| {
            native.drive(
                &mut self.player,
                store,
                ctx,
                frame,
                self.scope == "Picture" && self.camera.is_none(),
            )
        });
        if let Some(Err(err)) = &direct {
            self.native.take();
            self.player.native_status=format!("FFmpeg fallback · {err}");
            self.player.native_picture=None;
            self.player.invalidate();
        }
        if self.player.direct_scrub() || !matches!(direct, Some(Ok(true))) {
            self.player.tick(ctx,store,&self.p,self.camera.as_ref().map(|g| &g.clip));
        }
        TopBottomPanel::bottom("sequence")
            .resizable(true)
            .default_height(290.)
            .height_range(130.0..=ctx.screen_rect().height() * 0.65)
            .show(ctx, |ui| self.timeline(ui));
        SidePanel::left("library")
            .default_width(286.)
            .width_range(214.0..=520.)
            .resizable(true)
            .show(ctx, |ui| self.library(ui));
        SidePanel::right("controls")
            .default_width(320.)
            .width_range(220.0..=480.)
            .resizable(true)
            .show(ctx, |ui| self.inspector(ui));
        CentralPanel::default().show(ctx, |ui| self.preview(ui));
        self.dialogs(ctx);
    }
}
use adovinci::model::Key;

impl Editor {
    fn speech_running(&self, id: &str) -> bool {
        self.job.as_ref().is_some_and(
            |j| matches!(&j.task,Task::Process(m,k) if m==id&&Task::label(k)=="Transcribe"),
        )
    }
    fn persist(&mut self) -> Result<()> {
        if let Some(s) = &self.store {
            let mut tasks = self.jobs.clone();
            if let Some(j) = &self.job {
                tasks.push_front(j.task.clone())
            }
            Queue {
                tasks,
                finished: self.finished.clone(),
            }
            .save(s, &mut self.queued_hash)?;
        }
        Ok(())
    }
    fn resolve_save(&mut self) -> bool {
        use rfd::{MessageButtons, MessageDialog, MessageDialogResult};
        let recording = self.voice.mic.as_ref().is_some_and(|m| m.path.is_some());
        if !recording && self.pending_save.is_none() {
            return true;
        }
        let choice = MessageDialog::new()
            .set_title("Unsaved project changes")
            .set_description(if recording {
                "Save this voiceover in the project before closing?"
            } else {
                "The last edit could not be saved. Retry saving it? Choose No to discard that edit."
            })
            .set_buttons(MessageButtons::YesNoCancel)
            .show();
        match choice {
            MessageDialogResult::Yes => {
                if recording {
                    let revision = self.p.revision;
                    self.finish_take();
                    return self.p.revision != revision;
                }
                if let Some((rev, ops)) = self.pending_save.clone() {
                    match self.store.as_ref().unwrap().change(rev, "apply", &ops) {
                        Ok(p) => {
                            self.p = p;
                            self.pending_save = None;
                            self.player.invalidate();
                        }
                        Err(e) => {
                            MessageDialog::new()
                                .set_title("Save failed")
                                .set_description(format!("{e:#}"))
                                .show();
                            return false;
                        }
                    }
                }
                true
            }
            MessageDialogResult::No => {
                if recording && let Some(mic) = self.voice.mic.as_mut() {
                    let _ = mic.finish();
                }
                self.pending_save = None;
                true
            }
            _ => false,
        }
    }
    fn leave(&mut self) -> bool {
        if !self.resolve_save() {
            return false;
        }
        if let Err(e) = self.persist() {
            rfd::MessageDialog::new()
                .set_title("Could not save processing queue")
                .set_description(format!("{e:#}"))
                .show();
            return false;
        }
        if let Some(native)=self.native.as_mut(){native.stop();}
        self.player.native_picture=None;
        self.player.shutdown();
        if let Some(j) = self.job.take() {
            self.jobs.push_front(j.task.clone());
            drop(j);
        }
        true
    }
    fn processing_ui(&mut self, ui: &mut Ui) {
        ui.set_width(470.);
        if let Some(job) = &self.job {
            ui.strong(format!(
                "{}   {}",
                if self.paused { "Paused" } else { "Active" },
                job.name
            ));
            if let Some(encoder) = job.cancel.proxy_encoder() {
                ui.small(encoder);
            }
            ui.add(ProgressBar::new(job.progress as f32).show_percentage());
        } else {
            ui.label(&self.status);
        }
        for task in &self.jobs {
            ui.label(format!("Pending   {}", task.description(&self.p)));
        }
        ui.separator();
        for m in &self.p.media {
            let prefix = format!("{}/", m.id);
            for (key, state) in self
                .finished
                .range(prefix.clone()..)
                .take_while(|(k, _)| k.starts_with(&prefix))
            {
                ui.label(format!("{}   {}   {}", m.name, &key[prefix.len()..], state));
            }
            if !m.audio {
                ui.weak(format!("{}   Transcription skipped · no audio", m.name));
            }
        }
    }
}
