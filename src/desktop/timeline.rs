use super::*;
impl Editor {
    pub(super) fn sequence(&mut self) {
        if self.player.source.take().is_some() {
            self.player.seek(0)
        }
    }
    fn select(&mut self, c: &Clip, multi: bool) {
        if !multi {
            self.selected.clear()
        }
        self.track = c.track.clone();
        self.sequence();
        let remove = self.selected.contains(&c.id);
        for x in &self.p.clips {
            if x.id == c.id
                || !c.group.is_empty() && x.group == c.group
                || self.linked && !c.link.is_empty() && x.link == c.link
            {
                if remove {
                    self.selected.retain(|i| i != &x.id)
                } else if !self.selected.contains(&x.id) {
                    self.selected.push(x.id.clone())
                }
            }
        }
        self.selected.sort_by_key(|id| id != &c.id)
    }
    fn cut(&mut self, action: &str) {
        let play = self.player.frame;
        let mut ops = vec![];
        let group = uid();
        let mut links = HashMap::new();
        let mut clips: Vec<_> = self
            .p
            .clips
            .iter()
            .filter(|c| self.selected.contains(&c.id))
            .cloned()
            .collect();
        if action == "copy" {
            self.clipboard = clips;
            return;
        }
        if action == "paste" {
            clips = self.clipboard.clone()
        }
        let min = clips.iter().map(|c| c.start).min().unwrap_or(0);
        clips.sort_by_key(|c| std::cmp::Reverse(c.start));
        for mut c in clips {
            let link = if c.link.is_empty() {
                String::new()
            } else {
                links.entry(c.link.clone()).or_insert_with(uid).clone()
            };
            let op = match action {
                "split" if play > c.start && play < c.end() => {
                    json!({"op":"split","id":c.id,"frame":play,"new_link":link})
                }
                "trim in" | "trim out" if play > c.start && play < c.end() => {
                    json!({"op":"trim","id":c.id,"start":if action=="trim in"{play}else{c.start},"end":if action=="trim out"{play}else{c.end()}})
                }
                "paste" | "duplicate" => {
                    c.id = uid();
                    c.link = link;
                    c.start = if action == "paste" {
                        play + c.start - min
                    } else {
                        c.end()
                    };
                    if !c.group.is_empty() {
                        c.group = group.clone()
                    }
                    json!({"op":"place","value":c})
                }
                "delete" | "ripple" => json!({"op":action,"id":c.id}),
                "group" | "ungroup" | "link" | "unlink" => {
                    let key = if action.ends_with("group") {
                        "group"
                    } else {
                        "link"
                    };
                    json!({"op":"clip","id":c.id,"value":{(key):if action.starts_with("un"){""}else{&group}}})
                }
                "toggle" => json!({"op":"clip","id":c.id,"value":{"disabled":!c.disabled}}),
                _ => continue,
            };
            ops.push(op)
        }
        if !ops.is_empty() {
            self.change("apply", ops)
        }
    }
    pub(super) fn shortcuts(&mut self, ctx: &Context) {
        if ctx.wants_keyboard_input() || !self.dialog.is_empty() {
            return;
        }
        let pressed = |key| ctx.input(|i| i.key_pressed(key));
        let mods = ctx.input(|i| i.modifiers);
        if mods.command {
            if pressed(Key::Z) {
                self.change(if mods.shift { "redo" } else { "undo" }, vec![])
            }
            if pressed(Key::Y) {
                self.change("redo", vec![])
            }
            if pressed(Key::S) {
                self.change("checkpoint", vec![])
            }
            if pressed(Key::C) {
                self.cut("copy")
            }
            if pressed(Key::V) {
                self.cut("paste")
            }
            if pressed(Key::D) {
                self.cut("duplicate")
            }
            if pressed(Key::G) {
                self.cut(if mods.shift { "ungroup" } else { "group" })
            }
            if pressed(Key::K) {
                self.cut("split")
            }
            return;
        }
        let f = self.player.frame;
        if pressed(Key::Space) {
            self.player.toggle()
        }
        if pressed(Key::J) || pressed(Key::L) {
            let sign = if pressed(Key::J) { -1. } else { 1. };
            self.player.rate = if self.player.playing && self.player.rate.signum() == sign {
                sign * (self.player.rate.abs() * 2.).min(4.)
            } else {
                sign
            };
            self.player.playing = true;
            self.player.dirty = true
        }
        if pressed(Key::K) {
            self.player.stop();
            self.player.rate = 1.
        }
        if pressed(Key::ArrowLeft) {
            self.player.seek(f - if mods.shift { 10 } else { 1 })
        }
        if pressed(Key::ArrowRight) {
            self.player.seek(f + if mods.shift { 10 } else { 1 })
        }
        if pressed(Key::Home) {
            self.player.seek(0)
        }
        if pressed(Key::End) {
            self.player.seek(self.p.end() - 1)
        }
        if pressed(Key::Delete) || pressed(Key::Backspace) {
            self.cut(if mods.shift { "ripple" } else { "delete" })
        }
        if pressed(Key::B) {
            self.cut("split")
        }
        if pressed(Key::Q) {
            self.cut("trim in")
        }
        if pressed(Key::W) {
            self.cut("trim out")
        }
        if pressed(Key::M) {
            self.edit(json!({"op":"marker","value":{"frame":f,"label":format!("Mark {}",self.p.markers.len()+1)}}))
        }
        if pressed(Key::I) {
            self.mark = f
        }
        if pressed(Key::O) {
            self.edit(json!({"op":"range","value":[self.mark,f+1]}))
        }
        if pressed(Key::S) {
            self.snap = !self.snap
        }
        if pressed(Key::F) {
            self.detach = true;
            self.full = !self.full
        }
    }
    pub(super) fn place(&mut self, id: &str, track: &str, start: i64) {
        self.sequence();
        let result = self
            .p
            .asset(id)
            .and_then(|m| self.p.place(m, track, start, &self.mode, self.linked));
        match result {
            Ok(ops) => {
                let id = ops.last().unwrap()["value"]["id"]
                    .as_str()
                    .unwrap()
                    .to_string();
                self.change("apply", ops);
                if let Ok(i) = self.p.index(&id) {
                    self.select(&self.p.clips[i].clone(), false)
                }
            }
            Err(e) => self.status = e.to_string(),
        }
    }
    fn snap_to(&self, f: i64) -> i64 {
        let f = f.max(0);
        if !self.snap {
            return f;
        }
        self.p
            .clips
            .iter()
            .filter(|c| !self.selected.contains(&c.id))
            .flat_map(|c| [c.start, c.end()])
            .chain(self.p.markers.iter().map(|m| m.frame))
            .chain([self.player.frame])
            .min_by_key(|x| x.abs_diff(f))
            .filter(|x| x.abs_diff(f) as f32 * self.zoom < 8.)
            .unwrap_or(f)
    }
    pub(super) fn timeline(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui|{
 label(ui,"SEQUENCE");ui.separator();
 for (s,a)in [("Split","split"),("Trim in","trim in"),("Trim out","trim out"),("Ripple","ripple")]{if ui.button(s).clicked(){self.cut(a)}}
 ui.menu_button("Edit",|ui|{for a in ["copy","paste","duplicate","delete","group","ungroup","link","unlink","toggle"]{if ui.button(a).clicked(){self.cut(a);ui.close_menu()}}});
 ui.menu_button("+ Track",|ui|{for k in ["video","audio","title","adjustment"]{if ui.button(k).clicked(){self.edit(json!({"op":"add_track","value":{"kind":k,"name":format!("{} {}",k,self.p.tracks.len()+1)}}));ui.close_menu()}}});
 ui.toggle_value(&mut self.snap,"Snap");ui.toggle_value(&mut self.linked,"Link");
 ui.add(Slider::new(&mut self.zoom,0.005..=40.).logarithmic(true).show_value(false).text("Zoom"));
 if let Some([a,b])=self.p.range{if ui.button(format!("{} – {} ×",a,b)).clicked(){self.edit(json!({"op":"range","value":null}))}}
 });
        let fps = self.p.settings.fps;
        let z = self.zoom;
        let mut tracks: Vec<_> = self
            .p
            .tracks
            .iter()
            .filter(|t| t.kind != "audio")
            .rev()
            .chain(self.p.tracks.iter().filter(|t| t.kind == "audio"))
            .cloned()
            .collect();
        let height = tracks.iter().map(|t| t.height).sum::<f32>() + 28.;
        let width =
            (self.p.end().max(self.player.frame) as f32 * z + 600.).max(ui.available_width());
        let mut action = None;
        let mut patch_track = None;
        let mut seek = None;
        let mut selection = None;
        let mut place = None;
        let mut ops = vec![];
        let mut draw_tracks = |ui: &mut Ui, view: Rect| {
            let (all, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
            let x0 = all.left() + 132.;
            let y0 = all.top();
            let painter = ui.painter().clone();
            painter.rect_filled(all, 0., BASE);
            let ruler = Rect::from_min_size(pos2(x0, y0), vec2(width - 132., 26.));
            let response = ui.interact(ruler, Id::new("ruler"), Sense::click_and_drag());
            if response.clicked() || response.dragged() {
                if let Some(p) = response.interact_pointer_pos() {
                    seek = Some(((p.x - x0) / z).round() as i64)
                }
            }
            let step = (90. / (z * fps as f32)).ceil().max(1.);
            let spacing = step * z * fps as f32;
            for i in (view.left() / spacing) as i32..=(view.right() / spacing) as i32 + 1 {
                let x = x0 + i as f32 * spacing;
                painter.text(
                    pos2(x + 4., y0 + 6.),
                    Align2::LEFT_TOP,
                    tc((i as f64 * step as f64 * fps).round() as i64, fps),
                    FontId::monospace(10.),
                    DIM,
                );
                painter.vline(x, all.y_range(), Stroke::new(1_f32, Color32::from_gray(48)));
            }
            if let Some([a, b]) = self.p.range {
                painter.rect_filled(
                    Rect::from_min_max(
                        pos2(x0 + a as f32 * z, y0),
                        pos2(x0 + b as f32 * z, y0 + 4.),
                    ),
                    0.,
                    MINT,
                );
            }
            for m in &self.p.markers {
                let x = x0 + m.frame as f32 * z;
                painter.circle_filled(pos2(x, y0 + 20.), 4., Color32::GOLD);
            }
            let mut y = y0 + 26.;
            let mut rows = vec![];
            for t in &tracks {
                rows.push((y, y + t.height, t.id.clone()));
                y += t.height
            }
            for (i, t) in tracks.iter_mut().enumerate() {
                let y = rows[i].0;
                let row = Rect::from_min_size(pos2(x0, y), vec2(width - 132., t.height - 2.));
                painter.rect_filled(
                    row,
                    0.,
                    if self.track == t.id {
                        Color32::from_rgb(36, 42, 52)
                    } else {
                        PANEL
                    },
                );
                let bg = ui.interact(row, Id::new(("lane", &t.id)), Sense::click());
                if bg.clicked() {
                    self.track = t.id.clone();
                    self.selected.clear();
                    seek = bg
                        .interact_pointer_pos()
                        .map(|p| ((p.x - x0) / z).round() as i64)
                }
                if let Some(id) = bg.dnd_release_payload::<String>() {
                    let x = ui.ctx().pointer_latest_pos().unwrap_or_default().x;
                    place = Some((
                        (*id).clone(),
                        t.id.clone(),
                        self.snap_to(((x - x0) / z).round() as i64),
                    ))
                }
                for c in self.p.clips.iter().filter(|c| c.track == t.id) {
                    let r = Rect::from_min_size(
                        pos2(x0 + c.start as f32 * z, y + 2.),
                        vec2((c.len as f32 * z - 1.).max(2.), t.height - 6.),
                    );
                    if !ui.is_rect_visible(r) {
                        continue;
                    }
                    let resp = ui.interact(r, Id::new(("clip", &c.id)), Sense::click_and_drag());
                    let selected = self.selected.contains(&c.id);
                    let fill = if c.disabled {
                        Color32::DARK_GRAY
                    } else {
                        match t.kind.as_str() {
                            "audio" => Color32::from_rgb(37, 105, 90),
                            "title" => Color32::from_rgb(144, 88, 57),
                            "adjustment" => Color32::from_rgb(104, 76, 142),
                            _ => Color32::from_rgb(49, 86, 131),
                        }
                    };
                    let paint = painter.with_clip_rect(r.intersect(ui.clip_rect()));
                    paint.rect_filled(r, 4., fill);
                    let m = self.p.asset(&c.media).ok();
                    if let Some(m) = m {
                        if t.kind == "audio" {
                            if let Some(wave) = self.assets.waves.get(&m.id) {
                                let a = r.left().max(ui.clip_rect().left()) as i32;
                                let b = r.right().min(ui.clip_rect().right()) as i32;
                                for x in (a..b).step_by(2) {
                                    let k = (x as f32 - r.left()) as f64 / z as f64;
                                    let sec = c.source
                                        + (if c.speed < 0. { c.len as f64 - k } else { k })
                                            * c.speed.abs()
                                            / fps;
                                    let amp = *wave.get((sec * 20.) as usize).unwrap_or(&0) as f32
                                        / 255.
                                        * r.height()
                                        * 0.42;
                                    paint.vline(
                                        x as f32,
                                        r.center().y - amp..=r.center().y + amp,
                                        Stroke::new(1_f32, MINT),
                                    );
                                }
                            }
                        } else if let Some(tex) = self.assets.textures.get(&m.id) {
                            let h = r.height() - 18.;
                            paint.image(
                                tex.id(),
                                Rect::from_min_size(
                                    r.min + vec2(1., 17.),
                                    vec2(h * tex.aspect_ratio(), h),
                                ),
                                Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
                                Color32::WHITE,
                            );
                        }
                    }
                    paint.text(
                        r.min + vec2(6., 3.),
                        Align2::LEFT_TOP,
                        m.map_or(
                            if c.text.is_empty() {
                                "Adjustment"
                            } else {
                                &c.text
                            },
                            |m| m.name.as_str(),
                        ),
                        FontId::proportional(12.),
                        Color32::WHITE,
                    );
                    if selected || resp.hovered() {
                        paint.rect_stroke(
                            r,
                            4.,
                            Stroke::new(
                                if selected { 2_f32 } else { 1_f32 },
                                if selected { MINT } else { DIM },
                            ),
                            StrokeKind::Inside,
                        );
                    }
                    if resp.clicked() || resp.drag_started() && !selected {
                        selection = Some((
                            c.clone(),
                            ui.input(|i| i.modifiers.shift || i.modifiers.command),
                        ))
                    }
                    if resp.dragged() || resp.drag_stopped() {
                        let drag_id = resp.id.with("total_motion");
                        let delta = if resp.drag_stopped() {
                            ui.data_mut(|d| d.remove_temp::<Vec2>(drag_id))
                                .unwrap_or_default()
                        } else {
                            let motion = resp.drag_motion();
                            ui.data_mut(|d| {
                                let sum = d.get_temp::<Vec2>(drag_id).unwrap_or_default() + motion;
                                d.insert_temp(drag_id, sum);
                                sum
                            })
                        };
                        let at = self.snap_to(c.start + (delta.x / z).round() as i64);
                        let shift = at - c.start;
                        painter.rect_stroke(
                            r.translate(vec2(shift as f32 * z, delta.y)),
                            3.,
                            Stroke::new(2_f32, MINT),
                            StrokeKind::Inside,
                        );
                        if resp.drag_stopped() {
                            let py = resp
                                .interact_pointer_pos()
                                .map_or(r.center().y + delta.y, |p| p.y);
                            let target = rows
                                .iter()
                                .find(|(a, b, _)| py >= *a && py < *b)
                                .map_or(&c.track, |t| &t.2);
                            for x in self.p.clips.iter().filter(|x| {
                                x.id == c.id || selected && self.selected.contains(&x.id)
                            }) {
                                ops.push(json!({"op":"move","id":x.id,"start":x.start+shift,"track":if x.track==c.track{target}else{&x.track}}))
                            }
                        }
                    }
                    resp.context_menu(|ui| {
                        for a in ["split", "duplicate", "toggle", "unlink", "ripple", "delete"] {
                            if ui.button(a).clicked() {
                                selection = Some((c.clone(), false));
                                action = Some(a);
                                ui.close_menu()
                            }
                        }
                    });
                }
                let left =
                    Rect::from_min_size(pos2(all.left() + view.left(), y), vec2(131., t.height));
                painter.rect_filled(left, 0., PANEL);
                let mut buttons = |ui: &mut Ui| {
                    ui.horizontal(|ui|{
 if ui.selectable_label(self.track==t.id,&t.name).clicked(){self.track=t.id.clone()}
 let mut changed=ui.toggle_value(&mut t.locked,"L").on_hover_text("Lock").changed();
 if t.kind=="audio"{changed|=ui.toggle_value(&mut t.mute,"M").changed();changed|=ui.toggle_value(&mut t.solo,"S").changed()}else{changed|=ui.toggle_value(&mut t.hidden,"H").on_hover_text("Hide").changed()}
 if changed{patch_track=Some(json!({"op":"track","id":t.id,"value":{"locked":t.locked,"hidden":t.hidden,"mute":t.mute,"solo":t.solo}}))}
 });
                };
                ui.scope_builder(UiBuilder::new().max_rect(left.shrink(3.)), &mut buttons);
            }
            let x = x0 + self.player.frame as f32 * z;
            painter.vline(x, all.y_range(), Stroke::new(1.5_f32, CORAL));
            painter.circle_filled(pos2(x, y0 + 3.), 4., CORAL);
        };
        ScrollArea::both()
            .id_salt("tracks")
            .auto_shrink([false, false])
            .show_viewport(ui, &mut draw_tracks);
        if let Some(op) = patch_track {
            self.edit(op)
        }
        if let Some((c, multi)) = selection {
            self.select(&c, multi)
        }
        if let Some(f) = seek {
            self.sequence();
            self.player.seek(f)
        }
        if !ops.is_empty() {
            self.change("apply", ops)
        }
        if let Some((id, t, f)) = place {
            self.place(&id, &t, f)
        }
        if let Some(a) = action {
            self.cut(a)
        }
    }
}
use eframe::egui::Key;
