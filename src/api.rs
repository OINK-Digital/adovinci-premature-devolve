use crate::{media::*, model::*, render::*, store::*};
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
};
pub fn source(p: &Project, m: &Media) -> Result<Project> {
    let mut q = Project::default();
    q.settings = p.settings.clone();
    // A standalone source has no predecessors. Keep ordering on the project itself.
    q.media.push(Media {
        after: String::new(),
        ..m.clone()
    });
    let mut ops = q.place(m, if m.width == 0 { "A1" } else { "V1" }, 0, "place", true)?;
    // Standalone source reads must not inherit timeline motion correction.
    if m.spherical {
        for op in &mut ops {
            op["value"]["effects"] = json!([]);
        }
    }
    q.apply(&ops)
}
pub fn attach(s: &Store, m: &Media, key: &str, path: &Path) -> Result<Value> {
    let candidate = probe(s, path)?;
    match key {
        "path" => ensure!(
            candidate.fingerprint == m.fingerprint,
            "original fingerprint differs"
        ),
        "proxy" | "sphere" => {
            ensure!(
                (candidate.duration - m.duration).abs() < 0.2 && (!m.audio || candidate.audio),
                "incompatible duration or audio"
            );
            if m.spherical || key == "sphere" {
                ensure!(
                    candidate.width == 2 * candidate.height,
                    "expected stitched 2:1 sphere"
                )
            }
        }
        _ => bail!("unknown attachment"),
    }
    Ok(json!({"op":"media","id":m.id,"value":{(key):candidate.path}}))
}
pub(crate) fn prefer_proxy(req: &Value) -> bool {
    req["original"] != true && req["preview"] != false && req["options"]["preview"] != false
}

