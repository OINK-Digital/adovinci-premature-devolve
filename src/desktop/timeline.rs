use super::*;
impl Editor {
    pub(super) fn sequence(&mut self) {
        self.player.return_to_sequence();
    }
    fn select(&mut self, c: &Clip, multi: bool) {
        self.isolated = false;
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
        if matches!(
            action,
            "split" | "ripple" | "previous" | "next" | "delete" | "trim in" | "trim out"
        ) && self.player.source.is_some()
        {
            self.status = "Switch back to Sequence to edit the timeline".into();
            return;
        }
        let play = self.player.sequence_frame();
        let together = self.linked && !self.isolated;
        let action = if action == "link toggle" {
            if self.selected.iter().any(|id| {
                self.p
                    .index(id)
                    .is_ok_and(|i| !self.p.clips[i].link.is_empty())
            }) {
                "unlink"
            } else {
                "link"
            }
        } else {
            action
        };
        if action == "link" && self.selected.len() < 2 {
            self.status = "Select two or more clips to link".into();
            return;
        }
        if action == "link" {
            self.linked = true;
            self.isolated = false
        }
        if matches!(action, "previous" | "next") {
            match self
                .p
                .linked_ripple(&self.track, play, action == "previous", together)
            {
                Err(e) => self.status = e.to_string(),
                Ok((op, at)) => {
                    let old = self.p.revision;
                    self.change("apply", op);
                    if old != self.p.revision {
                        self.player.seek(at);
                        self.selected.clear()
                    }
                }
            }
            return;
        }
        if action == "split" {
            let active = |c: &&Clip| c.track == self.track && play > c.start && play < c.end();
            if let Some(c) = self
                .p
                .clips
                .iter()
                .rev()
                .filter(active)
                .find(|c| self.selected.contains(&c.id))
                .or_else(|| self.p.clips.iter().rev().find(active))
            {
                match self.p.linked_split(c, play, together) {
                    Ok((ops, ids)) => {
                        let old = self.p.revision;
                        self.change("apply", ops);
                        if old != self.p.revision {
                            self.selected = ids;
                            self.player.seek(play)
                        }
                    }
                    Err(e) => self.status = e.to_string(),
                }
            } else {
                self.status = format!("No clip to split on {}", self.track)
            }
            return;
        }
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
        if (together && matches!(action, "cut" | "delete" | "ripple" | "duplicate" | "copy"))
            || action == "unlink"
        {
            let links: std::collections::HashSet<_> = clips
                .iter()
                .filter(|c| !c.link.is_empty())
                .map(|c| c.link.clone())
                .collect();
            clips = self
                .p
                .clips
                .iter()
                .filter(|c| self.selected.contains(&c.id) || links.contains(&c.link))
                .cloned()
                .collect();
        }
        if action == "ripple" && !clips.is_empty() {
            match self.p.ripple_selection(&clips, together) {
                Ok(ops) => {
                    let old = self.p.revision;
                    self.change("apply", ops);
                    if old != self.p.revision {
                        self.selected.clear();
                        self.player
                            .seek(clips.iter().map(|c| c.start).min().unwrap())
                    }
                }
                Err(e) => self.status = e.to_string(),
            }
            return;
        }
        if matches!(action, "trim in" | "trim out") {
            if let Some(c) = clips
                .iter()
                .find(|c| c.track == self.track && c.start < play && play < c.end())
            {
                let left = action == "trim in";
                match self.p.linked_resize(
                    c,
                    left,
                    play - if left { c.start } else { c.end() },
                    together,
                ) {
                    Ok(ops) => self.change("apply", ops),
                    Err(e) => self.status = e.to_string(),
                }
            }
            return;
        }
        if action == "cut" && !clips.is_empty() {
            self.clipboard = clips.clone()
        }
        if action == "ripple" && clips.is_empty() {
            let edge = self.p.clips.iter().filter(|c| c.track == self.track);
            let a = edge
                .clone()
                .filter(|c| c.end() <= play)
                .map(Clip::end)
                .max()
                .unwrap_or(0);
            let b = edge
                .clone()
                .filter(|c| c.start > play)
                .map(|c| c.start)
                .min();
            if let Some(b) = b
                && !edge.clone().any(|c| c.start <= play && c.end() > play)
            {
                let old = self.p.revision;
                match self.p.gap_extract(&self.track, a, b, together) {
                    Ok(ops) => self.change("apply", ops),
                    Err(e) => self.status = e.to_string(),
                }
                if self.p.revision != old {
                    self.player.seek(a)
                }
            } else {
                self.status = "Select a clip or point to a gap on the targeted track".into()
            }
            return;
        }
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
                "cut" => json!({"op":"delete","id":c.id}),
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
            let old = self.p.revision;
            self.change("apply", ops);
            if old != self.p.revision && matches!(action, "delete" | "ripple" | "cut") {
                self.selected.clear();
                if action == "ripple" {
                    self.player.seek(min)
                }
            }
        }
    }
    pub(super) fn shortcuts(&mut self, ctx: &Context) {
        if ctx.wants_keyboard_input() || !self.dialog.is_empty() {
            return;
        }
        let pressed = |key| {
            ctx.input(|i| {
                if matches!(
                    key,
                    Key::Q
                        | Key::W
                        | Key::Delete
                        | Key::Backspace
                        | Key::X
                        | Key::K
                        | Key::B
                        | Key::L
                ) {
                    i.events.iter().any(
                        |e| matches!(e,Event::Key{key:k,pressed:true,repeat:false,..} if *k==key),
                    )
                } else {
                    i.key_pressed(key)
                }
            })
        };
        let mods = ctx.input(|i| i.modifiers);
        if mods.command {
            if pressed(Key::L) {
                self.cut("link toggle")
            }
            if pressed(Key::Z) {
                self.change(if mods.shift { "redo" } else { "undo" }, vec![])
            }
            if pressed(Key::Y) {
                self.change("redo", vec![])
            }
            if pressed(Key::S) {
                self.change("checkpoint", vec![])
            }
            if pressed(Key::X) {
                self.cut("cut")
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
        let f = self.player.sequence_frame();
        if pressed(Key::Escape) {
            self.drag = None;
            self.box_select = None;
            self.selected.clear()
        }
        if pressed(Key::ArrowUp) || pressed(Key::ArrowDown) {
            let points = self
                .p
                .clips
                .iter()
                .filter(|c| c.track == self.track)
                .flat_map(|c| [c.start, c.end()]);
            if let Some(at) = if pressed(Key::ArrowUp) {
                points.filter(|&n| n < f).max()
            } else {
                points.filter(|&n| n > f).min()
            } {
                self.sequence();
                self.player.seek(at)
            }
        }
        if pressed(Key::Equals) || pressed(Key::Plus) {
            self.zoom = (self.zoom * 1.5).min(80.)
        }
        if pressed(Key::Minus) {
            self.zoom = (self.zoom / 1.5).max(0.005)
        }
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
            self.player.pause();
            self.player.rate = 1.
        }
        if pressed(Key::ArrowLeft) {
            self.player.seek(self.player.frame - if mods.shift { 10 } else { 1 })
        }
        if pressed(Key::ArrowRight) {
            self.player.seek(self.player.frame + if mods.shift { 10 } else { 1 })
        }
        if pressed(Key::Home) {
            self.player.seek(0)
        }
        if pressed(Key::End) {
            self.player.seek(self.player.source.as_ref().unwrap_or(&self.p).end() - 1)
        }
        if pressed(Key::Delete) || pressed(Key::Backspace) {
            self.cut(if mods.shift { "ripple" } else { "delete" })
        }
        if pressed(Key::B) {
            self.cut("split")
        }
        if pressed(Key::Q) {
            self.cut("previous")
        }
        if pressed(Key::W) {
            self.cut("next")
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
    pub(super) fn chosen_parts<'a>(&'a self,m:&'a Media)->Vec<&'a Media>{
        let mut parts=self.p.recording_parts(&m.studio_take);
        if self.assets.expanded.contains(&m.studio_take) {
            let selected=self.assets.selection.contains(&m.id);
            parts.retain(|p|p.id==m.id || selected && self.assets.selection.contains(&p.id));
        }
        parts
    }
    pub(super) fn library_source(&self,m:&Media)->Result<Project>{
        if m.recording.is_none(){return api::source(&self.p,m)}
        let parts=self.chosen_parts(m);
        let mut q=Project::default();
        q.settings=self.p.settings.clone();
        for part in &parts {
            q.media.push(Media{after:String::new(),..(*part).clone()})
        }
        let track=if parts.iter().any(|p|p.width>0){"V1"}else{"A1"};
        let ops=q.place_recording(parts,track,0,"place",true)?;
        q.apply(&ops)
    }
    fn placement(&self,m:&Media,track:&str,start:i64)->Result<Vec<Value>> {
        if m.recording.is_none(){return self.p.place(m,track,start,&self.mode,!self.silent)}
        self.p.place_recording(self.chosen_parts(m),track,if self.mode=="append"{0}else{start},&self.mode,!self.silent)
    }
    pub(super) fn place(&mut self, id: &str, track: &str, start: i64) {
        self.sequence();
        let result = self
            .p
            .asset(id)
            .and_then(|m| self.placement(m, track, start));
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

    fn snap_delta(&self, points: &[i64], ignored: &[String], bypass: bool) -> (i64, Option<i64>) {
        if !self.snap || bypass {
            return (0, None);
        }
        let mut best = None;
        let mut dist = 9.;
        for edge in [0, self.player.sequence_frame()]
            .into_iter()
            .chain(self.p.markers.iter().map(|m| m.frame))
            .chain(self.p.range.into_iter().flatten())
            .chain(
                self.p
                    .clips
                    .iter()
                    .filter(|c| !ignored.contains(&c.id))
                    .flat_map(|c| [c.start, c.end()]),
            )
        {
            for &point in points {
                let d = edge.abs_diff(point) as f32 * self.zoom;
                if d < dist {
                    best = Some((edge - point, Some(edge)));
                    dist = d
                }
            }
        }
        best.unwrap_or((0, None))
    }
    fn bar(&mut self, ui: &mut Ui) {
        let controls = |ui: &mut Ui| {
            ui.colored_label(
                MINT,
                RichText::new(format!("TARGET  {}", self.track)).strong(),
            )
            .on_hover_text(
                "Click a track name to target only that track for cuts and ripple edits.",
            );
            ui.separator();
            for (name, action, help) in [
                ("Split", "split", "Ctrl / Cmd + K   •   Add edit on target"),
                (
                    "Q  Ripple left",
                    "previous",
                    "Remove from previous edit to playhead",
                ),
                (
                    "W  Ripple right",
                    "next",
                    "Remove from playhead to next edit",
                ),
                (
                    "Ripple",
                    "ripple",
                    "Shift + Delete   •   Close the selected clip or gap",
                ),
            ] {
                if ui.button(name).on_hover_text(help).clicked() {
                    self.cut(action)
                }
            }
            ui.menu_button("Edit", |ui| {
                for a in [
                    "trim in",
                    "trim out",
                    "cut",
                    "copy",
                    "paste",
                    "duplicate",
                    "delete",
                    "group",
                    "ungroup",
                    "link",
                    "unlink",
                    "toggle",
                ] {
                    if ui.button(a).clicked() {
                        self.cut(a);
                        ui.close_menu()
                    }
                }
            });
            ui.menu_button("+ Track",|ui|{
                for k in ["video","audio","title","adjustment"]{
                    if ui.button(k).clicked(){
                        self.edit(json!({"op":"add_track","value":{"kind":k,"name":format!("{} {}",k,self.p.tracks.len()+1)}}));ui.close_menu()
                    }
                }
            });
            ui.toggle_value(&mut self.compact_tracks, "Compact tracks")
                .on_hover_text(
                    "Fit more tracks and their switches without changing saved track heights",
                );
            ui.toggle_value(&mut self.snap, "Snap")
                .on_hover_text("S   •   Hold Shift while dragging to bypass snapping");
            if ui
                .toggle_value(&mut self.linked, "Linked selection")
                .on_hover_text(
                    "Ctrl / Cmd + L links or unlinks the selection. Alt isolates one clip.",
                )
                .changed()
            {
                self.selected.clear();
                self.isolated = false
            }
            ui.toggle_value(&mut self.silent, "Silent drop")
                .on_hover_text("Add picture only, without source audio");
            if !self.selected.is_empty() {
                let lanes: std::collections::BTreeSet<_> = self
                    .p
                    .clips
                    .iter()
                    .filter(|c| self.selected.contains(&c.id))
                    .map(|c| c.track.as_str())
                    .collect();
                ui.colored_label(
                    MINT,
                    format!(
                        "{} selected · {}",
                        self.selected.len(),
                        lanes.into_iter().collect::<Vec<_>>().join(" + ")
                    ),
                );
            }
            ui.add(
                Slider::new(&mut self.zoom, 0.005..=80.)
                    .logarithmic(true)
                    .show_value(false)
                    .text("Zoom"),
            );
            if ui.button("Fit").clicked() {
                self.zoom = ((ui.max_rect().width() - GUTTER - 35.) / self.p.end().max(1) as f32)
                    .clamp(0.005, 80.);
                self.scroll_x = Some(0.);
            }
            if let Some([a, b]) = self.p.range
                && ui.button(format!("{a} – {b} ×")).clicked()
            {
                self.edit(json!({"op":"range","value":null}))
            }
        };
        ui.horizontal_wrapped(controls);
    }

    pub(super) fn timeline(&mut self, ui: &mut Ui) {
        self.bar(ui);
        let fps = self.p.settings.fps;
        let z = self.zoom;
        let last_z = ui.data_mut(|d| d.get_temp::<f32>(Id::new("sequence_zoom")));
        if last_z.is_some_and(|v| v != z) && self.scroll_x.is_none() {
            self.scroll_x = Some(
                (self.player.sequence_frame() as f32 * z - (ui.available_width() - GUTTER) * 0.4).max(0.),
            );
        }
        ui.data_mut(|d| d.insert_temp(Id::new("sequence_zoom"), z));
        let (overview, navigate) =
            ui.allocate_exact_size(vec2(ui.available_width(), 12.), Sense::click_and_drag());
        let navigate = navigate
            .on_hover_cursor(CursorIcon::Grab)
            .on_hover_text("Drag to pan the visible section of the sequence");
        let (head, ruler) =
            ui.allocate_exact_size(vec2(ui.available_width(), 29.), Sense::click_and_drag());
        let head_paint = ui.painter().clone();
        head_paint.rect_filled(head, 0., Color32::from_rgb(16, 19, 24));
        let mut tracks: Vec<_> = self
            .p
            .tracks
            .iter()
            .filter(|t| t.kind != "audio")
            .rev()
            .chain(self.p.tracks.iter().filter(|t| t.kind == "audio"))
            .cloned()
            .collect();
        if self.compact_tracks {
            for track in &mut tracks {
                track.height = 36.;
            }
        }
        let solo = tracks.iter().any(|t| t.kind == "audio" && t.solo);
        let height = tracks.iter().map(|t| t.height).sum::<f32>() + 3.;
        let mut width = (self.p.end().max(self.player.sequence_frame()) as f32 * z + GUTTER + 500.)
            .max(ui.available_width() - 14.);
        if self.drag.is_some() || DragAndDrop::has_payload_of_type::<String>(ui.ctx()) {
            let offset = self.scroll_x.unwrap_or_else(|| {
                ui.data(|d| d.get_temp::<f32>(Id::new("sequence_offset")))
                    .unwrap_or(0.)
            });
            width = width.max(offset + ui.available_width() + 240.);
        }
        let mut seek = None;
        let mut patch_track = None;
        let mut selection = None;
        let mut action = None;
        let mut drop_media = None;
        let mut ops = vec![];
        let mut moved = None;
        let mut area = ScrollArea::both()
            .id_salt(("tracks", &self.store.as_ref().unwrap().0))
            .drag_to_scroll(false)
            .auto_shrink([false, false]);
        if let Some(offset) = self.scroll_x.take() {
            area = area.horizontal_scroll_offset(offset)
        }
        let draw = |ui: &mut Ui, view: Rect| {
            let (all, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
            ui.data_mut(|d| d.insert_temp(Id::new("sequence_offset"), view.left()));
            let x0 = all.left() + GUTTER;
            let x_at = |f: i64| x0 + f as f32 * z;
            let frame_at = |x: f32| ((x - x0) / z).round().max(0.) as i64;
            let mut clip_rect = ui.clip_rect().intersect(view.translate(all.min.to_vec2()));
            let left = all.left() + view.left();
            let rail = Rect::from_min_max(overview.min + vec2(GUTTER, 0.), overview.max);
            head_paint.rect_filled(rail, 3., BASE);
            let total = (width - GUTTER).max(1.);
            let shown = (view.width() - GUTTER).max(1.);
            let thumb_w = (rail.width() * shown / total).clamp(18., rail.width().max(18.));
            let travel = (rail.width() - thumb_w).max(1.);
            let extent = (total - shown).max(0.);
            let thumb = Rect::from_min_size(
                pos2(
                    rail.left() + view.left() / extent.max(1.) * travel,
                    rail.top(),
                ),
                vec2(thumb_w, rail.height()),
            );
            head_paint.rect_filled(
                thumb,
                3.,
                if navigate.hovered() || navigate.dragged() {
                    MINT
                } else {
                    Color32::from_rgb(107, 126, 148)
                },
            );
            head_paint.vline(
                rail.left() + self.player.sequence_frame() as f32 * z / total * rail.width(),
                rail.y_range(),
                Stroke::new(2_f32, CORAL),
            );
            if (navigate.clicked() || navigate.dragged())
                && let Some(pt) = navigate.interact_pointer_pos()
            {
                let key = navigate.id.with("grip");
                let origin = ui.input(|i| i.pointer.press_origin()).unwrap_or(pt);
                if navigate.drag_started() || navigate.clicked() {
                    let grip = if thumb.contains(origin) {
                        origin.x - thumb.left()
                    } else {
                        thumb_w / 2.
                    };
                    ui.data_mut(|d| d.insert_temp(key, grip));
                }
                let grip = ui.data(|d| d.get_temp::<f32>(key)).unwrap_or(thumb_w / 2.);
                self.scroll_x = Some(((pt.x - rail.left() - grip) / travel).clamp(0., 1.) * extent);
                ui.ctx().request_repaint()
            }
            clip_rect.min.x = left + GUTTER;
            let painter = ui.painter().with_clip_rect(clip_rect);
            let mut ticks = head;
            ticks.min.x = left + GUTTER;
            ticks.max.x = clip_rect.right();
            let tick = head_paint.with_clip_rect(ticks);
            let px = x_at(self.player.sequence_frame());
            let display = tc(self.player.sequence_frame(), fps);
            head_paint.text(
                head.left_center() + vec2(10., 0.),
                Align2::LEFT_CENTER,
                display,
                FontId::monospace(15.),
                MINT,
            );
            if (ruler.clicked() || ruler.dragged() || ruler.is_pointer_button_down_on())
                && let Some(pt) = ruler.interact_pointer_pos()
                && pt.x >= ticks.left()
            {
                seek = Some(frame_at(pt.x));
            }
            let step = if z * fps as f32 > 100. {
                (88. / z).ceil().max(1.)
            } else {
                (100. / (z * fps as f32)).ceil() * fps as f32
            };
            let spacing = step * z;
            let grid_start = (view.left() / spacing).floor() as i64;
            let grid_end = (view.right() / spacing).ceil() as i64;
            for i in grid_start..=grid_end {
                let f = (i as f32 * step).round() as i64;
                let x = x_at(f);
                tick.text(
                    pos2(x + 4., head.top() + 2.),
                    Align2::LEFT_TOP,
                    tc(f, fps),
                    FontId::monospace(11.),
                    DIM,
                );
                tick.vline(
                    x,
                    head.bottom() - 10.0..=head.bottom(),
                    Stroke::new(1_f32, DIM),
                );
                for j in 1..5 {
                    tick.vline(
                        x + spacing * j as f32 / 5.,
                        head.bottom() - 4.0..=head.bottom(),
                        Stroke::new(1_f32, Color32::from_gray(115)),
                    );
                }
            }
            if let Some([a, b]) = self.p.range {
                tick.rect_filled(
                    Rect::from_min_max(pos2(x_at(a), head.top()), pos2(x_at(b), head.top() + 3.)),
                    0.,
                    MINT,
                );
            }
            for m in &self.p.markers {
                tick.circle_filled(pos2(x_at(m.frame), head.bottom() - 5.), 4., Color32::GOLD);
            }
            let mut y = all.top();
            let rows: Vec<_> = tracks
                .iter()
                .map(|t| {
                    let r = Rect::from_min_size(pos2(x0, y), vec2(width - GUTTER, t.height - 2.));
                    y += t.height;
                    (t.clone(), r)
                })
                .collect();
            let pointer = ui.ctx().pointer_latest_pos();
            let released = ui.input(|i| i.pointer.primary_released());
            let bypass = ui.input(|i| i.modifiers.shift);
            for (i, t) in tracks.iter_mut().enumerate() {
                let row = rows[i].1;
                if !ui.is_rect_visible(row) {
                    continue;
                }
                let active = self.track == t.id;
                painter.rect_filled(
                    row,
                    0.,
                    if active {
                        Color32::from_rgb(34, 43, 54)
                    } else {
                        Color32::from_rgb(22, 25, 31)
                    },
                );
                for k in grid_start..=grid_end {
                    painter.vline(
                        x0 + k as f32 * spacing,
                        row.y_range(),
                        Stroke::new(1_f32, Color32::from_white_alpha(15)),
                    );
                }
                let bg = ui.interact(
                    row.intersect(clip_rect),
                    Id::new(("lane", &t.id)),
                    Sense::click_and_drag(),
                );
                if bg.drag_started_by(PointerButton::Primary)
                    && let Some(origin) = ui.input(|i| i.pointer.press_origin())
                {
                    self.sequence();
                    self.track = t.id.clone();
                    self.isolated = ui.input(|i| i.modifiers.alt);
                    self.box_select = Some((
                        origin - all.min.to_vec2(),
                        if ui.input(|i| i.modifiers.shift || i.modifiers.command) {
                            self.selected.clone()
                        } else {
                            vec![]
                        },
                    ));
                }
                if bg.clicked() {
                    self.track = t.id.clone();
                    self.selected.clear();
                    seek = bg.interact_pointer_pos().map(|p| frame_at(p.x))
                }
                for c in self.p.clips.iter().filter(|c| c.track == t.id) {
                    let r = Rect::from_min_size(
                        pos2(x_at(c.start), row.top() + 2.),
                        vec2((c.len as f32 * z - 1.).max(2.), row.height() - 4.),
                    );
                    if !r.intersects(clip_rect) {
                        continue;
                    }
                    let resp = ui.interact(
                        r.intersect(clip_rect),
                        Id::new(("clip", &c.id)),
                        Sense::click_and_drag(),
                    );
                    let selected = self.selected.contains(&c.id);
                    let bypassed = c.disabled
                        || if t.kind == "audio" {
                            t.mute || (solo && !t.solo)
                        } else {
                            t.hidden
                        };
                    let m = self.p.asset(&c.media).ok();
                    let color = m.and_then(|m| library::label_color(&m.color))
                        .or_else(|| library::label_color(&t.color));
                    let fill = if bypassed {
                        Color32::from_gray(49)
                    } else if let Some(color) = color {
                        BASE.lerp_to_gamma(color, 0.44)
                    } else {
                        match t.kind.as_str() {
                            "audio" => Color32::from_rgb(16, 76, 68),
                            "title" => Color32::from_rgb(129, 72, 39),
                            "adjustment" => Color32::from_rgb(81, 55, 126),
                            _ => Color32::from_rgb(34, 76, 125),
                        }
                    };
                    let paint = painter.with_clip_rect(r.intersect(clip_rect));
                    paint.rect_filled(r, 2., fill);
                    if let Some(color) = color.filter(|_| !bypassed) {
                        paint.hline(r.x_range(), r.top() + 1., Stroke::new(2_f32, color));
                    }
                    let visible = r.intersect(clip_rect);
                    if t.kind == "audio" {
                        if let Some(wave) = self.assets.waves.get(&c.media) {
                            let body = Rect::from_min_max(
                                pos2(r.left(), r.top() + if r.height() > 37. { 17. } else { 0. }),
                                r.max,
                            );
                            let center = body.center().y;
                            paint.hline(
                                visible.x_range(),
                                center,
                                Stroke::new(1_f32, Color32::from_white_alpha(85)),
                            );
                            let time = |x: f32| {
                                let k = ((x - r.left()) / z).clamp(0., c.len as f32) as f64;
                                c.source
                                    + if c.speed < 0. { c.len as f64 - k } else { k }
                                        * c.speed.abs()
                                        / fps
                            };
                            for x in visible.left().floor() as i32..visible.right().ceil() as i32 {
                                let (neg, pos) = wave.peaks(time(x as f32), time(x as f32 + 1.));
                                let scale = body.height() * 0.46;
                                paint.vline(
                                    x as f32,
                                    center - pos * scale..=center + neg * scale,
                                    Stroke::new(
                                        1_f32,
                                        if bypassed {
                                            DIM
                                        } else {
                                            Color32::from_rgb(133, 246, 206)
                                        },
                                    ),
                                );
                            }
                        }
                    } else if let Some(tex) = self.assets.textures.get(&c.media) {
                        let h = (r.height() - 18.).max(1.);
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
                    if bypassed {
                        paint.rect_filled(r, 0., Color32::from_black_alpha(120));
                    }
                    let name = m.map_or(
                        if c.text.is_empty() {
                            "Adjustment"
                        } else {
                            &c.text
                        },
                        |m| m.name.as_str(),
                    );
                    let delta = self.p.sync_delta(c).unwrap_or(0);
                    let name = if bypassed {
                        format!("OFF   {name}")
                    } else if delta != 0 {
                        format!("SYNC {delta:+}f  {name}")
                    } else if !c.link.is_empty() {
                        format!("[L]  {name}")
                    } else {
                        name.into()
                    };
                    if delta != 0 {
                        paint.rect_filled(
                            Rect::from_min_size(r.min, vec2(r.width(), 17.)),
                            0.,
                            Color32::from_rgb(170, 53, 37),
                        );
                    }
                    if t.kind != "audio" || r.height() > 37. || delta != 0 {
                        paint.rect_filled(
                            Rect::from_min_size(r.min, vec2(r.width(), 17.)),
                            0.,
                            Color32::from_black_alpha(76),
                        );
                        paint.text(
                            visible.min + vec2(7., 2.),
                            Align2::LEFT_TOP,
                            name,
                            FontId::proportional(12.),
                            Color32::WHITE,
                        );
                    }
                    let part = |x: f32| {
                        let edge = (r.width() * 0.24).min(8.);
                        if x <= r.left() + edge {
                            Part::In
                        } else if x >= r.right() - edge {
                            Part::Out
                        } else {
                            Part::Move
                        }
                    };
                    if selected || resp.hovered() {
                        paint.rect_stroke(
                            r,
                            2.,
                            Stroke::new(
                                if selected { 2_f32 } else { 1_f32 },
                                if selected && active {
                                    Color32::WHITE
                                } else {
                                    MINT
                                },
                            ),
                            StrokeKind::Inside,
                        );
                        if !t.locked && r.width() > 12. {
                            for x in [r.left() + 3., r.right() - 3.] {
                                paint.vline(
                                    x,
                                    r.center().y - 7.0..=r.center().y + 7.,
                                    Stroke::new(2_f32, Color32::WHITE),
                                );
                            }
                        }
                    }
                    if resp.hovered()
                        && let Some(pos) = pointer
                    {
                        ui.ctx().set_cursor_icon(if t.locked {
                            CursorIcon::NotAllowed
                        } else if part(pos.x) == Part::Move {
                            CursorIcon::Grab
                        } else {
                            CursorIcon::ResizeHorizontal
                        })
                    }
                    if resp.clicked() {
                        selection = Some((
                            c.clone(),
                            ui.input(|i| i.modifiers.shift || i.modifiers.command),
                        ))
                    }
                    if !t.locked
                        && resp.drag_started_by(PointerButton::Primary)
                        && let Some(origin) = ui.input(|i| i.pointer.press_origin())
                    {
                        let mode = part(origin.x);
                        if mode != Part::Move
                            || !selected
                            || self.track != c.track
                            || ui.input(|i| i.modifiers.alt)
                        {
                            selection = Some((c.clone(), false))
                        }
                        self.player.stop();
                        self.drag = Some(Drag {
                            id: c.id.clone(),
                            mode,
                            origin: origin.x - x0,
                            revision: self.p.revision,
                        });
                    }
                    resp.context_menu(|ui| {
                        for a in [
                            "split",
                            "previous",
                            "next",
                            "duplicate",
                            "toggle",
                            "unlink",
                            "ripple",
                            "delete",
                        ] {
                            if ui
                                .button(match a {
                                    "previous" => "Ripple left to playhead",
                                    "next" => "Ripple right from playhead",
                                    _ => a,
                                })
                                .clicked()
                            {
                                selection = Some((c.clone(), false));
                                action = Some(a);
                                ui.close_menu()
                            }
                        }
                    });
                }
                let header =
                    Rect::from_min_size(pos2(left, row.top()), vec2(GUTTER - 1., row.height()));
                ui.painter().rect_filled(
                    header,
                    0.,
                    if active {
                        Color32::from_rgb(40, 64, 72)
                    } else {
                        Color32::from_rgb(32, 36, 44)
                    },
                );
                if active {
                    ui.painter().vline(
                        header.left() + 2.,
                        header.y_range(),
                        Stroke::new(3_f32, MINT),
                    );
                }
                let before = (t.locked, t.hidden, t.mute, t.solo);
                if track_header(ui, header, t, active, solo) {
                    self.track = t.id.clone();
                    self.selected.clear();
                    self.sequence();
                }
                if before != (t.locked, t.hidden, t.mute, t.solo) {
                    patch_track = Some(json!({"op":"track","id":t.id,"value":{
                        "locked":t.locked,"hidden":t.hidden,"mute":t.mute,"solo":t.solo
                    }}));
                }
            }
            if let Some((anchor, base)) = &self.box_select
                && let Some(pt) = pointer
            {
                let rect = Rect::from_two_pos(*anchor + all.min.to_vec2(), pt);
                let mut ids = base.clone();
                for (lane, row) in &rows {
                    if !row.intersects(rect) {
                        continue;
                    }
                    for c in self.p.clips.iter().filter(|c| {
                        c.track == lane.id
                            && x_at(c.start) <= rect.right()
                            && x_at(c.end()) >= rect.left()
                    }) {
                        for member in self.p.partners(c, self.linked && !self.isolated) {
                            if !ids.contains(&member.id) {
                                ids.push(member.id.clone())
                            }
                        }
                    }
                }
                painter.rect_filled(rect, 1., MINT.gamma_multiply(0.14));
                painter.rect_stroke(rect, 1., Stroke::new(1_f32, MINT), StrokeKind::Inside);
                self.selected = ids;
            }
            if released || !ui.input(|i| i.pointer.primary_down()) {
                self.box_select = None
            }
            if let Some((c, multi)) = selection.take() {
                self.select(&c, multi);
                if ui.input(|i| i.modifiers.alt) {
                    self.isolated = true;
                    self.selected = vec![c.id]
                }
            }
            let ghost = |track: &str, start: i64, end: i64, valid: bool| {
                if let Some((_, row)) = rows.iter().find(|(t, _)| t.id == track) {
                    let rect = Rect::from_min_max(
                        pos2(x_at(start), row.top() + 1.),
                        pos2(x_at(end), row.bottom() - 1.),
                    );
                    let color = if valid { MINT } else { CORAL };
                    painter.rect_filled(rect, 2., color.gamma_multiply(0.32));
                    painter.rect_stroke(rect, 2., Stroke::new(2_f32, color), StrokeKind::Inside);
                    painter.with_clip_rect(rect.intersect(clip_rect)).text(
                        rect.left_center() + vec2(7., 0.),
                        Align2::LEFT_CENTER,
                        format!("{}   ·   {}f", tc(start, fps), end - start),
                        FontId::monospace(12.),
                        Color32::WHITE,
                    );
                }
            };
            let mut guide = None;
            let payload = DragAndDrop::payload::<String>(ui.ctx());
            if let Some(pt) = pointer
                && clip_rect.contains(pt)
            {
                let lane = rows
                    .iter()
                    .find(|(_, r)| pt.y >= r.top() && pt.y < r.bottom() + 2.);
                if self.drag.is_some() || payload.is_some() {
                    let dir = if pt.x < clip_rect.left() + 25. {
                        -1.
                    } else if pt.x > clip_rect.right() - 25. {
                        1.
                    } else {
                        0.
                    };
                    if !released
                        && (payload.is_some()
                            || self.drag.as_ref().is_some_and(|d| d.mode == Part::Move))
                    {
                        if pt.y < clip_rect.top() + 14. && view.top() > 0. {
                            ui.scroll_with_delta(vec2(0., 8.));
                            ui.ctx().request_repaint()
                        }
                        if pt.y > clip_rect.bottom() - 14. && view.bottom() < height {
                            ui.scroll_with_delta(vec2(0., -8.));
                            ui.ctx().request_repaint()
                        }
                    }
                    if dir != 0. && !released {
                        self.scroll_x = Some((view.left() + dir * 12.).max(0.));
                        ui.ctx().request_repaint()
                    }
                }
                if let Some(id) = payload
                    && let Some((target, _)) = lane
                    && let Ok(m) = self.p.asset(&id)
                {
                    let len = (m.duration * fps).round().max(1.) as i64;
                    let raw = frame_at(pt.x);
                    let (delta, g) = self.snap_delta(&[raw, raw + len], &[], bypass);
                    let at = if self.mode == "append" {
                        self.p
                            .clips
                            .iter()
                            .filter(|x| x.track == target.id)
                            .map(Clip::end)
                            .max()
                            .unwrap_or(0)
                    } else {
                        (raw + delta).max(0)
                    };
                    guide = if self.mode == "append" { Some(at) } else { g };
                    let plans = self.placement(m, &target.id, at);
                    let valid = plans.is_ok()
                        && !target.locked
                        && (m.recording.is_some() || match target.kind.as_str() {
                            "video" => m.width > 0,
                            "audio" => m.audio,
                            _ => false,
                        });
                    if let Ok(plan) = plans {
                        for op in plan {
                            if let Ok(c) = serde_json::from_value::<Clip>(op["value"].clone()) {
                                ghost(&c.track, c.start, c.end(), valid);
                            }
                        }
                    }
                    if released {
                        DragAndDrop::clear_payload(ui.ctx());
                        if valid {
                            drop_media = Some((id.to_string(), target.id.clone(), at))
                        } else {
                            self.status = "Choose a compatible, unlocked track".into()
                        }
                    }
                } else if let Some(drag) = &self.drag
                    && drag.revision == self.p.revision
                    && let Ok(index) = self.p.index(&drag.id)
                {
                    let c = &self.p.clips[index];
                    let delta = ((pt.x - x0 - drag.origin) / z).round() as i64;
                    if drag.mode != Part::Move {
                        ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
                        let before = drag.mode == Part::In;
                        let original = if before { c.start } else { c.end() };
                        let together = self.linked && !self.isolated;
                        let members = self.p.partners(c, together);
                        let (mut lo, mut hi) = self.p.edge_bounds(c, before);
                        for x in &members {
                            let (a, b) = self.p.edge_bounds(x, before);
                            let diff = original - if before { x.start } else { x.end() };
                            lo = lo.max(a + diff);
                            hi = hi.min(b + diff);
                        }
                        let raw = original + delta;
                        let (snap, g) =
                            self.snap_delta(&[raw], std::slice::from_ref(&c.id), bypass);
                        let at = (raw + snap).clamp(lo, hi);
                        guide = g.filter(|&v| v == at);
                        let (a, b) = if before { (at, c.end()) } else { (c.start, at) };
                        for x in &members {
                            let valid = self.p.track(&x.track).is_ok_and(|t| !t.locked);
                            ghost(
                                &x.track,
                                x.start + a - c.start,
                                x.end() + b - c.end(),
                                valid,
                            )
                        }
                        painter.vline(x_at(at), clip_rect.y_range(), Stroke::new(1_f32, MINT));
                        if released && at != original {
                            match self.p.linked_resize(c, before, at - original, together) {
                                Ok(batch) => ops.extend(batch),
                                Err(e) => self.status = e.to_string(),
                            }
                        }
                    } else if let Some((target, _)) = lane {
                        let moving: Vec<_> = self
                            .p
                            .clips
                            .iter()
                            .filter(|x| x.id == c.id || self.selected.contains(&x.id))
                            .collect();
                        let min = moving.iter().map(|x| x.start).min().unwrap_or(c.start);
                        let (snap, g) = self.snap_delta(
                            &[c.start + delta, c.end() + delta],
                            &self.selected,
                            bypass,
                        );
                        let shift = (delta + snap).max(-min);
                        guide = g.filter(|_| shift == delta + snap);
                        let mut valid = true;
                        for x in &moving {
                            let old = self.p.track(&x.track).unwrap();
                            let dest = if x.track == c.track { target } else { old };
                            valid &= !old.locked && !dest.locked && old.kind == dest.kind;
                        }
                        ui.ctx().set_cursor_icon(if valid {
                            CursorIcon::Grabbing
                        } else {
                            CursorIcon::NotAllowed
                        });
                        for x in &moving {
                            let dest = if x.track == c.track {
                                &target.id
                            } else {
                                &x.track
                            };
                            ghost(dest, x.start + shift, x.end() + shift, valid);
                            if released && valid && (shift != 0 || dest != &x.track) {
                                ops.push(json!({"op":"move","id":x.id,"start":x.start+shift,"track":dest}));
                            }
                        }
                        if released && valid {
                            moved = Some(target.id.clone())
                        }
                    }
                }
            }
            if released || !ui.input(|i| i.pointer.primary_down()) {
                self.drag = None
            }
            if let Some(f) = guide {
                painter.vline(x_at(f), clip_rect.y_range(), Stroke::new(1.5_f32, MINT));
            }
            painter.vline(px, clip_rect.y_range(), Stroke::new(1.5_f32, CORAL));
            tick.vline(px, head.y_range(), Stroke::new(1.5_f32, CORAL));
            tick.circle_filled(pos2(px, head.bottom() - 5.), 5., CORAL);
            if self.player.playing
                && self.player.source.is_none()
                && !navigate.dragged()
                && (px < ticks.left() || px > ticks.right())
            {
                self.scroll_x = Some((self.player.sequence_frame() as f32 * z - ticks.width() * 0.2).max(0.));
            }
        };
        area.show_viewport(ui, draw);
        if let Some(op) = patch_track {
            self.sequence();
            self.edit(op)
        }
        if let Some(f) = seek {
            self.sequence();
            if ruler.dragged() || ruler.is_pointer_button_down_on() {
                self.player
                    .scrub_to(ui.ctx(), self.store.as_ref().unwrap(), &self.p, f,false);
            } else {
                self.player.seek(f)
            }
        }
        if !ops.is_empty() {
            let old = self.p.revision;
            self.change("apply", ops);
            if old != self.p.revision
                && let Some(id) = moved
            {
                self.track = id
            }
        }
        if let Some((id, t, f)) = drop_media {
            self.place(&id, &t, f)
        }
        if let Some(a) = action {
            self.cut(a)
        }
    }
}
const GUTTER: f32 = 192.;

// Fixed hit rectangles keep switches in the same columns even for long names,
// minimum-height tracks and horizontally scrolled timelines.
fn track_header(ui: &mut Ui, header: Rect, t: &mut Track, active: bool, solo: bool) -> bool {
    let y = if header.height() >= 48. {
        header.top() + 17.
    } else {
        header.center().y
    };
    let slot = |column: f32| {
        Rect::from_center_size(pos2(header.right() - 20. - 31. * column, y), vec2(28., 26.))
    };
    let paint = ui.painter().with_clip_rect(header);
    if let Some(color) = library::label_color(&t.color) {
        paint.vline(header.left() + 3., header.y_range(), Stroke::new(3_f32, color));
    }
    let name = Rect::from_min_max(
        pos2(header.left() + 7., y - 13.),
        pos2(slot(2.).left() - 4., y + 13.),
    );
    let target = ui
        .put(
            name,
            Button::new(RichText::new(&t.name).strong().color(if active {
                MINT
            } else {
                Color32::WHITE
            }))
            .truncate()
            .selected(active),
        )
        .on_hover_text(format!("Target {} for edits", t.name));
    let switch = |rect: Rect, id: &str, text: &str, enabled: bool, color: Color32, tip: &str| {
        let response = ui
            .interact(rect, Id::new(("track-switch", &t.id, id)), Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand)
            .on_hover_text(tip);
        let fill = if enabled {
            color
        } else if response.hovered() {
            Color32::from_gray(76)
        } else {
            BASE
        };
        paint.rect_filled(rect, 4., fill);
        if !text.is_empty() {
            paint.text(
                rect.center(),
                Align2::CENTER_CENTER,
                text,
                FontId::proportional(14.),
                if enabled { BASE } else { Color32::WHITE },
            );
        }
        response.clicked()
    };
    if switch(
        slot(2.),
        "lock",
        "L",
        t.locked,
        DIM,
        if t.locked {
            "Unlock track"
        } else {
            "Lock track"
        },
    ) {
        t.locked = !t.locked;
    }
    let status = if t.kind == "audio" {
        if switch(
            slot(1.),
            "mute",
            "M",
            t.mute,
            CORAL,
            if t.mute { "Unmute track" } else { "Mute track" },
        ) {
            t.mute = !t.mute;
        }
        if switch(
            slot(0.),
            "solo",
            "S",
            t.solo,
            Color32::from_rgb(249, 201, 83),
            if t.solo { "Clear solo" } else { "Solo track" },
        ) {
            t.solo = !t.solo;
        }
        if t.mute {
            "MUTED"
        } else if t.solo {
            "SOLO"
        } else if solo {
            "OTHER TRACK SOLO"
        } else {
            "AUDIO"
        }
    } else {
        let eye = slot(1.).union(slot(0.));
        if switch(
            eye,
            "visibility",
            "",
            false,
            MINT,
            if t.hidden {
                "Show track in preview and export"
            } else {
                "Hide track in preview and export"
            },
        ) {
            t.hidden = !t.hidden;
        }
        let center = eye.center();
        let color = if t.hidden { CORAL } else { MINT };
        let stroke = Stroke::new(1.7_f32, color);
        for sign in [-1., 1.] {
            let points = (-10..=10)
                .map(|x| {
                    let x = x as f32;
                    center + vec2(x, sign * 6. * (1. - (x / 10.).powi(2)))
                })
                .collect();
            paint.add(Shape::line(points, stroke));
        }
        paint.circle_filled(center, 3., color);
        if t.hidden {
            let d = vec2(10., 9.);
            paint.line_segment([center - d, center + d], Stroke::new(4_f32, BASE));
            paint.line_segment([center - d, center + d], stroke);
            "HIDDEN"
        } else {
            match t.kind.as_str() {
                "adjustment" => "ADJUSTMENT",
                "title" => "TITLE",
                _ => "VIDEO",
            }
        }
    };
    if header.height() >= 48. {
        paint.text(
            pos2(header.left() + 10., header.bottom() - 5.),
            Align2::LEFT_BOTTOM,
            if t.locked {
                format!("{status}   LOCKED")
            } else {
                status.to_owned()
            },
            FontId::proportional(11.),
            DIM,
        );
    }
    target.clicked()
}
use eframe::egui::Key;
#[derive(Clone, Copy, PartialEq)]
enum Part {
    In,
    Out,
    Move,
}
pub(super) struct Drag {
    id: String,
    mode: Part,
    origin: f32,
    revision: u64,
}

pub(super) struct Wave(Vec<Vec<u8>>);
impl Wave {
    pub(super) fn new(bytes: Vec<u8>) -> Self {
        let mut levels = vec![bytes];
        while levels.last().unwrap().len() > 32 {
            let next = levels
                .last()
                .unwrap()
                .chunks(16)
                .flat_map(|chunk| {
                    chunk
                        .chunks_exact(2)
                        .fold([0u8; 2], |a, b| [a[0].max(b[0]), a[1].max(b[1])])
                })
                .collect();
            levels.push(next);
        }
        Self(levels)
    }
    fn peaks(&self, a: f64, b: f64) -> (f32, f32) {
        let mut from = a.min(b) * 400.;
        let mut to = a.max(b) * 400.;
        let mut level = 0;
        while to - from > 32. && level + 1 < self.0.len() {
            from /= 8.;
            to /= 8.;
            level += 1
        }
        let data = &self.0[level];
        let i = (from.floor() as usize).min(data.len() / 2);
        let j = (to.ceil() as usize).max(i + 1).min(data.len() / 2);
        let [n, p] = data[i * 2..j * 2]
            .chunks_exact(2)
            .fold([0u8; 2], |a, b| [a[0].max(b[0]), a[1].max(b[1])]);
        ((n as f32 / 255.).sqrt(), (p as f32 / 255.).sqrt())
    }
}
