//! Local transcription, dialogue searches and translation between source time and sequence frames.
use crate::{
    media::{Cancel, cache, command, ff, fingerprint, run},
    model::*,
    store::{Store, write},
};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    fs,
    path::PathBuf,
    process::Command,
};

fn engine() -> Result<(Command, PathBuf, String)> {
    let root = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .map(|p| p.join("AdoVinci/Speech"))
        .or_else(|| {
            std::env::var_os("HOME").map(|p| PathBuf::from(p).join(".local/share/adovinci/speech"))
        });
    let cli = std::env::var_os("WHISPER_CLI")
        .map(PathBuf::from)
        .or_else(|| {
            root.as_ref()
                .map(|p| p.join("whisper-1.9.2/whisper-cli.exe"))
                .filter(|p| p.is_file())
        })
        .unwrap_or_else(|| "whisper-cli".into());
    let model = std::env::var_os("WHISPER_MODEL")
        .map(PathBuf::from)
        .or_else(|| root.map(|p| p.join("ggml-base.en.bin")))
        .filter(|p| p.is_file())
        .context("Install local transcription or set WHISPER_MODEL to a whisper.cpp model")?;
    let language = std::env::var("WHISPER_LANGUAGE").unwrap_or_else(|_| "en".into());
    Ok((
        command(cli.to_str().context("invalid whisper-cli path")?),
        model,
        language,
    ))
}

fn timestamp(ms: i64) -> String {
    format!(
        "{:02}:{:02}:{:02},{:03}",
        ms / 3600000,
        ms / 60000 % 60,
        ms / 1000 % 60,
        ms % 1000
    )
}

#[derive(Deserialize)]
struct WordList {
    transcription: Vec<Segment>,
}
#[derive(Deserialize)]
struct Segment {
    #[serde(default)]
    tokens: Vec<Token>,
    offsets: Offsets,
    text: String,
}
#[derive(Deserialize)]
struct Token {
    text: String,
    #[serde(default)]
    offsets: Option<Offsets>,
    p: Option<f64>,
}
#[derive(Deserialize)]
struct Offsets {
    from: i64,
    to: i64,
}

fn merge_chunk(out: &mut Vec<Value>, part: WordList, start: i64, end: i64) {
    for segment in part.transcription {
        let from = start.saturating_add(segment.offsets.from).clamp(start, end);
        let to = start.saturating_add(segment.offsets.to).clamp(start, end);
        let text = segment.text.trim();
        if text.is_empty() || from >= to {
            continue;
        }
        let mut words: Vec<(String, i64, i64)> = vec![];
        let mut probabilities = vec![];
        for token in segment.tokens {
            let Some(t) = token.offsets else { continue };
            let piece = token.text.trim();
            if piece.is_empty() || piece.starts_with("[_") || t.from < 0 || t.to < t.from {
                continue;
            }
            let a = start.saturating_add(t.from).clamp(from, to);
            let b = start.saturating_add(t.to).clamp(from, to);
            if !token.text.starts_with(char::is_whitespace)
                && let Some(last) = words.last_mut()
            {
                last.0.push_str(piece);
                last.2 = last.2.max(b);
            } else {
                words.push((piece.into(), a, b))
            }
            if let Some(prob) = token.p {
                probabilities.push(prob);
            }
        }
        words.retain(|(_, a, b)| *a < *b);
        let confidence = (!probabilities.is_empty())
            .then(|| probabilities.iter().sum::<f64>() / probabilities.len() as f64);
        out.push(json!({"words_ms":words,"mean_token_probability":confidence,"offsets":{"from":from,"to":to},"timestamps":{"from":timestamp(from),"to":timestamp(to)},"text":text}));
    }
}
fn split_at(start: i64, duration: i64, quiet: &[[f64; 2]]) -> i64 {
    let end = (start + 300000).min(duration);
    if end == duration {
        return end;
    }
    quiet
        .iter()
        .map(|[a, b]| ((a + b) * 500.).round() as i64)
        .filter(|t| *t >= end - 15000 && *t <= end)
        .max()
        .unwrap_or(end)
}

