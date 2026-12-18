//! Small responses for editors. References are one-based and never recycled.
use crate::{
    media::cache,
    model::*,
    speech,
    store::{Store, write},
};
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::{fs, path::Path};

pub fn short(p: &Project, id: &str) -> Value {
    p.media_refs
        .iter()
        .position(|x| x == id)
        .map_or_else(|| json!(id), |i| json!(i + 1))
}
fn resolve_field(p: &Project, v: &mut Value, key: &str) -> Result<()> {
    if let Some(x) = v.get_mut(key)
        && x.is_number()
    {
        let n = x
            .as_u64()
            .and_then(|n| n.checked_sub(1))
            .context("expected positive media ref")?;
        let id = p.media_refs.get(n as usize).context("unknown media ref")?;
        p.asset(id)?;
        *x = json!(id)
    }
    Ok(())
}
pub fn resolve(p: &Project, v: &mut Value) -> Result<()> {
    for k in ["id", "exclude", "reference"] {
        resolve_field(p, v, k)?
    }
    if let Some(ops) = v.get_mut("ops").and_then(Value::as_array_mut) {
        for op in ops {
            if matches!(
                op["op"].as_str(),
                Some("media" | "observe" | "forget_observation" | "remove_media")
            ) {
                resolve_field(p, op, "id")?;
            }
            for k in ["media", "music"] {
                resolve_field(p, op, k)?
            }
            if matches!(
                op["op"].as_str(),
                Some("place" | "append" | "insert" | "overwrite" | "broll" | "clip")
            ) && let Some(val) = op.get_mut("value")
            {
                resolve_field(p, val, "media")?;
            }
            if let Some(shots) = op.get_mut("shots").and_then(Value::as_array_mut) {
                for shot in shots {
                    resolve_field(p, shot, "media")?
                }
            }
        }
    }
    Ok(())
}
pub fn rows(req: &Value, defaults: &[&str], values: impl Iterator<Item = Value>) -> Result<Value> {
    let fields: Vec<String> =
        serde_json::from_value(req.get("fields").cloned().unwrap_or(json!(defaults)))?;
    ensure!(!fields.is_empty(), "fields required");
    let mut rows = vec![];
    for value in values {
        let row = fields
            .iter()
            .map(|f| {
                value
                    .get(f)
                    .cloned()
                    .with_context(|| format!("unknown compact field {f}"))
            })
            .collect::<Result<Vec<_>>>()?;
        rows.push(row);
    }
    Ok(json!(rows))
}
/// Match complete bin path components. The empty path explicitly selects Unfiled.
#[derive(Default)]
pub(crate) struct BinFilter<'a> {
    path: Option<&'a str>,
    exact: bool,
}
impl<'a> BinFilter<'a> {
    pub fn new(req: &'a Value) -> Result<Self> {
        let path = req
            .get("bin")
            .map(|v| v.as_str().context("bin must be a path string"))
            .transpose()?;
        let exact = req
            .get("exact_bin")
            .map(|v| v.as_bool().context("exact_bin must be boolean"))
            .transpose()?
            .unwrap_or(false);
        ensure!(!exact || path.is_some(), "exact_bin requires bin");
        Ok(Self { path, exact })
    }
    pub fn matches(&self, m: &Media) -> bool {
        self.path.is_none_or(|path| {
            m.bin == path
                || (!self.exact
                    && !path.is_empty()
                    && m.bin
                        .strip_prefix(path)
                        .is_some_and(|tail| tail.starts_with('/')))
        })
    }
}

#[derive(Default)]
struct BinStats {
    videos: usize,
    stills: usize,
    audio: usize,
    seconds: f64,
    dialogue_ms: i64,
    missing: usize,
}

