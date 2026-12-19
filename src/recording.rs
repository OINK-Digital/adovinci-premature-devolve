use crate::model::*;
use anyhow::{Context, Result, ensure};
use image::{Rgba, RgbaImage};
use serde_json::{Value, json};

/// Fixed camera coordinates, before clip transforms. Alpha encodes how much to override.
pub fn raster(strokes: &[BrushStroke], w: u32, h: u32) -> RgbaImage {
    let mut img = RgbaImage::new(w, h);
    for stroke in strokes {
        let radius = stroke.radius.clamp(0.001, 0.5) * w as f32;
        let edge = (radius * stroke.softness.clamp(0., 1.)).max(0.5);
        let mut last = None;
        for &[u, v] in &stroke.points {
            let x = u.clamp(0., 1.) * w as f32;
            let y = v.clamp(0., 1.) * h as f32;
            let (a, b) = last.unwrap_or((x, y));
            last = Some((x, y));
            let dx = x - a;
            let dy = y - b;
            let length = (dx * dx + dy * dy).max(0.001);
            for j in (b.min(y) - radius) as u32..((b.max(y) + radius).ceil() as u32).min(h) {
                for i in (a.min(x) - radius) as u32..((a.max(x) + radius).ceil() as u32).min(w) {
                    let px = i as f32 + 0.5 - a;
                    let py = j as f32 + 0.5 - b;
                    let t = ((px * dx + py * dy) / length).clamp(0., 1.);
                    let dist = ((px - dx * t).powi(2) + (py - dy * t).powi(2)).sqrt();
                    let weight = ((radius - dist) / edge).clamp(0., 1.);
                    if weight <= 0. {
                        continue;
                    }
                    let pixel = img.get_pixel_mut(i, j);
                    if stroke.mode == 0 {
                        pixel[3] = pixel[3].min(((1. - weight) * 255.) as u8);
                    } else {
                        let value = if stroke.mode > 0 { 255 } else { 0 };
                        let mut alpha = (weight * 255.) as u8;
                        if pixel[0] == value {
                            alpha = alpha.max(pixel[3])
                        }
                        *pixel = Rgba([value, value, value, alpha]);
                    }
                }
            }
        }
    }
    img
}

impl Project {
    pub fn recording_parts(&self, take: &str) -> Vec<&Media> {
        let mut parts: Vec<_> = self
            .media
            .iter()
            .filter(|m| m.studio_take == take && !take.is_empty() && m.recording.is_some())
            .collect();
        parts.sort_by_key(|m| match m.recording.as_ref().unwrap().role.as_str() {
            "Screen" => 0,
            "Webcam" => 1,
            "Microphone" => 2,
            _ => 3,
        });
        parts
    }

    pub fn place_recording(
        &self,
        mut parts: Vec<&Media>,
        track: &str,
        at: i64,
        mode: &str,
        audio: bool,
    ) -> Result<Vec<Value>> {
        ensure!(
            matches!(mode, "place" | "append" | "insert" | "overwrite"),
            "Invalid placement mode"
        );
        let m = *parts.first().context("No recording parts")?;
        if !audio && m.width > 0 {
            parts.retain(|p| p.width > 0)
        }
        let len = parts
            .iter()
            .map(|p| (p.duration * self.settings.fps).floor() as i64)
            .min()
            .unwrap_or_default();
        ensure!(len > 0, "Empty recording");
        let start_lane = self
            .tracks
            .iter()
            .position(|t| t.id == track)
            .context("Select a track")?;
        let target = self.track(track)?;
        ensure!(
            !target.locked && target.kind == if m.width > 0 { "video" } else { "audio" },
            "Choose an unlocked compatible track"
        );
        let mut ops = vec![];
        let mut clips = vec![];
        let link = if parts.len() > 1 {
            uid()
        } else {
            String::new()
        };
        let mut v = start_lane;
        let mut a = if m.width > 0 { 0 } else { start_lane };
        let mut start = at;
        for part in parts {
            let cfg = part
                .recording
                .as_ref()
                .context("Missing recording settings")?;
            let (kind, next) = if part.width > 0 {
                ("video", &mut v)
            } else {
                ("audio", &mut a)
            };
            let lane = if let Some((i, t)) =
                self.tracks.iter().enumerate().skip(*next).find(|(_, t)| {
                    t.kind == kind && !t.locked && (t.id == track || (!t.hidden && !t.mute))
                }) {
                *next = i + 1;
                t.id.clone()
            } else {
                let t = Track {
                    kind: kind.into(),
                    name: cfg.role.clone(),
                    ..Default::default()
                };
                ops.push(json!({"op":"add_track","value":t}));
                t.id
            };
            if mode == "append" {
                start = start.max(
                    self.clips
                        .iter()
                        .filter(|c| c.track == lane)
                        .map(Clip::end)
                        .max()
                        .unwrap_or(0),
                )
            }
            clips.push(Clip {
                media: part.id.clone(),
                track: lane,
                len,
                link: link.clone(),
                params: cfg.params.clone(),
                paint: cfg.paint.clone(),
                effects: cfg.effects.clone(),
                ..Default::default()
            });
        }
        for mut c in clips {
            c.start = start;
            ops.push(json!({"op":if mode=="append" {"place"}else{mode},"value":c}))
        }
        Ok(ops)
    }
}