pub fn transcribe(s: &Store, m: &Media, cancel: &Cancel, force: bool) -> Result<Value> {
    ensure!(m.audio, "{} has no audio stream", m.name);
    let dir = cache(s, m);
    fs::create_dir_all(&dir)?;
    let source = s.locate(m, true)?;
    let hash = fingerprint(&source)?;
    let dest = dir.join("transcript.json");
    if !force
        && let Ok(data) = fs::read(&dest)
        && let Ok(v) = serde_json::from_slice::<Value>(&data)
        && (v["fingerprint"] == hash || !m.fingerprint.is_empty() && v["original"] == m.fingerprint)
        && v.get("original").is_none_or(|v| v == &m.fingerprint)
        && serde_json::from_value::<WordList>(v.clone()).is_ok()
    {
        return Ok(v);
    }
    let (mut cli, model, language) = engine()?;
    let model_hash = fingerprint(&model)?;
    let quiet: Vec<[f64; 2]> = fs::read(dir.join("index.json"))
        .ok()
        .and_then(|data| serde_json::from_slice::<Value>(&data).ok())
        .filter(|v| v["fingerprint"] == hash)
        .and_then(|v| serde_json::from_value(v["inferred"]["silence"].clone()).ok())
        .unwrap_or_default();
    let tmp = tempfile::tempdir_in(&dir)?;
    let wav = tmp.path().join("speech.wav");
    let words = tmp.path().join("words.json");
    cli.arg("-m")
        .arg(&model)
        .arg("-f")
        .arg(&wav)
        .args([
            "-l", &language, "-t", "4", "-ojf", "-sow", "-ml", "58", "-of",
        ])
        .arg(tmp.path().join("words"));
    let duration = (m.duration * 1000.).ceil() as i64;
    ensure!(duration > 0, "empty audio source");
    let checkpoint = dir.join("transcription.pending.json");
    let signature = json!([
        2,
        m.fingerprint,
        model_hash,
        language,
        duration,
        if m.fingerprint.is_empty() {
            &hash
        } else {
            &m.fingerprint
        }
    ]);
    let mut at = 0i64;
    let mut cues: Vec<Value> = vec![];
    if !force
        && let Ok(bytes) = fs::read(&checkpoint)
        && let Ok((key, offset, saved)) = serde_json::from_slice::<(Value, i64, Vec<Value>)>(&bytes)
        && key == signature
        && offset > 0
        && offset <= duration
        && saved
            .iter()
            .all(|v| serde_json::from_value::<Segment>(v.clone()).is_ok())
    {
        cancel.reuse();
        at = offset;
        cues = saved;
        cancel.set_progress(at as f64 / duration as f64);
    }
    while at < duration {
        let end = split_at(at, duration, &quiet);
        run(
            ff().args([
                "-ss",
                &(at as f64 / 1000.).to_string(),
                "-t",
                &((end - at) as f64 / 1000.).to_string(),
                "-i",
            ])
            .arg(&source)
            .args([
                "-map",
                "0:a:0",
                "-vn",
                "-af",
                "aresample=16000:async=1:first_pts=0",
                "-ar",
                "16000",
                "-ac",
                "1",
                "-c:a",
                "pcm_s16le",
            ])
            .arg(&wav),
            cancel,
        )?;
        run(&mut cli, cancel).context("local whisper-cli failed")?;
        merge_chunk(
            &mut cues,
            serde_json::from_slice(&fs::read(&words)?)?,
            at,
            end,
        );
        fs::remove_file(&wav)?;
        fs::remove_file(&words)?;
        at = end;
        write(
            &checkpoint,
            &serde_json::to_vec(&(&signature, at, &cues))?,
            true,
        )?;
        cancel.set_progress(at as f64 / duration as f64);
    }
    cancel.checkpoint()?;
    ensure!(
        fingerprint(&source)? == hash,
        "source changed while transcribing"
    );
    // Only suggest cuts backed by an actual quiet interval outside the cue.
    for cue in &mut cues {
        let a = cue["offsets"]["from"].as_i64().unwrap();
        let b = cue["offsets"]["to"].as_i64().unwrap();
        let mut left = None;
        let mut right = None;
        for [x, y] in &quiet {
            let lo = (x * 1000.).round() as i64 + 50;
            let hi = (y * 1000.).round() as i64 - 50;
            if lo <= hi && lo <= a && hi >= a - 450 {
                left = Some(hi.min(a));
            }
            if lo <= hi && hi >= b && lo <= b + 450 {
                right = Some(lo.max(b));
                break;
            }
        }
        cue["quiet_cuts_ms"] = json!([left, right]);
    }
    let result = json!({"word_index":2,"fingerprint":hash,"original":m.fingerprint,"language":language,"engine":"whisper.cpp","model_hash":model_hash,"transcription":cues});
    write(&dest, &serde_json::to_vec(&result)?, true)?;
    let _ = fs::remove_file(checkpoint);
    Ok(result)
}

