use super::*;
use std::{collections::BTreeSet, path::Path};

const COLORS: &[(&str, Color32)] = &[
    ("Red", Color32::from_rgb(245, 107, 121)),
    ("Orange", Color32::from_rgb(247, 160, 100)),
    ("Yellow", Color32::from_rgb(241, 209, 100)),
    ("Green", Color32::from_rgb(126, 202, 131)),
    ("Teal", MINT),
    ("Blue", Color32::from_rgb(110, 174, 245)),
    ("Purple", Color32::from_rgb(187, 153, 247)),
    ("Pink", Color32::from_rgb(231, 139, 201)),
];

pub(super) fn label_color(name: &str) -> Option<Color32> {
    COLORS
        .iter()
        .find(|(key, _)| *key == name)
        .map(|(_, color)| *color)
}

fn color_options(ui: &mut Ui, selected: &str) -> Option<&'static str> {
    let mut value = ui
        .selectable_label(selected.is_empty(), "No color")
        .clicked()
        .then_some("");
    for &(name, color) in COLORS {
        if ui
            .selectable_label(
                selected == name,
                RichText::new(format!("●  {name}")).color(color),
            )
            .clicked()
        {
            value = Some(name);
        }
    }
    value
}

fn child_bin(parent: &str, name: &str) -> String {
    if parent.is_empty() {
        name.into()
    } else {
        format!("{parent}/{name}")
    }
}

fn folder_name(name: &std::ffi::OsStr) -> String {
    let name = name.to_string_lossy().replace(char::is_control, " ");
    if name.trim().is_empty() {
        "Unnamed folder".into()
    } else {
        name
    }
}

pub(super) fn scan_into(paths: &[PathBuf], bin: &str) -> Vec<Task> {
    let mut tasks = Vec::new();
    for path in paths {
        if path.is_dir() {
            let root = path
                .file_name()
                .map_or_else(|| bin.to_owned(), |name| child_bin(bin, &folder_name(name)));
            for file in files(std::slice::from_ref(path)) {
                let mut target = root.clone();
                if let Some(parent) = file.parent().and_then(|p| p.strip_prefix(path).ok()) {
                    for component in parent.components() {
                        target = child_bin(&target, &folder_name(component.as_os_str()));
                    }
                }
                tasks.push(Task::ImportInto(file, target));
            }
        } else {
            tasks.push(Task::ImportInto(path.clone(), bin.to_owned()));
        }
    }
    tasks
}

#[derive(Default)]
pub(super) struct Removal {
    ids: Vec<String>,
    timeline: bool,
    proxies: bool,
}

