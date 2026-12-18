//! Source-time estimates only. A weak or irregular pulse has no beat grid.
use crate::{
    media::*,
    model::Media,
    speech,
    store::{Store, write},
};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::fs;
pub fn activity(motion: &[usize], duration: f64) -> Value {
    let mut spans: Vec<(f64, f64, &str)> = vec![];
    for (i, block) in motion.chunks(6).enumerate() {
        let label = if block.iter().any(|&v| v > 38) {
            "large_change"
        } else if block.iter().filter(|&&v| v >= 5).count() * 2 >= block.len() {
            "sustained_motion"
        } else {
            "low_motion"
        };
        let start = i as f64 * 3.;
        let end = ((i + 1) as f64 * 3.).min(duration);
        if start >= end {
            break;
        }
        if let Some(prev) = spans.last_mut()
            && prev.2 == label
        {
            prev.1 = end
        } else {
            spans.push((start, end, label))
        }
    }
    if let Some(last) = spans.last_mut() {
        last.1 = duration
    }
    json!(spans)
}
pub fn music(detail: &[u8], energy: &[f64]) -> Value {
    let changes = energy
        .windows(6)
        .enumerate()
        .filter_map(|(i, a)| {
            let delta = (a[3..].iter().sum::<f64>() - a[..3].iter().sum::<f64>()) / 3.;
            (delta.abs() > 6.).then_some((i + 3, delta))
        })
        .fold(Vec::new(), |mut out: Vec<(usize, f64)>, x| {
            if let Some(last) = out.last_mut()
                && x.0 - last.0 < 4
            {
                if last.1.abs() < x.1.abs() {
                    *last = x;
                }
            } else {
                out.push(x)
            }
            out
        });
    let mut result = json!({"energy_changes":changes});
    if energy.len() < 10 {
        return result;
    }
    let mut avg = 0.;
    let onset = detail
        .chunks(8)
        .map(|chunk| {
            let peak = (*chunk.iter().max().unwrap() as f64 + 1.).ln();
            let strength = (peak - avg).max(0.);
            avg = 0.8 * avg + 0.2 * peak;
            strength
        })
        .collect::<Vec<_>>();
    let power = onset.iter().map(|a| a * a).sum::<f64>();
    if power < 1. {
        return result;
    }
    let score = |lag: usize| {
        onset
            .iter()
            .zip(&onset[lag..])
            .map(|(a, b)| a * b)
            .sum::<f64>()
            / power
    };
    let (lag, confidence) = (60..=200)
        .map(|n| (n, score(n)))
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .unwrap();
    if confidence < 0.32 {
        return result;
    }
    let phase = (0..lag)
        .map(|n| (n, onset.iter().skip(n).step_by(lag).sum::<f64>()))
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .unwrap()
        .0;
    let mut beats = vec![];
    let mut pos = phase;
    let mut strong = 0;
    while pos < onset.len() {
        let a = pos.saturating_sub(7);
        let b = (pos + 8).min(onset.len());
        let hit = (a..b)
            .max_by(|&i, &j| onset[i].total_cmp(&onset[j]))
            .unwrap();
        let actual = if onset[hit] > 0.24 {
            strong += 1;
            hit
        } else {
            pos
        };
        beats.push(actual as f64 / 200.);
        pos = actual + lag;
    }
    if strong * 3 >= beats.len() * 2 {
        result["beats"] = json!(beats);
        result["bpm"] = json!(12000. / lag as f64);
        result["periodicity"] = json!(confidence);
    }
    result
}

// Keep R128 analysis at the source rate, separate from the 8 kHz waveform.
pub fn audio(s: &Store, m: &Media, req: &Value, cancel: &Cancel) -> Result<Value> {
    ensure!(m.audio, "audio stream required");
    let source = s.locate(m, true)?;
    let hash = fingerprint(&source)?;
    let dir = cache(s, m);
    fs::create_dir_all(&dir)?;
    let file = dir.join("loudness.json");
    let mut data: Value = if let Ok(bytes) = fs::read(&file)
        && let Ok(v) = serde_json::from_slice::<Value>(&bytes)
        && v["fingerprint"] == hash
    {
        v
    } else {
        let tmp = tempfile::tempdir_in(&dir)?;
        run(
            ff().current_dir(tmp.path()).arg("-i").arg(&source).args([
                "-map",
                "0:a:0",
                "-vn",
                "-af",
                "ebur128=metadata=1,ametadata=print:file=levels.txt",
                "-f",
                "null",
                "-",
            ]),
            cancel,
        )?;
        let text = fs::read_to_string(tmp.path().join("levels.txt"))?;
        let values = |k: &str| {
            text.lines()
                .filter_map(|line| line.strip_prefix(k)?.parse::<f64>().ok())
                .collect::<Vec<_>>()
        };
        let mut short = values("lavfi.r128.S=");
        let integrated = values("lavfi.r128.I=");
        let last = integrated
            .last()
            .copied()
            .filter(|x| x.is_finite() && *x > -70.);
        let series = short
            .drain(..)
            .enumerate()
            .filter(|(i, _)| i % 10 == 9 && *i >= 29)
            .map(|(i, v)| ((i + 1) / 10, v))
            .collect::<Vec<_>>();
        let data = json!({"fingerprint":hash,"integrated_lufs":last,"short_term_lufs":series,"proxy":source==s.resolve(&m.proxy)});
        write(&file, &serde_json::to_vec(&data)?, true)?;
        data
    };
    let index = analyze(s, m, cancel)?;
    data["peak_dbfs"] = index["peak_dbfs"].clone();
    data["noise_floor_dbfs"] = index["inferred"]["noise_floor_dbfs"].clone();
    let cues = speech::read_cues(s, m).ok();
    data["transcribed"] = json!(cues.is_some());
    let mut intervals: Vec<(usize, usize, &str)> = vec![];
    for (i, level) in index["inferred"]["energy_dbfs_1hz"]
        .as_array()
        .context("missing energy")?
        .iter()
        .enumerate()
    {
        let ms = i as i64 * 1000;
        let kind = if cues
            .iter()
            .flatten()
            .any(|c| c.from_ms < ms + 1000 && c.to_ms > ms)
        {
            "transcribed_speech"
        } else if level.as_f64().unwrap_or(0.) < -50. {
            "quiet"
        } else {
            "unclassified"
        };
        if let Some(last) = intervals.last_mut()
            && last.2 == kind
        {
            last.1 = i + 1
        } else {
            intervals.push((i, i + 1, kind))
        }
    }
    data["intervals"] = json!(intervals);
    if let Some(ptr) = req["pointer"].as_str() {
        let a = data
            .pointer(ptr)
            .and_then(Value::as_array)
            .context("array pointer required")?;
        return Ok(json!(
            a.iter()
                .skip(req["offset"].as_u64().unwrap_or(0) as usize)
                .take(req["limit"].as_u64().unwrap_or(100) as usize)
                .collect::<Vec<_>>()
        ));
    }
    for key in ["intervals", "short_term_lufs"] {
        data.as_object_mut().unwrap().remove(key);
    }
    Ok(data)
}