#[derive(Clone, Debug, Serialize)]
pub struct Cue {
    pub media: String,
    pub text: String,
    pub from_ms: i64,
    pub to_ms: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub clip: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub track: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub start: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub end: Option<i64>,
    pub partial: bool,
}
impl Cue {
    fn placed(&self, c: &Clip, fps: f64) -> Option<Cue> {
        if c.speed <= 0. {
            return None;
        }
        let seconds = c.len as f64 * c.speed / fps;
        let from = self.from_ms as f64 / 1000. - c.source;
        let to = self.to_ms as f64 / 1000. - c.source;
        if to <= 0. || from >= seconds {
            return None;
        }
        let frame = |v: f64| c.start + (v * fps / c.speed).round().clamp(0., c.len as f64) as i64;
        let start = frame(from);
        let end = frame(to);
        if end <= start {
            return None;
        }
        Some(Cue {
            start: Some(start),
            end: Some(end),
            track: Some(c.track.clone()),
            clip: Some(c.id.clone()),
            partial: from < -0.0005 || to > seconds + 0.0005,
            ..self.clone()
        })
    }
    pub fn caption(&self, track: &str, height: u32) -> Result<Value> {
        let start = self.start.context("caption requires a timeline clip")?;
        let end = self.end.context("missing cue end")?;
        ensure!(!self.partial, "review trimmed speech before captioning");
        Ok(
            json!({"op":"place","value":{"track":track,"text":self.text,"start":start,"len":end-start,
            "background":"101218C0","params":{"size":height as f64*0.037,"y":0.37,"outline":1.0}}}),
        )
    }
}

pub fn captions<'a>(
    p: &Project,
    track: &str,
    cues: impl IntoIterator<Item = &'a Cue>,
) -> Result<Vec<Value>> {
    let mut taken: Vec<_> = p
        .clips
        .iter()
        .filter(|c| c.track == track && !c.disabled)
        .map(|c| (c.start, c.end()))
        .collect();
    let mut ops = vec![];
    for cue in cues.into_iter().filter(|c| !c.partial) {
        ops.push(cue.caption(track, p.settings.height)?);
        taken.push((cue.start.unwrap(), cue.end.unwrap()));
    }
    taken.sort_unstable();
    if let Some(pair) = taken.windows(2).find(|w| w[0].1 > w[1].0) {
        anyhow::bail!(
            "Overlapping titles on {track} at frame {}. Narrow the search or choose a free title track.",
            pair[1].0
        )
    }
    Ok(ops)
}

pub fn read_cues(s: &Store, m: &Media) -> Result<Vec<Cue>> {
    let path = cache(s, m).join("transcript.json");
    let data = fs::read(path)?;
    #[derive(Deserialize)]
    struct Doc {
        fingerprint: String,
        original: Option<String>,
        transcription: Vec<Segment>,
    }
    let doc: Doc = serde_json::from_slice(&data)?;
    ensure!(
        doc.original.as_ref().is_none_or(|v| v == &m.fingerprint),
        "stale transcript for {}",
        m.name
    );
    if doc.original.is_none() && doc.fingerprint != m.fingerprint {
        ensure!(
            fingerprint(&s.resolve(&m.proxy))? == doc.fingerprint,
            "stale transcript for {}",
            m.name
        )
    }
    Ok(doc
        .transcription
        .into_iter()
        .filter_map(|seg| {
            let from = seg.offsets.from.max(0);
            let to = seg.offsets.to.min((m.duration * 1000.).ceil() as i64);
            if from >= to || seg.text.trim().is_empty() {
                return None;
            }
            Some(Cue {
                media: m.id.clone(),
                from_ms: from,
                to_ms: to,
                text: seg.text.trim().into(),
                clip: None,
                track: None,
                start: None,
                end: None,
                partial: false,
            })
        })
        .collect())
}

