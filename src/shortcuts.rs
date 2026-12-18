//! Lower conveniences to ordinary operations against the evolving proposal.
use crate::{media::cache, model::*, store::Store};
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};

fn string<'a>(op: &'a Value, k: &str) -> Result<&'a str> {
    op[k].as_str().with_context(|| format!("{k} required"))
}
fn number(op: &Value, k: &str, d: f64) -> Result<f64> {
    op.get(k).map_or(Ok(d), |v| {
        v.as_f64().with_context(|| format!("numeric {k} required"))
    })
}
fn frames(op: &Value, k: &str, d: i64) -> Result<i64> {
    op.get(k).map_or(Ok(d), |v| {
        v.as_i64().with_context(|| format!("integer {k} required"))
    })
}
fn tail(p: &Project, t: &str) -> i64 {
    p.clips
        .iter()
        .filter(|c| c.track == t)
        .map(Clip::end)
        .max()
        .unwrap_or(0)
}
fn clip<'a>(p: &'a Project, id: &str) -> Result<&'a Clip> {
    Ok(&p.clips[p.index(id)?])
}
fn place(p: &Project, op: &Value, kind: &str) -> Result<Vec<Value>> {
    let fps = p.settings.fps;
    let voice = kind == "append_dialogue" && p.asset(string(op, "media")?)?.width == 0;
    let av = !voice && matches!(kind, "append_av" | "append_dialogue");
    let bed = kind == "music_bed";
    let overlay = matches!(kind, "cover" | "fit_overlay");
    let m = p.asset(string(op, "media")?)?;
    let track = op["track"]
        .as_str()
        .or(op["video"].as_str())
        .unwrap_or(if voice {
            op["audio"].as_str().unwrap_or("A1")
        } else if bed {
            "A2"
        } else if overlay {
            "V2"
        } else {
            "V1"
        });
    let audio = op["audio"].as_str().unwrap_or("A1");
    let t = p.track(track)?;
    ensure!(
        if bed || voice {
            t.kind == "audio"
        } else {
            t.kind == "video"
        },
        "wrong target track"
    );
    if av {
        ensure!(
            m.audio && p.track(audio)?.kind == "audio",
            "linked edit requires audio"
        );
    }
    let speed = number(op, "speed", 1.)?;
    ensure!(
        (0.0..=64.).contains(&speed) && speed > 0.,
        "expected positive playback speed"
    );
    let source = number(op, "in", number(op, "from_ms", 0.)? / 1000.)?;
    let out = number(op, "out", number(op, "to_ms", m.duration * 1000.)? / 1000.)?;
    ensure!(
        source >= 0. && out > source && (m.still || out <= m.duration + 0.00001),
        "invalid source range"
    );
    if kind == "append_dialogue" {
        ensure!(
            op.get("to_ms").is_some() || op.get("out").is_some(),
            "provide a transcript range"
        );
    }
    let default = if av {
        tail(p, track).max(tail(p, audio))
    } else {
        tail(p, track)
    };
    let target = op
        .get("target")
        .or(op.get("relative_to"))
        .map(|v| clip(p, v.as_str().context("target clip id required")?))
        .transpose()?;
    let mut start = frames(op, "start", default)?;
    let raw = (out - source) * fps / speed;
    let mut len = frames(
        op,
        "len",
        if speed > 1. && raw.round() * speed > (out - source) * fps + 0.5 {
            raw.floor() as i64
        } else {
            raw.round() as i64
        },
    )?;
    let offset = (number(op, "offset_seconds", 0.)? * fps).round() as i64;
    if let Some(c) = target {
        ensure!(
            op.get("start").is_none(),
            "choose absolute or relative start"
        );
        let align = op["align"].as_str().unwrap_or("start");
        start = match align {
            "start" => c.start,
            "end" if overlay => c
                .end()
                .saturating_sub(if op.get("len").is_none() && m.still {
                    len = c.len;
                    len
                } else {
                    len
                }),
            "end" => c.end(),
            _ => bail!("align must be start or end"),
        };
        if overlay {
            ensure!(
                p.tracks.iter().position(|t| t.id == track)
                    > p.tracks.iter().position(|t| t.id == c.track),
                "overlay must be above target"
            );
        }
    } else if let Some(anchor) = op["anchor"].as_str() {
        let mut markers = p.markers.iter().filter(|m| m.label == anchor);
        start = markers.next().context("unknown anchor")?.frame;
        ensure!(markers.next().is_none(), "ambiguous anchor");
    }
    start = start.checked_add(offset).context("offset overflow")?;
    ensure!((0..=1_000_000_000).contains(&start), "invalid start");
    if op["end"] == "target_end"
        || overlay
            && target.is_some()
            && op.get("end").is_none()
            && op.get("len").is_none()
            && op["align"] != "end"
    {
        len = target.context("target required")?.end() - start;
    } else if op.get("end").is_some() {
        len = frames(op, "end", 0)?
            .checked_sub(start)
            .context("end overflow")?;
    }
    ensure!(
        len > 0 && len <= 1_000_000_000,
        "invalid placement duration"
    );
    if !m.still && (op.get("out").is_some() || op.get("to_ms").is_some()) {
        ensure!(
            len as f64 * speed <= (out - source) * fps + 0.50001,
            "placement exceeds selection"
        );
    }
    let mut c = Clip {
        track: track.into(),
        media: m.id.clone(),
        source,
        start,
        len,
        speed,
        ..Default::default()
    };
    if let Some(id) = op["id"].as_str() {
        c.id = id.into()
    }
    let mut result = vec![];
    if av || bed || voice {
        let fade = frames(
            op,
            "audio_fades",
            if bed { (fps * 0.5).round() as i64 } else { 0 },
        )?;
        ensure!(fade >= 0 && fade <= len / 2, "invalid audio fades");
        let gain = number(op, "gain", 0.)?;
        ensure!((-96.0..=24.).contains(&gain), "invalid gain");
        let mut a = c.clone();
        if av {
            c.link = uid();
            a.link = c.link.clone();
            a.track = audio.into();
            a.id = op["audio_id"]
                .as_str()
                .map(String::from)
                .unwrap_or_else(uid);
        }
        a.params.insert("gain".into(), gain);
        a.fade = fade;
        a.fade_out = fade;
        if bed && op["duck"] == true {
            a.effects.push(Effect {
                kind: "duck".into(),
                ..Default::default()
            });
        }
        result.push(a)
    }
    if !bed && !voice {
        result.push(c)
    }
    for x in &result {
        ensure!(
            op["allow_overlap"] == true
                || !p.clips.iter().any(|y| !y.disabled
                    && y.track == x.track
                    && y.start < x.end()
                    && y.end() > x.start),
            "overlapping placement on {}",
            x.track
        );
    }
    Ok(result
        .into_iter()
        .map(|x| json!({"op":"place","value":x}))
        .collect())
}
fn montage(s: &Store, p: &Project, op: &Value) -> Result<Vec<Value>> {
    let shots = op["shots"]
        .as_array()
        .filter(|x| !x.is_empty())
        .context("shots required")?;
    let track = op["video"].as_str().unwrap_or("V1");
    let mut at = frames(op, "start", tail(p, track))?;
    let first = at;
    let mut result = vec![];
    let beats: Vec<f64> = if op.get("sync").is_some() {
        ensure!(op["sync"] == "beats", "expected beats");
        if let Some(b) = op.get("beats") {
            serde_json::from_value(b.clone())?
        } else {
            let m = p.asset(string(op, "music")?)?;
            let data: Value =
                serde_json::from_slice(&std::fs::read(cache(s, m).join("index.json"))?)?;
            ensure!(data["original"] == m.fingerprint, "stale music index");
            serde_json::from_value(data["inferred"]["music"]["beats"].clone())
                .context("no regular beat grid")?
        }
    } else {
        vec![]
    };
    ensure!(
        beats.windows(2).all(|a| a[0] >= 0. && a[1] > a[0]),
        "beat timestamps must be nonnegative and increasing"
    );
    let step = frames(op, "beats_per_shot", 4)?;
    ensure!((1..=128).contains(&step), "invalid beats_per_shot");
    let offset = frames(op, "beat_offset", 0)?;
    ensure!(offset >= 0, "invalid beat_offset");
    for (i, shot) in shots.iter().enumerate() {
        ensure!(shot.is_object(), "expected shot");
        let mut v = shot.clone();
        v["track"] = json!(track);
        v["start"] = json!(at);
        if op.get("sync").is_some() {
            let b = beats
                .get(offset as usize..)
                .context("invalid beat offset")?;
            let end = *b
                .get((i + 1) * step as usize)
                .context("insufficient beats")?;
            let n = first
                .checked_add(((end - b[0]) * p.settings.fps).round() as i64)
                .context("beat overflow")?
                .checked_sub(at)
                .context("beat interval")?;
            ensure!(n > 0, "beats must increase");
            v["len"] = json!(n);
            if shot.get("out").is_some() {
                v["speed"] = json!(
                    (number(shot, "out", 0.)? - number(shot, "in", 0.)?) * p.settings.fps
                        / n as f64
                );
            }
        } else if v.get("speed").is_none() {
            v["speed"] = json!(number(op, "speed", 1.)?);
        }
        let placed = place(p, &v, "shot")?;
        at = at
            .checked_add(placed[0]["value"]["len"].as_i64().unwrap())
            .context("montage overflow")?;
        result.extend(placed);
    }
    Ok(result)
}
fn effects(s: &Store, p: &Project, op: &Value, kind: &str) -> Result<Vec<Value>> {
    let mut fx = if kind == "apply_lut" && op.get("library").is_some() {
        ensure!(op.get("lut").is_none(), "choose either library or lut");
        vec![Effect {
            kind: "lut".into(),
            file: crate::luts::select(s, string(op, "library")?)?,
            ..Default::default()
        }]
    } else if kind == "normalize_dialogue" {
        vec![Effect {
            kind: "normalize".into(),
            ..Default::default()
        }]
    } else {
        p.presets
            .get(string(
                op,
                if kind == "apply_lut" { "lut" } else { "look" },
            )?)
            .context("unknown preset")?
            .clone()
    };
    for e in &fx {
        if e.kind == "lut" && !e.off {
            ensure!(s.resolve(&e.file).is_file(), "missing LUT file {}", e.file);
        }
    }
    if kind == "apply_lut" {
        ensure!(fx.len() == 1 && fx[0].kind == "lut", "select a LUT preset");
        let amount = number(op, "amount", 1.)?;
        ensure!((0.0..=1.).contains(&amount), "invalid amount");
        fx[0].params.insert("amount".into(), amount);
    }
    let mut result = vec![];
    for c in &p.clips {
        if let Some(id) = op["target"].as_str() {
            if id != c.id {
                continue;
            }
        } else {
            let camera = string(op, "camera")?;
            let profile = string(op, "profile")?;
            ensure!(
                !profile.is_empty() && !camera.is_empty(),
                "explicit camera and recording profile required"
            );
            if p.track(&c.track)?.kind != "video" {
                continue;
            }
            let m = p.asset(&c.media)?;
            if m.camera != camera || m.profile != profile {
                continue;
            }
        }
        ensure!(
            p.track(&c.track)?.kind
                == if kind == "normalize_dialogue" {
                    "audio"
                } else {
                    "video"
                },
            "incompatible target"
        );
        let mut stack = c.effects.clone();
        if kind == "apply_lut" {
            stack.retain(|e| e.kind != "lut" || e.file != fx[0].file);
            stack.insert(0, fx[0].clone());
        } else {
            stack.extend(fx.clone())
        }
        result.push(json!({"op":"clip","id":c.id,"value":{"effects":stack}}));
    }
    ensure!(!result.is_empty(), "no matching clips");
    Ok(result)
}
pub fn expand(
    s: &Store,
    p: &Project,
    ops: &[Value],
    cancel: &crate::media::Cancel,
    render: bool,
) -> Result<Vec<Value>> {
    if !ops.iter().any(|op| {
        matches!(
            op["op"].as_str(),
            Some(
                "append_av"
                    | "append_dialogue"
                    | "cover"
                    | "fit_overlay"
                    | "music_bed"
                    | "graphic"
                    | "append_montage"
                    | "apply_lut"
                    | "apply_look"
                    | "normalize_dialogue"
                    | "crossfade_audio"
            )
        ) || op["op"] == "place" && op.get("value").is_none()
    }) {
        return Ok(ops.to_owned());
    }
    let mut q = p.clone();
    let mut result = vec![];
    for (i, op) in ops.iter().enumerate() {
        let kind = string(op, "op")?;
        let edits = match kind {
            "append_av" | "append_dialogue" | "cover" | "fit_overlay" | "music_bed" => {
                place(&q, op, kind)?
            }
            "place" if op.get("value").is_none() => place(&q, op, kind)?,
            "graphic" => {
                let (m, len) = crate::graphics::prepare_card(s, &q, op, cancel, render)?;
                let mut placement = op.clone();
                placement["media"] = json!(m.id);
                placement["len"] = json!(len);
                let mut edits = vec![];
                let mut preview = q.clone();
                if q.asset(&m.id).is_err() {
                    let add = json!({"op":"add_media","value":m});
                    preview.edit(&add)?;
                    edits.push(add);
                }
                edits.extend(place(&preview, &placement, "fit_overlay")?);
                edits
            }
            "append_montage" => montage(s, &q, op)?,
            "apply_lut" | "apply_look" | "normalize_dialogue" => effects(s, &q, op, kind)?,
            "crossfade_audio" => {
                let a = clip(&q, string(op, "left")?)?;
                let b = clip(&q, string(op, "right")?)?;
                let n = a.end() - b.start;
                ensure!(
                    a.start < b.start
                        && a.end() < b.end()
                        && n > 0
                        && q.track(&a.track)?.kind == "audio"
                        && q.track(&b.track)?.kind == "audio",
                    "select overlapping audio clips in order"
                );
                vec![
                    json!({"op":"clip","id":a.id,"value":{"fade_out":n}}),
                    json!({"op":"clip","id":b.id,"value":{"fade":n}}),
                ]
            }
            _ => vec![op.clone()],
        };
        for edit in edits {
            q.edit(&edit)
                .and_then(|_| q.validate())
                .with_context(|| format!("operation {i} ({kind})"))?;
            result.push(edit);
        }
    }
    Ok(result)
}
