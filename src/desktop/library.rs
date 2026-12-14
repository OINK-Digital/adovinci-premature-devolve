use super::*;
impl Editor {
    pub(super) fn import(&mut self, paths: Vec<PathBuf>) {
        self.jobs.push_back(Task::Scan(paths));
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
        ui.horizontal(|ui| {
            label(ui, "MEDIA");
            ui.small(format!("{}", self.p.media.len()));
            if ui.button("+ Files").clicked() {
                if let Some(paths) = FileDialog::new().pick_files() {
                    self.import(paths)
                }
            }
            if ui.button("Folder").clicked() {
                if let Some(p) = FileDialog::new().pick_folder() {
                    self.import(vec![p])
                }
            }
            ui.toggle_value(&mut self.assets.list, "☰");
        });
        ui.add(
            TextEdit::singleline(&mut self.assets.query)
                .hint_text("Search footage, camera, bin…")
                .desired_width(f32::INFINITY),
        );
        if self.assets.sort.is_empty() {
            self.assets.sort = "Recorded".into();
            self.assets.filter = "All".into()
        }
        ui.horizontal(|ui| {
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
                _ => true,
            };
            filter && m.matches(&query)
        });
        let mut preview = None;
        let h = if self.assets.list { 36. } else { 58. };
        ScrollArea::vertical()
            .id_salt("media")
            .max_height((ui.available_height() - 92.).max(60.))
            .auto_shrink([false, false])
            .show_rows(ui, h, items.len(), |ui, range| {
                if items.is_empty() {
                    ui.add_space(18.);
                    ui.label(RichText::new("Drop files or a folder here").color(DIM));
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
                        if self.assets.selected == m.id {
                            Color32::from_rgb(43, 67, 71)
                        } else {
                            BASE
                        },
                    );
                    let mut x = r.left() + 6.;
                    if !self.assets.list {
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
                            m.name
                        ),
                        FontId::proportional(12.),
                        Color32::WHITE,
                    );
                    painter.text(
                        pos2(x, r.bottom() - 4.),
                        Align2::LEFT_BOTTOM,
                        format!(
                            "{:.1}s  ·  {}  {}",
                            m.duration,
                            status,
                            if m.spherical { "360°" } else { "" }
                        ),
                        FontId::monospace(10.),
                        if status == "Offline" { CORAL } else { MINT },
                    );
                    if !self.assets.list {
                        painter.text(
                            pos2(x, r.top() + 22.),
                            Align2::LEFT_TOP,
                            &m.camera,
                            FontId::proportional(11.),
                            DIM,
                        );
                    }
                    if resp.clicked() {
                        self.selected.clear();
                        self.assets.selected = m.id.clone()
                    }
                    if resp.double_clicked() {
                        preview = Some(m.id.clone())
                    }
                    resp.on_hover_text(format!(
                        "{} × {}   {:.3} fps\n{}\n{}",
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
                    if m.width == 0 {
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
            if let Ok(q) = self.p.asset(&id).and_then(|m| api::source(&self.p, m)) {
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
    }
    pub(super) fn asset_controls(&mut self, ui: &mut Ui) {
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
            ("Bin", &mut m.bin),
            ("Tags", &mut m.tags),
            ("Session", &mut m.session),
        ] {
            ui.horizontal(|ui| {
                ui.label(title);
                ui.text_edit_singleline(v);
            });
        }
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
                self.edit(json!({"op":"track","id":t.id,"value":{"name":t.name,"height":t.height,"gain":t.gain,"pan":t.pan}}))
            }
        }
    }
}
