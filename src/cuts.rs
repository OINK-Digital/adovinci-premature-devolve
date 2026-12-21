//! Read-only editorial checks and short, independently cached review windows.
use crate::{media::*, model::*, render::*, store::Store};
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::{
    collections::{BTreeSet, HashMap},
    fs,
    path::PathBuf,
};

fn active(p: &Project, c: &Clip) -> bool {
    let Ok(t) = p.track(&c.track) else {
        return false;
    };
    !c.disabled
        && if t.kind == "audio" {
            !t.mute
                && c.speed != 0.
                && (t.solo || !p.tracks.iter().any(|t| t.kind == "audio" && t.solo))
        } else {
            !t.hidden
        }
}
fn audit(
    s: &Store,
    p: &Project,
    req: &Value,
    cancel: &Cancel,
    mut progress: impl FnMut(f64),
) -> Result<Value> {
    let fps = p.settings.fps;
    let mut warnings = vec![];
    let mut words = HashMap::new();
    let mut unknown = BTreeSet::new();
    let mut seen: HashMap<&str, Vec<&Clip>> = HashMap::new();
    let mut lower: Vec<&Clip> = vec![];
    let mut boundaries = BTreeSet::new();
    let mut warn = |code: &str, frame: i64, c: &Clip, detail: Value| {
        warnings.push(json!({"code":code,"frame":frame,"seconds":(frame as f64*1000./fps).round()/1000.,"track":c.track,"clip":c.id,"detail":detail}));
    };
    for t in &p.tracks {
        let mut clips: Vec<_> = p
            .clips
            .iter()
            .filter(|c| active(p, c) && c.track == t.id)
            .collect();
        clips.sort_by_key(|c| c.start);
        let mut last: Option<&Clip> = None;
        for &c in &clips {
            cancel.checkpoint()?;
            let m = p.asset(&c.media).ok();
            if let Some(m) = m
                && !(m.metadata.get("recipe").is_some() && m.fingerprint.is_empty())
                && s.locate(m, true).is_err()
            {
                warn("offline", c.start, c, json!(m.name))
            }
            for e in c.effects.iter().filter(|e| !e.off && e.kind == "lut") {
                if !s.resolve(&e.file).is_file() {
                    warn("missing_lut", c.start, c, json!(e.file));
                }
            }
            if let Some(prev) = last {
                let gap = c.start - prev.end();
                if (1..=10).contains(&gap) {
                    warn("tiny_gap", prev.end(), c, json!(gap))
                }
                if gap == 0 && t.kind == "video" {
                    boundaries.insert(c.start);
                }
            }
            if last.is_none_or(|x| x.end() <= c.end()) {
                last = Some(c)
            }
            if matches!(t.kind.as_str(), "video" | "title") {
                if c.len <= 10 {
                    warn("short_shot", c.start, c, json!(c.len))
                }
                for under in &lower {
                    let gap = under.end() - c.end();
                    if (1..=10).contains(&gap)
                        && under.start < c.end()
                        && !clips
                            .iter()
                            .any(|x| x.start <= c.end() && x.end() >= under.end())
                    {
                        warn(
                            "overlay_ends_early",
                            c.end(),
                            c,
                            json!({"frames":gap,"under":under.id}),
                        )
                    }
                }
            }
            if t.kind == "video" {
                if !c.link.is_empty()
                    && m.is_some_and(|m| m.audio)
                    && !p.clips.iter().any(|x| {
                        x.link == c.link
                            && active(p, x)
                            && p.track(&x.track).is_ok_and(|t| t.kind == "audio")
                            && x.start < c.end()
                            && x.end() > c.start
                    })
                {
                    warn("missing_linked_audio", c.start, c, json!(c.link))
                }
                if !m.is_some_and(|m| m.still) {
                    if c.speed == 0. {
                        warn("freeze", c.start, c, json!(c.len))
                    }
                    let prior = seen.entry(&c.media).or_default();
                    let end = |x: &Clip| x.source + x.len as f64 * x.speed.abs() / fps;
                    if let Some(other) = prior
                        .iter()
                        .find(|x| end(x).min(end(c)) - x.source.max(c.source) > 0.5 / fps)
                    {
                        warn("repeated_footage", c.start, c, json!(other.id));
                    }
                    prior.push(c);
                }
            }
            if t.kind == "audio"
                && let Some(m) = m
            {
                let spans = words.entry(&m.id).or_insert_with(|| {
                    let v = fs::read(cache(s, m).join("transcript.json"))
                        .ok()
                        .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
                        .unwrap_or_default();
                    let mut ranges = vec![];
                    if v["original"] == m.fingerprint && v["word_index"] == 2 {
                        for cue in v["transcription"].as_array().into_iter().flatten() {
                            for w in cue["words_ms"].as_array().into_iter().flatten() {
                                if let (Some(a), Some(b)) = (w[1].as_i64(), w[2].as_i64()) {
                                    ranges.push((a, b));
                                }
                            }
                        }
                    }
                    if ranges.is_empty() {
                        unknown.insert(crate::editorial::short(p, &m.id).to_string());
                    }
                    ranges
                });
                for (frame, source) in [
                    (c.start, c.source),
                    (c.end(), c.source + c.len as f64 * c.speed.abs() / fps),
                ] {
                    let ms = (source * 1000.).round() as i64;
                    if spans.iter().any(|&(a, b)| ms > a + 25 && ms < b - 25)
                        && !clips.iter().any(|x| {
                            x.id != c.id
                                && x.media == c.media
                                && x.speed == c.speed
                                && ((x.end() == frame
                                    && (x.source + x.len as f64 * x.speed / fps - source).abs()
                                        < 0.5 / fps)
                                    || (x.start == frame && (x.source - source).abs() < 0.5 / fps))
                        })
                    {
                        warn(
                            "inside_word",
                            if c.speed < 0. {
                                if frame == c.start { c.end() } else { c.start }
                            } else {
                                frame
                            },
                            c,
                            json!(ms),
                        );
                    }
                }
            }
        }
        if t.kind == "video" {
            lower.extend(clips)
        }
    }
    if req["measure"] == true && p.end() > 0 {
        let preview = crate::api::prefer_proxy(req);
        let audio = crate::measure::measure(
            s,
            p,
            Output {
                preview,
                ..Default::default()
            },
            &json!({"audit_signal":true}),
            cancel,
            |v| progress(v * 0.5),
        )?;
        warnings.extend(audio["signal"].as_array().into_iter().flatten().cloned());
        for channel in ["left", "right"] {
            let a = &audio["audio"][channel];
            if let Some(frame) = a["first_full_scale_frame"].as_i64() {
                warnings.push(json!({"code":"full_scale","frame":frame,"channel":channel,"peak_dbfs":a["peak_dbfs"]}));
            }
        }
        let count = boundaries.len().max(1);
        for (i, f) in boundaries.into_iter().enumerate() {
            let sample = crate::measure::measure(
                s,
                p,
                Output {
                    preview,
                    ..Default::default()
                },
                &json!({"audio":false,"frames":[f-1,f],"sample_width":256}),
                cancel,
                |_| {},
            )?;
            let a = &sample["frames"][0];
            let b = &sample["frames"][1];
            let delta = b["mean_luma"].as_f64().unwrap() - a["mean_luma"].as_f64().unwrap();
            if delta.abs() > 45. {
                warnings.push(json!({"code":"luma_jump","frame":f,"change":delta}));
            }
            for v in [a, b] {
                if v["near_black"].as_f64().unwrap() > 0.99 {
                    warnings.push(json!({"code":"near_black","frame":v["frame"]}));
                }
            }
            progress(0.5 + 0.5 * (i + 1) as f64 / count as f64);
        }
    }
    warnings.sort_by_key(|v| v["frame"].as_i64());
    let total = warnings.len();
    let page = warnings
        .into_iter()
        .skip(req["offset"].as_u64().unwrap_or(0) as usize)
        .take(req["limit"].as_u64().unwrap_or(100) as usize)
        .collect::<Vec<_>>();
    Ok(
        json!({"revision":p.revision,"applied":false,"total":total,"warnings":page,"no_word_timing":unknown,"measured":req["measure"]==true}),
    )
}
pub(crate) fn window(
    s: &Store,
    p: &Project,
    o: Output,
    dir: &std::path::Path,
    fresh: bool,
    cancel: &Cancel,
    progress: impl FnMut(f64),
) -> Result<(PathBuf, bool)> {
    let mut sources = vec![];
    let mut inputs = vec![];
    let mut reuse = !fresh;
    for c in p
        .clips
        .iter()
        .filter(|c| active(p, c) && c.start < o.end && c.end() > o.start)
    {
        if p.track(&c.track)?.kind == "title" {
            reuse = false
        }
        if !c.media.is_empty() {
            let m = p.asset(&c.media)?;
            let file = s.locate(m, o.preview)?;
            sources.push(json!([
                m,
                file,
                fingerprint(&file)?,
                file.metadata()?.modified()?
            ]));
        }
        for e in c.effects.iter().filter(|e| !e.off && e.kind == "lut") {
            sources.push(json!(
                blake3::hash(&fs::read(s.resolve(&e.file))?)
                    .to_hex()
                    .to_string()
            ));
        }
        let mut x = c.clone();
        x.link.clear();
        x.group.clear();
        x.id.clear();
        inputs.push(x);
    }
    let key = json!([
        2,
        std::env::current_exe()?.metadata()?.modified()?,
        p.settings,
        p.tracks,
        o,
        sources,
        inputs
    ]);
    let name = if reuse {
        blake3::hash(&serde_json::to_vec(&key)?)
            .to_hex()
            .to_string()
    } else {
        uid()
    };
    let path = dir.join(format!("cut-{name}.mp4"));
    let cached = path.is_file();
    if !cached {
        export(s, p, o, &path, cancel, progress)?
    }
    Ok((path, cached))
}
pub fn request(
    s: &Store,
    base: &Project,
    req: &Value,
    cancel: &Cancel,
    mut progress: impl FnMut(f64),
) -> Result<Value> {
    if req.get("revision").is_some() {
        ensure!(req["revision"] == base.revision, "revision conflict");
    }
    let p = base.apply(req["ops"].as_array().map_or(&[][..], Vec::as_slice))?;
    if req["action"] == "audit" {
        return audit(s, &p, req, cancel, progress);
    }
    let fps = p.settings.fps;
    let radius = |key: &str| -> Result<i64> {
        let n = req
            .get(key)
            .map_or(Ok(1.5), |v| v.as_f64().context("expected seconds"))?;
        ensure!((0.0..=15.).contains(&n), "use 0 to 15 seconds on each side");
        Ok((n * fps).round() as i64)
    };
    let before = radius("before_seconds")?;
    let after = radius("after_seconds")?;
    ensure!(before + after > 0, "empty review range");
    let width = req["width"].as_u64().unwrap_or(640);
    ensure!(
        (64..=1280).contains(&width) && width % 2 == 0,
        "expected even width 64 to 1280"
    );
    let [width, height] = preview_size(&p, width as u32);
    let mut cuts = BTreeSet::new();
    let mode = req["mode"].as_str().unwrap_or("video");
    let mut dialogue = std::collections::HashSet::new();
    if mode == "dialogue" {
        let result = crate::speech::search(s, &p, true, req["track"].as_str().unwrap_or(""), "")?;
        dialogue.extend(result.cues.into_iter().filter_map(|c| c.clip));
    }
    for c in p.clips.iter().filter(|c| active(&p, c)) {
        let kind = p.track(&c.track)?.kind.as_str();
        if req["track"].as_str().is_some_and(|t| c.track != t) {
            continue;
        }
        let select = match mode {
            "all" => true,
            "video" => kind != "audio",
            "audio" => kind == "audio",
            "dialogue" => dialogue.contains(&c.id),
            "music" => {
                kind == "audio"
                    && (c.effects.iter().any(|e| e.kind == "duck") || {
                        let m = p.asset(&c.media)?;
                        [
                            m.tags.as_str(),
                            m.bin.as_str(),
                            p.track(&c.track)?.name.as_str(),
                        ]
                        .iter()
                        .any(|x| x.to_lowercase().contains("music"))
                    })
            }
            "montage" => kind == "video" && c.speed.abs() > 1.,
            "colour" => c
                .effects
                .iter()
                .any(|e| !e.off && matches!(e.kind.as_str(), "grade" | "lut" | "curves")),
            "overlays" => kind == "title" || kind == "video" && c.track != "V1",
            "changed" => !base
                .clips
                .iter()
                .any(|x| x.id == c.id && json!(x) == json!(c)),
            _ => bail!("unknown cut mode"),
        };
        if select {
            cuts.extend([c.start, c.end()]);
        }
    }
    if mode == "changed" {
        for c in &base.clips {
            if p.index(&c.id).is_err() {
                cuts.extend([c.start, c.end()]);
            }
        }
    }
    cuts.retain(|f| *f > 0 && *f < p.end());
    let total = cuts.len();
    let offset = req["offset"].as_u64().unwrap_or(0) as usize;
    let selection = cuts
        .into_iter()
        .skip(offset)
        .take(req["limit"].as_u64().unwrap_or(100).min(300) as usize)
        .collect::<Vec<_>>();
    let dir = s.data().join("reviews");
    fs::create_dir_all(&dir)?;
    let tmp = tempfile::tempdir_in(&dir)?;
    let work = tmp.path();
    let mut list = String::new();
    let mut filters = vec![];
    let mut entries = vec![];
    let mut elapsed = 0.;
    for (i, &cut) in selection.iter().enumerate() {
        cancel.checkpoint()?;
        let start = (cut - before).max(0);
        let end = (cut + after).min(p.end());
        let o = Output {
            start,
            end,
            width,
            height,
            fps: fps.min(30.),
            preview: crate::api::prefer_proxy(req),
            crf: 23,
            kbps: 128,
            ..Default::default()
        };
        let (file, cached) = window(s, &p, o, &dir, req["fresh"] == true, cancel, |v| {
            progress(0.9 * (i as f64 + v) / selection.len() as f64)
        })?;
        let name = format!("{i}.mp4");
        let dest = work.join(&name);
        if fs::hard_link(&file, &dest).is_err() {
            fs::copy(&file, &dest)?;
        }
        let duration = (end - start) as f64 / fps;
        list += &format!("file '{name}'\nduration {duration:.9}\n");
        let time = cut as f64 / fps;
        let mut label = format!(
            "#{}  {:02}:{:06.3}",
            offset + i + 1,
            time as i64 / 60,
            time % 60.
        );
        for c in p
            .clips
            .iter()
            .filter(|c| active(&p, c) && c.start <= cut && c.end() >= cut)
        {
            let track = p.track(&c.track)?;
            if track.kind == "audio" {
                label += &format!("  {}", track.id)
            } else if let Ok(m) = p.asset(&c.media) {
                label += &format!(
                    "  {} {}x",
                    m.name.chars().take(22).collect::<String>(),
                    c.speed
                )
            }
        }
        if req["labels"] != false {
            fs::write(work.join(format!("label{i}.txt")), &label)?;
            filters.push(format!("drawtext=textfile=label{i}.txt:expansion=none:fontsize={}:fontcolor=white:box=1:boxcolor=black@0.65:x=6:y=6:enable='gte(t,{elapsed})*lt(t,{})'",(width/52).max(10),elapsed+duration));
        }
        entries.push(json!({"cut":cut,"start":start,"end":end,"reel_seconds":elapsed+(cut-start) as f64/fps,"cached":cached,"label":label}));
        elapsed += duration;
    }
    if entries.is_empty() {
        return Ok(json!({"revision":p.revision,"total":total,"cuts":[],"path":null}));
    }
    fs::write(work.join("list.txt"), list)?;
    let mut cmd = ff();
    cmd.current_dir(work)
        .args(["-f", "concat", "-i", "list.txt"]);
    if filters.is_empty() {
        cmd.args(["-c:v", "copy"]);
    } else {
        fs::write(work.join("labels.txt"), filters.join(","))?;
        cmd.args([
            "-filter_script:v",
            "labels.txt",
            "-c:v",
            "libx264",
            "-crf",
            "20",
            "-preset",
            "veryfast",
        ]);
    }
    if req["include_audio"] == false {
        cmd.arg("-an");
    } else {
        cmd.args([
            "-af",
            "aresample=async=1:first_pts=0",
            "-c:a",
            "aac",
            "-b:a",
            "160k",
        ]);
    }
    run(cmd.arg("reel.mp4"), cancel)?;
    let path = dir.join(format!("cuts-{}.mp4", uid()));
    fs::rename(work.join("reel.mp4"), &path)?;
    progress(1.);
    Ok(
        json!({"revision":p.revision,"proposed":req.get("ops").is_some(),"total":total,"path":path,"cuts":entries}),
    )
}