enum MediaAction {
    Move(String),
    Color(&'static str),
    Process(&'static str),
    Remove,
}

fn media_menu(
    ui: &mut Ui,
    bins: &BTreeSet<&str>,
    color: &str,
    count: usize,
) -> Option<MediaAction> {
    let mut action = None;
    if count > 1 {
        ui.strong(format!("{count} selected"));
    }
    ui.menu_button("Move to bin", |ui| {
        if ui.button("Unfiled").clicked() {
            action = Some(MediaAction::Move(String::new()));
        }
        ScrollArea::vertical().max_height(220.).show(ui, |ui| {
            for &bin in bins {
                if ui.button(bin).clicked() {
                    action = Some(MediaAction::Move(bin.into()));
                }
            }
        });
    });
    ui.menu_button("Label color", |ui| {
        action = color_options(ui, color).map(MediaAction::Color);
    });
    ui.separator();
    if ui.button("Generate or regenerate proxy").clicked() {
        action = Some(MediaAction::Process("Rebuild"));
    }
    if ui.button("Rebuild media index").clicked() {
        action = Some(MediaAction::Process("Index"));
    }
    if ui.button("Transcribe audio").clicked() {
        action = Some(MediaAction::Process("Transcribe"));
    }
    ui.separator();
    if ui.button("Remove from project…").clicked() {
        action = Some(MediaAction::Remove);
    }
    action
}

impl Assets {
    pub(super) fn select(&mut self, id: String) {
        self.selection.clear();
        self.selection.insert(id.clone());
        self.anchor.clone_from(&id);
        self.selected = id;
    }

    fn click(&mut self, items: &[&Media], index: usize, modifiers: Modifiers) {
        let id = &items[index].id;
        if modifiers.shift {
            let from = items
                .iter()
                .position(|m| m.id == self.anchor)
                .unwrap_or(index);
            if !modifiers.command {
                self.selection.clear();
            }
            self.selection.extend(
                items[index.min(from)..=index.max(from)]
                    .iter()
                    .map(|m| m.id.clone()),
            );
            self.selected.clone_from(id);
        } else if modifiers.command {
            self.anchor.clone_from(id);
            if self.selection.remove(id) {
                if self.selected == *id {
                    self.selected = self.selection.first().cloned().unwrap_or_default();
                }
            } else {
                self.selection.insert(id.clone());
                self.selected.clone_from(id);
            }
        } else {
            self.select(id.clone());
        }
    }
}

impl Editor {
    pub(super) fn import(&mut self, paths: Vec<PathBuf>) {
        self.jobs.push_back(Task::ScanInto(
            paths,
            self.assets.bin.clone().unwrap_or_default(),
        ));
    }
    fn load_assets(&mut self, ui: &Ui) {
        let s = self.store.as_ref().unwrap();
        if self
            .assets
            .next_load
            .is_some_and(|next| next > Instant::now())
        {
            return;
        }
        self.assets.next_load = Some(Instant::now() + Duration::from_secs(2));
        let used: std::collections::HashSet<_> = self.p.clips.iter().map(|c| &c.media).collect();
        let mut loaded = 0;
        for m in &self.p.media {
            if loaded >= 4 {
                self.assets.next_load = None;
                break;
            }
            let dir = cache(s, m);
            if !self.assets.textures.contains_key(&m.id) && dir.join("thumb.jpg").is_file() {
                if let Ok(img) = image::open(dir.join("thumb.jpg")) {
                    let img = img.to_rgb8();
                    let tex = ui.ctx().load_texture(
                        &m.id,
                        ColorImage::from_rgb([img.width() as usize, img.height() as usize], &img),
                        TextureOptions::LINEAR,
                    );
                    self.assets.textures.insert(m.id.clone(), tex);
                    loaded += 1
                }
            }
            if m.audio && used.contains(&m.id) && !self.assets.waves.contains_key(&m.id) {
                if let Ok(bytes) = fs::read(dir.join("wave400.bin")) {
                    self.assets
                        .waves
                        .insert(m.id.clone(), timeline::Wave::new(bytes));
                    loaded += 1;
                } else if !self.job.as_ref().is_some_and(|j|j.indexing.as_ref()==Some(&m.id)) && !self.jobs.iter().any(
                    |j| matches!(j,Task::Process(id,k) if id==&m.id && (k=="Index"||k=="Waveform")),
                ) && self.assets.requested.insert(m.id.clone())
                {
                    self.jobs
                        .push_back(Task::Process(m.id.clone(), "Waveform".into()));
                }
            }
        }
    }
    pub(super) fn library(&mut self, ui: &mut Ui) {
        self.load_assets(ui);
        ui.horizontal_wrapped(|ui| {
            label(ui, "MEDIA LIBRARY");
            let count = self.p.media.iter().filter(|m|m.recording.is_none()).count()
                + self.p.media.iter().filter(|m|m.recording.is_some()).map(|m|&m.studio_take).collect::<BTreeSet<_>>().len();
            ui.small(count.to_string());
        });
        ui.horizontal_wrapped(|ui| {
            if ui.button("+ Files").clicked() {
                if let Some(paths) = FileDialog::new().pick_files() {
                    self.import(paths)
                }
            }
            if ui
                .button("Import folder")
                .on_hover_text("Keep the imported folder structure as bins")
                .clicked()
            {
                if let Some(p) = FileDialog::new().pick_folder() {
                    self.import(vec![p])
                }
            }
            ui.toggle_value(&mut self.assets.list, "☰")
                .on_hover_text("Toggle compact list");
        });
        self.bin_controls(ui);
        ui.add(
            TextEdit::singleline(&mut self.assets.query)
                .hint_text("Search footage, camera, bin…")
                .desired_width(f32::INFINITY),
        );
        if self.assets.sort.is_empty() {
            self.assets.sort = "Recorded".into();
            self.assets.filter = "All".into()
        }
        ui.horizontal_wrapped(|ui| {
            combo(
                ui,
                "sort",
                &mut self.assets.sort,
                &["Recorded", "Filename", "Camera", "Duration"],
            );
            combo(
                ui,
                "filter",
                &mut self.assets.filter,
                &[
                    "All",
                    "Favourites",
                    "Rejected",
                    "Offline",
                    "Spherical",
                    "Audio",
                    "Recordings",
                ],
            )
        });
        let mut items = self.p.chronology().unwrap_or_default();
        match self.assets.sort.as_str() {
            "Filename" => items.sort_by_key(|m| &m.name),
            "Camera" => items.sort_by_key(|m| &m.camera),
            "Duration" => items.sort_by(|a, b| a.duration.total_cmp(&b.duration)),
            _ => {}
        }
        let query = self.assets.query.to_lowercase();
        let s = self.store.as_ref().unwrap();
        items.retain(|m| {
            let filter = match self.assets.filter.as_str() {
                "Favourites" => m.rating > 0,
                "Rejected" => m.rating < 0,
                "Offline" => !s.resolve(&m.path).is_file(),
                "Spherical" => m.spherical,
                "Audio" => m.width == 0,
                "Recordings" => m.recording.is_some(),
                _ => true,
            };
            filter && m.matches(&query) && self.assets.bin.as_ref().is_none_or(|bin| m.bin == *bin)
        });
        let mut shown=BTreeSet::new();
        let mut rows=Vec::new();
        for m in items {
            if m.recording.is_none() {rows.push(m);continue}
            if !shown.insert(&m.studio_take) {continue}
            let parts=self.p.recording_parts(&m.studio_take);
            if self.assets.expanded.contains(&m.studio_take) {
                rows.extend(parts)
            } else if let Some(first)=parts.first(){rows.push(*first)}
        }
        let items=rows;
        let visible: BTreeSet<_> = items.iter().map(|m| m.id.as_str()).collect();
        self.assets
            .selection
            .retain(|id| visible.contains(id.as_str()));
        let mut action = None;
        ui.horizontal_wrapped(|ui| {
            if self.assets.selection.is_empty() {
                ui.small(format!("{} items", items.len()));
            } else {
                ui.small(format!("{} selected", self.assets.selection.len()));
            }
            if ui
                .add_enabled(
                    !items.is_empty() && self.assets.selection.len() < items.len(),
                    Button::new("Select all"),
                )
                .on_hover_text("Select all visible items")
                .clicked()
            {
                self.selected.clear();
                self.assets.selection = items.iter().map(|m| m.id.clone()).collect();
                self.assets.selected.clone_from(&items[0].id);
                self.assets.anchor.clone_from(&items[0].id);
            }
            if ui
                .add_enabled(!self.assets.selection.is_empty(), Button::new("Remove…"))
                .clicked()
            {
                action = Some(MediaAction::Remove);
            }
        });
        let mut preview = None;
        let bins = self.p.media_bins();
        let h = if self.assets.list { 39. } else { 58. };
        ScrollArea::vertical()
            .id_salt(("media", &self.assets.bin))
            .max_height((ui.available_height() - 85.).max(48.))
            .auto_shrink([false, false])
            .show_rows(ui, h, items.len(), |ui, range| {
                if items.is_empty() {
                    ui.add_space(18.);
                    let message = if !query.is_empty() || self.assets.filter != "All" {
                        "No matching media"
                    } else if self.assets.bin.is_some() {
                        "This bin is empty. Import files or move media here."
                    } else {
                        "Drop files or a folder here"
                    };
                    ui.label(RichText::new(message).color(DIM));
                }
                for i in range {
                    let m = items[i];
                    let (r, resp) = ui.allocate_exact_size(
                        vec2(ui.available_width(), h),
                        Sense::click_and_drag(),
                    );
                    resp.dnd_set_drag_payload(m.id.clone());
                    let painter = ui.painter().with_clip_rect(r.intersect(ui.clip_rect()));
                    painter.rect_filled(
                        r,
                        5.,
                        if self.assets.selection.contains(&m.id) {
                            Color32::from_rgb(43, 67, 71)
                        } else if resp.hovered() {
                            Color32::from_rgb(32, 38, 47)
                        } else {
                            BASE
                        },
                    );
                    if let Some(color) = label_color(&m.color) {
                        painter.rect_filled(Rect::from_min_size(r.min, vec2(3., r.height())), 2., color);
                    }
                    let mut x = r.left() + 8.;
                    let grouped = m.recording.is_some() && !self.assets.expanded.contains(&m.studio_take);
                    if m.recording.is_some(){
                        painter.text(pos2(x,r.center().y),Align2::LEFT_CENTER,if grouped {"▶"}else{"▼"},FontId::proportional(15.),MINT);
                        x+=20.;
                    }
                    if !self.assets.list && m.recording.is_none() {
                        let boxr = Rect::from_min_size(pos2(x, r.top() + 6.), vec2(72., 46.));
                        if let Some(t) = self.assets.textures.get(&m.id) {
                            painter.image(
                                t.id(),
                                boxr,
                                Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
                                Color32::WHITE,
                            );
                        } else {
                            painter.text(
                                boxr.center(),
                                Align2::CENTER_CENTER,
                                if m.width == 0 { "♫" } else { "◇" },
                                FontId::proportional(20.),
                                DIM,
                            );
                        }
                        x += 79.
                    }
                    let status = if s.resolve(&m.proxy).is_file() {
                        if m.proxy.contains("/draft-") {
                            "Draft 360"
                        } else {
                            "Proxy"
                        }
                    } else if !s.resolve(&m.path).is_file() {
                        "Offline"
                    } else if m.raw && !s.resolve(&m.sphere).is_file() {
                        "Stitch"
                    } else {
                        "Original"
                    };
                    painter.text(
                        pos2(x, r.top() + 4.),
                        Align2::LEFT_TOP,
                        format!(
                            "{}{}",
                            if m.rating > 0 {
                                "★ "
                            } else if m.rating < 0 {
                                "× "
                            } else {
                                ""
                            },
                            if let Some(part)=&m.recording {
                                if grouped {&part.name} else {&part.role}
                            } else {&m.name}
                        ),
                        FontId::proportional(12.),
                        Color32::WHITE,
                    );
                    let detail = if self.assets.list && self.assets.bin.is_none() && !m.bin.is_empty() {
                        format!("{:.1}s  ·  {status}  ·  {}", m.duration, m.bin)
                    } else {
                        format!("{:.1}s  ·  {status}  {}", m.duration, if m.spherical { "360°" } else { "" })
                    };
                    painter.text(
                        pos2(x, r.bottom() - 4.),
                        Align2::LEFT_BOTTOM,
                        detail,
                        FontId::monospace(10.),
                        if status == "Offline" { CORAL } else { MINT },
                    );
                    if !self.assets.list {
                        let info = if let Some(part)=&m.recording {
                            if grouped {format!("Recording · {} sources",self.p.recording_parts(&m.studio_take).len())}
                            else {part.name.clone()}
                        } else if self.assets.bin.is_none() && !m.bin.is_empty() {
                            if m.camera.is_empty() { m.bin.clone() } else { format!("{}  ·  {}", m.bin, m.camera) }
                        } else if m.bin.is_empty() {
                            let source = Path::new(&m.path).parent().and_then(Path::file_name).map(|name| name.to_string_lossy());
                            match source {
                                Some(folder) if m.camera.is_empty() => folder.into_owned(),
                                Some(folder) => format!("{folder}  ·  {}", m.camera),
                                None => m.camera.clone(),
                            }
                        } else { m.camera.clone() };
                        painter.text(
                            pos2(x, r.top() + 22.),
                            Align2::LEFT_TOP,
                            info,
                            FontId::proportional(11.),
                            DIM,
                        );
                    }
                    if m.recording.is_some() && resp.clicked() && resp.interact_pointer_pos().is_some_and(|p|p.x<r.left()+29.) {
                        if grouped {self.assets.expanded.insert(m.studio_take.clone());}
                        else {self.assets.expanded.remove(&m.studio_take);}
                        self.assets.select(self.p.recording_parts(&m.studio_take)[0].id.clone());
                        continue;
                    }
                    if resp.clicked() {
                        self.selected.clear();
                        self.assets.click(&items, i, ui.input(|input| input.modifiers));
                    }
                    if resp.secondary_clicked() {
                        self.selected.clear();
                        if !self.assets.selection.contains(&m.id) {
                            self.assets.select(m.id.clone());
                        } else {
                            self.assets.selected.clone_from(&m.id);
                        }
                    }
                    if resp.double_clicked() {
                        preview = Some(m.id.clone())
                    }
                    resp.context_menu(|ui| {
                        if let Some(chosen) = media_menu(ui, &bins, &m.color, self.assets.selection.len()) {
                            action = Some(chosen);
                            ui.close_menu();
                        }
                    });
                    resp.on_hover_text(format!(
                        "{} × {}   {:.3} fps\n{}\n{}\nCtrl-click to toggle selection · Shift-click for a range",
                        m.width,
                        m.height,
                        m.fps,
                        m.path,
                        if m.recorded.is_empty() {
                            "Approximate time"
                        } else {
                            &m.recorded
                        }
                    ));
                }
            });
        if let Some(action) = action {
            self.media_action(action);
        }
        ui.separator();
        ui.horizontal(|ui| {
            combo(
                ui,
                "mode",
                &mut self.mode,
                &["place", "append", "insert", "overwrite"],
            );
            if ui.button("Add").clicked() {
                let id = self.assets.selected.clone();
                let mut track = self.track.clone();
                if let Ok(m) = self.p.asset(&id) {
                    if m.recording.is_some() {
                        let kind=if self.chosen_parts(m).iter().any(|p|p.width>0){"video"}else{"audio"};
                        if !self.p.track(&track).is_ok_and(|t|t.kind==kind&&!t.locked)
                            && let Some(t)=self.p.tracks.iter().find(|t|t.kind==kind&&!t.locked){track=t.id.clone()}
                    } else if m.width == 0 {
                        track = "A1".into()
                    } else if self
                        .p
                        .track(&track)
                        .is_ok_and(|t| !matches!(t.kind.as_str(), "audio" | "video"))
                    {
                        track = "V1".into()
                    }
                }
                self.place(&id, &track, self.player.frame)
            }
            if ui.button("View").clicked() {
                preview = Some(self.assets.selected.clone())
            }
        });
        if let Some(id) = preview {
            if let Ok(q) = self.p.asset(&id).and_then(|m| self.library_source(m)) {
                self.player.source = Some(q);
                self.player.invalidate();
                self.player.seek(0)
            }
        }
        ui.horizontal(|ui| {
            for (label, kind) in [("+ Title", "title"), ("+ Adjustment", "adjustment")] {
                if ui.button(label).clicked() {
                    self.sequence();
                    if let Some(t) = self
                        .p
                        .tracks
                        .iter()
                        .rev()
                        .find(|t| t.kind == kind && !t.locked)
                    {
                        let c = Clip {
                            track: t.id.clone(),
                            start: self.player.frame,
                            len: (self.p.settings.fps * 5.).round() as i64,
                            text: if kind == "title" {
                                "Your title".into()
                            } else {
                                String::new()
                            },
                            ..Default::default()
                        };
                        self.edit(json!({"op":"place","value":c}));
                        self.selected = vec![c.id];
                    }
                }
            }
        });
        self.remove_media_dialog(ui.ctx());
    }

    fn bin_controls(&mut self, ui: &mut Ui) {
        let mut bin = self.assets.bin.clone();
        let bins = self.p.media_bins();
        if bin
            .as_deref()
            .is_some_and(|name| !name.is_empty() && !bins.contains(name))
        {
            bin = None;
        }
        ui.horizontal_wrapped(|ui| {
            let name = match bin.as_deref() {
                None => "All media",
                Some("") => "Unfiled",
                Some(path) => path,
            };
            let picker = ComboBox::from_id_salt("bins")
                .selected_text(name)
                .width((ui.available_width() - 96.).max(100.))
                .truncate();
            picker.show_ui(ui, |ui| {
                ui.selectable_value(&mut bin, None, "All media");
                ui.selectable_value(&mut bin, Some(String::new()), "Unfiled");
                if !bins.is_empty() {
                    ui.separator();
                }
                let mut tree: Vec<_> = bins.iter().copied().collect();
                tree.sort_by(|a, b| a.split('/').cmp(b.split('/')));
                for path in tree {
                    let (parent, leaf) = path.rsplit_once('/').unwrap_or(("", path));
                    let indent = if parent.is_empty() {
                        0
                    } else {
                        parent.split('/').count().min(6)
                    };
                    ui.selectable_value(
                        &mut bin,
                        Some(path.into()),
                        format!("{}▸ {leaf}", "    ".repeat(indent)),
                    )
                    .on_hover_text(path);
                }
            });
            if ui.button("+ Bin").clicked() {
                self.assets.new_bin = Some(String::new());
                ui.memory_mut(|mem| mem.request_focus(ui.id().with("bin-name")));
            }
        });
        if let Some(current) = bin.clone().filter(|name| !name.is_empty()) {
            let prefix = format!("{current}/");
            let children: Vec<_> = bins
                .iter()
                .filter_map(|path| {
                    path.strip_prefix(&prefix)
                        .filter(|name| !name.contains('/'))
                        .map(|name| (*path, name))
                })
                .collect();
            if !children.is_empty() || current.contains('/') {
                ScrollArea::horizontal()
                    .id_salt("child-bins")
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            if let Some((parent, _)) = current.rsplit_once('/') {
                                if ui.small_button("↑ Up").on_hover_text(parent).clicked() {
                                    bin = Some(parent.into());
                                }
                            }
                            for (path, name) in children {
                                if ui.small_button(format!("▸ {name}")).clicked() {
                                    bin = Some(path.into());
                                }
                            }
                        });
                    });
            }
        }
        if bin != self.assets.bin {
            self.assets.bin = bin;
            self.assets.selection.clear();
            self.assets.selected.clear();
            self.assets.anchor.clear();
        }

        let Some(draft) = &mut self.assets.new_bin else {
            return;
        };
        let mut create = None;
        let mut cancel = false;
        ui.horizontal_wrapped(|ui| {
            let edit = ui.add(
                TextEdit::singleline(draft)
                    .id(ui.id().with("bin-name"))
                    .hint_text("Bin name")
                    .desired_width(100.),
            );
            let name = draft.trim();
            let valid =
                !name.is_empty() && !name.contains('/') && !name.chars().any(char::is_control);
            let path = child_bin(self.assets.bin.as_deref().unwrap_or(""), name);
            let exists = bins.contains(path.as_str());
            if ui
                .add_enabled(valid && !exists, Button::new("Create"))
                .clicked()
                || (valid
                    && !exists
                    && edit.lost_focus()
                    && ui.input(|i| i.key_pressed(eframe::egui::Key::Enter)))
            {
                create = Some(path);
            }
            cancel = ui.button("Cancel").clicked();
            if exists && valid {
                ui.small("A bin already has that name here");
            }
        });
        if cancel {
            self.assets.new_bin = None;
        }
        if let Some(path) = create {
            let revision = self.p.revision;
            self.edit(json!({"op":"add_bin","value":path}));
            if self.p.revision != revision {
                self.assets.bin = Some(path);
                self.assets.new_bin = None;
                self.assets.selection.clear();
                self.assets.selected.clear();
                self.assets.anchor.clear();
            }
        }
    }

    fn media_action(&mut self, action: MediaAction) {
        let mut ids=self.assets.selection.clone();
        for id in &self.assets.selection {
            if let Ok(m)=self.p.asset(id) && m.recording.is_some() && !self.assets.expanded.contains(&m.studio_take) {
                ids.extend(self.p.recording_parts(&m.studio_take).iter().map(|p|p.id.clone()));
            }
        }
        let ids:Vec<_>=ids.into_iter().collect();
        if ids.is_empty() {
            return;
        }
        match action {
            MediaAction::Remove => {
                self.assets.remove = Some(Removal {
                    ids,
                    ..Default::default()
                })
            }
            MediaAction::Move(bin) => {
                let mut ops = Vec::new();
                for id in ids {
                    if self.p.asset(&id).is_ok_and(|m| m.bin != bin) {
                        ops.push(json!({"op":"media","id":id,"value":{"bin":bin}}));
                    }
                }
                if !ops.is_empty() {
                    self.change("apply", ops);
                }
            }
            MediaAction::Color(color) => {
                let ops: Vec<_> = ids
                    .into_iter()
                    .filter(|id| self.p.asset(id).is_ok_and(|m| m.color != color))
                    .map(|id| json!({"op":"media","id":id,"value":{"color":color}}))
                    .collect();
                if !ops.is_empty() {
                    self.change("apply", ops);
                }
            }
            MediaAction::Process(kind) => {
                let store = self.store.as_ref().unwrap();
                let mut queued = 0;
                for id in ids {
                    let Ok(m) = self.p.asset(&id) else { continue };
                    let eligible = match kind {
                        "Rebuild" => {
                            m.width > 0
                                && !m.still
                                && (store.locate(m, false).is_ok()
                                    || (m.raw && store.resolve(&m.path).is_file()))
                        }
                        "Transcribe" => m.audio,
                        _ => true,
                    };
                    let matches = |task: &Task| matches!(task, Task::Process(other, k) if other == &id && Task::label(k) == Task::label(kind));
                    if !eligible || self.job.as_ref().is_some_and(|job| matches(&job.task)) {
                        continue;
                    }
                    self.jobs.retain(|task| !matches(task));
                    self.jobs.push_back(Task::Process(id, kind.into()));
                    queued += 1;
                }
                self.last_queue = None;
                self.status = if queued == 0 {
                    "No eligible media, or processing is already running".into()
                } else {
                    format!(
                        "Queued {} for {queued} media item(s)",
                        Task::label(kind).to_lowercase()
                    )
                };
            }
        }
    }

    fn remove_media_dialog(&mut self, ctx: &Context) {
        let Some(mut removal) = self.assets.remove.take() else {
            return;
        };
        removal.ids.retain(|id| self.p.asset(id).is_ok());
        if removal.ids.is_empty() {
            return;
        }
        let ids: BTreeSet<_> = removal.ids.iter().map(String::as_str).collect();
        let clips: Vec<_> = self
            .p
            .clips
            .iter()
            .filter(|c| ids.contains(c.media.as_str()))
            .collect();
        let locked = clips
            .iter()
            .any(|c| self.p.track(&c.track).is_ok_and(|t| t.locked));
        let busy = self
            .job
            .as_ref()
            .is_some_and(|j| matches!(&j.task, Task::Process(id, _) if ids.contains(id.as_str())));
        let mut confirm = false;
        let mut cancel = false;
        let modal = Modal::new(Id::new("remove-media")).show(ctx, |ui| {
            ui.set_width(360.);
            ui.heading("Remove media from project?");
            if removal.ids.len() == 1 {
                ui.label(&self.p.asset(&removal.ids[0]).unwrap().name);
            } else {
                ui.label(format!("{} media items selected", removal.ids.len()));
            }
            ui.small("Original files and externally linked proxies stay on disk.");
            if !clips.is_empty() {
                ui.checkbox(
                    &mut removal.timeline,
                    format!("Also remove {} timeline clip(s)", clips.len()),
                );
            }
            ui.checkbox(
                &mut removal.proxies,
                "Delete AdoVinci-generated proxy files",
            );
            if removal.proxies {
                ui.small("Undo restores the project entries. Deleted proxies can be regenerated.");
            }
            if locked {
                ui.colored_label(
                    CORAL,
                    "Unlock the affected timeline tracks before removing this media.",
                );
            }
            if busy {
                ui.small("Wait for this media’s background processing to finish.");
            }
            ui.horizontal(|ui| {
                cancel = ui.button("Cancel").clicked();
                confirm = ui
                    .add_enabled(
                        !busy && !locked && (clips.is_empty() || removal.timeline),
                        Button::new("Remove media"),
                    )
                    .clicked();
            });
        });
        if !confirm {
            if !cancel && !modal.should_close() {
                self.assets.remove = Some(removal);
            }
            return;
        }

        let protected: Vec<_> = removal
            .ids
            .iter()
            .filter_map(|id| self.p.asset(id).ok())
            .flat_map(|m| [&m.path, &m.sphere, &m.lens, &m.lrv])
            .filter(|path| !path.is_empty())
            .cloned()
            .collect();
        let mut ops: Vec<_> = clips
            .iter()
            .map(|c| json!({"op":"delete","id":c.id}))
            .collect();
        ops.extend(
            removal
                .ids
                .iter()
                .map(|id| json!({"op":"remove_media","id":id})),
        );
        let revision = self.p.revision;
        self.change("apply", ops);
        if revision == self.p.revision {
            return;
        }
        self.jobs
            .retain(|task| !matches!(task, Task::Process(id, _) if ids.contains(id.as_str())));
        self.finished
            .retain(|key, _| key.split_once('/').is_none_or(|(id, _)| !ids.contains(id)));
        self.last_queue = None;
        self.assets.selection.clear();
        self.assets.anchor.clear();
        self.assets.selected.clear();
        for id in &removal.ids {
            self.assets.textures.remove(id);
            self.assets.waves.remove(id);
            self.assets.requested.remove(id);
        }
        self.clipboard.retain(|c| !ids.contains(c.media.as_str()));
        self.dialogue.invalidate();
        self.status = format!("Removed {} media item(s)", removal.ids.len());
        if removal.proxies {
            match self
                .store
                .as_ref()
                .unwrap()
                .clear_media_proxies(&removal.ids, &protected)
            {
                Ok(bytes) if bytes > 0 => self.status.push_str(&format!(
                    "  /  Freed {} of proxies",
                    export::file_size(bytes as f64)
                )),
                Ok(_) => self
                    .status
                    .push_str("  /  No unreferenced generated proxies found"),
                Err(e) => self
                    .status
                    .push_str(&format!("  /  Proxy cleanup could not finish: {e:#}")),
            }
        }
    }

    pub(super) fn asset_controls(&mut self, ui: &mut Ui) {
        if self.assets.selection.len() > 1 {
            label(ui, "SOURCE");
            ui.strong(format!(
                "{} media items selected",
                self.assets.selection.len()
            ));
            ui.small("Right-click the selection in the media library for batch actions.");
            self.track_controls(ui);
            return;
        }
        let Ok(media) = self.p.asset(&self.assets.selected) else {
            label(ui, "INSPECTOR");
            ui.label("Select a clip or media item.");
            self.track_controls(ui);
            return;
        };
        let mut m = media.clone();
        let s = self.store.as_ref().unwrap();
        label(ui, "SOURCE");
        ui.strong(&m.name);
        ui.small(format!(
            "{} × {}   {:.3} fps   {:.2}s",
            m.width, m.height, m.fps, m.duration
        ));
        ui.small(if m.recorded.is_empty() {
            "Time inferred from file"
        } else {
            &m.recorded
        });
        ui.horizontal(|ui| {
            ui.selectable_value(&mut m.rating, 1, "★ Pick");
            ui.selectable_value(&mut m.rating, 0, "Clear");
            ui.selectable_value(&mut m.rating, -1, "Reject");
        });
        for (title, v) in [
            ("Camera", &mut m.camera),
            ("Recording profile", &mut m.profile),
            ("Tags", &mut m.tags),
            ("Session", &mut m.session),
        ] {
            ui.horizontal(|ui| {
                ui.label(title);
                ui.text_edit_singleline(v);
            });
        }
        ui.horizontal_wrapped(|ui| {
            ui.label("Bin");
            let caption = if m.bin.is_empty() {
                "Unfiled"
            } else {
                m.bin.as_str()
            };
            ComboBox::from_id_salt("asset-bin")
                .selected_text(caption)
                .truncate()
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut m.bin, String::new(), "Unfiled");
                    for bin in self.p.media_bins() {
                        ui.selectable_value(&mut m.bin, bin.into(), bin);
                    }
                });
        });
        ui.checkbox(&mut m.spherical, "Equirectangular 360°");
        ui.collapsing("Chronology", |ui| {
            ui.add(
                DragValue::new(&mut m.correction)
                    .prefix("Offset ")
                    .suffix(" s"),
            );
            ComboBox::from_label("After")
                .selected_text(self.p.asset(&m.after).map_or("Automatic", |x| &x.name))
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut m.after, String::new(), "Automatic");
                    for x in &self.p.media {
                        if x.id != m.id {
                            ui.selectable_value(&mut m.after, x.id.clone(), &x.name);
                        }
                    }
                });
        });
        let mut op = None;
        ui.horizontal_wrapped(|ui| {
            for (title, key) in [
                ("Relink", "path"),
                ("Attach proxy", "proxy"),
                ("Attach sphere", "sphere"),
            ] {
                if ui.button(title).clicked() {
                    if let Some(f) = FileDialog::new().pick_file() {
                        match api::attach(s, &m, key, &f) {
                            Ok(v) => op = Some(v),
                            Err(e) => self.status = e.to_string(),
                        }
                    }
                }
            }
            if m.raw && ui.button("Draft 360").on_hover_text("Approximate dual-fisheye projection without gyro or optical seam correction").clicked(){self.jobs.push_front(Task::Process(m.id.clone(),"Draft 360".into()))}
            for k in ["Rebuild", "Index", "Transcribe"] {
                if ui.button(k).clicked() {
                    self.jobs.push_front(Task::Process(m.id.clone(), k.into()))
                }
            }
        });
        if m.width > 0 {
            ui.collapsing("Contact sheets", |ui| {
                let dir = cache(s, &m);
                let path = dir.join("index.json");
                let Ok(stamp) = fs::metadata(&path).and_then(|f| f.modified()) else {
                    ui.small("Index this source to generate sheets.");
                    return;
                };
                if self
                    .assets
                    .sheet_index
                    .as_ref()
                    .is_none_or(|(file, time, _, _)| file != &path || time != &stamp)
                {
                    let sheets = fs::read(&path)
                        .ok()
                        .and_then(|data| serde_json::from_slice::<Value>(&data).ok())
                        .filter(|v| v["original"] == m.fingerprint)
                        .and_then(|v| v["storyboard"].as_array().cloned())
                        .unwrap_or_default();
                    self.assets.sheet_index = Some((path, stamp, sheets, 0));
                    self.assets.sheet = None;
                }
                let (_, _, pages, page) = self.assets.sheet_index.as_mut().unwrap();
                if pages.is_empty() {
                    ui.small("Index this source to generate sheets.");
                    return;
                }
                ui.horizontal(|ui| {
                    if ui.add_enabled(*page > 0, Button::new("Previous")).clicked() {
                        *page -= 1;
                    }
                    ui.label(format!("{} / {}", *page + 1, pages.len()));
                    if ui
                        .add_enabled(*page + 1 < pages.len(), Button::new("Next"))
                        .clicked()
                    {
                        *page += 1;
                    }
                });
                let Some(name) = pages[*page]["file"]
                    .as_str()
                    .filter(|n| n.starts_with("board-") && !n.contains(['/', '\\']))
                else {
                    return;
                };
                let file = dir.join(name);
                if self
                    .assets
                    .sheet
                    .as_ref()
                    .is_none_or(|(path, _)| path != &file)
                {
                    let Ok(img) = image::open(&file) else {
                        ui.small("Index this source to restore missing sheets.");
                        return;
                    };
                    let img = img.to_rgb8();
                    let texture = ui.ctx().load_texture(
                        name,
                        ColorImage::from_rgb([img.width() as usize, img.height() as usize], &img),
                        TextureOptions::LINEAR,
                    );
                    self.assets.sheet = Some((file, texture));
                }
                let tex = &self.assets.sheet.as_ref().unwrap().1;
                let Some(times) = pages[*page]["seconds"].as_array() else {
                    return;
                };
                ui.small("Select a frame to seek in the source.");
                let width = ((ui.available_width() - ui.spacing().item_spacing.x) / 2.).max(1.);
                for (row, pair) in times.chunks(2).enumerate() {
                    ui.horizontal(|ui| {
                        for (column, time) in pair.iter().enumerate() {
                            let i = row * 2 + column;
                            let x = (i % 4) as f32 * 0.25;
                            let h = 168. / tex.size_vec2().y;
                            let y = (i / 4) as f32 * h;
                            let uv = Rect::from_min_size(pos2(x, y), vec2(0.25, h));
                            let tile = Image::new((tex.id(), vec2(width, width * 168. / 256.)))
                                .uv(uv)
                                .sense(Sense::click());
                            if ui.add(tile).clicked()
                                && let Some(t) = time.as_f64()
                                && let Ok(src) = api::source(&self.p, &m)
                            {
                                self.player.source = Some(src);
                                self.player.invalidate();
                                self.player.seek((t * self.p.settings.fps).round() as i64);
                            }
                        }
                    });
                }
            });
        }
        if !m.observations.is_empty() {
            ui.collapsing(format!("Scene notes ({})", m.observations.len()), |ui| {
                for note in &m.observations {
                    if ui
                        .link(format!(
                            "{:.2} – {:.2} s",
                            note.from_ms as f64 / 1000.,
                            note.to_ms as f64 / 1000.
                        ))
                        .clicked()
                        && let Ok(mut src) = api::source(&self.p, &m)
                    {
                        for c in src.clips.iter_mut().filter(|c| c.track == "V1") {
                            c.params = note.view.clone()
                        }
                        self.player.source = Some(src);
                        self.player.invalidate();
                        self.player.seek(
                            (note.from_ms as f64 * self.p.settings.fps / 1000.).round() as i64,
                        );
                    }
                    if !note.picture.is_empty() {
                        ui.label(&note.picture);
                    }
                    if !note.sound.is_empty() {
                        ui.label(&note.sound);
                    }
                    ui.small(note.tags.join(" · "));
                    if ui.small_button("Remove note").clicked() {
                        op = Some(json!({"op":"forget_observation","id":m.id,"value":note}))
                    }
                    ui.separator();
                }
            });
        }
        ui.collapsing("Metadata & analysis", |ui| {
            ui.small(&m.path);
            for key in ["index.json", "transcript.json"] {
                if let Ok(bytes) = fs::read(cache(s, &m).join(key)) {
                    if let Ok(mut data) = serde_json::from_slice::<Value>(&bytes) {
                        if let Some(obj) = data.as_object_mut() {
                            obj.remove("waveform_20hz");
                        }
                        ui.monospace(serde_json::to_string_pretty(&data).unwrap());
                    }
                }
            }
            ui.monospace(serde_json::to_string_pretty(&m.metadata).unwrap());
        });
        let mut value = json!(m);
        value.as_object_mut().unwrap().remove("id");
        if json!(m) != json!(media) {
            op = Some(json!({"op":"media","id":m.id,"value":value}))
        }
        if let Some(op) = op {
            self.edit(op)
        }
        self.track_controls(ui)
    }
    pub(super) fn track_controls(&mut self, ui: &mut Ui) {
        ui.separator();
        label(ui, "TRACK");
        if let Ok(track) = self.p.track(&self.track) {
            let mut t = track.clone();
            ui.horizontal(|ui| {
                ui.label("Name");
                ui.text_edit_singleline(&mut t.name);
            });
            ui.horizontal_wrapped(|ui| {
                ui.label("Track color");
                let caption = label_color(&t.color).map_or_else(
                    || RichText::new("Default"),
                    |color| RichText::new(&t.color).color(color),
                );
                ComboBox::from_id_salt("track-color")
                    .selected_text(caption)
                    .show_ui(ui, |ui| {
                        if let Some(color) = color_options(ui, &t.color) {
                            t.color = color.into();
                        }
                    });
            });
            ui.add(Slider::new(&mut t.height, 36.0..=180.).text("Height"));
            if t.kind == "audio" {
                ui.add(Slider::new(&mut t.gain, -60.0..=18.).text("dB"));
                ui.add(Slider::new(&mut t.pan, -1.0..=1.).text("Pan"));
            }
            let mut order: Vec<_> = self.p.tracks.iter().map(|track| track.id.clone()).collect();
            let i = order.iter().position(|id| id == &t.id).unwrap();
            let mut reorder = false;
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(i + 1 < order.len(), Button::new("Raise"))
                    .clicked()
                {
                    order.swap(i, i + 1);
                    reorder = true
                }
                if ui.add_enabled(i > 0, Button::new("Lower")).clicked() {
                    order.swap(i, i - 1);
                    reorder = true
                }
            });
            if reorder {
                self.edit(json!({"op":"order","value":order}))
            } else if json!(t) != json!(track) {
                self.edit(json!({"op":"track","id":t.id,"value":{"name":t.name,"color":t.color,"height":t.height,"gain":t.gain,"pan":t.pan}}))
            }
        }
    }
}
