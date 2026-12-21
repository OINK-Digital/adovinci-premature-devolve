use super::*;
fn prop(
    ui: &mut Ui,
    params: &mut Map<f64>,
    keys: &mut Map<Vec<Key>>,
    k: &str,
    default: f64,
    f: i64,
    ease: &str,
    copy: &mut Vec<Key>,
) {
    let base = *params.get(k).unwrap_or(&default);
    let mut value = sample(keys.get(k).map_or(&[], Vec::as_slice), f as f64, base);
    let mut add = false;
    let exists = keys.get(k).is_some_and(|v| v.iter().any(|x| x.frame == f));
    ui.push_id(k, |ui| {
        ui.horizontal(|ui| {
            let caption = match k {
                "hz" => "Frequency (Hz)".into(),
                "rs" | "rm" | "rh" => "Red".into(),
                "gs" | "gm" | "gh" => "Green".into(),
                "bs" | "bm" | "bh" => "Blue".into(),
                "r25" | "g25" | "b25" => "25% input".into(),
                "r50" | "g50" | "b50" => "50% input".into(),
                "r75" | "g75" | "b75" => "75% input".into(),
                _ => format!(
                    "{}{}",
                    k[..1].to_ascii_uppercase(),
                    k[1..].replace('_', " ")
                ),
            };
            let response = ui.add_sized([100., 18.], Label::new(caption));
            response.context_menu(|ui| {
                if ui.button("Copy keys").clicked() {
                    *copy = keys.get(k).cloned().unwrap_or_default();
                    ui.close_menu()
                }
                if ui.button("Paste keys").clicked() {
                    keys.insert(k.into(), copy.clone());
                    ui.close_menu()
                }
                if ui.button("Reset").clicked() {
                    params.remove(k);
                    keys.remove(k);
                    ui.close_menu()
                }
            });
            if ui
                .add(
                    DragValue::new(&mut value)
                        .speed(
                            if matches!(
                                k,
                                "yaw" | "pitch" | "roll" | "rotation" | "fov" | "size" | "hue"
                            ) {
                                0.5
                            } else {
                                0.01
                            },
                        )
                        .max_decimals(3),
                )
                .changed()
            {
                if keys.get(k).is_some_and(|x| !x.is_empty()) {
                    add = true
                } else {
                    params.insert(k.into(), value);
                }
            }
            if ui
                .selectable_label(exists, "◆")
                .on_hover_text("Toggle key at playhead")
                .clicked()
            {
                if exists {
                    keys.get_mut(k).unwrap().retain(|x| x.frame != f)
                } else {
                    add = true
                }
            }
            if add {
                let list = keys.entry(k.into()).or_default();
                list.retain(|x| x.frame != f);
                list.push(Key {
                    frame: f,
                    value,
                    ease: ease.into(),
                });
                list.sort_by_key(|x| x.frame)
            }
        });
        if let Some(list) = keys.get_mut(k).filter(|v| !v.is_empty()) {
            ui.collapsing(format!("{} keys", list.len()), |ui| {
                let mut remove = None;
                for (i, key) in list.iter_mut().enumerate() {
                    ui.push_id(i, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            ui.add(DragValue::new(&mut key.frame).prefix("f "));
                            ui.add(DragValue::new(&mut key.value).speed(0.01));
                            combo(
                                ui,
                                "ease",
                                &mut key.ease,
                                &["linear", "smooth", "in", "out", "hold"],
                            );
                            if ui.button("×").clicked() {
                                remove = Some(i)
                            }
                        });
                    });
                }
                if let Some(i) = remove {
                    list.remove(i);
                }
                list.sort_by_key(|k| k.frame);
            });
        }
    });
}
#[derive(Clone, Copy, Debug, Default, Hash, PartialEq, Eq)]
pub(super) enum Tab {
    #[default]
    Clip,
    Title,
    Effects,
}