pub fn media_rows(s: &Store, p: &Project, req: &Value) -> Result<Value> {
    let bin = BinFilter::new(req)?;
    let q = req["query"].as_str().unwrap_or("").to_lowercase();
    let id = req["id"].as_str().unwrap_or("");
    if !id.is_empty() {
        p.asset(id)?;
    }
    let speech = req.get("fields").is_none_or(|v| {
        v.as_array()
            .is_some_and(|a| a.iter().any(|k| k == "speech"))
    });
    let wants = |field: &str| {
        req.get("fields")
            .and_then(Value::as_array)
            .is_some_and(|a| a.iter().any(|k| k == field))
    };
    let used = if wants("used") {
        p.clips
            .iter()
            .map(|c| c.media.as_str())
            .collect::<std::collections::HashSet<_>>()
    } else {
        Default::default()
    };
    let analysis = wants("analysis");
    let refs = p
        .media_refs
        .iter()
        .enumerate()
        .map(|(i, id)| (id.as_str(), i + 1))
        .collect::<std::collections::HashMap<_, _>>();
    let items=p.chronology()?.into_iter()
        .filter(|m|bin.matches(m)&&(id.is_empty()||id==m.id)&&m.matches(&q))
        .skip(req["offset"].as_u64().unwrap_or(0) as usize)
        .take(req["limit"].as_u64().unwrap_or(u64::MAX) as usize)
        .map(|m|{
            let talking=if !m.audio{Some(false)}else if speech{speech::read_cues(s,m).ok().map(|c|!c.is_empty())}else{None};
            let kind=if m.still{"still"}else if m.width==0{"audio"}else{"video"};
            json!({
                "ref":refs.get(m.id.as_str()),"id":m.id,"name":m.name,"duration":(m.duration*1000.).round()/1000.,
                "camera":m.camera,"profile":m.profile,"speech":talking,
                "description":m.observations.iter().find(|n|!n.picture.is_empty()).map(|n|&n.picture),
                "audio":m.audio,"bin":m.bin,"tags":m.tags,"recorded":m.recorded,"rating":m.rating,
                "analysis":analysis&&cache(s,m).join("index.json").is_file(),"used":used.contains(m.id.as_str()),
                "kind":kind,"observations":m.observations.len()
            })
        });
    rows(
        req,
        &["ref", "name", "duration", "camera", "speech", "description"],
        items,
    )
}
fn briefing(s: &Store, p: &Project, compact: bool) -> Result<Value> {
    let mut bins = Map::<BinStats>::new();
    for path in p.media_bins() {
        bins.entry(path.into()).or_default();
    }
    let mut groups = Map::<Map<(usize, f64)>>::new();
    let (mut audio, mut missing, mut pending, mut speech_pending, mut observations) =
        (vec![], vec![], vec![], vec![], vec![]);
    let mut ms = 0;
    let mut count = 0;
    for m in p.chronology()? {
        let r = if compact {
            Value::Null
        } else {
            short(p, &m.id)
        };
        let stats = bins.entry(m.bin.clone()).or_default();
        if m.still {
            stats.stills += 1
        } else if m.width == 0 {
            stats.audio += 1
        } else {
            stats.videos += 1
        }
        stats.seconds += m.duration;
        let prior_ms = ms;
        if !compact {
            let day = m.recorded.get(..10).unwrap_or("undated");
            let g = groups
                .entry(day.into())
                .or_default()
                .entry(m.camera.clone())
                .or_default();
            g.0 += 1;
            g.1 += m.duration;
            if m.width == 0 {
                audio.push(json!([r, m.name, m.bin, m.tags]))
            }
        }
        if s.locate(m, true).is_err() {
            missing.push(r.clone())
        }
        if !cache(s, m).join("index.json").is_file() {
            pending.push(r.clone())
        }
        if m.audio {
            if let Ok(cues) = speech::read_cues(s, m) {
                let mut end = 0;
                for c in cues {
                    ms += (c.to_ms - end.max(c.from_ms)).max(0);
                    end = end.max(c.to_ms);
                }
            } else {
                stats.missing += 1;
                speech_pending.push(r.clone())
            }
        }
        stats.dialogue_ms += ms - prior_ms;
        count += m.observations.len();
        if !compact
            && observations.len() < 6
            && let Some(n) = m.observations.first()
        {
            observations.push(json!([
                r,
                n.from_ms,
                n.text().chars().take(100).collect::<String>()
            ]))
        }
    }
    let bin_rows = bins
        .into_iter()
        .map(|(path, b)| {
            json!([
                path,
                b.videos,
                b.stills,
                b.audio,
                b.seconds.round() as u64,
                (b.dialogue_ms + 500) / 1000,
                b.missing
            ])
        })
        .collect::<Vec<_>>();
    let columns = [
        "bin",
        "video",
        "still",
        "audio_only",
        "seconds",
        "dialogue_seconds",
        "missing_transcripts",
    ];
    let mut history = if compact { vec![] } else { s.versions()? };
    history.reverse();
    history.truncate(6);
    let tracks = p
        .tracks
        .iter()
        .map(|t| {
            json!([
                t.id,
                t.name,
                p.clips.iter().filter(|c| c.track == t.id).count()
            ])
        })
        .collect::<Vec<_>>();
    if compact {
        return Ok(
            json!({"title":p.title,"revision":p.revision,"fps":p.settings.fps,"end":p.end(),"tracks":tracks,"media":p.media.len(),
            "bin_columns":columns,"bins":bin_rows,"offline_count":missing.len(),"unindexed_count":pending.len(),
            "observations":count,"brief":p.brief,"note_ids":p.notes.keys().collect::<Vec<_>>(),
            "markers":p.markers.iter().take(12).collect::<Vec<_>>()}),
        );
    }
    Ok(
        json!({"bin_columns":columns,"bins":bin_rows,"title":p.title,"revision":p.revision,"settings":p.settings,"end":p.end(),"tracks":tracks,"markers":p.markers.iter().take(20).collect::<Vec<_>>(),"recent_snapshots":history,"media":p.media.len(),"by_day_camera":groups,"seconds":p.media.iter().map(|m|m.duration).sum::<f64>(),"dialogue_seconds":ms as f64/1000.,"audio_assets":audio,"offline":missing,"unindexed":pending,"missing_transcripts":speech_pending,"observations":count,"examples":observations,"brief":p.brief,"note_ids":p.notes.keys().collect::<Vec<_>>() }),
    )
}
pub fn manage_lut(s: &Store, path: &Path) -> Result<String> {
    ensure!(
        path.extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("cube"))
            && path.metadata()?.len() <= 128 * 1024 * 1024,
        "expected .cube file up to 128 MiB"
    );
    let bytes = fs::read(path)?;
    validate_cube(&bytes)?;
    let target = store_cube(&s.data().join("LUTs"), &bytes)?;
    Ok(s.relative(&target))
}

