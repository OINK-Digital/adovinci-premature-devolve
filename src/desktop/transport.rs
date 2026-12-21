use super::dialogs::meter;
use super::*;
use crate::player::{PlaybackSettings, Quality};

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Icon {
    Start,
    Previous,
    Play,
    Pause,
    Next,
    End,
    Loop,
    Detach,
    Expand,
    Settings,
    Back,
}
pub(super) fn icon(ui: &mut Ui, kind: Icon, hint: &str, active: bool) -> bool {
    use Icon::*;
    let main = matches!(kind, Play | Pause);
    let side = if main { 32. } else { 26. };
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(side), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, ui.is_enabled(), hint));
    let hot = response.hovered() || response.has_focus();
    let p = ui.painter();
    let c = rect.center();
    let ink = if main {
        BASE
    } else if active {
        MINT
    } else if hot {
        Color32::WHITE
    } else {
        DIM
    };
    let line = Stroke::new(1.65_f32, ink);
    if main {
        p.circle_filled(c, 15., if hot { Color32::WHITE } else { MINT });
    } else if hot || active {
        p.rect_filled(
            rect,
            6.,
            if active {
                MINT.gamma_multiply(0.16)
            } else {
                Color32::from_white_alpha(22)
            },
        );
    }
    let at = |x, y| c + vec2(x, y);
    let seg = |x, y, u, v| {
        p.line_segment([at(x, y), at(u, v)], line);
    };
    let triangle = |x: f32, d: f32, h: f32| {
        p.add(Shape::convex_polygon(
            vec![
                at(x - d * h * 0.75, -h),
                at(x + d * h, 0.),
                at(x - d * h * 0.75, h),
            ],
            ink,
            Stroke::NONE,
        ));
    };
    match kind {
        Play => triangle(0., 1., 6.5),
        Pause => {
            for x in [-3., 3.] {
                p.rect_filled(Rect::from_center_size(at(x, 0.), vec2(3.5, 12.)), 1., ink);
            }
        }
        Previous | Next | Start | End => {
            let d = if matches!(kind, Previous | Start) {
                -1.
            } else {
                1.
            };
            if matches!(kind, Start | End) {
                seg(d * 7., -6., d * 7., 6.);
                triangle(-4. * d, d, 4.6);
                triangle(2. * d, d, 4.6);
            } else {
                seg(-d * 6., -6., -d * 6., 6.);
                triangle(d * 1.5, d, 5.5);
            }
        }
        Back => {
            seg(-7., 0., 7., 0.);
            seg(-7., 0., -1., -6.);
            seg(-7., 0., -1., 6.);
        }
        Loop => {
            for d in [-1., 1.] {
                p.add(Shape::line(
                    vec![
                        at(-7. * d, 1. * d),
                        at(-7. * d, -3. * d),
                        at(-5. * d, -5. * d),
                        at(5. * d, -5. * d),
                    ],
                    line,
                ));
                seg(2. * d, -8. * d, 5. * d, -5. * d);
                seg(5. * d, -5. * d, 2. * d, -2. * d);
            }
        }
        Expand => {
            for x in [-1., 1.] {
                for y in [-1., 1.] {
                    let (a, b) = if active { (3., 7.) } else { (7., 3.) };
                    seg(a * x, a * y, b * x, a * y);
                    seg(a * x, a * y, a * x, b * y);
                }
            }
        }
        Detach => {
            p.add(Shape::line(
                vec![
                    at(-2., -5.),
                    at(-7., -5.),
                    at(-7., 7.),
                    at(5., 7.),
                    at(5., 2.),
                ],
                line,
            ));
            seg(-1., 1., 7., -7.);
            seg(1., -7., 7., -7.);
            seg(7., -7., 7., -1.);
        }
        Settings => {
            for (y, x) in [(-5., 3.), (0., -3.), (5., 2.)] {
                seg(-7., y, 7., y);
                p.circle_filled(at(x, y), 2.2, ink);
            }
        }
    }
    response.on_hover_text(hint).clicked()
}

pub(super) fn quality(ui: &mut Ui, prefs: &mut PlaybackSettings, project: &Project, source: bool) {
    use Quality::*;
    let choices = [
        (Full, "Full", "100%"),
        (Reduced, "Reduced", "75%"),
        (Half, "Half", "50%"),
        (Quarter, "Quarter", "25%"),
        (Eighth, "Eighth", "12.5%"),
    ];
    let name = choices
        .iter()
        .find(|(q, _, _)| *q == prefs.quality)
        .map(|(_, name, _)| name.to_string())
        .unwrap_or_else(|| format!("{} px", prefs.width));
    let [w, h] = prefs.dimensions(project, source);
    ComboBox::from_id_salt("monitor-quality").width(92.).height(365.)
        .selected_text(RichText::new(name).color(MINT).strong())
        .show_ui(ui,|ui|{
            ui.set_min_width(208.);
            label(ui,"PLAYBACK QUALITY");
            for (q,name,ratio) in choices {
                let next=PlaybackSettings{quality:q,..*prefs};
                let [w,h]=next.dimensions(project,source);
                if ui.selectable_label(prefs.quality==q,format!("{name}   {ratio}    ·    {w} × {h}")).clicked() {
                    prefs.quality=q;
                }
            }
            ui.small("Full uses original media.");
            ui.separator();
            label(ui,"FIXED LONG EDGE");
                for n in [240,320,480,640,960,1280,1920] {
                    if ui.selectable_label(prefs.quality==Fixed && prefs.width==n,format!("{n} px")).clicked(){
                        prefs.width=n;
                        prefs.quality=Fixed;

                    }
                }
        }).response.on_hover_text(format!("Playback quality  ·  {w} × {h}\nApplies to source and sequence previews. Export is unchanged."));
}