impl Editor {
    pub(super) fn inspector(&mut self, ui: &mut Ui) {
        let Some(index) = self.selected.first().and_then(|id| self.p.index(id).ok()) else {
            self.inspector_selection.clear();
            ScrollArea::vertical().show(ui, |ui| self.asset_controls(ui));
            return;
        };
        let mut c = self.p.clips[index].clone();
        let track = self.p.track(&c.track).unwrap();
        let kind = track.kind.clone();
        let track_hidden = track.hidden;
        let audio = kind == "audio";
        if self.inspector_selection != c.id {
            self.inspector_selection.clone_from(&c.id);
            self.inspector_tab = match kind.as_str() {
                "title" => Tab::Title,
                "adjustment" => Tab::Effects,
                _ => Tab::Clip,
            };
        }

        label(ui, "INSPECTOR");
        let name = match kind.as_str() {
            "title" => c
                .text
                .lines()
                .find(|line| !line.trim().is_empty())
                .unwrap_or("Title"),
            "adjustment" => "Adjustment clip",
            _ => self
                .p
                .asset(&c.media)
                .map_or(kind.as_str(), |m| m.name.as_str()),
        };
        ui.add(Label::new(RichText::new(name).strong().size(17.)).truncate())
            .on_hover_text(name);
        ui.horizontal_wrapped(|ui| {
            ui.small(format!("{}  ·  {} frames", c.track, c.len));
            if self.selected.len() > 1 {
                ui.small(format!("{} selected", self.selected.len()));
            }
        });
        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.inspector_tab, Tab::Clip, "Clip");
            if kind == "title" {
                ui.selectable_value(&mut self.inspector_tab, Tab::Title, "Title");
            }
            ui.selectable_value(
                &mut self.inspector_tab,
                Tab::Effects,
                format!("Effects ({})", c.effects.len()),
            );
        });
        ui.separator();

        let f = (self.player.sequence_frame() - c.start).clamp(0, c.len - 1);
        let mut ops = Vec::new();
        let tab = self.inspector_tab;
        ScrollArea::vertical()
            .id_salt(("inspector", &c.id, tab))
            .show(ui, |ui| {
                if let Some(delta) = self.p.sync_delta(&c).filter(|v| *v != 0) {
                    ui.colored_label(CORAL, format!("Audio offset {delta:+} frames"));
                    if ui.button("Resync audio to picture").clicked() {
                        match self.p.resync(&c) {
                            Ok(op) => self.edit(op),
                            Err(e) => self.status = e.to_string(),
                        }
                        return;
                    }
                }
                match tab {
                    Tab::Clip => self.clip_controls(ui, &mut c, audio, f),
                    Tab::Title => {
                        self.font_picker.show(ui, &mut c);
                        ui.separator();
                        self.key_easing(ui);
                        for (k, default) in [("size", 80.), ("outline", 0.), ("shadow", 0.)] {
                            prop(
                                ui,
                                &mut c.params,
                                &mut c.keys,
                                k,
                                default,
                                f,
                                &self.ease,
                                &mut self.keys,
                            );
                        }
                    }
                    Tab::Effects => {
                        if kind == "adjustment" {
                            let message = if track_hidden || c.disabled {
                                "Bypassed. Enable the track and clip to see the grade."
                            } else if self.player.sequence_frame() < c.start || self.player.sequence_frame() >= c.end() {
                                "Move the playhead inside this clip to preview the adjustment."
                            } else {
                                "Effects apply to visible layers below."
                            };
                            ui.small(message);
                        }
                        if let Some(op) = self.effect_controls(ui, &mut c, audio, f) {
                            ops.push(op);
                        }
                    }
                }
                self.apply_inspector_edit(index, &mut c, ops);
                if tab == Tab::Clip {
                    ui.separator();
                    self.track_controls(ui);
                }
            });
    }

    fn apply_inspector_edit(&mut self, index: usize, c: &mut Clip, mut ops: Vec<Value>) {
        let orig = &self.p.clips[index];
        if json!(c) != json!(orig) {
            if c.speed != orig.speed && c.speed != 0. && orig.speed != 0. {
                c.len = (orig.len as f64 * orig.speed.abs() / c.speed.abs())
                    .round()
                    .max(1.) as i64
            }
            if self.linked
                && !self.isolated
                && !c.link.is_empty()
                && (c.start, c.len, c.source, c.speed)
                    != (orig.start, orig.len, orig.source, orig.speed)
            {
                for other in self
                    .p
                    .clips
                    .iter()
                    .filter(|x| x.id != c.id && x.link == c.link)
                {
                    let speed = if c.speed == orig.speed {
                        other.speed
                    } else {
                        c.speed
                    };
                    ops.push(json!({
                        "op": "clip",
                        "id": other.id,
                        "value": {
                            "start": other.start + c.start - orig.start,
                            "len": other.len + c.len - orig.len,
                            "source": other.source + c.source - orig.source,
                            "speed": speed
                        }
                    }));
                }
            }
            let mut value = json!(c);
            value.as_object_mut().unwrap().remove("id");
            ops.push(json!({"op":"clip","id":c.id,"value":value}));
        }
        if !ops.is_empty() {
            self.change("apply", ops)
        }
    }

    fn key_easing(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.label("New key easing");
            choice(
                ui,
                "ease",
                &mut self.ease,
                &[
                    ("linear", "Linear"),
                    ("smooth", "Smooth"),
                    ("in", "Ease in"),
                    ("out", "Ease out"),
                    ("hold", "Hold"),
                ],
            );
        });
    }

    fn clip_controls(&mut self, ui: &mut Ui, c: &mut Clip, audio: bool, f: i64) {
        let mut enabled = !c.disabled;
        ui.checkbox(&mut enabled, "Clip enabled");
        c.disabled = !enabled;
        ui.collapsing("Timing & speed", |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label("Start");
                ui.add(DragValue::new(&mut c.start).range(0..=1_000_000_000));
                ui.label("Duration");
                ui.add(
                    DragValue::new(&mut c.len)
                        .suffix(" fr")
                        .range(1..=1_000_000_000),
                );
            });
            if !c.media.is_empty() {
                ui.horizontal_wrapped(|ui| {
                    ui.label("Source offset");
                    ui.add(DragValue::new(&mut c.source).suffix(" s").speed(0.01));
                    ui.label("Speed");
                    ui.add(DragValue::new(&mut c.speed).suffix("×").speed(0.01));
                });
                ui.horizontal_wrapped(|ui| {
                    if ui.button("Reverse").clicked() {
                        c.speed = -c.speed
                    }
                    if !audio && ui.button("Freeze").clicked() {
                        let at = (self.player.sequence_frame() - c.start).clamp(0, c.len - 1);
                        let index = if c.speed < 0. { c.len - 1 - at } else { at };
                        c.source += index as f64 * c.speed.abs() / self.p.settings.fps;
                        c.speed = 0.
                    }
                });
            }
        });
        self.key_easing(ui);
        if !audio
            && let Ok(media) = self.p.asset(&c.media)
            && media.width > 0
            && !media.studio_take.is_empty()
            && (media.path.ends_with("Webcam.mkv") || !media.matte.is_empty())
        {
            if !media.matte.is_empty()
                && self
                    .store
                    .as_ref()
                    .is_some_and(|s| s.resolve(&media.matte).is_file())
            {
                let mut on = c.at("remove_background", 0., 0.) > 0.5;
                if ui.checkbox(&mut on, "Remove background").changed() {
                    c.params
                        .insert("remove_background".into(), if on { 1. } else { 0. });
                }
                if on {
                    if ui.add_enabled(!self.studio.busy(),Button::new("Paint and adjust mask")).clicked()
                        && let Err(e)=self.edit_mask(c,f){self.status=e.to_string();}
                    let mut softness = c.at("mask_feather", 0., 0.);
                    if ui
                        .add(Slider::new(&mut softness, 0.0..=8.).text("Edge softness"))
                        .changed()
                    {
                        c.params.insert("mask_feather".into(), softness);
                    }
                }
            } else {
                if c.at("remove_background", 0., 0.) > 0.5 {
                    ui.colored_label(CORAL, "Webcam mask missing");
                    if ui.button("Use original webcam").clicked() {
                        c.params.remove("remove_background");
                    }
                }
                if ui.button("Generate background mask…").on_hover_text("Optional full recording pass for clips without a live mask").clicked()
                    && let Err(e) = self.mask_clip(&c.id)
                {
                    self.status = format!("{e:#}");
                }
            }
        }
        let mut group = |ui: &mut Ui, heading: &str, fields: &[(&str, f64)]| {
            CollapsingHeader::new(heading)
                .default_open(matches!(heading, "Audio" | "Transform" | "Virtual camera"))
                .show(ui, |ui| {
                    for &(k, d) in fields {
                        prop(
                            ui,
                            &mut c.params,
                            &mut c.keys,
                            k,
                            d,
                            f,
                            &self.ease,
                            &mut self.keys,
                        )
                    }
                });
        };
        if audio {
            group(ui, "Audio", &[("gain", 0.), ("pan", 0.)]);
            let mut preserve = c.params.get("preserve_pitch").copied().unwrap_or(0.) >= 0.5;
            if ui
                .checkbox(&mut preserve, "Preserve pitch at changed speed")
                .on_hover_text(
                    "Time stretching can shift short sounds. Leave off for precise timing.",
                )
                .changed()
            {
                c.params
                    .insert("preserve_pitch".into(), if preserve { 1. } else { 0. });
            }
        } else {
            if self.p.asset(&c.media).is_ok_and(|m| m.spherical) {
                group(
                    ui,
                    "Virtual camera",
                    &[
                        ("yaw", 0.),
                        ("pitch", 0.),
                        ("roll", 0.),
                        ("fov", 90.),
                        ("zoom", 1.),
                        ("perspective", 0.),
                    ],
                )
            }
            group(
                ui,
                "Transform",
                &[
                    ("x", 0.),
                    ("y", 0.),
                    ("scale", 1.),
                    ("rotation", 0.),
                    ("opacity", 1.),
                ],
            );
            group(
                ui,
                "Crop & anchor",
                &[
                    ("left", 0.),
                    ("right", 0.),
                    ("top", 0.),
                    ("bottom", 0.),
                    ("anchor_x", 0.5),
                    ("anchor_y", 0.5),
                    ("flip_x", 0.),
                    ("flip_y", 0.),
                ],
            );
            ui.separator();
            blend(ui, &mut c.blend);
        }
        ui.collapsing("Transition & fades", |ui| {
            if !audio {
                combo(
                    ui,
                    "fade",
                    &mut c.transition,
                    &["dissolve", "black", "white", "wipe", "slide"],
                )
            }
            ui.horizontal_wrapped(|ui| {
                ui.add(DragValue::new(&mut c.fade).prefix("In "));
                ui.add(DragValue::new(&mut c.fade_out).prefix("Out "));
                ui.small("frames");
            });
        });
    }
}

