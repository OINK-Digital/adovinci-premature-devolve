mod dialogs;
mod dialogue;
mod inspector;
mod library;
mod timeline;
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
#[derive(Clone)]
enum Task {
    Transfer {
        pack: bool,
        revision: u64,
        path: PathBuf,
    },
    Scan(Vec<PathBuf>),
    Import(PathBuf),
    Process(String, String),
    Measure(Output, u64),
    Export(Output, PathBuf, u64),
}
enum Msg {
    Scanned(Vec<PathBuf>),
    Added(Media),
    Ready(String, Value, String),
    Done(String),
    Measured(Value),
    Progress(f64),
    Error(String),
}
struct Job {
    rx: mpsc::Receiver<Msg>,
    cancel: Cancel,
    background: bool,
    name: String,
    indexing: Option<String>,
    start: Instant,
    progress: f64,
}
impl Drop for Job {
    fn drop(&mut self) {
        self.cancel.cancel()
    }
}
#[derive(Default)]
struct Assets {
    textures: HashMap<String, TextureHandle>,
    waves: HashMap<String, timeline::Wave>,
    requested: std::collections::HashSet<String>,
    query: String,
    sort: String,
    list: bool,
    filter: String,
    selected: String,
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
    assets: Assets,
    voice: Voice,
    last_poll: Instant,
    modified: Option<std::time::SystemTime>,
    status: String,
    selected: Vec<String>,
    clipboard: Vec<Clip>,
    keys: Vec<Key>,
    track: String,
    zoom: f32,
    drag: Option<timeline::Drag>,
    scroll_x: Option<f32>,
    snap: bool,
    linked: bool,
    mode: String,
    dialogue: dialogue::Dialogue,
    jobs: VecDeque<Task>,
    job: Option<Job>,
    paused: bool,
    dialog: String,
    codex_brief: String,
    output: Output,
    mix_report: Option<Value>,
    format: String,
    detach: bool,
    full: bool,
    position: Option<Pos2>,
    display_poll: Instant,
    scope: String,
    preset: String,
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
            assets: Assets::default(),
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
            snap: true,
            linked: true,
            mode: "place".into(),
            dialogue: Default::default(),
            jobs: VecDeque::new(),
            job: None,
            paused: false,
            dialog: String::new(),
            codex_brief: String::new(),
            output: Default::default(),
            mix_report: None,
            format: "mp4".into(),
            detach: false,
            full: false,
            position,
            display_poll: Instant::now() - Duration::from_secs(5),
            scope: "Picture".into(),
            preset: "Travel".into(),
            ease: "smooth".into(),
            mark: 0,
        };
        if let Some(file) = file {
            e.open(file, false)
        }
        e
    }
    fn open(&mut self, path: PathBuf, new: bool) {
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
                self.dialogue = Default::default();
                self.codex_brief.clear();
                self.drag = None;
                self.scroll_x = Some(0.);
                self.track = p
                    .tracks
                    .iter()
                    .find(|t| t.kind == "video")
                    .map(|t| t.id.clone())
                    .unwrap_or_default();
                self.mix_report = None;
                self.output = Default::default();
                self.paused = false;
                self.assets = Default::default();
                self.voice = Voice {
                    count: 3,
                    track: "A2".into(),
                    ..Default::default()
                };
                self.player.source = None;
                self.player.texture = None;
                self.player.invalidate();
                self.player.seek(0);
                self.selected.clear();
                self.clipboard.clear();
                self.modified = fs::metadata(&s.0).and_then(|m| m.modified()).ok();
                self.store = Some(s);
                self.p = p;
                self.status = "Project ready".into();
                self.dialog.clear();
                self.mark = 0;
            }
        }
    }
    fn change(&mut self, action: &str, ops: Vec<Value>) {
        let Some(s) = &self.store else { return };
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
                            .any(|op| op["id"] == id || op["op"] == "settings")
                    {
                        self.player.source =
                            self.p.asset(&id).and_then(|m| api::source(&self.p, m)).ok();
                        self.player.invalidate();
                    }
                } else if action != "apply" || ops.iter().any(|op| op["op"] != "add_media") {
                    self.player.invalidate();
                }
                self.status = format!("Saved   /   Revision {}", self.p.revision)
            }
            Err(e) => self.status = format!("{e:#}"),
        }
    }
    fn edit(&mut self, op: Value) {
        self.change("apply", vec![op])
    }
    fn poll(&mut self) {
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
                        self.player.source = None;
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
            j.cancel
                .pause(self.paused || j.background && self.player.playing);
            if j.cancel.progress() > 0. {
                j.progress = j.cancel.progress()
            }
            match j.rx.try_recv() {
                Ok(Msg::Progress(v)) => j.progress = v,
                Ok(msg) => {
                    if let Some(id) = &j.indexing {
                        self.assets.waves.remove(id);
                    }
                    self.job = None;
                    match msg {
                        Msg::Scanned(list) => self.jobs.extend(list.into_iter().map(Task::Import)),
                        Msg::Added(m) => {
                            if self.p.media.iter().any(|x| x.fingerprint == m.fingerprint) {
                                self.status = format!("Duplicate skipped   /   {}", m.name)
                            } else {
                                let id = m.id.clone();
                                self.edit(json!({"op":"add_media","value":m}));
                                self.assets.selected = id.clone();
                                if (self.p.settings.auto_proxy || m.raw)
                                    && m.width > 0
                                    && !m.still
                                    && m.proxy.is_empty()
                                {
                                    self.jobs
                                        .push_back(Task::Process(id.clone(), "Proxy".into()))
                                }
                                self.jobs.push_back(Task::Process(id, "Index".into()))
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
                                if self.player.source.is_none() {
                                    self.player.dirty = true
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
        if self.job.is_some() || self.paused || self.player.playing {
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
            Task::Scan(_) => "Scanning folders".into(),
            Task::Import(f) => format!(
                "Import {}",
                f.file_name().unwrap_or_default().to_string_lossy()
            ),
            Task::Process(id, k) => format!(
                "{k} {}",
                self.p.asset(id).map(|m| m.name.as_str()).unwrap_or("")
            ),
            Task::Measure(..) => "Measuring audio".into(),
            Task::Export(..) => "Export".into(),
        };
        let (tx, rx) = mpsc::channel();
        let cancel = Cancel::default();
        self.job = Some(Job {
            rx,
            cancel: cancel.clone(),
            background: matches!(&task, Task::Process(_, _) | Task::Measure(..)),
            name,
            indexing: match &task {
                Task::Process(id, k) if k == "Index" || k == "Waveform" => Some(id.clone()),
                _ => None,
            },
            start: Instant::now(),
            progress: 0.,
        });
        let p = self.p.clone();
        let ctx = ctx.clone();
        thread::spawn(move || {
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
                    Task::Scan(list) => Ok(Msg::Scanned(files(&list))),
                    Task::Import(f) => Ok(Msg::Added(probe(&s, &f)?)),
                    Task::Process(id, k) => {
                        let m = p.asset(&id)?;
                        match k.as_str() {
                            "Waveform" => waveform(&s, m, &cancel)?,
                            "Index" => {
                                analyze(&s, m, &cancel)?;
                            }
                            "Transcribe" => {
                                transcript(&s, m, &cancel)?;
                            }
                            _ => {
                                return Ok(Msg::Ready(
                                    id,
                                    if k == "Draft 360"
                                        || (k == "Proxy"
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
                        export(&s, &p, o, &path, &cancel, |v| {
                            let _ = tx.send(Msg::Progress(v));
                        })?;
                        Ok(Msg::Done(format!("Exported {}", path.display())))
                    }
                }
            })();
            let _ = tx.send(res.unwrap_or_else(|e| Msg::Error(format!("{e:#}"))));
            ctx.request_repaint();
        });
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
                for d in ["Project", "Codex", "Voiceover", "Dialogue", "History"] {
                    if ui.button(d).clicked() {
                        self.dialog = d.into()
                    }
                }
            });
        });
    }
    fn footer(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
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
                        j.cancel
                            .pause(self.paused || j.background && self.player.playing)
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
        if let Some(p) = self.position {
            eframe::set_value(s, "monitor", &p)
        }
    }
    fn update(&mut self, ctx: &Context, _: &mut eframe::Frame) {
        ctx.request_repaint_after(Duration::from_millis(200));
        self.poll();
        self.jobs(ctx);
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
        self.shortcuts(ctx);
        self.record_tick(ctx);
        self.player.tick(ctx, self.store.as_ref().unwrap(), &self.p);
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
            .default_width(280.)
            .width_range(220.0..=480.)
            .resizable(true)
            .show(ctx, |ui| {
                ScrollArea::vertical().show(ui, |ui| self.inspector(ui));
            });
        CentralPanel::default().show(ctx, |ui| self.preview(ui));
        self.dialogs(ctx);
    }
}
use adovinci::model::Key;
