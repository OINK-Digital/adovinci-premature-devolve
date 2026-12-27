//! Deterministic candidate search. Interpretation stays with the editor or agent.
use crate::{media::cache, model::*, speech, store::Store};
use anyhow::{Context, Result, ensure};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{collections::HashMap, fs};

fn bounds(c: &Clip, fps: f64) -> (f64, f64) {
    (
        c.source,
        c.source + (c.len as f64 * c.speed.abs()).max(1.) / fps,
    )
}
fn intersection((a, b): (f64, f64), (x, y): (f64, f64)) -> bool {
    a < y - 1e-8 && x < b - 1e-8
}

pub fn place(p: &mut Project, op: &Value) -> Result<()> {
    let mut video: Clip = serde_json::from_value(op["value"].clone())?;
    let track = p.track(&video.track)?;
    ensure!(
        track.kind == "video" && !track.hidden && !track.locked,
        "choose an unlocked visible video track"
    );
    if let Some(base) = op.get("over") {
        let base = base.as_str().context("over must be a track ID")?;
        let pos = |id: &str| p.tracks.iter().position(|t| t.id == id);
        ensure!(
            p.track(base)?.kind == "video" && pos(&video.track) > pos(base),
            "overlay must be above {base}"
        );
    }
    let m = p.asset(&video.media)?;
    if op["value"].get("effects").is_none() {
        video.default_motion(m);
    }
    ensure!(
        video.len > 0 && video.start >= 0 && video.end() <= 1_000_000_000,
        "invalid B-roll range"
    );
    let fps = p.settings.fps;
    for other in p.clips.iter().filter(|c| !c.disabled) {
        if other.track == video.track && op["allow_overlap"] != true {
            ensure!(
                other.start >= video.end() || other.end() <= video.start,
                "overlay intersects {}",
                other.id
            )
        }
        if other.media == m.id
            && op["allow_repeat"] != true
            && p.track(&other.track)?.kind == "video"
        {
            ensure!(
                !m.still && !intersection(bounds(other, fps), bounds(&video, fps)),
                "footage already used by {}",
                other.id
            )
        }
    }
    if let Some(ambient) = op.get("ambient") {
        let audio = ambient["track"]
            .as_str()
            .context("ambient.track required")?;
        let t = p.track(audio)?;
        ensure!(
            m.audio && t.kind == "audio" && !t.locked,
            "ambient sound needs source audio and an unlocked audio track"
        );
        let gain = ambient["gain"]
            .as_f64()
            .context("ambient.gain in dB required")?;
        ensure!((-96.0..=24.).contains(&gain), "invalid ambient gain");
        if video.link.is_empty() {
            video.link = uid()
        }
        p.clips.push(Clip {
            id: ambient["id"].as_str().map(String::from).unwrap_or_else(uid),
            track: audio.into(),
            media: video.media.clone(),
            source: video.source,
            speed: video.speed,
            start: video.start,
            len: video.len,
            link: video.link.clone(),
            group: video.group.clone(),
            params: Map::from([("gain".into(), gain)]),
            fade: video.fade,
            fade_out: video.fade_out,
            disabled: video.disabled,
            ..Default::default()
        });
    }
    p.clips.push(video);
    Ok(())
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Index {
    original: Option<String>,
    fingerprint: String,
    inferred: Analysis,
}
#[derive(Default, Deserialize)]
#[serde(default)]
struct Analysis {
    scenes: Vec<f64>,
    motion_2hz: Vec<u8>,
}

fn windows(
    mut cuts: Vec<f64>,
    mut used: Vec<(f64, f64)>,
    duration: f64,
    need: f64,
) -> Vec<(f64, f64)> {
    cuts.retain(|t| *t > 0. && *t < duration);
    cuts.extend([0., duration]);
    cuts.sort_by(f64::total_cmp);
    used.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut available = Vec::new();
    for pair in cuts.windows(2) {
        let (mut from, to) = (pair[0], pair[1]);
        for &(left, right) in &used {
            if left >= to {
                break;
            }
            if left - from + 1e-8 >= need {
                available.push((from, left))
            }
            from = from.max(right);
            if from >= to {
                break;
            }
        }
        if to - from + 1e-8 >= need {
            available.push((from, to))
        }
    }
    available
}

pub fn candidates(s: &Store, p: &Project, req: &Value) -> Result<Value> {
    let fps = p.settings.fps;
    let len = if let Some(v) = req.get("len") {
        v.as_i64().context("len must be frames")?
    } else {
        (fps * req["duration"].as_f64().unwrap_or(3.)).round() as i64
    };
    ensure!(
        (1..=1_000_000_000).contains(&len),
        "invalid requested length"
    );
    let need = len as f64 / fps;
    let query = req["query"].as_str().unwrap_or("").to_lowercase();
    let terms: Vec<_> = query.split_whitespace().collect();
    let score = |s: &str| {
        let s = s.to_lowercase();
        terms.iter().filter(|term| s.contains(**term)).count()
    };
    let mut used: HashMap<&str, Vec<_>> = HashMap::new();
    if req["allow_repeat"] != true {
        for clip in &p.clips {
            if !clip.disabled && p.track(&clip.track)?.kind == "video" {
                used.entry(&clip.media).or_default().push(bounds(clip, fps));
            }
        }
    }
    let bin = crate::editorial::BinFilter::new(req)?;
    let mut results = vec![];
    for m in p.chronology()? {
        if !bin.matches(m)
            || m.width == 0
            || m.rating < 0
            || req["exclude"].as_str() == Some(&m.id)
            || s.locate(m, true).is_err()
        {
            continue;
        }
        let reference = crate::editorial::short(p, &m.id);
        let ranges = used.get(m.id.as_str()).cloned().unwrap_or_default();
        if m.still && !ranges.is_empty() {
            continue;
        }
        let info = score(&format!(
            "{} {} {} {} {}",
            m.name, m.tags, m.bin, m.session, m.camera
        ));
        let dir = cache(s, m);
        let index = fs::read(dir.join("index.json"))
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Index>(&bytes).ok())
            .filter(|v| {
                v.original
                    .as_ref()
                    .map_or(v.fingerprint == m.fingerprint, |f| f == &m.fingerprint)
            });
        let indexed = index.is_some();
        let Analysis { scenes, motion_2hz } = index.unwrap_or_default().inferred;
        let speech_filter = req["speech"].as_bool();
        let transcript = if m.audio && (speech_filter.is_some() || !terms.is_empty()) {
            speech::read_cues(s, m).ok()
        } else {
            None
        };
        if speech_filter.is_some() && m.audio && transcript.is_none() {
            continue;
        }
        let cues = if terms.is_empty() {
            vec![]
        } else {
            transcript
                .iter()
                .flatten()
                .filter_map(|c| {
                    let rank = score(&c.text);
                    (rank > 0).then_some((rank, c))
                })
                .collect::<Vec<_>>()
        };
        let observed = m
            .observations
            .iter()
            .filter_map(|note| {
                let rank = score(&note.text());
                (rank > 0).then_some((rank, note))
            })
            .collect::<Vec<_>>();
        if !terms.is_empty() && info == 0 && cues.is_empty() && observed.is_empty() {
            continue;
        }
        let duration = if m.still { need } else { m.duration };
        for (from, to) in windows(scenes, ranges, duration, need) {
            let best = cues
                .iter()
                .filter(|(_, c)| {
                    intersection(
                        (from, to),
                        (c.from_ms as f64 / 1000., c.to_ms as f64 / 1000.),
                    )
                })
                .max_by_key(|(rank, _)| rank);
            let words = best.map_or(0, |(rank, _)| *rank);
            let seen = observed
                .iter()
                .filter(|(_, n)| {
                    intersection(
                        (from, to),
                        (n.from_ms as f64 / 1000., n.to_ms as f64 / 1000.),
                    )
                })
                .max_by_key(|(rank, _)| rank);
            let hits = seen.map_or(0, |(rank, _)| *rank);
            if !terms.is_empty() && info + words + hits == 0 {
                continue;
            }
            let center = best.map_or((from + to) / 2., |(_, c)| {
                (c.from_ms + c.to_ms) as f64 / 2000.
            });
            let center = seen.map_or(center, |(_, note)| {
                (note.from_ms as f64 + note.to_ms as f64) / 2000.
            });
            let source = (center - need / 2.).clamp(from, (to - need).max(from));
            if let Some(want) = speech_filter
                && want
                    != transcript.iter().flatten().any(|c| {
                        intersection(
                            (source, source + need),
                            (c.from_ms as f64 / 1000., c.to_ms as f64 / 1000.),
                        )
                    })
            {
                continue;
            }
            let best = best.filter(|(_, c)| {
                intersection(
                    (source, source + need),
                    (c.from_ms as f64 / 1000., c.to_ms as f64 / 1000.),
                )
            });
            let a = (source * 2.).floor() as usize;
            let b = (((source + need) * 2.).ceil() as usize).min(motion_2hz.len());
            let motion = motion_2hz
                .get(a..b)
                .filter(|s| !s.is_empty())
                .map(|s| s.iter().map(|v| *v as usize).sum::<usize>() / s.len());
            let rank = (
                info + best.map_or(0, |(r, _)| *r) + hits * 2,
                m.rating,
                indexed,
            );
            let item = json!({"ref":reference,"bin":m.bin,"thumbnail":dir.join("thumb.jpg"),"media":m.id,"name":m.name,"source":source,"len":len,"available_seconds":[from,to],
                "spherical":m.spherical,"audio":m.audio,"favourite":m.rating>0,"indexed":indexed,
                "observation":seen.map(|(_,n)|n),"metadata_hits":info,"speech":best.map(|(_,c)|&c.text),"motion":motion});
            results.push((rank, item));
        }
    }
    results.sort_by_key(|v| std::cmp::Reverse(v.0));
    let offset = req["offset"].as_u64().unwrap_or(0) as usize;
    let limit = req["limit"].as_u64().unwrap_or(12).min(200) as usize;
    let total = results.len();
    let items = results
        .into_iter()
        .skip(offset)
        .take(limit)
        .map(|(_, v)| v)
        .collect::<Vec<_>>();
    if req["format"] == "compact" {
        return crate::editorial::rows(
            req,
            &["ref", "bin", "source", "len", "motion"],
            items.into_iter(),
        );
    }
    Ok(json!({"revision":p.revision,"total":total,"items":items}))
}