fn choice(ui: &mut Ui, id: &str, value: &mut String, options: &[(&str, &str)]) {
    let caption = options
        .iter()
        .find(|(key, _)| *key == value.as_str())
        .map_or(value.as_str(), |(_, caption)| *caption);
    ComboBox::from_id_salt(id)
        .selected_text(caption)
        .show_ui(ui, |ui| {
            for &(key, caption) in options {
                ui.selectable_value(value, key.into(), caption);
            }
        });
}

fn blend(ui: &mut Ui, value: &mut String) {
    const MODES: &[(&str, &str, &str)] = &[
        ("normal", "Normal", "Composite using the clip’s opacity."),
        (
            "multiply",
            "Multiply",
            "Darkens the layers below. White has no effect.",
        ),
        (
            "screen",
            "Screen",
            "Lightens the layers below. Black has no effect.",
        ),
        (
            "overlay",
            "Overlay",
            "Increases contrast by blending light and dark areas differently.",
        ),
        ("addition", "Add", "Adds brightness to the layers below."),
    ];
    let (_, caption, detail) = MODES
        .iter()
        .find(|(key, _, _)| *key == value.as_str())
        .unwrap_or(&MODES[0]);
    ui.horizontal_wrapped(|ui| {
        ui.label("Blend mode");
        ComboBox::from_id_salt("blend")
            .selected_text(*caption)
            .show_ui(ui, |ui| {
                for &(key, caption, detail) in MODES {
                    ui.selectable_value(value, key.into(), caption)
                        .on_hover_text(detail);
                }
            });
    });
    ui.small(*detail);
}