#[derive(Default)]
pub struct Search {
    pub cues: Vec<Cue>,
    pub missing: Vec<String>,
    pub invalid: Vec<String>,
    pub reverse: Vec<String>,
    pub unknown: Vec<[i64; 2]>,
}
fn audible(p: &Project, track: &str) -> HashSet<String> {
    let solo = p.tracks.iter().any(|t| t.kind == "audio" && t.solo);
    p.tracks
        .iter()
        .filter(|t| {
            t.kind == "audio" && !t.mute && (!solo || t.solo) && (track.is_empty() || t.id == track)
        })
        .map(|t| t.id.clone())
        .collect()
}
pub fn search(s: &Store, p: &Project, timeline: bool, track: &str, id: &str) -> Result<Search> {
    search_in(s, p, timeline, track, id, Default::default())
}
fn search_in(
    s: &Store,
    p: &Project,
    timeline: bool,
    track: &str,
    id: &str,
    bin: crate::editorial::BinFilter<'_>,
) -> Result<Search> {
    if !track.is_empty() {
        ensure!(
            timeline && p.track(track)?.kind == "audio",
            "select an audio track in timeline scope"
        )
    }
    if !id.is_empty() {
        p.asset(id)?;
    }
    let active = audible(p, track);
    let mut placements: HashMap<&str, Vec<&Clip>> = HashMap::new();
    if timeline {
        for c in &p.clips {
            if !c.disabled && active.contains(&c.track) && c.speed != 0. {
                placements.entry(&c.media).or_default().push(c)
            }
        }
    }
    let mut result = Search::default();
    for m in p.chronology()? {
        if !bin.matches(m) || !m.audio || !id.is_empty() && m.id != id {
            continue;
        }
        let clips = placements.get(m.id.as_str());
        if timeline && clips.is_none() {
            continue;
        }
        let Ok(cues) = read_cues(s, m) else {
            if cache(s, m).join("transcript.json").exists() {
                result.invalid.push(m.id.clone())
            } else {
                result.missing.push(m.id.clone())
            }
            if let Some(clips) = clips {
                result
                    .unknown
                    .extend(clips.iter().map(|c| [c.start, c.end()]))
            }
            continue;
        };
        if let Some(clips) = clips {
            for c in clips {
                if c.speed < 0. {
                    result.reverse.push(c.id.clone());
                    result.unknown.push([c.start, c.end()]);
                    continue;
                }
                result
                    .cues
                    .extend(cues.iter().filter_map(|cue| cue.placed(c, p.settings.fps)));
            }
        } else {
            result.cues.extend(cues)
        }
    }
    if timeline {
        result.cues.sort_by_key(|v| v.start)
    }
    Ok(result)
}

