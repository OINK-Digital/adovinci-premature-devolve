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
            let response = ui.add_sized([90., 18.], Label::new(k.replace('_', " ")));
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
impl Editor {
    pub(super) fn inspector(&mut self, ui: &mut Ui) {
        let Some(index) = self.selected.first().and_then(|id| self.p.index(id).ok()) else {
            self.asset_controls(ui);
            return;
        };
        let orig = &self.p.clips[index];
        let mut c = orig.clone();
        let kind = &self.p.track(&c.track).unwrap().kind;
        let audio = kind == "audio";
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
        label(ui, "CLIP CONTROLS");
        ui.strong(
            self.p
                .asset(&c.media)
                .map_or(kind.as_str(), |m| m.name.as_str()),
        );
        ui.horizontal(|ui| {
            ui.checkbox(&mut c.disabled, "Disabled");
            ui.label(format!("{} selected", self.selected.len()));
        });
        ui.horizontal(|ui| {
            ui.label("Start");
            ui.add(DragValue::new(&mut c.start).range(0..=1_000_000_000));
            ui.label("Frames");
            ui.add(DragValue::new(&mut c.len).range(1..=1_000_000_000));
        });
        if !c.media.is_empty() {
            ui.horizontal(|ui| {
                ui.label("Source s");
                ui.add(DragValue::new(&mut c.source).speed(0.01));
                ui.label("Rate");
                ui.add(DragValue::new(&mut c.speed).speed(0.01));
            });
            ui.horizontal(|ui| {
                if ui.button("Reverse").clicked() {
                    c.speed = -c.speed
                }
                if !audio && ui.button("Freeze").clicked() {
                    let at = (self.player.frame - c.start).clamp(0, c.len - 1);
                    let index = if c.speed < 0. { c.len - 1 - at } else { at };
                    c.source += index as f64 * c.speed.abs() / self.p.settings.fps;
                    c.speed = 0.
                }
            });
        }
        if kind == "title" {
            ui.text_edit_multiline(&mut c.text);
            for (k, v) in [
                ("Font", &mut c.font),
                ("RGB", &mut c.color),
                ("Backdrop", &mut c.background),
            ] {
                ui.horizontal(|ui| {
                    ui.label(k);
                    ui.text_edit_singleline(v);
                });
            }
            ui.horizontal(|ui| {
                ui.checkbox(&mut c.bold, "Bold");
                ui.checkbox(&mut c.italic, "Italic");
                combo(ui, "align", &mut c.align, &["left", "center", "right"]);
            });
        }
        ui.separator();
        ui.horizontal(|ui| {
            ui.label("Key easing");
            combo(
                ui,
                "ease",
                &mut self.ease,
                &["linear", "smooth", "in", "out", "hold"],
            )
        });
        let f = (self.player.frame - c.start).clamp(0, c.len - 1);
        let mut group = |ui: &mut Ui, heading: &str, fields: &[(&str, f64)]| {
            CollapsingHeader::new(heading)
                .default_open(heading != "Crop & anchor")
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
            if kind == "title" {
                group(
                    ui,
                    "Typography",
                    &[("size", 80.), ("outline", 0.), ("shadow", 0.)],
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
            ui.horizontal(|ui| {
                ui.label("Blend");
                combo(
                    ui,
                    "blend",
                    &mut c.blend,
                    &["normal", "multiply", "screen", "overlay", "addition"],
                );
            });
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
            ui.horizontal(|ui| {
                ui.add(DragValue::new(&mut c.fade).prefix("In "));
                ui.add(DragValue::new(&mut c.fade_out).prefix("Out "));
                ui.small("frames");
            });
        });
        ui.separator();
        label(ui, "EFFECTS");
        let effects: &[&str] = if audio {
            &["eq", "compress", "limit", "normalize", "duck"]
        } else {
            &[
                "grade",
                "curves",
                "lut",
                "blur",
                "sharpen",
                "vignette",
                "stabilize",
            ]
        };
        ui.horizontal_wrapped(|ui| {
            for &kind in effects {
                if ui.button(format!("+ {kind}")).clicked() {
                    let mut e = Effect {
                        kind: kind.into(),
                        ..Default::default()
                    };
                    if kind == "lut" {
                        let Some(path) =
                            FileDialog::new().add_filter("Cube", &["cube"]).pick_file()
                        else {
                            continue;
                        };
                        e.file = self.store.as_ref().unwrap().relative(&path)
                    }
                    c.effects.push(e)
                }
            }
        });
        let mut action = None;
        for (i, e) in c.effects.iter_mut().enumerate() {
            ui.push_id(i, |ui| {
                ui.horizontal(|ui| {
                    ui.strong(&e.kind);
                    ui.checkbox(&mut e.off, "Off");
                    for (a, s) in [(-1, "↑"), (1, "↓"), (0, "×")] {
                        if ui.button(s).clicked() {
                            action = Some((i, a))
                        }
                    }
                });
                if e.kind == "grade" {
                    wheels(ui, e);
                }
                let fields: Vec<(&str, f64)> = match e.kind.as_str() {
                    "grade" => vec![
                        ("exposure", 0.),
                        ("brightness", 0.),
                        ("contrast", 1.),
                        ("temperature", 0.),
                        ("tint", 0.),
                        ("highlights", 0.),
                        ("shadows", 0.),
                        ("whites", 0.),
                        ("blacks", 0.),
                        ("saturation", 1.),
                        ("vibrance", 0.),
                        ("lift", 0.),
                        ("gamma", 1.),
                        ("gain", 0.),
                        ("hue", 0.),
                        ("rs", 0.),
                        ("gs", 0.),
                        ("bs", 0.),
                        ("rm", 0.),
                        ("gm", 0.),
                        ("bm", 0.),
                        ("rh", 0.),
                        ("gh", 0.),
                        ("bh", 0.),
                    ],
                    "curves" => vec![
                        ("r25", 0.25),
                        ("r50", 0.5),
                        ("r75", 0.75),
                        ("g25", 0.25),
                        ("g50", 0.5),
                        ("g75", 0.75),
                        ("b25", 0.25),
                        ("b50", 0.5),
                        ("b75", 0.75),
                    ],
                    "eq" => vec![("hz", 1000.), ("amount", 0.)],
                    "sharpen" | "lut" => vec![("amount", 1.)],
                    "blur" => vec![("amount", 2.)],
                    "vignette" => vec![("amount", 0.5)],
                    _ => vec![],
                };
                for (k, d) in fields {
                    prop(
                        ui,
                        &mut e.params,
                        &mut e.keys,
                        k,
                        d,
                        f,
                        &self.ease,
                        &mut self.keys,
                    )
                }
            });
        }
        if let Some((i, a)) = action {
            if a == 0 {
                c.effects.remove(i);
            } else {
                let j = i as i32 + a;
                if j >= 0 && (j as usize) < c.effects.len() {
                    c.effects.swap(i, j as usize)
                }
            }
        }
        let mut ops = vec![];
        ui.collapsing("Presets", |ui| {
            ui.text_edit_singleline(&mut self.preset);
            if ui.button("Save effects").clicked() {
                let mut presets = self.p.presets.clone();
                presets.insert(self.preset.clone(), c.effects.clone());
                ops.push(json!({"op":"presets","value":presets}))
            }
            for (k, v) in &self.p.presets {
                if ui.button(k).clicked() {
                    c.effects = v.clone()
                }
            }
        });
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
                    ops.push(json!({"op":"clip","id":other.id,"value":{"start":other.start+c.start-orig.start,"len":other.len+c.len-orig.len,"source":other.source+c.source-orig.source,"speed":if c.speed==orig.speed{other.speed}else{c.speed}}}))
                }
            }
            let mut value = json!(c);
            value.as_object_mut().unwrap().remove("id");
            ops.push(json!({"op":"clip","id":c.id,"value":value}));
        }
        if !ops.is_empty() {
            self.change("apply", ops)
        }
        self.track_controls(ui)
    }
}

fn limit(v: Vec2) -> Vec2 {
    v / v.length().max(1.)
}
fn wheels(ui: &mut Ui, e: &mut Effect) {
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
                        e.params.insert(
                            k.clone(),
                            if res.double_clicked() {
                                0.
                            } else {
                                delta.dot(axis(i)) as f64 * 0.5
                            },
                        );
                    }
                }
                let delta = keys
                    .iter()
                    .enumerate()
                    .map(|(i, k)| axis(i) * e.params.get(k).copied().unwrap_or(0.) as f32)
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
