use super::*;
use ::image::{GrayImage, RgbaImage};
use serde::{Deserialize, Serialize};

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Tune {
    threshold: f32,
    transition: f32,
    expand: i32,
    pub feather: f32,
    pub strokes: Vec<BrushStroke>,
}
impl Default for Tune {
    fn default() -> Self {
        Self {
            threshold: 0.5,
            transition: 1.,
            expand: 0,
            feather: 0.,
            strokes: vec![],
        }
    }
}
impl Tune {
    pub fn store(&self, params: &mut Map<f64>) {
        for (k, v) in [
            ("mask_threshold", self.threshold),
            ("mask_transition", self.transition),
            ("mask_expand", self.expand as f32),
            ("mask_feather", self.feather),
        ] {
            params.insert(k.into(), v as f64);
        }
    }
    pub fn controls(&mut self, ui: &mut Ui) {
        ui.add(Slider::new(&mut self.threshold, 0.01..=0.99).text("Threshold"))
            .on_hover_text("Raise to hide more of the room. Lower to keep more of your shirt.");
        ui.add(Slider::new(&mut self.transition, 0.02..=1.).text("Transition"));
        ui.add(Slider::new(&mut self.expand, -6..=6).text("Shrink / grow"));
        ui.add(Slider::new(&mut self.feather, 0.0..=8.).text("Edge softness"));
        if ui.small_button("Reset edges").clicked() {
            let strokes = std::mem::take(&mut self.strokes);
            *self = Self {
                strokes,
                ..Default::default()
            };
        }
    }
    pub fn process(&self, mut raw: RgbaImage, brush: &Brush) -> ColorImage {
        let (w, h) = raw.dimensions();
        let mut alpha = GrayImage::from_fn(w, h, |x, y| {
            let a = raw.get_pixel(x, y)[3] as f32;
            let v =
                ((a - self.threshold * 255.) / self.transition.max(0.01) + 127.5).clamp(0., 255.);
            ::image::Luma([if a == 0. || a == 255. {
                a as u8
            } else {
                v.round() as u8
            }])
        });
        let scale = w as f32 / 1280.;
        for _ in 0..(self.expand.unsigned_abs() as f32 * scale).round().min(6.) as u32 {
            alpha = GrayImage::from_fn(w, h, |x, y| {
                let mut v = alpha.get_pixel(x, y)[0];
                for j in y.saturating_sub(1)..=(y + 1).min(h - 1) {
                    for i in x.saturating_sub(1)..=(x + 1).min(w - 1) {
                        let a = alpha.get_pixel(i, j)[0];
                        v = if self.expand > 0 { v.max(a) } else { v.min(a) };
                    }
                }
                ::image::Luma([v])
            })
        }
        if self.feather > 0. {
            alpha = ::image::imageops::blur(&alpha, self.feather.min(8.) * scale)
        }
        let fix = adovinci::recording::raster(&self.strokes, w, h);
        for ((p, a), f) in raw.pixels_mut().zip(alpha.pixels()).zip(fix.pixels()) {
            let amount = f[3] as f32 / 255.;
            p[3] = ((1. - amount) * a[0] as f32 + amount * f[0] as f32).round() as u8;
            if brush.mask {
                let v = p[3];
                p.0 = [v, v, v, 255];
            }
            if brush.active && !brush.mask {
                p[3] = p[3].max(115);
                if brush.overlay && f[3] > 0 {
                    let ink = if f[0] > 0 {
                        [54, 242, 173]
                    } else {
                        [255, 72, 75]
                    };
                    for i in 0..3 {
                        p[i] = (p[i] as f32 * (1. - 0.55 * amount) + ink[i] as f32 * 0.55 * amount)
                            as u8;
                    }
                }
            }
        }
        ColorImage::from_rgba_unmultiplied([w as _, h as _], &raw)
    }
}

pub(super) struct Brush {
    pub active: bool,
    pub mask: bool,
    overlay: bool,
    mode: i8,
    size: f32,
    soft: f32,
    drawing: bool,
}
impl Default for Brush {
    fn default() -> Self {
        Self {
            active: false,
            mask: false,
            overlay: true,
            mode: 1,
            size: 54.,
            soft: 0.22,
            drawing: false,
        }
    }
}
impl Brush {
    pub fn controls(&mut self, ui: &mut Ui, t: &mut Tune) {
        ui.checkbox(&mut self.mask, "Black and white mask");
        ui.checkbox(&mut self.active, "Paint fixed areas");
        if self.active {
            ui.horizontal_wrapped(|ui| {
                ui.selectable_value(&mut self.mode, 1, "Protect");
                ui.selectable_value(&mut self.mode, -1, "Remove");
                ui.selectable_value(&mut self.mode, 0, "Erase");
            });
            ui.add(Slider::new(&mut self.size, 4.0..=320.).text("Brush px"));
            ui.add(Slider::new(&mut self.soft, 0.0..=1.).text("Feather"));
            ui.checkbox(&mut self.overlay, "Show painted areas");
            ui.horizontal(|ui| {
                if ui.button("Undo stroke").clicked() {
                    t.strokes.pop();
                }
                if ui.button("Clear").clicked() {
                    t.strokes.clear()
                }
            });
            ui.small("Green keeps the area visible. Red hides it. These marks stay fixed in the camera frame.");
        }
    }
    pub fn draw(&mut self, ui: &mut Ui, rect: Rect, t: &mut Tune) {
        if !self.active {
            return;
        }
        let resp = ui.interact(rect, ui.id().with("paint"), Sense::click_and_drag());
        if let Some(p) = resp.hover_pos().or_else(|| resp.interact_pointer_pos())
            && rect.contains(p)
        {
            ui.ctx().set_cursor_icon(CursorIcon::Crosshair);
            let radius = self.size / 2560.;
            ui.painter().circle_stroke(
                p,
                rect.width() * radius,
                Stroke::new(
                    1.5f32,
                    match self.mode {
                        1 => MINT,
                        -1 => CORAL,
                        _ => Color32::WHITE,
                    },
                ),
            );
            if resp.is_pointer_button_down_on() || resp.clicked() {
                let v = (p - rect.min) / rect.size();
                if !self.drawing || t.strokes.is_empty() {
                    t.strokes.push(BrushStroke {
                        mode: self.mode,
                        radius,
                        softness: self.soft,
                        points: vec![],
                    });
                }
                let points = &mut t.strokes.last_mut().unwrap().points;
                if points.last() != Some(&[v.x, v.y]) {
                    points.push([v.x, v.y]);
                }
                self.drawing = true;
                return;
            }
        }
        self.drawing = false;
    }
}