pub fn gaps(results: &Search, start: i64, end: i64, min: i64) -> Vec<[i64; 2]> {
    let mut covered = results.unknown.clone();
    covered.extend(results.cues.iter().filter_map(|v| Some([v.start?, v.end?])));
    covered.sort_unstable();
    let mut cursor = start;
    let mut gaps = vec![];
    for [left, right] in covered {
        if left >= end {
            break;
        }
        if left - cursor >= min {
            gaps.push([cursor, left])
        }
        cursor = cursor.max(right)
    }
    if end - cursor >= min {
        gaps.push([cursor, end])
    }
    gaps
}
pub fn query(s: &Store, p: &Project, req: &Value) -> Result<Value> {
    let scope = req["scope"].as_str().unwrap_or("timeline");
    ensure!(
        matches!(scope, "source" | "timeline"),
        "scope must be source or timeline"
    );
    let timeline = scope == "timeline";
    let track = req["track"].as_str().unwrap_or("");
    let id = req["id"].as_str().unwrap_or("");
    let text = req["query"].as_str().unwrap_or("").trim().to_lowercase();
    let start = req["start"].as_i64().unwrap_or(0);
    let end = req["end"].as_i64().unwrap_or(p.end());
    ensure!(
        start >= 0 && end >= start && end <= 1_000_000_000,
        "invalid frame range"
    );
    ensure!(
        timeline || req.get("start").is_none() && req.get("end").is_none(),
        "source search uses media offsets, not timeline ranges"
    );
    ensure!(
        req.get("bin").is_none() || req.get("gap_frames").is_none(),
        "omit bin when checking timeline gaps"
    );
    let result = search_in(
        s,
        p,
        timeline,
        track,
        id,
        crate::editorial::BinFilter::new(req)?,
    )?;
    let offset = req["offset"].as_u64().unwrap_or(0) as usize;
    let limit = req["limit"].as_u64().unwrap_or(40).min(500) as usize;
    let matches: Vec<_> = result
        .cues
        .iter()
        .filter(|v| {
            (!timeline || v.start.unwrap() < end && v.end.unwrap() > start)
                && (text.is_empty() || v.text.to_lowercase().contains(&text))
        })
        .collect();
    let page: Vec<_> = matches.iter().skip(offset).take(limit).collect();
    if req["format"] == "compact" {
        ensure!(
            req.get("caption_track").is_none() && req.get("gap_frames").is_none(),
            "use full dialogue for captions or gaps"
        );
        return crate::editorial::rows(
            req,
            &["ref", "from_ms", "to_ms", "text"],
            page.iter().map(|c| {
                let mut v = json!(c);
                v["ref"] = crate::editorial::short(p, &c.media);
                v["bin"] = json!(p.asset(&c.media).ok().map(|m| &m.bin));
                v["start"] = json!(c.start);
                v["end"] = json!(c.end);
                v["clip"] = json!(c.clip);
                v["track"] = json!(c.track);
                v
            }),
        );
    }
    let mut out = json!({"revision":p.revision,"total":matches.len(),"cues":page,"missing":result.missing,"invalid":result.invalid,"reversed_clips":result.reverse});
    if let Some(min) = req.get("gap_frames") {
        let min = min.as_i64().context("gap_frames must be an integer")?;
        ensure!(
            timeline && min > 0,
            "gaps require timeline scope and a positive threshold"
        );
        out["gaps"] = json!(gaps(&result, start, end, min));
    }
    if let Some(target) = req.get("caption_track") {
        let target = target
            .as_str()
            .context("caption_track must be a track id")?;
        ensure!(
            timeline && p.track(target)?.kind == "title",
            "captions require timeline scope and a title track"
        );
        let ops = captions(p, target, page.into_iter().copied())?;
        p.apply(&ops)?;
        out["ops"] = json!(ops);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn long_audio_uses_silence_and_offsets_each_chunk() {
        let boundary = split_at(0, 660000, &[[275., 280.], [294., 296.], [300., 302.]]);
        assert_eq!(boundary, 295000);
        assert_eq!(split_at(boundary, 660000, &[]), 595000);
        assert_eq!(split_at(595000, 660000, &[]), 660000);
        let mut cues = Vec::new();
        let chunk = serde_json::from_value(json!({"transcription":[
          {"offsets":{"from":-50,"to":1000},"text":"  first "},
          {"offsets":{"from":299000,"to":300500},"text":" last"},
          {"offsets":{"from":300001,"to":300500},"text":" outside"}
        ]}))
        .unwrap();
        merge_chunk(&mut cues, chunk, boundary, 595000);
        assert_eq!(cues.len(), 2);
        assert_eq!(cues[0]["timestamps"]["from"], "00:04:55,000");
        assert_eq!(cues[1]["timestamps"]["to"], "00:09:55,000");
    }
}