const COLOR: &[(&str, &str, &str)] = &[
    (
        "grade",
        "Color grade",
        "Exposure, contrast, saturation and color wheels",
    ),
    (
        "curves",
        "RGB curves",
        "Shape shadows, midtones and highlights by channel",
    ),
];
const PICTURE: &[(&str, &str, &str)] = &[
    ("blur", "Blur", "Soften picture detail"),
    ("sharpen", "Sharpen", "Bring out edges and fine detail"),
    ("vignette", "Vignette", "Darken the edges of the frame"),
    ("stabilize", "Stabilize", "Reduce camera movement"),
];
const AUDIO: &[(&str, &str, &str)] = &[
    ("eq", "Equalizer", "Boost or cut a frequency band"),
    (
        "compress",
        "Compressor",
        "Reduce the difference between loud and quiet sounds",
    ),
    ("limit", "Limiter", "Control peaks"),
    ("normalize", "Normalize", "Even out perceived loudness"),
    ("duck", "Ducking", "Lower this clip underneath dialogue"),
];
fn choose_lut(ui: &mut Ui, store: &Store, title: &str, current: &str) -> Option<String> {
    let mut choice = None;
    let id = ui.make_persistent_id(("lut-search", title));
    ComboBox::from_id_salt(title)
        .selected_text(title)
        .width(ui.available_width())
        .height(360.)
        .show_ui(ui, |ui| {
            if ui.button("Browse for a .cube file…").clicked() {
                ui.memory_mut(|m| m.close_popup());
                if let Some(path) = FileDialog::new()
                    .set_title("Choose a 3D LUT")
                    .add_filter("3D LUT (.cube)", &["cube"])
                    .pick_file()
                {
                    choice = Some(adovinci::editorial::manage_lut(store, &path));
                }
            }
            let library = match adovinci::luts::catalog() {
                Ok(items) if items.is_empty() => return,
                Ok(items) => items,
                Err(err) => {
                    ui.colored_label(CORAL, err.to_string());
                    return;
                }
            };
            let mut query = ui.data(|d| d.get_temp::<String>(id)).unwrap_or_default();
            if ui.add(TextEdit::singleline(&mut query).hint_text("Search LUTs…")
                .desired_width(ui.available_width())).changed() {
                ui.data_mut(|d| d.insert_temp(id, query.clone()));
            }
            let query = query.trim().to_lowercase();
            let active = adovinci::luts::label(current);
            let mut group = None;
            for name in library.keys().filter(|n| n.to_lowercase().contains(&query)) {
                let (folder, file) = name.rsplit_once('/').unwrap_or(("General", name));
                if group != Some(folder) {
                    ui.separator();
                    ui.small(folder);
                    group = Some(folder);
                }
                if ui.selectable_label(active == Some(name.as_str()), file).on_hover_text(name).clicked() {
                    choice = Some(adovinci::luts::select(store, name));
                    ui.memory_mut(|m| m.close_popup());
                    ui.data_mut(|d| d.remove::<String>(id));
                }
            }
            if group.is_none() {
                ui.small("No matching LUTs");
            }
        });
    choice?.map_err(|err| {
        rfd::MessageDialog::new()
            .set_title("Could not load LUT")
            .set_description(err.to_string())
            .show();
    }).ok()
}
fn effect_menu(
    ui: &mut Ui,
    title: &str,
    options: &[(&'static str, &str, &str)],
    choice: &mut Option<&'static str>,
) {
    label(ui, title);
    for &(kind, name, detail) in options {
        if ui
            .selectable_label(false, name)
            .on_hover_text(detail)
            .clicked()
        {
            *choice = Some(kind);
            ui.memory_mut(|m| m.close_popup());
        }
    }
}
impl Editor {
    fn effect_controls(&mut self, ui: &mut Ui, c: &mut Clip, audio: bool, f: i64) -> Option<Value> {
        let mut selected = None;
        ComboBox::from_id_salt("effect-picker")
            .selected_text("+ Add effect")
            .width(ui.available_width())
            .height(360.)
            .show_ui(ui, |ui| {
                if audio {
                    effect_menu(ui, "AUDIO", AUDIO, &mut selected);
                } else {
                    effect_menu(ui, "COLOR", COLOR, &mut selected);
                    ui.separator();
                    effect_menu(ui, "PICTURE", PICTURE, &mut selected);
                }
            });
        let mut opened = None;
        let lut = if !audio {
            choose_lut(ui, self.store.as_ref().unwrap(), "+ Add 3D LUT", "")
        } else {
            None
        };
        if let Some(kind) = selected.or(lut.as_ref().map(|_| "lut")) {
            opened = Some(c.effects.len());
            c.effects.push(Effect {
                kind: kind.into(),
                file: lut.unwrap_or_default(),
                ..Default::default()
            });
        }
        if c.effects.is_empty() {
            ui.small("No effects applied");
        } else {
            ui.small("Effects run from top to bottom.");
            self.key_easing(ui);
        }
        let store = self.store.as_ref().unwrap();
        let mut action = None;
        let count = c.effects.len();
        for (i, e) in c.effects.iter_mut().enumerate() {
            Frame::group(ui.style()).show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.push_id(i, |ui| {
                    let name = COLOR
                        .iter()
                        .chain(PICTURE)
                        .chain(AUDIO)
                        .find(|(kind, _, _)| *kind == e.kind)
                        .map_or(e.kind.as_str(), |(_, name, _)| *name);
                    let name = if e.kind == "lut" {
                        adovinci::luts::label(&e.file)
                            .and_then(|n| n.rsplit('/').next()).unwrap_or("3D LUT")
                    } else { name };
                    let caption = if e.off {
                        format!("{name} · Bypassed")
                    } else {
                        name.to_owned()
                    };
                    CollapsingHeader::new(RichText::new(caption).strong())
                        .id_salt("effect")
                        .default_open(i == count - 1)
                        .open((opened == Some(i)).then_some(true))
                        .show(ui, |ui| {
                            ui.horizontal_wrapped(|ui| {
                                let mut enabled = !e.off;
                                ui.checkbox(&mut enabled, "Enabled");
                                e.off = !enabled;
                                for (available, step, icon, help) in [
                                    (i > 0, -1, "↑", "Move earlier"),
                                    (i + 1 < count, 1, "↓", "Move later"),
                                    (true, 0, "×", "Remove effect"),
                                ] {
                                    if ui
                                        .add_enabled(available, Button::new(icon))
                                        .on_hover_text(help)
                                        .clicked()
                                    {
                                        action = Some((i, step));
                                    }
                                }
                            });
                            if e.kind == "lut" {
                                let file = PathBuf::from(&e.file);
                                let name = file
                                    .file_name()
                                    .and_then(|name| name.to_str())
                                    .unwrap_or("No LUT selected");
                                ui.add(Label::new(adovinci::luts::label(&e.file).unwrap_or(name)).truncate())
                                    .on_hover_text(e.file.as_str());
                                if !e.file.is_empty() && !store.resolve(&e.file).is_file() {
                                    ui.colored_label(CORAL, "LUT file is missing");
                                }
                                if let Some(file) = choose_lut(ui, store, "Replace LUT…", &e.file) {
                                    e.file = file;
                                }
                            }
                            effect_settings(ui, e, f, &self.ease, &mut self.keys);
                        });
                });
            });
        }
        if let Some((i, step)) = action {
            if step == 0 {
                c.effects.remove(i);
            } else {
                c.effects.swap(i, i.saturating_add_signed(step));
            }
        }
        ui.separator();
        let mut op = None;
        ui.collapsing("Effect presets", |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.add(
                    TextEdit::singleline(&mut self.preset)
                        .hint_text("Preset name")
                        .desired_width(120.),
                );
                let name = self.preset.trim();
                if ui
                    .add_enabled(
                        !name.is_empty() && !c.effects.is_empty(),
                        Button::new("Save stack"),
                    )
                    .clicked()
                {
                    let mut presets = self.p.presets.clone();
                    presets.insert(name.into(), c.effects.clone());
                    op = Some(json!({"op":"presets","value":presets}));
                }
            });
            for (name, effects) in &self.p.presets {
                if ui
                    .button(name)
                    .on_hover_text("Replace the effect stack with this preset")
                    .clicked()
                {
                    c.effects.clone_from(effects);
                }
            }
        });
        op
    }
}
fn effect_settings(ui: &mut Ui, e: &mut Effect, f: i64, ease: &str, copy: &mut Vec<Key>) {
    if e.kind == "grade" {
        ui.collapsing("Color wheels", |ui| wheels(ui, e, f, ease));
    }
    let mut fields = |ui: &mut Ui, controls: &[(&str, f64)]| {
        for &(key, default) in controls {
            prop(ui, &mut e.params, &mut e.keys, key, default, f, ease, copy);
        }
    };
    match e.kind.as_str() {
        "grade" => {
            fields(
                ui,
                &[
                    ("exposure", 0.),
                    ("contrast", 1.),
                    ("saturation", 1.),
                    ("temperature", 0.),
                    ("tint", 0.),
                ],
            );
            ui.collapsing("Tone", |ui| {
                fields(
                    ui,
                    &[
                        ("brightness", 0.),
                        ("highlights", 0.),
                        ("shadows", 0.),
                        ("whites", 0.),
                        ("blacks", 0.),
                        ("lift", 0.),
                        ("gamma", 1.),
                        ("gain", 0.),
                    ],
                )
            });
            ui.collapsing("Color", |ui| fields(ui, &[("vibrance", 0.), ("hue", 0.)]));
            for (heading, rgb) in [
                ("Shadows RGB", ["rs", "gs", "bs"]),
                ("Midtones RGB", ["rm", "gm", "bm"]),
                ("Highlights RGB", ["rh", "gh", "bh"]),
            ] {
                ui.collapsing(heading, |ui| fields(ui, &rgb.map(|key| (key, 0.))));
            }
        }
        "curves" => {
            for (channel, controls) in [
                ("Red", [("r25", 0.25), ("r50", 0.5), ("r75", 0.75)]),
                ("Green", [("g25", 0.25), ("g50", 0.5), ("g75", 0.75)]),
                ("Blue", [("b25", 0.25), ("b50", 0.5), ("b75", 0.75)]),
            ] {
                ui.collapsing(channel, |ui| fields(ui, &controls));
            }
        }
        "eq" => fields(ui, &[("hz", 1000.), ("amount", 0.)]),
        "lut" | "sharpen" => fields(ui, &[("amount", 1.)]),
        "blur" => fields(ui, &[("amount", 2.)]),
        "vignette" => fields(ui, &[("amount", 0.5)]),
        _ => {}
    }
}
fn limit(v: Vec2) -> Vec2 {
    v / v.length().max(1.)
}
fn wheels(ui: &mut Ui, e: &mut Effect, frame: i64, ease: &str) {
    ui.horizontal_wrapped(|ui| {
        for (suffix, name) in [("s", "Shadows"), ("m", "Midtones"), ("h", "Lights")] {
            ui.vertical(|ui| {
                let (r, res) = ui.allocate_exact_size(vec2(70., 70.), Sense::click_and_drag());
                let center = r.center();
                let radius = 32.;
                let mut mesh = Mesh::default();
                mesh.colored_vertex(center, Color32::from_gray(122));
                for i in 0..=48 {
                    let h = i as f32 / 48.;
                    let pos = center + Vec2::angled(h * std::f32::consts::TAU) * radius;
                    mesh.colored_vertex(pos, ecolor::Hsva::new(h, 0.92, 0.95, 1.).into());
                    if i > 0 {
                        mesh.add_triangle(0, i, i + 1)
                    }
                }
                ui.painter().add(Shape::mesh(mesh));
                let keys = ["r", "g", "b"].map(|s| format!("{s}{suffix}"));
                let axis = |i: usize| Vec2::angled(i as f32 * std::f32::consts::TAU / 3.);
                if let Some(pointer) = res.interact_pointer_pos() {
                    let delta = limit((pointer - center) / radius);
                    for (i, k) in keys.iter().enumerate() {
                        let value = if res.double_clicked() {
                            0.
                        } else {
                            delta.dot(axis(i)) as f64 * 0.5
                        };
                        if let Some(list) = e.keys.get_mut(k).filter(|list| !list.is_empty()) {
                            match list.binary_search_by_key(&frame, |key| key.frame) {
                                Ok(i) => list[i].value = value,
                                Err(i) => list.insert(
                                    i,
                                    Key {
                                        frame,
                                        value,
                                        ease: ease.into(),
                                    },
                                ),
                            }
                        } else {
                            e.params.insert(k.clone(), value);
                        }
                    }
                }
                let delta = keys
                    .iter()
                    .enumerate()
                    .map(|(i, k)| {
                        axis(i)
                            * sample(
                                e.keys.get(k).map_or(&[], Vec::as_slice),
                                frame as f64,
                                e.params.get(k).copied().unwrap_or(0.),
                            ) as f32
                    })
                    .fold(Vec2::ZERO, |a, b| a + b);
                ui.painter().circle_stroke(
                    center + limit(delta / 0.75) * radius,
                    4.,
                    Stroke::new(1.5_f32, Color32::WHITE),
                );
                ui.small(name);
            });
        }
    });
}