pub(crate) fn validate_cube(bytes: &[u8]) -> Result<()> {
    let text = std::str::from_utf8(bytes)?;
    let mut size = 0usize;
    let mut samples = 0;
    for line in text.trim_start_matches('\u{feff}').lines() {
        let line = line.split('#').next().unwrap().trim();
        let mut fields = line.split_whitespace();
        match fields.next() {
            None | Some("TITLE" | "DOMAIN_MIN" | "DOMAIN_MAX") => continue,
            Some("LUT_3D_SIZE") => {
                size = fields.next().context("missing LUT size")?.parse()?;
                ensure!((2..=256).contains(&size), "invalid LUT size");
            }
            _ => {
                ensure!(
                    line.split_whitespace().count() == 3
                        && line
                            .split_whitespace()
                            .all(|v| v.parse::<f64>().is_ok_and(f64::is_finite)),
                    "invalid LUT data"
                );
                samples += 1;
            }
        }
    }
    ensure!(size > 0 && samples == size.pow(3), "incomplete 3D LUT");
    Ok(())
}

pub(crate) fn store_cube(dir: &Path, bytes: &[u8]) -> Result<std::path::PathBuf> {
    fs::create_dir_all(dir)?;
    let target = dir.join(format!("{}.cube", blake3::hash(bytes).to_hex()));
    if !target.exists() {
        write(&target, bytes, false)?
    } else {
        ensure!(fs::read(&target)? == bytes, "managed LUT changed")
    }
    Ok(target)
}
pub fn dispatch(s: &Store, p: &Project, req: &Value) -> Result<Value> {
    match req["action"].as_str().unwrap() {
        "briefing" => briefing(s, p, req["format"] == "compact"),
        "memory" if req.get("note").is_some() => {
            let key = req["note"].as_str().context("note must be a string")?;
            Ok(
                json!({"revision":p.revision,"note":key,"value":p.notes.get(key).context("unknown note")?}),
            )
        }
        "memory" => Ok(json!({"revision":p.revision,"brief":p.brief,"notes":p.notes})),
        "style" => Ok(json!({"brief":p.brief,"presets":p.presets})),
        "luts" if req["library"] == true => {
            let query = req["query"].as_str().unwrap_or("").to_lowercase();
            let names = crate::luts::catalog()?.keys()
                .filter(|name| name.to_lowercase().contains(&query))
                .collect::<Vec<_>>();
            Ok(json!({"revision":p.revision,"library":names}))
        }
        "luts" => {
            let mut items = Map::new();
            for (name, fx) in &p.presets {
                for e in fx.iter().filter(|e| e.kind == "lut") {
                    items.insert(
                        name.clone(),
                        json!({"file":e.file,"available":s.resolve(&e.file).is_file()}),
                    );
                }
            }
            let files = p
                .clips
                .iter()
                .flat_map(|c| &c.effects)
                .filter(|e| e.kind == "lut")
                .map(|e| &e.file)
                .collect::<std::collections::BTreeSet<_>>();
            Ok(json!({"revision":p.revision,"items":items,"in_use":files,
                "library_count":crate::luts::catalog().map_or(0, |library| library.len())}))
        }
        "import_style" | "import_lut" => {
            ensure!(req["revision"] == p.revision, "revision conflict");
            let path = Path::new(req["path"].as_str().context("path required")?);
            let mut presets = p.presets.clone();
            let mut ops = vec![];
            if req["action"] == "import_style" {
                let other = Store::new(path)?;
                let style = other.read()?;
                for (name, mut fx) in style.presets {
                    ensure!(
                        !presets.contains_key(&name) || req["replace"] == true,
                        "preset exists: {name}"
                    );
                    for e in fx.iter_mut().filter(|e| e.kind == "lut") {
                        e.file = manage_lut(s, &other.resolve(&e.file))?;
                    }
                    presets.insert(name, fx);
                }
                if req["brief"] == true {
                    ops.push(json!({"op":"brief","value":style.brief}));
                }
            } else {
                let name = req["name"]
                    .as_str()
                    .filter(|n| !n.trim().is_empty())
                    .context("LUT name required")?;
                ensure!(
                    !presets.contains_key(name) || req["replace"] == true,
                    "preset exists"
                );
                presets.insert(
                    name.into(),
                    vec![Effect {
                        kind: "lut".into(),
                        file: manage_lut(s, path)?,
                        ..Default::default()
                    }],
                );
            }
            ops.push(json!({"op":"presets","value":presets}));
            Ok(json!({"revision":s.change(p.revision,"apply",&ops)?.revision}))
        }
        _ => bail!("unknown editorial action"),
    }
}
