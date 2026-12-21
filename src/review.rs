//! Compact, time-addressable audiovisual previews for an external editor.
//! Generating a preview never marks a scene as seen or applies a proposed cut.
use crate::{
    api,
    media::{Cancel, cache, fingerprint},
    model::*,
    render::{Output, export, preview_size},
    speech,
    store::Store,
};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::fs;

fn integer(req: &Value, key: &str, default: i64) -> Result<i64> {
    req.get(key)
        .map(|v| {
            v.as_i64()
                .with_context(|| format!("expected integer {key}"))
        })
        .unwrap_or(Ok(default))
}
pub fn plan(s: &Store, p: &Project, req: &Value) -> Result<Value> {
    let offset = integer(req, "offset", 0)?;
    let limit = integer(req, "limit", 24)?;
    let seconds = integer(req, "seconds", 30)?;
    ensure!(
        offset >= 0 && (1..=200).contains(&limit) && (1..=120).contains(&seconds),
        "invalid review page or window"
    );
    let id = req["id"].as_str().unwrap_or("");
    if !id.is_empty() {
        p.asset(id)?;
    }
    let fps = p.settings.fps;
    let bin = crate::editorial::BinFilter::new(req)?;
    let mut windows = vec![];
    let mut total = 0i64;
    let mut offline = vec![];
    for m in p.chronology()? {
        if !bin.matches(m) || !id.is_empty() && m.id != id || id.is_empty() && m.rating < 0 {
            continue;
        }
        let duration = (m.duration * 1000.).ceil() as i64;
        if s.locate(m, true).is_err() {
            offline.push(m.id.clone());
            continue;
        }
        // Subtract only intervals with evidence for every requested modality.
        let mut todo = vec![];
        let mut cursor = 0;
        if req["all"] != true {
            let mut reviewed: Vec<_> = m
                .observations
                .iter()
                .filter(|n| {
                    (m.width == 0 || !n.picture.trim().is_empty())
                        && (!m.audio || !n.sound.trim().is_empty())
                })
                .collect();
            reviewed.sort_by_key(|n| n.from_ms);
            for note in reviewed {
                if note.from_ms > cursor {
                    todo.push((cursor, note.from_ms))
                }
                cursor = cursor.max(note.to_ms)
            }
        }
        if cursor < duration {
            todo.push((cursor, duration))
        }
        for (mut a, b) in todo {
            while a < b {
                let end = (a + seconds * 1000).min(b);
                if total >= offset && (windows.len() as i64) < limit {
                    let start_frame = (a as f64 * fps / 1000.).floor() as i64;
                    let end_frame = ((end as f64 * fps / 1000.).ceil() as i64)
                        .min((m.duration * fps).round().max(1.) as i64);
                    let start_frame = start_frame.min(end_frame - 1);
                    windows.push(json!({"id":m.id,"name":m.name,"from_ms":a,"to_ms":end,"audio":m.audio,"video":m.width>0,"spherical":m.spherical,"transcribed":cache(s,m).join("transcript.json").is_file(),
                        "request":{"action":"review","id":m.id,"start":start_frame,"end":end_frame}}));
                }
                total += 1;
                a = end;
            }
        }
    }
    Ok(json!({"revision":p.revision,"fps":fps,"total":total,"offline":offline,"windows":windows}))
}

pub fn prepare(
    s: &Store,
    p: &Project,
    req: &Value,
    cancel: &Cancel,
    progress: impl FnMut(f64),
) -> Result<Value> {
    let id = req["id"].as_str().unwrap_or("");
    let proposed = req.get("ops").is_some();
    if proposed || req.get("revision").is_some() {
        ensure!(req["revision"] == p.revision, "review revision conflict");
    }
    let mut q = if proposed {
        ensure!(id.is_empty(), "proposed edits require a timeline review");
        p.apply(req["ops"].as_array().context("ops must be a list")?)?
    } else if id.is_empty() {
        p.clone()
    } else {
        api::source(p, p.asset(id)?)?
    };
    if let Some(v) = req.get("view") {
        ensure!(
            !id.is_empty() && p.asset(id)?.spherical,
            "view requires a spherical source"
        );
        let params: Map<f64> = serde_json::from_value(v.clone())?;
        ensure!(
            params.keys().all(|k| matches!(
                k.as_str(),
                "yaw" | "pitch" | "roll" | "zoom" | "fov" | "perspective"
            )),
            "invalid view"
        );
        for c in q.clips.iter_mut().filter(|c| c.track == "V1") {
            c.params = params.clone()
        }
    }
    let fps = q.settings.fps;
    let start = integer(req, "start", 0)?;
    let end = integer(
        req,
        "end",
        q.end()
            .min(start.saturating_add((30. * fps).round() as i64)),
    )?;
    ensure!(
        start >= 0 && end > start && end <= q.end() && end - start <= (121. * fps).ceil() as i64,
        "review up to 120 seconds within the source or sequence"
    );
    let width = integer(req, "width", 640)?;
    ensure!(
        (64..=1280).contains(&width) && width % 2 == 0,
        "select an even width of 64 to 1280"
    );
    let [width, height] = preview_size(&q, width as u32);
    let options = Output {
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
    let mut sources = vec![];
    let mut contributors = vec![];
    let mut used = std::collections::HashSet::new();
    for c in q
        .clips
        .iter()
        .filter(|c| !c.disabled && c.start < end && c.end() > start)
    {
        let t = q.track(&c.track)?;
        if if t.kind == "audio" {
            t.mute
                || c.speed == 0.
                || !t.solo && q.tracks.iter().any(|t| t.kind == "audio" && t.solo)
        } else {
            t.hidden
        } {
            continue;
        }
        if id.is_empty() {
            let cut = c.slice(c.start.max(start), c.end().min(end), fps);
            contributors.push(json!({"clip":c.id,"track":c.track,"id":c.media,"start":cut.start,"end":cut.end(),"source":cut.source,"speed":cut.speed}));
        }
        if c.media.is_empty() || !used.insert(&c.media) {
            continue;
        }
        let m = q.asset(&c.media)?;
        let path = s.locate(m, options.preview)?;
        sources.push(json!({"id":m.id,"hash":fingerprint(&path)?,"proxy":path==s.resolve(&m.proxy),"draft_360":m.proxy.contains("/draft-")&&path==s.resolve(&m.proxy),"audio":m.audio,"spherical":m.spherical}));
    }
    let key = json!({"version":1,"options":options,"fps":fps,"sources":sources,"view":req.get("view"),"id":id});
    let dir = s.data().join("reviews");
    fs::create_dir_all(&dir)?;
    let (path, reused) = if id.is_empty() {
        crate::cuts::window(
            s,
            &q,
            options.clone(),
            &dir,
            req["fresh"] == true,
            cancel,
            progress,
        )?
    } else {
        let token = if req["fresh"] == true {
            uid()
        } else {
            blake3::hash(&serde_json::to_vec(&key)?)
                .to_hex()
                .to_string()
        };
        let path = dir.join(format!("{token}.mp4"));
        let reused = path.is_file();
        if !reused {
            export(s, &q, options.clone(), &path, cancel, progress)?;
        }
        (path, reused)
    };
    let lines = speech::query(s, &q, &json!({"start":start,"end":end,"limit":80}))?;
    Ok(
        json!({"path":path,"revision":p.revision,"proposed":proposed,"cached":reused,"id":id,"start":start,"end":end,"timeline_end":q.end(),"project_fps":fps,"preview_fps":options.fps,"time_origin_seconds":start as f64/fps,"sources":sources,"contributors":contributors,"dialogue":lines["cues"],"total_lines":lines["total"]}),
    )
}