pub(super) struct Edit {
    id: String,
    tune: Tune,
    brush: Brush,
    raw: Option<RgbaImage>,
    pending: Option<thread::JoinHandle<Result<RgbaImage>>>,
    texture: Option<TextureHandle>,
}
impl Editor {
    pub(super) fn edit_mask(&mut self, c: &Clip, frame: i64) -> Result<()> {
        let m = self.p.asset(&c.media)?;
        let s = self.store.as_ref().context("No project")?;
        let video = s.locate(m, true)?;
        let mask = s.resolve(&m.matte);
        let offset = c
            .slice(c.start + frame, c.start + frame + 1, self.p.settings.fps)
            .source;
        let pending = thread::spawn(move || -> Result<RgbaImage> {
            let grab = |path: PathBuf, gray: bool| -> Result<Vec<u8>> {
                let out = ff()
                    .args(["-ss", &offset.to_string(), "-i"])
                    .arg(path)
                    .args([
                        "-frames:v",
                        "1",
                        "-vf",
                        "scale=960:540",
                        "-pix_fmt",
                        if gray { "gray" } else { "rgba" },
                        "-f",
                        "rawvideo",
                        "-",
                    ])
                    .output()?;
                ensure!(
                    out.status.success()
                        && out.stdout.len() == 960 * 540 * if gray { 1 } else { 4 },
                    "Cannot decode mask frame. Try a different playhead position."
                );
                Ok(out.stdout)
            };
            let mut rgba = grab(video, false)?;
            for (p, a) in rgba.chunks_exact_mut(4).zip(grab(mask, true)?) {
                p[3] = a
            }
            RgbaImage::from_raw(960, 540, rgba).context("Invalid webcam frame")
        });
        self.player.stop();
        self.mask_editor = Some(Edit {
            id: c.id.clone(),
            tune: Tune {
                threshold: c.at("mask_threshold", 0., 0.5) as f32,
                transition: c.at("mask_transition", 0., 1.) as f32,
                expand: c.at("mask_expand", 0., 0.) as i32,
                feather: c.at("mask_feather", 0., 0.) as f32,
                strokes: c.paint.clone(),
            },
            brush: Brush {
                active: true,
                ..Default::default()
            },
            raw: None,
            pending: Some(pending),
            texture: None,
        });
        Ok(())
    }
    pub(super) fn mask_ui(&mut self, ctx: &Context) {
        let Some(edit) = &mut self.mask_editor else {
            return;
        };
        if edit.pending.as_ref().is_some_and(|t| t.is_finished()) {
            match edit
                .pending
                .take()
                .unwrap()
                .join()
                .unwrap_or_else(|_| Err(anyhow::anyhow!("Mask reader stopped")))
            {
                Ok(img) => edit.raw = Some(img),
                Err(e) => {
                    self.status = e.to_string();
                    self.mask_editor = None;
                    return;
                }
            }
        }
        let mut apply = false;
        let mut close = false;
        SidePanel::left("edit mask")
            .default_width(270.)
            .show(ctx, |ui| {
                ScrollArea::vertical().show(ui, |ui| {
                    ui.heading("Webcam mask");
                    edit.tune.controls(ui);
                    edit.brush.controls(ui, &mut edit.tune);
                    ui.separator();
                    apply = ui.button("Apply to clip").clicked();
                    close = ui.button("Cancel").clicked();
                });
            });
        CentralPanel::default().show(ctx, |ui| {
            if let Some(raw) = &edit.raw {
                let w = ui.available_width().min(ui.available_height() * 16. / 9.);
                let r = Rect::from_center_size(
                    ui.available_rect_before_wrap().center(),
                    vec2(w, w * 9. / 16.),
                );
                let pixels = edit.tune.process(raw.clone(), &edit.brush);
                let tex = edit.texture.get_or_insert_with(|| {
                    ctx.load_texture("mask", pixels.clone(), TextureOptions::LINEAR)
                });
                tex.set(pixels, TextureOptions::LINEAR);
                ui.painter().image(
                    tex.id(),
                    r,
                    Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
                    Color32::WHITE,
                );
                edit.brush.draw(ui, r, &mut edit.tune);
                if edit.brush.drawing {ctx.request_repaint()}
            } else {
                ui.spinner();
            }
        });
        if apply {
            if let Ok(i) = self.p.index(&edit.id) {
                let mut params = self.p.clips[i].params.clone();
                edit.tune.store(&mut params);
                let op = json!({"op":"clip","id":edit.id,"value":{"params":params,"paint":edit.tune.strokes}});
                self.edit(op);
            }
        }
        if apply || close {
            self.mask_editor = None;
        }
    }
}