pub fn call(s: &Store, req: &Value, cancel: &Cancel, progress: impl FnMut(f64)) -> Result<Value> {
    let action = req["action"].as_str().context("action required")?;
    if action == "create" {
        return Ok(serde_json::to_value(s.create()?)?);
    }
    if action == "versions" {
        return Ok(json!(s.versions()?));
    }
    if action == "recover" {
        let revision = req
            .get("snapshot")
            .map(|v| v.as_u64().context("snapshot number required"))
            .transpose()?;
        let (copy, restored) = s.recover(revision)?;
        return Ok(json!({"path":copy.0,"snapshot":restored,"revision":0}));
    }
    let mut p = s.read()?;
    p.register_refs();
    // These read-only actions also spawn nested scans. Restrict only this
    // request's project snapshot so every scan uses the same source.
    if !prefer_proxy(req)
        && matches!(
            action,
            "analyze" | "transcribe" | "audio_analysis" | "storyboard"
        )
    {
        for media in &mut p.media {
            media.proxy.clear();
        }
    }
    let mut request = req.clone();
    crate::editorial::resolve(&p, &mut request)?;
    if matches!(
        action,
        "apply" | "validate" | "review" | "review_cuts" | "audit" | "measure"
    ) && request.get("ops").is_some()
    {
        ensure!(request["revision"] == p.revision, "revision conflict");
        let ops = request["ops"].as_array().context("ops must be a list")?;
        request["ops"] = json!(crate::shortcuts::expand(
            s,
            &p,
            ops,
            cancel,
            !matches!(action, "validate" | "audit") || req["measure"] == true
        )?);
    }
    let req = &request;
    let id = req["id"].as_str().unwrap_or("");
    let rev = || req["revision"].as_u64().context("revision required");
    let path = || {
        req["path"]
            .as_str()
            .map(PathBuf::from)
            .context("path required")
    };
    let commit = |ops: &[Value]| -> Result<Value> {
        let q = s.change(rev()?, "apply", ops)?;
        Ok(json!({"revision":q.revision}))
    };
    let get = |file: &str| -> Result<Value> {
        let m = p.asset(id)?;
        Ok(serde_json::from_slice(&fs::read(cache(s, m).join(file))?)?)
    };
    match action {
        "briefing" | "memory" | "luts" | "import_lut" | "style" | "import_style" => {
            crate::editorial::dispatch(s, &p, req)
        }
        "storyboard" | "frame" => crate::board::request(s, &p, req, cancel, progress),
        "audit" | "review_cuts" => crate::cuts::request(s, &p, req, cancel, progress),
        "travel" => Ok(json!({"path":crate::travel::pack(s,rev()?,&path()?,cancel,progress)?})),
        "return" => Ok(
            json!({"revision":crate::travel::bring_back(s,rev()?,&path()?,cancel,progress)?.revision}),
        ),
        "match_grade" | "match_shots" => {
            let rgb = |id: &str| -> Result<[f64; 3]> {
                let v: Value = serde_json::from_slice(
                    &fs::read(cache(s, p.asset(id)?).join("index.json"))
                        .context("run analyze for both media first")?,
                )?;
                Ok(serde_json::from_value(v["inferred"]["rgb"].clone())?)
            };
            let src = rgb(id)?;
            let dst = match req["reference"].as_str() {
                Some(other) => rgb(other)?,
                None => [118.; 3],
            };
            let lum = |v: [f64; 3]| 0.2126 * v[0] + 0.7152 * v[1] + 0.0722 * v[2];
            let scale = lum(dst).max(1.) / lum(src).max(1.);
            let channel = |i: usize| ((dst[i] - src[i] * scale) / 255.).clamp(-0.4, 0.4);
            Ok(
                json!({"kind":"grade","params":{"exposure":scale.log2().clamp(-2.,2.),"rm":channel(0),"gm":channel(1),"bm":channel(2)}}),
            )
        }
        "open" => Ok(serde_json::to_value(p)?),
        "info" => Ok(
            json!({"revision":p.revision,"title":p.title,"settings":p.settings,"unsaved":false,"end":p.end(),"media":p.media.len(),"clips":p.clips.len(),"range":p.range}),
        ),
        "timeline" => {
            let a = req["start"].as_i64().unwrap_or(0);
            let b = req["end"].as_i64().unwrap_or(i64::MAX);
            let clips: Vec<_> = p
                .clips
                .iter()
                .filter(|c| c.end() > a && c.start < b && (id.is_empty() || c.id == id))
                .collect();
            if req["format"] == "compact" {
                return crate::editorial::rows(
                    req,
                    &["id", "track", "ref", "start", "len", "source", "speed"],
                    clips
                        .iter()
                        .skip(req["offset"].as_u64().unwrap_or(0) as usize)
                        .take(req["limit"].as_u64().unwrap_or(u64::MAX) as usize)
                        .map(|c| {
                            let mut v = json!(c);
                            v["ref"] = crate::editorial::short(&p, &c.media);
                            v
                        }),
                );
            }
            Ok(
                json!({"revision":p.revision,"tracks":p.tracks,"markers":p.markers,"clips":clips,"presets":p.presets}),
            )
        }
        "media" if req["format"] == "compact" => crate::editorial::media_rows(s, &p, req),
        "media" => {
            let bin = crate::editorial::BinFilter::new(req)?;
            if !id.is_empty() {
                ensure!(bin.matches(p.asset(id)?), "media outside selected bin");
                return Ok(json!(p.asset(id)?));
            }
            let query = req["query"].as_str().unwrap_or("").to_lowercase();
            let mut items = vec![];
            for m in p.chronology()? {
                if !bin.matches(m) || !m.matches(&query) {
                    continue;
                }
                let dir = cache(s, m);
                items.push(json!({"id":m.id,"name":m.name,"camera":m.camera,"recorded":m.recorded,"timestamp":m.timestamp,"uncertain":m.recorded.is_empty()||m.after.is_empty(),"seconds":m.duration,"size":[m.width,m.height],"sphere":m.spherical,"audio":m.audio,"rating":m.rating,"tags":m.tags,"bin":m.bin,"original":s.resolve(&m.path).is_file(),"ready":s.locate(m,false).is_ok(),"proxy":s.resolve(&m.proxy).is_file(),"analysis":dir.join("index.json").is_file(),"transcript":dir.join("transcript.json").is_file(),"observations":m.observations.len(),"thumbnail":dir.join("thumb.jpg")}))
            }
            Ok(json!({"revision":p.revision,"items":items}))
        }
        "audio_analysis" => crate::signals::audio(s, p.asset(id)?, req, cancel),
        "analysis" | "transcript" => {
            let mut v = get(if action == "analysis" {
                "index.json"
            } else {
                "transcript.json"
            })?;
            if action == "transcript" && req["format"] == "compact" {
                let cues = v["transcription"]
                    .as_array()
                    .context("transcript unavailable")?;
                return crate::editorial::rows(req,&["from_ms","to_ms","text"],cues.iter()
                    .filter(|c|c["offsets"]["to"].as_i64().unwrap_or(0)>req["from_ms"].as_i64().unwrap_or(-1)
                     &&c["offsets"]["from"].as_i64().unwrap_or(0)<req["to_ms"].as_i64().unwrap_or(i64::MAX))
                    .skip(req["offset"].as_u64().unwrap_or(0) as usize).take(req["limit"].as_u64().unwrap_or(40) as usize)
                    .map(|c|json!({"from_ms":c["offsets"]["from"],"to_ms":c["offsets"]["to"],"text":c["text"],"words_ms":c["words_ms"],"quiet_cuts_ms":c["quiet_cuts_ms"],"mean_token_probability":c["mean_token_probability"]})));
            }
            if let Some(ptr) = req["pointer"].as_str() {
                v = v.pointer(ptr).context("missing JSON pointer")?.clone()
            }
            if let Some(arr) = v.as_array_mut() {
                let start = req["offset"].as_u64().unwrap_or(0) as usize;
                let n = req["limit"].as_u64().unwrap_or(arr.len() as u64) as usize;
                v = json!(arr.iter().skip(start).take(n).collect::<Vec<_>>())
            }
            Ok(v)
        }
        "analyze" => {
            let result = analyze(s, p.asset(id)?, cancel)?;
            if req["summary"] == true {
                Ok(json!({"id":id,"indexed":true}))
            } else {
                Ok(result)
            }
        }
        "transcribe" => {
            let v = crate::speech::transcribe(
                s,
                p.asset(id)?,
                cancel,
                req["force"] == true || !prefer_proxy(req),
            )?;
            if req["summary"] == true {
                Ok(json!({"id":id,"cues":v["transcription"].as_array().map_or(0,Vec::len)}))
            } else {
                Ok(v)
            }
        }
        "review_plan" => crate::review::plan(s, &p, req),
        "review" => crate::review::prepare(s, &p, req, cancel, progress),
        "candidates" => crate::broll::candidates(s, &p, req),
        "dialogue" => crate::speech::query(s, &p, req),
        "proxy" => {
            ensure!(rev()? == p.revision, "conflict");
            let v = if req["draft"] == true {
                draft_sphere(s, p.asset(id)?, &p.settings, cancel)?
            } else {
                prepare(s, p.asset(id)?, &p.settings, cancel, req["force"] == true)?
            };
            let mut result = commit(&[json!({"op":"media","id":id,"value":v})])?;
            result["proxy_encoder"] =
                json!(cancel.proxy_encoder().unwrap_or_else(|| "reused".into()));
            Ok(result)
        }
        "cleanup" => Ok(json!({"bytes":s.clear_unused(rev()?)?})),
        "relink" => {
            let root = path()?;
            ensure!(root.is_dir(), "directory required");
            let mut ops = vec![];
            let missing: Vec<_> = p
                .media
                .iter()
                .filter(|m| !s.resolve(&m.path).is_file())
                .collect();
            for file in files(&[root]) {
                for m in &missing {
                    if file.file_name().is_some_and(|n| n == m.name.as_str())
                        && fingerprint(&file)? == m.fingerprint
                    {
                        ops.push(attach(s, m, "path", &file)?);
                    }
                }
            }
            ensure!(!ops.is_empty(), "no matches");
            commit(&ops)
        }
        "attach" => commit(&[attach(
            s,
            p.asset(id)?,
            req["key"].as_str().context("key")?,
            &path()?,
        )?]),
        "import" => {
            let paths: Vec<PathBuf> = serde_json::from_value(req["paths"].clone())?;
            let mut ops = vec![];
            let mut added = vec![];
            let mut duplicates = vec![];
            for file in files(&paths) {
                let m = probe(s, &file)?;
                if p.media.iter().any(|x| x.fingerprint == m.fingerprint)
                    || ops
                        .iter()
                        .any(|op: &Value| op["value"]["fingerprint"] == m.fingerprint)
                {
                    duplicates.push(file);
                    continue;
                }
                added.push(m.id.clone());
                ops.push(json!({"op":"add_media","value":m}))
            }
            let mut res = if ops.is_empty() {
                json!({"revision":p.revision})
            } else {
                commit(&ops)?
            };
            res["added"] = json!(added);
            res["duplicates"] = json!(duplicates);
            Ok(res)
        }
        "validate" | "apply" | "undo" | "redo" | "checkpoint" | "restore" => {
            let ops = req["ops"].as_array().map_or(&[][..], Vec::as_slice);
            ensure!(
                !matches!(action, "apply" | "validate") || !ops.is_empty(),
                "ops required"
            );
            let q = s.change(rev()?, action, ops)?;
            Ok(
                json!({"revision":q.revision,"clips":q.clips.len(),"end":q.end(),"applied":action!="validate"}),
            )
        }
        "render" | "measure" => {
            let mut o: Output =
                serde_json::from_value(req.get("options").cloned().unwrap_or(json!({})))?;
            // Render is also the final export endpoint. Only opt into proxies there for preview exports.
            o.preview =
                prefer_proxy(req) && (action == "measure" || o.preview || req["preview"] == true);
            let mut q = if !id.is_empty() {
                source(&p, p.asset(id)?)?
            } else {
                p.clone()
            };
            if action == "measure"
                && let Some(ops) = req["ops"].as_array()
            {
                ensure!(id.is_empty(), "measure proposals on timeline only");
                q = q.apply(ops)?;
            }
            if let Some(view) = req.get("view") {
                ensure!(!id.is_empty(), "view requires media id");
                for c in &mut q.clips {
                    c.params = serde_json::from_value(view.clone())?
                }
            }
            if action == "measure" {
                q.revision = p.revision;
                return crate::measure::measure(s, &q, o, req, cancel, progress);
            }
            let path = path()?;
            export(s, &q, o, &path, cancel, progress)?;
            Ok(json!({"revision":p.revision,"path":path}))
        }
        _ => bail!("unknown action {action}"),
    }
}
