use super::*;

pub(super) struct Gesture {
    pub(super) clip: Clip,
    revision: u64,
    frame: i64,
    source: bool,
    dragging: bool,
    changed: Instant,
    needs_preview: bool,
}

impl Gesture {
    fn set(&mut self, name: &str, value: f64, ease: &str) {
        let frame = self.frame - self.clip.start;
        if let Some(keys) = self.clip.keys.get_mut(name).filter(|k| !k.is_empty()) {
            match keys.binary_search_by_key(&frame, |k| k.frame) {
                Ok(i) => keys[i].value = value,
                Err(i) => keys.insert(
                    i,
                    adovinci::model::Key {
                        frame,
                        value,
                        ease: ease.into(),
                    },
                ),
            }
        } else {
            self.clip.params.insert(name.into(), value);
        }
    }
}

// Match the renderer's compositing order. Never reach through a flat or locked shot.
fn camera_clip(project: &Project, frame: i64) -> Option<&Clip> {
    for track in project
        .tracks
        .iter()
        .rev()
        .filter(|t| t.kind == "video" && !t.hidden)
    {
        if let Some(c) = project
            .clips
            .iter()
            .rev()
            .find(|c| c.track == track.id && !c.disabled && c.start <= frame && frame < c.end())
        {
            return (!track.locked && project.asset(&c.media).ok()?.spherical).then_some(c);
        }
    }
    None
}

impl Editor {
    fn finish_camera(&mut self) {
        let Some(g) = self.camera.take() else { return };
        self.player.invalidate();
        if self.p.revision != g.revision || g.source != self.player.source.is_some() {
            return;
        }
        if let Some(project) = self.player.source.as_mut() {
            // Source browsing is temporary and must never change a timeline clip.
            if let Ok(i) = project.index(&g.clip.id) {
                project.clips[i] = g.clip;
            }
        } else {
            self.edit(json!({"op":"clip","id":g.clip.id,"value":{
                "keys":g.clip.keys, "params":g.clip.params
            }}));
        }
    }

    pub(super) fn update_camera(&mut self, ctx: &Context) {
        let Some(g) = &mut self.camera else { return };
        let idle = Duration::from_millis(260);
        if g.revision != self.p.revision
            || g.source != self.player.source.is_some()
            || ctx.input(|i| i.key_pressed(eframe::egui::Key::Escape))
        {
            self.camera = None;
            self.player.invalidate();
        } else if self.player.frame != g.frame
            || self.player.playing
            || (!g.dragging && g.changed.elapsed() >= idle)
        {
            self.finish_camera();
        } else {
            // Let a frame complete before requesting the latest pose, even on slow media.
            if g.needs_preview && !self.player.pending() {
                self.player.invalidate();
                g.needs_preview = false;
            }
            if !g.dragging {
                ctx.request_repaint_after(idle.saturating_sub(g.changed.elapsed()));
            }
        }
    }

    pub(super) fn camera_input(&mut self, ui: &mut Ui, response: Response) {
        if response.drag_stopped_by(PointerButton::Primary)
            && self.camera.as_ref().is_some_and(|g| g.dragging)
        {
            self.finish_camera();
            return;
        }
        let frame = self.player.frame;
        let project = self.player.source.as_ref().unwrap_or(&self.p);
        let Some(clip) = camera_clip(project, frame) else {
            return;
        };
        let dragging = response.dragged_by(PointerButton::Primary);
        let delta = if dragging {
            response.drag_delta()
        } else {
            Vec2::ZERO
        };
        let scroll = if response.hovered() {
            ui.input(|i| {
                if i.modifiers.command {
                    0.
                } else {
                    i.raw_scroll_delta.y
                }
            })
        } else {
            0.
        };
        let width = response.rect.width().max(1.);
        response
            .on_hover_cursor(if dragging {
                CursorIcon::Grabbing
            } else {
                CursorIcon::Grab
            })
            .on_hover_text(if self.player.source.is_some() {
                "360° source preview · Drag to look around · Scroll to zoom · Preview only"
            } else {
                "360° · Drag to pan · Scroll to zoom · Edits the shot at the playhead"
            });
        if delta == Vec2::ZERO && scroll == 0. {
            return;
        }
        let source = self.player.source.is_some();
        let g = self.camera.get_or_insert_with(|| Gesture {
            clip: clip.clone(),
            revision: self.p.revision,
            frame,
            source,
            dragging,
            changed: Instant::now(),
            needs_preview: true,
        });
        if g.clip.id != clip.id || g.frame != frame || g.source != source {
            return;
        }
        if self.player.playing {
            self.player.pause();
        }
        let local = (frame - g.clip.start) as f64;
        let zoom = g.clip.at("zoom", local, 1.).max(0.1);
        let fov = (g.clip.at("fov", local, 90.) / zoom).clamp(1., 179.);
        let degrees = fov / width as f64;
        if delta.x != 0. {
            let yaw = g.clip.at("yaw", local, 0.) - delta.x as f64 * degrees;
            g.set("yaw", yaw, &self.ease);
        }
        if delta.y != 0. {
            let pitch = g.clip.at("pitch", local, 0.) + delta.y as f64 * degrees;
            g.set("pitch", pitch.clamp(-90., 90.), &self.ease);
        }
        if scroll != 0. {
            let next = (fov * (-0.002 * scroll as f64).exp()).clamp(1., 179.);
            g.set("fov", next * zoom, &self.ease);
        }
        g.changed = Instant::now();
        g.dragging = dragging;
        g.needs_preview = true;
        ui.ctx().request_repaint();
    }
}
