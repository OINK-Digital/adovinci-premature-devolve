//! Measurements of the edited signal before delivery encoding.
use crate::{media::Cancel, model::Project, render::*, store::Store};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};

#[derive(Default)]
struct Levels {
    peak: f64,
    power: f64,
    count: u64,
    overs: u64,
    first_over: Option<u64>,
    peak_sample: u64,
}

impl Levels {
    fn add(&mut self, x: f64) {
        if x.abs() > self.peak {
            self.peak = x.abs();
            self.peak_sample = self.count;
        }
        if x.abs() >= 1. {
            self.overs += 1;
            self.first_over.get_or_insert(self.count);
        }
        self.power += x * x;
        self.count += 1;
    }
    fn report(&self, o: &Output, fps: f64) -> Value {
        let frame = |sample: u64| {
            (o.start + (sample as f64 * fps / o.rate as f64).floor() as i64).min(o.end - 1)
        };
        let db = |level: f64| (level > 0.).then(|| 20. * level.log10());
        json!({"peak_dbfs":db(self.peak),"rms_dbfs":db((self.power/self.count.max(1) as f64).sqrt()),
            "peak_frame":(self.peak>0.).then(||frame(self.peak_sample)),"full_scale_samples":self.overs,
            "first_full_scale_frame":self.first_over.map(frame)})
    }
}
pub(crate) fn picture(frame: i64, size: [usize; 2], bytes: &[u8]) -> Value {
    let mut saturation = [0u64; 256];
    let mut hist = [0u64; 256];
    let mut rgb = [0u64; 3];
    let mut luma = 0u64;
    let count = (bytes.len() / 3) as u64;
    for pixel in bytes.chunks_exact(3) {
        let high = *pixel.iter().max().unwrap() as usize;
        let low = *pixel.iter().min().unwrap() as usize;
        saturation[(high - low) * 255 / high.max(1)] += 1;
        for i in 0..3 {
            rgb[i] += pixel[i] as u64;
        }
        let y =
            (2126 * pixel[0] as usize + 7152 * pixel[1] as usize + 722 * pixel[2] as usize + 5000)
                / 10000;
        hist[y] += 1;
        luma += y as u64;
    }
    let quantile = |hist: &[u64], percent: u64| {
        let mut cumulative = 0;
        hist.iter().position(|v| {
            cumulative += v;
            cumulative * 100 >= count * percent
        })
    };
    let ratio = |n: u64| n as f64 / count as f64;
    json!({"frame":frame,"size":size,"mean_rgb":rgb.map(ratio),"mean_luma":ratio(luma),
    "luma_percentiles_5_50_95":[quantile(&hist,5),quantile(&hist,50),quantile(&hist,95)],
    "saturation_5_50_95":[quantile(&saturation,5),quantile(&saturation,50),quantile(&saturation,95)],
    "near_black":ratio(hist[..=5].iter().sum()),"near_white":ratio(hist[250..].iter().sum())})
}

pub fn measure(
    s: &Store,
    p: &Project,
    options: Output,
    req: &Value,
    cancel: &Cancel,
    mut progress: impl FnMut(f64),
) -> Result<Value> {
    let o = normalize(p, options)?;
    let sound = req
        .get("audio")
        .map(|v| v.as_bool().context("audio must be boolean"))
        .transpose()?
        .unwrap_or(true);
    let frames_to_read: Vec<i64> = req
        .get("frames")
        .map(|v| serde_json::from_value(v.clone()))
        .transpose()?
        .unwrap_or_default();
    ensure!(
        sound || !frames_to_read.is_empty(),
        "request audio or frame numbers"
    );
    ensure!(
        frames_to_read.len() <= 64 && frames_to_read.iter().all(|i| *i >= o.start && *i < o.end),
        "select up to 64 frames inside the requested range"
    );
    let width = req
        .get("sample_width")
        .map(|v| v.as_u64().context("sample_width must be an integer"))
        .transpose()?
        .unwrap_or(320);
    ensure!(
        (16..=1280).contains(&width) && width % 2 == 0,
        "sample_width must be even, 16 to 1280"
    );
    let mut result = json!({"revision":p.revision,"start":o.start,"end":o.end,"fps":p.settings.fps,"preview":o.preview,"id":req.get("id")});
    let audio_share = if !sound {
        0.
    } else if frames_to_read.is_empty() {
        1.
    } else {
        0.75
    };
    if sound {
        preflight(s, p, &o, "wav")?;
        let mut channels = [Levels::default(), Levels::default()];
        let audit = req["audit_signal"] == true;
        let mut edges = std::collections::BTreeSet::new();
        if audit {
            for c in p.clips.iter().filter(|c| {
                !c.disabled
                    && p.track(&c.track)
                        .is_ok_and(|t| t.kind == "audio" && !t.mute)
            }) {
                for f in [c.start, c.end()] {
                    if f > o.start && f < o.end {
                        edges.insert(sample_span(o.start, f, p.settings.fps, o.rate as f64) as u64);
                    }
                }
            }
        }
        let mut previous = [0f64; 2];
        let mut quiet = 0u64;
        let mut signal = vec![];
        let frame_of =
            |sample: u64| o.start + (sample as f64 * p.settings.fps / o.rate as f64).round() as i64;
        let mut at = o.start;
        while at < o.end {
            cancel.checkpoint()?;
            let end = next_boundary(p, &o, at, true);
            let raw = mix_samples(
                s,
                p,
                &Output {
                    start: at,
                    end,
                    ..o.clone()
                },
                cancel,
            )?;
            for (i, bytes) in raw.chunks_exact(4).enumerate() {
                let sample = f32::from_le_bytes(bytes.try_into().unwrap());
                ensure!(sample.is_finite(), "invalid signal at frame {at}");
                if audit {
                    let ch = i % 2;
                    let n = channels[ch].count;
                    if (sample as f64 - previous[ch]).abs() > 0.35 && edges.contains(&n) {
                        signal.push(json!({"code":"sample_jump","frame":frame_of(n),"channel":ch}));
                    }
                    previous[ch] = sample as f64;
                    if ch == 1 {
                        if previous[0].abs().max(previous[1].abs()) < 0.001 {
                            quiet += 1
                        } else {
                            if quiet >= o.rate as u64 {
                                signal.push(json!({"code":"quiet_mix","frame":frame_of(n-quiet),"end":frame_of(n)}));
                            }
                            quiet = 0;
                        }
                    }
                }
                channels[i % 2].add(sample as f64);
            }
            at = end;
            progress(audio_share * (at - o.start) as f64 / (o.end - o.start) as f64);
        }
        if audit {
            if quiet >= o.rate as u64 {
                signal.push(json!({"code":"quiet_mix","frame":frame_of(channels[0].count-quiet),"end":o.end}));
            }
            result["signal"] = json!(signal);
        }
        result["audio"] = json!({"sample_rate":o.rate,"samples_per_channel":channels[0].count,
            "left":channels[0].report(&o,p.settings.fps),"right":channels[1].report(&o,p.settings.fps)});
    }
    let mut images = vec![];
    for &frame in &frames_to_read {
        cancel.checkpoint()?;
        preflight(
            s,
            p,
            &Output {
                start: frame,
                end: frame + 1,
                ..o.clone()
            },
            "png",
        )?;
        let data = frames(s, p, frame, 1, width as u32, o.preview, false, cancel)?;
        images.push(picture(frame, data.size, &data.rgb));
        progress(
            audio_share + (1. - audio_share) * images.len() as f64 / frames_to_read.len() as f64,
        );
    }
    result["frames"] = json!(images);
    Ok(result)
}