impl Editor {
    pub(super) fn transport(&mut self, ui: &mut Ui) {
        use Icon::*;
        let q = self.player.source.as_ref().unwrap_or(&self.p);
        let end = q.end().max(1);
        let fps = q.settings.fps;
        let mut frame = self.player.frame.clamp(0, end - 1);
        let compact = ui.available_width() < 455.;
        let (rect, seek) =
            ui.allocate_exact_size(vec2(ui.available_width(), 18.), Sense::click_and_drag());
        let rail = rect.shrink2(vec2(6., 7.));
        if let Some(pos) = seek.interact_pointer_pos() {
            let f = ((pos.x - rail.left()) / rail.width().max(1.)).clamp(0., 1.);
            frame = (f as f64 * (end - 1) as f64).round() as i64;
            if seek.dragged() {
                if let Some(store) = &self.store {
                    let direct = self.native.is_some()
                        && self.scope == "Picture"
                        && self.player.prefs.native_source
                        && self
                            .player
                            .source
                            .as_ref()
                            .is_some_and(crate::native::plain);
                    self.player
                        .scrub_to(ui.ctx(), store, &self.p, frame, direct);
                }
            } else if seek.clicked() {
                self.player.seek(frame);
            }
        }
        seek.widget_info(|| WidgetInfo::labeled(WidgetType::Slider, true, "Playback position"));
        if seek.has_focus() {
            let step = ui.input(|i| {
                i.key_pressed(eframe::egui::Key::ArrowRight) as i64
                    - i.key_pressed(eframe::egui::Key::ArrowLeft) as i64
            });
            if step != 0 {
                frame = (frame + step).clamp(0, end - 1);
                self.player.seek(frame);
            }
        }
        let x = rail.left() + rail.width() * frame as f32 / (end - 1).max(1) as f32;
        ui.painter().rect_filled(rail, 2., Color32::from_gray(63));
        ui.painter().rect_filled(
            Rect::from_min_max(rail.min, pos2(x, rail.bottom())),
            2.,
            MINT,
        );
        ui.painter().circle_filled(
            pos2(x, rail.center().y),
            if seek.hovered() || seek.dragged() {
                6.
            } else {
                4.5
            },
            MINT,
        );
        if let Some(pos) = seek.hover_pos() {
            let f = ((pos.x - rail.left()) / rail.width().max(1.)).clamp(0., 1.);
            seek.on_hover_text(tc((f as f64 * (end - 1) as f64).round() as i64, fps));
        }
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 4.;
            ui.label(RichText::new(tc(frame, fps)).monospace().color(MINT));
            ui.label(
                RichText::new(format!("/ {}", tc(end, fps)))
                    .monospace()
                    .color(DIM),
            );
            if !compact && self.player.native_picture.is_some() {
                ui.small(&self.player.native_status);
            } else if !compact && self.player.speaker.is_some() {
                ui.add_space(6.);
                meter(ui, self.player.level);
            }
            if self.player.native_picture.is_none()
                && self.player.speaker.is_none()
                && ui
                    .button(RichText::new("Reconnect audio").color(CORAL))
                    .on_hover_text(&self.player.audio_error)
                    .clicked()
            {
                self.player.reconnect_audio();
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 3.;
            let pad = ((ui.available_width() - 254.) * 0.5).max(0.);
            ui.add_space(pad);
            if icon(ui, Start, "Go to start", false) {
                self.player.seek(0);
            }
            if icon(ui, Previous, "Previous frame", false) {
                self.player.seek(frame - 1);
            }
            let (kind, hint) = if self.player.playing {
                (Pause, "Pause  ·  Space")
            } else {
                (Play, "Play  ·  Space")
            };
            if icon(ui, kind, hint, false) {
                self.player.toggle();
            }
            if icon(ui, Next, "Next frame", false) {
                self.player.seek((frame + 1).min(end - 1));
            }
            if icon(ui, End, "Go to last frame", false) {
                self.player.seek(end - 1);
            }
            if icon(ui, Loop, "Loop playback", self.player.repeat) {
                self.player.repeat = !self.player.repeat;
                if self.player.playing {
                    self.player.dirty = true;
                }
            }
            ComboBox::from_id_salt("rate")
                .width(60.)
                .selected_text(format!("{}×", self.player.rate))
                .show_ui(ui, |ui| {
                    for r in [-2., -1., 0.25, 0.5, 0.75, 1., 1.25, 1.5, 2., 4.] {
                        if ui
                            .selectable_value(&mut self.player.rate, r, format!("{r}×"))
                            .changed()
                        {
                            self.player.dirty = true;
                        }
                    }
                })
                .response
                .on_hover_text("Playback speed");
        });
    }
}
