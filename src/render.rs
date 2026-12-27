use crate::{media::*, model::*, store::*};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{fs, path::Path, process::Command};
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Output {
    pub start: i64,
    pub end: i64,
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    pub preview: bool,
    pub codec: String,
    pub crf: u32,
    pub mbps: f64,
    pub max_mbps: f64,
    pub cbr: bool,
    pub kbps: u32,
    pub rate: u32,
    pub hw_decode: bool,
    pub native_video: bool,
}
impl Default for Output {
    fn default() -> Self {
        Self {
            start: 0,
            end: 0,
            width: 0,
            height: 0,
            fps: 0.,
            preview: false,
            codec: "libx264".into(),
            crf: 18,
            mbps: 0.,
            max_mbps: 0.,
            cbr: false,
            kbps: 256,
            rate: 48000,
            hw_decode: false,
            native_video: false,
        }
    }
}
fn expr(c: &Clip, key: &str, default: f64, offset: i64, fps: f64, var: &str) -> String {
    envelope(c.keys.get(key), c.at(key, 0., default), offset, fps, var)
}
fn envelope(keys: Option<&Vec<Key>>, base: f64, offset: i64, fps: f64, var: &str) -> String {
    let Some(keys) = keys.filter(|keys| !keys.is_empty()) else {
        return base.to_string();
    };
    let x = format!("({var}*{fps}+({offset}))");
    let mut v = keys.last().unwrap().value.to_string();
    for pair in keys.windows(2).rev() {
        let (a, b) = (&pair[0], &pair[1]);
        let t = format!("clip(({x}-({}))/{},0,1)", a.frame, b.frame - a.frame);
        let w = match a.ease.as_str() {
            "smooth" => format!("({t}*{t}*(3-2*{t}))"),
            "in" => format!("({t}*{t})"),
            "out" => format!("({t}*(2-{t}))"),
            "hold" => "0".into(),
            _ => t,
        };
        v = format!(
            "if(lt({x},{}),{}+({})*{w},{v})",
            b.frame,
            a.value,
            b.value - a.value
        )
    }
    v
}
fn color(s: &str) -> Result<&str> {
    ensure!(
        [6, 8].contains(&s.len()) && s.bytes().all(|c| c.is_ascii_hexdigit()),
        "expected RGB or RGBA hex"
    );
    Ok(s)
}
fn commands(
    dir: &Path,
    name: &str,
    len: i64,
    fps: f64,
    mut vals: impl FnMut(i64) -> Vec<(&'static str, f64)>,
) -> Result<String> {
    schedule(dir, name, len, fps, |i| {
        vals(i)
            .into_iter()
            .map(|(k, v)| (k.to_string(), format!("{v:.10}")))
            .collect()
    })
}

fn schedule(
    dir: &Path,
    name: &str,
    len: i64,
    fps: f64,
    mut values: impl FnMut(i64) -> Vec<(String, String)>,
) -> Result<String> {
    // Filter instances are initialized at the local start. Only send changes.
    let mut previous: Map<String> = values(0).into_iter().collect();
    let mut data = String::new();
    for i in 1..len {
        let mut changes = vec![];
        for (k, v) in values(i) {
            if previous.get(&k) != Some(&v) {
                changes.push(format!("{name} {k} '{v}'"));
                previous.insert(k, v);
            }
        }
        if !changes.is_empty() {
            data.push_str(&format!(
                "{:.9} {};\n",
                (i as f64 - 0.1) / fps,
                changes.join(",")
            ))
        }
    }
    if data.is_empty() {
        return Ok(String::new());
    }
    let file = format!("{name}.cmd");
    fs::write(dir.join(&file), data)?;
    let command = if name.starts_with("equalizer@") {
        "asendcmd"
    } else {
        "sendcmd"
    };
    Ok(format!(",{command}=f={file}"))
}
fn effects(
    dir: &Path,
    s: &Store,
    c: &Clip,
    n: usize,
    offset: i64,
    len: i64,
    fps: f64,
) -> Result<String> {
    let mut filters = String::new();
    for (i, e) in c.effects.iter().enumerate().filter(|(_, e)| !e.off) {
        let at = |k: &str, d: f64, f: i64| {
            sample(
                e.keys.get(k).map_or(&[], Vec::as_slice),
                (offset + f) as f64,
                *e.params.get(k).unwrap_or(&d),
            )
        };
        let p = |k: &str, d: f64| at(k, d, 0);
        let id = format!("fx{n}_{i}");
        let amount = |d, var| envelope(e.keys.get("amount"), p("amount", d), offset, fps, var);
        match e.kind.as_str() {
            "blur" => {
                if !e.keys.is_empty() {
                    filters += &commands(dir, &format!("gblur@{id}"), len, fps, |f| {
                        vec![("sigma", at("amount", 2., f))]
                    })?
                }
                filters += &format!(",gblur@{id}=sigma={}:planes=7", p("amount", 2.))
            }
            "sharpen" if e.keys.get("amount").is_some_and(|k| k.len() > 1) => {
                // The fixed unsharp filter cannot change strength at runtime. Interpolate
                // between the original and its 5x5 binomial low-pass in frame time.
                let a = amount(1., "T");
                filters += &format!(
                    ",split[base{id}][soft{id}];[soft{id}]unsharp=5:5:-1[low{id}];[base{id}][low{id}]blend=all_expr='A+(A-B)*({a})'"
                );
            }
            "sharpen" => filters += &format!(",unsharp=5:5:{}", p("amount", 1.)),
            "vignette" => filters += &format!(",vignette=angle='{}':eval=frame", amount(0.5, "t")),
            "stabilize" => filters += ",deshake",
            "lut" => {
                let file = format!("{id}.cube");
                fs::copy(s.resolve(&e.file), dir.join(&file))?;
                let a = format!("clip({},0,1)", amount(1., "T"));
                filters += &format!(
                    ",split[base{id}][lut{id}];[lut{id}]lut3d=file={file}[graded{id}];[base{id}][graded{id}]blend=all_expr='A*(1-{a})+B*{a}'"
                )
            }
            "curves" => {
                let name = format!("curves@{id}");
                let channels = |frame| {
                    ["r", "g", "b"]
                        .into_iter()
                        .map(|ch| {
                            let v = |pos| {
                                at(&format!("{ch}{pos}"), pos as f64 / 100., frame).clamp(0., 1.)
                            };
                            (
                                ch.to_string(),
                                format!("0/0 0.25/{} 0.5/{} 0.75/{} 1/1", v(25), v(50), v(75)),
                            )
                        })
                        .collect::<Vec<_>>()
                };
                if !e.keys.is_empty() {
                    filters += &schedule(dir, &name, len, fps, channels)?
                }
                let opts = channels(0)
                    .into_iter()
                    .map(|(k, v)| format!("{k}='{v}'"))
                    .collect::<Vec<_>>()
                    .join(":");
                filters += &format!(",{name}={opts}");
            }
            "grade" => {
                let balance = |f| {
                    let temp = at("temperature", 0., f);
                    let tint = at("tint", 0., f);
                    let lo = at("shadows", 0., f) + at("blacks", 0., f) + at("lift", 0., f);
                    let hi = at("highlights", 0., f) + at("whites", 0., f) + at("gain", 0., f);
                    vec![
                        ("rs", lo + at("rs", 0., f)),
                        ("gs", lo + at("gs", 0., f)),
                        ("bs", lo + at("bs", 0., f)),
                        ("rm", temp + at("rm", 0., f)),
                        ("gm", tint + at("gm", 0., f)),
                        ("bm", -temp + at("bm", 0., f)),
                        ("rh", hi + at("rh", 0., f)),
                        ("gh", hi + at("gh", 0., f)),
                        ("bh", hi + at("bh", 0., f)),
                    ]
                    .into_iter()
                    .map(|(k, v)| (k, v.clamp(-1., 1.)))
                    .collect::<Vec<_>>()
                };
                let eq = |f| {
                    vec![
                        ("brightness", at("brightness", 0., f)),
                        ("contrast", at("contrast", 1., f)),
                        ("gamma", at("gamma", 1., f)),
                        ("saturation", at("saturation", 1., f)),
                    ]
                };
                let opts = |a: Vec<(&str, f64)>| {
                    a.iter()
                        .map(|(k, v)| format!("{k}={v}"))
                        .collect::<Vec<_>>()
                        .join(":")
                };
                // Avoid converting every grade through all five color spaces.
                // An animated filter can start neutral and change later.
                let mut append =
                    |name: &str, initial: Vec<(&str, f64)>, active: bool, schedule: String| {
                        if active || !schedule.is_empty() {
                            filters += &schedule;
                            filters += &format!(",{name}@{id}={}", opts(initial));
                        }
                    };
                let animated = |name: &str, values: &dyn Fn(i64) -> Vec<(&'static str, f64)>| {
                    if e.keys.is_empty() {
                        Ok(String::new())
                    } else {
                        commands(dir, &format!("{name}@{id}"), len, fps, values)
                    }
                };
                let exposure = |f| vec![("exposure", at("exposure", 0., f))];
                let vibrance = |f| vec![("intensity", at("vibrance", 0., f))];
                let hue = |f| vec![("h", at("hue", 0., f))];
                append(
                    "exposure",
                    exposure(0),
                    p("exposure", 0.) != 0.,
                    animated("exposure", &exposure)?,
                );
                append(
                    "colorbalance",
                    balance(0),
                    balance(0).iter().any(|(_, v)| *v != 0.),
                    animated("colorbalance", &balance)?,
                );
                append(
                    "vibrance",
                    vibrance(0),
                    p("vibrance", 0.) != 0.,
                    animated("vibrance", &vibrance)?,
                );
                append(
                    "eq",
                    eq(0),
                    eq(0)
                        .iter()
                        .any(|(key, v)| *v != if *key == "brightness" { 0. } else { 1. }),
                    animated("eq", &eq)?,
                );
                append("hue", hue(0), p("hue", 0.) != 0., animated("hue", &hue)?);
            }
            _ => {}
        }
    }
    Ok(filters)
}
/// Rounding endpoints once makes every partition of a timeline add up to the
/// same sample count, including a seek into a fractional-rate sequence.
pub fn sample_span(start: i64, end: i64, fps: f64, rate: f64) -> i64 {
    let at = |frame: i64| (frame as f64 * rate / fps).round() as i64;
    at(end) - at(start)
}

mod native;
pub use native::native_available;
mod playback;
pub use playback::{monitor_frames, scrub_samples, stream_blocks};

fn graph(
    s: &Store,
    p: &Project,
    o: &Output,
    dir: &Path,
    c: &mut Command,
    mode: &str,
    origin: i64,
) -> Result<Vec<PictureInput>> {
    make_graph(s, p, o, dir, c, mode, origin, None, None)
}

fn make_graph(
    s: &Store,
    p: &Project,
    o: &Output,
    dir: &Path,
    c: &mut Command,
    mode: &str,
    origin: i64,
    monitor: Option<playback::Decode>,
    mut plan: Option<&mut native::Plan>,
) -> Result<Vec<PictureInput>> {
    let mut inputs = Vec::new();
    let fps = p.settings.fps;
    let (w, h) = (o.width, o.height);

    let video = mode != "wav";
    let audio = !matches!(mode, "png" | "video");
    let span = |a, b| sample_span(a, b, fps, o.rate as f64);
    let samples = span(o.start, o.end);
    let mut lines = vec![];
    if video {
        lines.push(format!(
            "color=black:s={w}x{h}:r={fps},trim=end_frame={},format=rgba[v0]",
            o.end - o.start
        ))
    }
    if audio {
        lines.push(format!(
            "anullsrc=r={}:cl=stereo,atrim=end_sample={samples}[a0]",
            o.rate
        ))
    }
    let mut top = 0;
    let mut input = 0;
    let mut aud = vec!["[a0]".to_string()];
    let mut duck = vec![];
    let solo = p.tracks.iter().any(|t| t.kind == "audio" && t.solo);
    for t in &p.tracks {
        let sound = t.kind == "audio";
        if (sound && (!audio || t.mute || solo && !t.solo)) || (!sound && (!video || t.hidden)) {
            continue;
        }
        for (n, x) in
            p.clips.iter().enumerate().filter(|(_, x)| {
                !x.disabled && x.track == t.id && x.start < o.end && x.end() > o.start
            })
        {
            let start = x.start.max(o.start);
            let stop = x.end().min(o.end);
            let offset = start - x.start;
            let clip = x.slice(start, stop, fps);
            let d = clip.len as f64 / fps;
            let delay = (start - o.start) as f64 / fps;
            let exp = |k: &str, default| expr(x, k, default, offset, fps, "t");
            let pos = |k: &str, default| expr(x, k, default, offset - (start - o.start), fps, "t");
            let param = |k: &str, default| x.at(k, offset as f64, default);
            let chain = if sound {
                String::new()
            } else {
                effects(dir, s, x, n, offset, clip.len, fps)?
            };
            if t.kind == "adjustment"
                && chain.is_empty()
                && x.params.is_empty()
                && x.keys.is_empty()
                && x.fade == 0
                && x.fade_out == 0
                && x.blend == "normal"
            {
                continue;
            }
            // A full-frame adjustment over the opaque program composite
            // needs no extra copy, alpha extraction or second overlay.
            if t.kind == "adjustment"
                && start == o.start
                && stop == o.end
                && x.params.is_empty()
                && x.keys.is_empty()
                && x.fade == 0
                && x.fade_out == 0
                && x.blend == "normal"
                && x.effects.iter().all(|e| e.off || e.kind == "grade")
            {
                let next = top + 1;
                lines.push(format!(
                    "[v{top}]format=gbrap16le{chain},format=rgb24,format=rgba[v{next}]"
                ));
                top = next;
                continue;
            }
            let mut f: String;
            let mut crop_aspect = None;
            if sound || t.kind == "video" {
                let m = p.asset(&x.media)?;
                let masked = !sound && !m.matte.is_empty() && param("remove_background", 0.) > 0.5;
                let path = s.locate(m, o.preview)?;
                let proxy = o.preview && !m.proxy.is_empty() && path == s.resolve(&m.proxy);
                let scaler = monitor.and_then(playback::Decode::scaler).filter(|_| {
                    !sound && !m.still && !proxy && !masked && playback::can_scale(m, x, w, h)
                });
                if !sound {
                    inputs.push(PictureInput {
                        decode: match (scaler, monitor) {
                            (Some((backend, _, _)), _) => backend,
                            (_, Some(playback::Decode::Cpu) | None) => "CPU",
                            _ => "Auto",
                        },
                        media: m.id.clone(),
                        start,
                        stop,
                        proxy,
                        still: m.still,
                        path: path.clone(),
                    });
                }
                if sound && x.speed == 0. {
                    continue;
                }
                let length = span(start, stop);
                let speed = x.speed.abs();
                // Follow the same source sample grid at every seek. Give atempo
                // lookahead at internal cuts without reading past the placement.
                let preserve_pitch = param("preserve_pitch", 0.) >= 0.5;
                let tail = if speed == 1. || !preserve_pitch {
                    0
                } else {
                    span(stop, x.end()).min(o.rate as i64 / 4)
                };
                let source_samples = (((length + tail) as f64 * speed).round() as i64).max(1);
                let seek = if sound {
                    let advance = if x.speed < 0. {
                        span(stop, x.end()) - tail
                    } else {
                        span(x.start, start)
                    };
                    x.source + (advance as f64 * speed).round() / o.rate as f64
                } else {
                    clip.source
                };
                if m.still {
                    c.args(["-loop", "1", "-framerate", &fps.to_string()]);
                } else {
                    if mode == "video" && !o.hw_decode {
                        c.args(["-threads:v", "4"]);
                    }
                    if let Some((backend, _, _)) = scaler {
                        let surface = if backend == "videotoolbox" {
                            "videotoolbox_vld"
                        } else {
                            backend
                        };
                        c.args(["-hwaccel", backend, "-hwaccel_output_format", surface]);
                    } else if !sound && monitor.is_some() {
                        if monitor != Some(playback::Decode::Cpu) {
                            c.args(["-hwaccel", "auto"]);
                        }
                        c.args(["-threads:v", "4"]);
                    } else if o.hw_decode && !sound {
                        c.args(["-hwaccel", "auto"]);
                    }
                    c.args(["-ss", &seek.to_string()]);
                }
                let take = if sound {
                    source_samples as f64 / o.rate as f64 + 0.05
                } else if m.still {
                    d
                } else if x.speed == 0. {
                    0.5
                } else if x.speed > 0. {
                    // Input seeking can land between two source frames. Keep
                    // decoder lookahead, then trim on the timeline frame grid.
                    d * speed + 2. / m.fps.max(1.)
                } else {
                    d * speed
                };
                if let Some(native) = plan.as_deref_mut() {
                    native.times.push((seek, take));
                }
                c.args(["-t", &take.to_string(), "-i"]).arg(path);
                let idx = input;
                input += 1;
                if sound {
                    f = format!(
                        "[{idx}:a:0]aresample={}:async=1:first_pts=0,aformat=sample_fmts=fltp:channel_layouts=stereo,atrim=end_sample={source_samples},asetpts=N/SR/TB",
                        o.rate
                    );
                    if x.speed < 0. {
                        f += ",areverse"
                    }
                    if speed != 1. && !preserve_pitch {
                        // Varispeed keeps transients at their source positions. WSOLA
                        // can move attacks while matching waveforms, especially in silence.
                        let shifted = (speed * o.rate as f64).round().max(1.) as u32;
                        f += &format!(",asetrate={shifted},aresample={},asetpts=N/SR/TB", o.rate);
                    } else if speed != 1. {
                        let mut speed = x.speed.abs();
                        while speed < 0.5 {
                            f += ",atempo=0.5";
                            speed *= 2.
                        }
                        while speed > 2. {
                            f += ",atempo=2";
                            speed /= 2.
                        }
                        if speed != 1. {
                            f += &format!(",atempo={speed}")
                        }
                    }
                    if x.keys.contains_key("pan") {
                        let pan = exp("pan", 0.);
                        f += &format!(
                            ",aeval=exprs='val(0)*clip(1-({pan})-({}),0,1)|val(1)*clip(1+({pan})+({}),0,1)':channel_layout=stereo",
                            t.pan, t.pan
                        );
                    } else {
                        let pan = (t.pan + param("pan", 0.)).clamp(-1., 1.);
                        f += &format!(
                            ",pan=stereo|c0={}*c0|c1={}*c1",
                            (1. - pan).min(1.),
                            (1. + pan).min(1.)
                        );
                    }
                    f += &format!(
                        ",volume='pow(10,(({})+({}))/20)':eval=frame",
                        exp("gain", 0.),
                        t.gain
                    );
                    for (i, e) in x.effects.iter().enumerate().filter(|(_, e)| !e.off) {
                        match e.kind.as_str() {
                            "eq" => {
                                let name = format!("equalizer@audio{n}_{i}");
                                let values = |frame: i64| {
                                    let at = |key: &str, d: f64| {
                                        sample(
                                            e.keys.get(key).map_or(&[], Vec::as_slice),
                                            (offset + frame) as f64,
                                            *e.params.get(key).unwrap_or(&d),
                                        )
                                    };
                                    vec![
                                        (
                                            "frequency",
                                            at("hz", 1000.).clamp(1., o.rate as f64 / 2. - 1.),
                                        ),
                                        ("gain", at("amount", 0.)),
                                    ]
                                };
                                if !e.keys.is_empty() {
                                    f += &commands(dir, &name, clip.len, fps, values)?;
                                }
                                let init = values(0);
                                f += &format!(
                                    ",{name}=f={}:width_type=o:w=1:g={}",
                                    init[0].1, init[1].1
                                );
                            }
                            "compress" => f += ",acompressor=threshold=0.125:ratio=4",
                            "limit" => f += ",alimiter=limit=0.95:latency=1",
                            "normalize" => f += ",dynaudnorm=f=150:g=5",
                            _ => {}
                        }
                    }
                    if x.fade > 0 {
                        f += &format!(
                            ",volume='clip((t*{fps}+{offset})/{},0,1)':eval=frame",
                            x.fade
                        )
                    }
                    if x.fade_out > 0 {
                        f += &format!(
                            ",volume='clip(({}-t*{fps}-{offset})/{},0,1)':eval=frame",
                            x.len, x.fade_out
                        )
                    }
                    f += &format!(
                        ",atrim=end_sample={length},asetpts=N/SR/TB,adelay={}S:all=1[a{idx}x]",
                        span(o.start, start)
                    );
                    lines.push(f);
                    if x.effects.iter().any(|e| e.kind == "duck" && !e.off) {
                        duck.push(format!("[a{idx}x]"))
                    } else {
                        aud.push(format!("[a{idx}x]"))
                    }
                    continue;
                }
                f = format!("[{idx}:v:0]setpts=PTS-STARTPTS");
                if let Some((_, filter, options)) = scaler {
                    let format = if m.metadata["streams"]
                        .as_array()
                        .and_then(|a| a.iter().find(|v| v["codec_type"] == "video"))
                        .is_some_and(|v| v["pix_fmt"] == "yuv420p10le")
                    {
                        "p010le"
                    } else {
                        "nv12"
                    };
                    f += &format!(",{filter}=w={w}:h={h}{options},hwdownload,format={format}");
                }
                if masked {
                    // Merge before retiming and crop so both streams follow the same edit.
                    // Travel projects only have a scaled proxy. Restore the mask's pixel grid.
                    if proxy {
                        f += &format!(",scale={}:{},setsar=1", m.width, m.height);
                    }
                    let mask = s.resolve(&m.matte);
                    ensure!(
                        mask.is_file(),
                        "Missing webcam mask. Disable Remove background or regenerate it."
                    );
                    c.args(["-ss", &seek.to_string(), "-t", &take.to_string(), "-i"])
                        .arg(mask);
                    let sigma = param("mask_feather", 0.).clamp(0., 8.);
                    let blur = if sigma > 0. {
                        format!(",gblur=sigma={sigma}")
                    } else {
                        String::new()
                    };
                    let threshold = param("mask_threshold", 0.5).clamp(0.01, 0.99);
                    let softness = param("mask_transition", 1.).clamp(0.01, 1.);
                    let adjust = format!(
                        ",lut=y='if(eq(val,0)+eq(val,255),val,clip((val-{})/{}+127.5,0,255))'",
                        threshold * 255.,
                        softness
                    );
                    let grow = param("mask_expand", 0.).round().clamp(-6., 6.) as i32;
                    let morph = if grow < 0 { ",erosion" } else { ",dilation" }
                        .repeat(grow.unsigned_abs() as usize);
                    f += &format!(
                        ",format=rgba[cam{n}];[{input}:v:0]setpts=PTS-STARTPTS,format=gray{adjust}{morph}{blur}"
                    );
                    input += 1;
                    if !x.paint.is_empty() {
                        ensure!(
                            m.width <= 4096 && m.height <= 4096,
                            "Unsupported webcam dimensions"
                        );
                        let file = dir.join(format!("paint-{n}.png"));
                        crate::recording::raster(&x.paint, m.width, m.height).save(&file)?;
                        c.arg("-i").arg(file);
                        f += &format!(
                            ",format=rgb24[auto{n}];[auto{n}][{input}:v:0]overlay=format=rgb:repeatlast=1,format=gray"
                        );
                        input += 1;
                    }
                    f += &format!("[mask{n}];[cam{n}][mask{n}]alphamerge");
                }
                if x.speed == 0. {
                    f += ",trim=end_frame=1"
                } else if !m.still {
                    if x.speed < 0. {
                        f += ",reverse"
                    }
                    f += &format!(",setpts=PTS/{}", x.speed.abs())
                }
                f += &format!(
                    ",tpad=stop_mode=clone:stop_duration={d},fps={fps},trim=end_frame={},setsar=1",
                    clip.len
                );
                if !m.still && !m.raw {
                    let stream = m.metadata["streams"]
                        .as_array()
                        .and_then(|v| v.iter().find(|v| v["codec_type"] == "video"));
                    if let Some(stream) = stream {
                        if matches!(
                            stream["color_transfer"].as_str(),
                            Some("smpte2084" | "arib-std-b67")
                        ) && stream["color_primaries"] == "bt2020"
                            && stream["color_space"] == "bt2020nc"
                        {
                            f += ",zscale=t=linear:npl=100,format=gbrpf32le,zscale=p=bt709,tonemap=tonemap=mobius:desat=2,zscale=t=bt709:m=bt709:r=limited:dither=error_diffusion,format=yuv444p10le";
                        }
                    }
                }
                if m.spherical {
                    let values = |i: i64| {
                        let a = |k, d| x.at(k, (offset + i) as f64, d);
                        let hf = (a("fov", 90.) / a("zoom", 1.).max(0.1)).clamp(1., 179.);
                        let vf = 2.
                            * ((hf.to_radians() / 2.).tan() * h as f64 / w as f64)
                                .atan()
                                .to_degrees();
                        vec![
                            ("yaw", (a("yaw", 0.) + 180.).rem_euclid(360.) - 180.),
                            ("pitch", a("pitch", 0.)),
                            ("roll", a("roll", 0.)),
                            ("h_fov", hf),
                            ("v_fov", vf),
                        ]
                    };
                    let projection = |kind: &str| -> Result<String> {
                        let name = format!("v360@cam{n}_{kind}");
                        let mut chain = String::new();
                        if ["yaw", "pitch", "roll", "fov", "zoom"]
                            .iter()
                            .any(|k| x.keys.contains_key(*k))
                        {
                            chain += &commands(dir, &name, clip.len, fps, values)?;
                        }
                        // Camera keys are absolute angles. Don't accumulate rotations on each command.
                        chain += &format!(",{name}=input=e:output={kind}:w={w}:h={h}:reset_rot=1");
                        for (k, v) in values(0) {
                            chain += &format!(":{k}={v}")
                        }
                        Ok(chain)
                    };
                    if x.keys.get("perspective").is_some_and(|keys| keys.len() > 1) {
                        let flat = projection("flat")?;
                        let stereo = projection("sg")?;
                        let switch = expr(x, "perspective", 0., offset, fps, "T");
                        f += &format!(
                            ",split[rect{n}][sphere{n}];[rect{n}]null{flat}[flat{n}];[sphere{n}]null{stereo}[sg{n}];[flat{n}][sg{n}]blend=all_expr='if(gt({switch},0),B,A)'"
                        );
                    } else {
                        f += &projection(if param("perspective", 0.) > 0. {
                            "sg"
                        } else {
                            "flat"
                        })?
                    }
                }
                let pixel_format =
                    if chain.is_empty() && matches!(mode, "both" | "png") && o.preview {
                        "rgba"
                    } else {
                        "gbrap16le"
                    };
                let margins = ["left", "right", "top", "bottom"];
                if margins
                    .iter()
                    .any(|k| x.keys.get(*k).is_some_and(|keys| keys.len() > 1))
                {
                    // A changing crop filter can deadlock the scaler on Windows. Map the
                    // source rectangle onto a constant frame and fit after grading.
                    let [l, r, u, b] = margins
                        .map(|k| format!("clip({},0,0.49)", expr(x, k, 0., offset, 1., "in")));
                    f += &format!(
                        ",perspective=x0='W*{l}':y0='H*{u}':x1='W*(1-{r})':y1='H*{u}':x2='W*{l}':y2='H*(1-{b})':x3='W*(1-{r})':y3='H*(1-{b})':eval=frame,scale={w}:{h},setsar=1,format={pixel_format}"
                    );
                    let [l, r, u, b] = margins.map(|k| format!("clip({},0,0.49)", exp(k, 0.)));
                    let rotation = m.metadata["streams"]
                        .as_array()
                        .and_then(|streams| streams.iter().find(|v| v["codec_type"] == "video"))
                        .and_then(|v| v["side_data_list"].as_array())
                        .and_then(|s| s.iter().find_map(|v| v["rotation"].as_i64()))
                        .unwrap_or(0);
                    let aspect = if m.spherical {
                        w as f64 / h as f64
                    } else if rotation.rem_euclid(180) == 90 {
                        m.height as f64 / m.width as f64
                    } else {
                        m.width as f64 / m.height.max(1) as f64
                    };
                    crop_aspect = Some(format!("({aspect}*(1-{l}-{r})/(1-{u}-{b}))"));
                } else if let Some(native) = plan.as_deref_mut()
                    && native::scaler_enabled()
                    && !proxy
                    && playback::can_scale(m, x, w, h)
                {
                    native.scaled = true;
                    let ten = m.metadata["streams"]
                        .as_array()
                        .and_then(|a| a.iter().find(|v| v["codec_type"] == "video"))
                        .is_some_and(|v| v["pix_fmt"] == "yuv420p10le");
                    let fmt = if ten { "yuv420p10le" } else { "yuv420p" };
                    f += &format!(
                        ",libplacebo=w={w}:h={h}:format={fmt}:downscaler=mitchell,setsar=1,format={pixel_format}"
                    );
                } else {
                    let [l, r, u, b] = margins.map(|k| param(k, 0.).clamp(0., 0.49));
                    f += &format!(
                        ",crop=iw*{}:ih*{}:iw*{l}:ih*{u},scale={w}:{h}:force_original_aspect_ratio=decrease,setsar=1,format={pixel_format}",
                        1. - l - r,
                        1. - u - b
                    );
                }
                for (key, filter) in [("flip_x", "hflip"), ("flip_y", "vflip")] {
                    if x.keys.contains_key(key) {
                        f += &format!(",{filter}=enable='gt({},0)'", exp(key, 0.))
                    } else if param(key, 0.) > 0. {
                        f += &format!(",{filter}")
                    }
                }
            } else if t.kind == "title" {
                let name = format!("title{n}.txt");
                fs::write(dir.join(&name), &x.text)?;
                let font = crate::fonts::drawtext_font(dir, &x.font, x.bold, x.italic)?;
                let align = match x.align.as_str() {
                    "left" => "0",
                    "right" => "w-text_w",
                    _ => "(w-text_w)/2",
                };
                let size = h as f64 / p.settings.height as f64;
                let target = format!("drawtext@title{n}");
                let typography = |i: i64| {
                    let px = |key, d| x.at(key, (offset + i) as f64, d) * size;
                    let shadow = px("shadow", 0.).round().to_string();
                    vec![
                        ("fontsize".into(), px("size", 80.).max(1.).to_string()),
                        (
                            "borderw".into(),
                            px("outline", 0.).round().max(0.).to_string(),
                        ),
                        ("shadowx".into(), shadow.clone()),
                        ("shadowy".into(), shadow),
                    ]
                };
                f = format!("color=black@0:s={w}x{h}:r={fps}:d={d},format=rgba");
                if ["size", "outline", "shadow"]
                    .iter()
                    .any(|k| x.keys.contains_key(*k))
                {
                    f += &schedule(dir, &target, clip.len, fps, typography)?
                }
                f += &format!(
                    ",{target}=textfile={name}:expansion=none:{font}:fontcolor=0x{}:x={align}:y=(h-text_h)/2",
                    color(&x.color)?
                );
                for (k, v) in typography(0) {
                    f += &format!(":{k}={v}")
                }
                if !x.background.is_empty() {
                    f += &format!(":box=1:boxcolor=0x{}:boxborderw=10", color(&x.background)?)
                }
            } else {
                lines.push(format!("[v{top}]split[under{n}][fx{n}]"));
                f = format!(
                    "[fx{n}]trim=start_frame={}:end_frame={},setpts=PTS-STARTPTS",
                    start - o.start,
                    stop - o.start
                )
            }
            if chain.is_empty() {
                f += ",format=rgba"
            } else {
                // Some grading filters negotiate formats without alpha. Carry coverage independently.
                f += &format!(
                    ",format=gbrap16le,split[coverage{n}][pixels{n}];[coverage{n}]alphaextract,format=gray[alpha{n}];[pixels{n}]null{chain},format=rgb24[processed{n}];[processed{n}][alpha{n}]alphamerge,format=rgba"
                );
            }
            if let Some(aspect) = crop_aspect {
                let z = exp("scale", 1.);
                f += &format!(
                    ",scale=w='max(2,min(iw,ih*{aspect})*({z}))':h='max(2,min(ih,iw/{aspect})*({z}))':eval=frame,setsar=1"
                );
            } else if param("scale", 1.) != 1. || x.keys.contains_key("scale") {
                let z = exp("scale", 1.);
                f += &format!(",scale=w='max(2,iw*({z}))':h='max(2,ih*({z}))':eval=frame")
            }
            if param("rotation", 0.) != 0. || x.keys.contains_key("rotation") {
                f += &format!(",rotate='({})*PI/180':c=none", exp("rotation", 0.))
            }
            if x.keys.contains_key("opacity") {
                f += &commands(
                    dir,
                    &format!("colorchannelmixer@op{n}"),
                    clip.len,
                    fps,
                    |i| vec![("aa", x.at("opacity", (offset + i) as f64, 1.))],
                )?
            }
            if x.keys.contains_key("opacity") || param("opacity", 1.) != 1. {
                f += &format!(",colorchannelmixer@op{n}=aa={}", param("opacity", 1.));
            }
            let mut slide = String::new();
            if x.fade > offset {
                let progress = format!("clip((T*{fps}+{offset})/{},0,1)", x.fade);
                match x.transition.as_str() {
                    "slide" => {
                        slide = format!("-W*(1-clip(((t-{delay})*{fps}+{offset})/{},0,1))", x.fade)
                    }
                    "wipe" => {
                        f += &format!(
                            ",geq=r='r(X,Y)':g='g(X,Y)':b='b(X,Y)':a='alpha(X,Y)*lt(X/W,{progress})'"
                        )
                    }
                    kind => {
                        f += &format!(
                            ",setpts=PTS+{offset}/{fps}/TB,fade=in:st=0:d={}:{}",
                            x.fade as f64 / fps,
                            if kind == "white" {
                                "color=white"
                            } else if kind == "black" {
                                "color=black"
                            } else {
                                "alpha=1"
                            }
                        );
                        f += ",setpts=PTS-STARTPTS"
                    }
                }
            }
            if x.fade_out > 0 {
                f += &format!(
                    ",setpts=PTS+{offset}/{fps}/TB,fade=out:st={}:d={}:alpha=1,setpts=PTS-STARTPTS",
                    (x.len - x.fade_out).max(0) as f64 / fps,
                    x.fade_out as f64 / fps
                )
            }
            // All picture layers are on the sequence grid by this point.
            // Add an integer frame offset to avoid rounding a cut one frame early.
            f += &format!(
                ",settb=expr=1/({fps}),setpts=PTS+{}[layer{n}]",
                start - o.start
            );
            lines.push(f);
            let base = if t.kind == "adjustment" {
                format!("under{n}")
            } else {
                format!("v{top}")
            };
            top += 1;
            let xy = format!(
                "x='W*(0.5+({}))-w*({}){slide}':y='H*(0.5+({}))-h*({})'",
                pos("x", 0.),
                pos("anchor_x", 0.5),
                pos("y", 0.),
                pos("anchor_y", 0.5)
            );
            // The base runs at project fps until the final resample. FFmpeg's
            // t = pts * time_base can round below frame / fps (e.g. 23 at
            // 30 fps), skipping the incoming picture on an exact cut.
            let active = format!("gte(n,{})*lt(n,{})", start - o.start, stop - o.start);
            if matches!(
                x.blend.as_str(),
                "screen" | "multiply" | "overlay" | "addition"
            ) {
                lines.push(format!("[{base}]split[orig{n}][copy{n}];[copy{n}][layer{n}]overlay={xy}:format=auto:eof_action=pass[over{n}];[orig{n}][over{n}]blend=all_mode={}:enable='{active}'[v{top}]",x.blend))
            } else {
                lines.push(format!("[{base}][layer{n}]overlay={xy}:format=auto:eof_action=pass:enable='{active}'[v{top}]"))
            }
        }
    }
    if video {
        if o.fps == fps {
            // A one-frame composite can have its EOF timestamp at the first
            // PTS. Resampling it again then drops the only frame.
            lines.push(format!("[v{top}]setsar=1[v]"));
        } else {
            let before = sample_span(0, o.start - origin, fps, o.fps);
            let frames = sample_span(0, o.end - origin, fps, o.fps) - before;
            let shift = (o.start - origin) as f64 / fps - before as f64 / o.fps;
            lines.push(format!("[v{top}]settb=AVTB,setpts=PTS+({shift})/TB,fps={}:start_time=0,tpad=stop=1:stop_mode=clone,trim=end_frame={},setsar=1[v]",o.fps,frames.max(1)))
        }
    }
    if audio {
        lines.push(format!(
            "{}amix=inputs={}:normalize=0:duration=first[main]",
            aud.concat(),
            aud.len()
        ));
        if duck.is_empty() {
            lines.push("[main]anull[mix]".into())
        } else {
            lines.push(format!("{}amix=inputs={}:normalize=0[music];[main]asplit[voice][key];[music][key]sidechaincompress=threshold=0.025:ratio=8:release=450[bed];[voice][bed]amix=inputs=2:normalize=0:duration=first[mix]",duck.concat(),duck.len()))
        }
        lines.push(format!(
            "[mix]apad=whole_len={samples},atrim=end_sample={samples},asetpts=N/SR/TB[a]"
        ));
    }
    let filters = lines.join(";\n");
    if let Some(native) = plan {
        native.graph = filters;
        return Ok(inputs);
    }
    if monitor.is_some()
        && filters.len() <= 8192
        && c.get_args().map(|a| a.len() + 3).sum::<usize>() < 16000
    {
        c.arg("-filter_complex").arg(filters);
    } else {
        fs::write(dir.join("graph.txt"), filters)?;
        c.args([ffmpeg_options().graph_file, "graph.txt"]);
    }
    if mode == "both" {
        return Ok(inputs);
    }
    if video {
        c.args(["-map", "[v]"]);
    }
    if audio {
        c.args(["-map", "[a]"]);
    }
    Ok(inputs)
}

pub fn normalize(p: &Project, mut o: Output) -> Result<Output> {
    if o.end == 0 {
        o.end = p.end()
    }
    if o.width == 0 {
        o.width = p.settings.width
    }
    if o.height == 0 {
        o.height = p.settings.height
    }
    if o.fps == 0. {
        o.fps = p.settings.fps
    }
    ensure!(
        o.start >= 0
            && o.end > o.start
            && o.end <= 1000000000
            && [o.width, o.height]
                .iter()
                .all(|n| (16..=16384).contains(n) && n % 2 == 0)
            && (1.0..=240.).contains(&o.fps)
            && o.crf <= 51
            && [44100, 48000, 96000].contains(&o.rate),
        "invalid export settings"
    );
    ensure!(
        matches!(
            o.codec.as_str(),
            "libx264"
                | "libx265"
                | "prores_ks"
                | "h264_nvenc"
                | "hevc_nvenc"
                | "h264_qsv"
                | "hevc_qsv"
                | "h264_amf"
                | "hevc_amf"
                | "h264_videotoolbox"
                | "hevc_videotoolbox"
        ),
        "unknown encoder"
    );
    ensure!(
        (o.mbps == 0. || (0.1..=1000.).contains(&o.mbps))
            && (o.max_mbps == 0.
                || (o.mbps > 0.
                    && (o.mbps..=1000.).contains(&o.max_mbps)
                    && (o.codec.starts_with("lib") || o.codec.ends_with("_nvenc"))))
            && (!o.cbr || (o.mbps > 0. && o.codec.ends_with("_nvenc") && o.max_mbps == 0.)),
        "Check bitrate settings. Maximum must cover the target. CBR requires NVENC and a target only."
    );
    Ok(o)
}

fn rate_control(c: &mut Command, o: &Output) {
    if o.codec == "prores_ks" {
        return;
    }
    let nvenc = o.codec.ends_with("_nvenc");
    let software = o.codec.starts_with("lib");
    if nvenc {
        c.args([
            "-preset",
            "p3",
            "-tune",
            "hq",
            "-rc",
            if o.cbr { "cbr" } else { "vbr" },
        ]);
    } else if software {
        c.args(["-preset", if o.preview { "ultrafast" } else { "medium" }]);
    }
    if o.mbps == 0. && (nvenc || software) {
        if nvenc {
            c.args(["-cq", &o.crf.to_string(), "-b:v", "0"]);
        } else {
            c.args(["-crf", &o.crf.to_string()]);
        }
        return;
    }
    let bps = |mbps: f64| ((mbps * 1_000_000.).round() as u64).to_string();
    c.args(["-b:v", &bps(if o.mbps > 0. { o.mbps } else { 20. })]);
    let peak = if o.cbr { o.mbps } else { o.max_mbps };
    if peak > 0. {
        c.args(["-maxrate:v", &bps(peak), "-bufsize:v", &bps(peak * 2.)]);
    }
}
pub(crate) fn preflight(s: &Store, p: &Project, o: &Output, mode: &str) -> Result<()> {
    let mut missing = vec![];
    let mut inspected = std::collections::HashSet::new();
    for x in &p.clips {
        if x.disabled || x.start >= o.end || x.end() <= o.start || x.media.is_empty() {
            continue;
        }
        let t = p.track(&x.track)?;
        if if t.kind == "audio" {
            mode == "png"
                || t.mute
                || x.speed == 0.
                || !t.solo
                    && p.tracks
                        .iter()
                        .any(|other| other.kind == "audio" && other.solo)
        } else {
            mode == "wav" || t.hidden
        } {
            continue;
        }
        if !inspected.insert(&x.media) {
            continue;
        }
        let asset = p.asset(&x.media)?;
        if !o.preview
            && !asset.fingerprint.is_empty()
            && s.resolve(&asset.path).is_file()
            && fingerprint(&s.resolve(&asset.path))? != asset.fingerprint
        {
            missing.push(format!("changed original: {}", asset.name));
            continue;
        }
        if let Err(e) = s.locate(asset, o.preview) {
            missing.push(e.to_string())
        }
    }
    ensure!(missing.is_empty(), "{}", missing.join(", "));
    Ok(())
}

pub(crate) fn next_boundary(p: &Project, o: &Output, a: i64, sound: bool) -> i64 {
    let relevant = |x: &Clip| {
        !x.disabled
            && p.track(&x.track)
                .is_ok_and(|t| (t.kind == "audio") == sound)
    };

    let mut b = (a + (p.settings.fps * 30.).round() as i64).min(o.end);
    let mut starts: Vec<_> = p
        .clips
        .iter()
        .filter(|x| relevant(x) && x.start > a && x.start < b)
        .map(|x| x.start)
        .collect();
    starts.sort();
    // Each video input opens its own decoder before the graph can emit a frame.
    // Limit future starts without splitting simultaneous layers or long single shots.
    let ahead = if sound { 24 } else { 4 };
    if let Some(&cut) = starts.get(ahead) {
        b = cut;
    }
    // Reverse buffers decoded frames. Bound memory per source instead of retaining 30 seconds of 8K.
    for clip in &p.clips {
        if sound || clip.speed >= 0. || !relevant(clip) || clip.start >= b || clip.end() <= a {
            continue;
        }
        if let Ok(m) = p.asset(&clip.media) {
            let frame_bytes = (m.width as f64 * m.height as f64 * 3.).max(1.);
            let frames = (256_000_000.0 / frame_bytes * p.settings.fps
                / m.fps.max(1.)
                / clip.speed.abs()) as i64;
            b = b.min(a + frames.max(1));
        }
    }

    b
}

pub(crate) fn mix_samples(s: &Store, p: &Project, o: &Output, cancel: &Cancel) -> Result<Vec<u8>> {
    let tmp = tempfile::tempdir()?;
    let mut c = ff();
    c.current_dir(tmp.path())
        .args(["-filter_complex_threads", "2"]);
    graph(s, p, o, tmp.path(), &mut c, "wav", o.start)?;
    run(c.args(["-ac", "2", "-f", "f32le", "mix.raw"]), cancel)?;
    let raw = fs::read(tmp.path().join("mix.raw"))?;
    ensure!(
        raw.len() as i64 == 8 * sample_span(o.start, o.end, p.settings.fps, o.rate as f64),
        "incomplete audio mix"
    );
    Ok(raw)
}

struct FfmpegOptions {
    graph_file: &'static str,
    frame_stats: bool,
}

fn ffmpeg_options() -> &'static FfmpegOptions {
    static OPTIONS: std::sync::OnceLock<FfmpegOptions> = std::sync::OnceLock::new();
    OPTIONS.get_or_init(|| {
        let stdout = ff()
            .args(["-h", "full"])
            .output()
            .map(|output| output.stdout)
            .unwrap_or_default();
        let help = String::from_utf8_lossy(&stdout);
        // FFmpeg 7 deprecated the script option. Newer builds may omit it entirely.
        let legacy = help.contains("-filter_complex_script") && !help.contains("-/filter_complex");
        FfmpegOptions {
            graph_file: if legacy {
                "-filter_complex_script"
            } else {
                "-/filter_complex"
            },
            // Older builds only report packets after the encoder drains its queue.
            frame_stats: help.contains("-stats_enc_pre_fmt"),
        }
    })
}

// Read only the tail so frequent updates stay cheap on long exports.
fn encoder_progress(report: &Path, frames: Option<i64>, seconds: f64) -> Option<f64> {
    use std::io::{Read, Seek, SeekFrom};
    let mut file = fs::File::open(report).ok()?;
    let offset = file.metadata().ok()?.len().saturating_sub(4096);
    file.seek(SeekFrom::Start(offset)).ok()?;
    let mut log = String::new();
    file.read_to_string(&mut log).ok()?;
    let latest = |key: &str| {
        log.lines().rev().find_map(|line| {
            let value = line.strip_prefix(key)?.trim().parse::<u64>().ok()?;
            Some(value as f64)
        })
    };
    if let Some(total) = frames
        && let Some(done) = latest("frame=")
    {
        return Some((done / total.max(1) as f64).min(1.));
    }
    Some((latest("out_time_us=")? / 1e6 / seconds).min(1.))
}

pub fn export(
    s: &Store,
    p: &Project,
    o: Output,
    path: &Path,
    cancel: &Cancel,
    mut progress: impl FnMut(f64),
) -> Result<()> {
    let path = std::path::absolute(path)?;
    ensure!(!path.exists(), "output exists, choose a new name");
    let mode = path
        .extension()
        .and_then(|s| s.to_str())
        .context("output extension")?;
    ensure!(
        matches!(mode, "mp4" | "mov" | "wav" | "png"),
        "choose mp4, mov, png or wav"
    );
    let mut o = normalize(p, o)?;
    ensure!(
        mode != "mp4" || o.codec != "prores_ks",
        "ProRes requires MOV"
    );
    if mode == "png" {
        o.end = o.start + 1;
        o.fps = p.settings.fps
    }
    preflight(s, p, &o, mode)?;
    let tmp = tempfile::tempdir_in(path.parent().unwrap())?;
    let dir = tmp.path();
    // Mix independently so picture edits and short reverse-video blocks never
    // restart the audio filters. Only the final mux encodes the PCM mix as AAC.
    let passes: &[&str] = match mode {
        "png" => &["png"],
        "wav" => &["wav"],
        _ => &["wav", "video"],
    };
    let filter_threads = std::thread::available_parallelism()
        .map_or(4, |n| n.get().clamp(2, 12))
        .to_string();
    let audio_weight = if mode == "wav" { 0.95 } else { 0.15 };
    for &pass in passes {
        let mut files = vec![];
        let sound = pass == "wav";
        let mut a = o.start;
        while a < o.end {
            let b = next_boundary(p, &o, a, sound);
            let ticks = |end| sample_span(0, end - o.start, p.settings.fps, o.fps);
            let count = ticks(b) - ticks(a);
            if pass == "video" && count == 0 && (ticks(o.end) > 0 || a != o.start) {
                a = b;
                continue;
            }
            let chunk = Output {
                start: a,
                end: b,
                ..o.clone()
            };
            let mut c = ff();
            c.current_dir(dir).args([
                "-filter_complex_threads",
                if sound { "2" } else { &filter_threads },
            ]);
            graph(s, p, &chunk, dir, &mut c, pass, o.start)?;
            let name = format!(
                "chunk{}.{}",
                files.len(),
                if sound {
                    "wav"
                } else if pass == "png" {
                    "png"
                } else {
                    "mov"
                }
            );
            match pass {
                "png" => {
                    c.args(["-frames:v", "1", "-update", "1"]);
                }
                "wav" => {
                    c.args(["-c:a", "pcm_s24le"]);
                }
                _ => {
                    c.args([
                        "-c:v",
                        &o.codec,
                        "-pix_fmt",
                        if o.codec == "prores_ks" {
                            "yuv422p10le"
                        } else {
                            "yuv420p"
                        },
                    ]);
                    rate_control(&mut c, &o);
                }
            }
            let frames_in = (pass == "video" && ffmpeg_options().frame_stats).then(|| {
                let stats = format!("{name}.frames");
                c.arg("-stats_enc_pre:v:0")
                    .arg(&stats)
                    .args(["-stats_enc_pre_fmt:v:0", "frame={n}"]);
                dir.join(stats)
            });
            let report = dir.join(format!("{name}.progress"));
            c.args(["-stats_period", "0.1", "-progress"])
                .arg(&report)
                .arg(&name);
            let weight = |frame: f64| {
                let fraction = (frame - o.start as f64) / (o.end - o.start) as f64;
                if sound {
                    fraction * audio_weight
                } else if pass == "png" {
                    0.95
                } else {
                    audio_weight + fraction * (0.95 - audio_weight)
                }
            };
            let mut last = a as f64;
            let native_name = format!("native-{name}");
            let native_result = if pass == "video" && o.native_video && count > 0 {
                let result = native::encode(
                    s,
                    p,
                    &chunk,
                    o.start,
                    dir,
                    &native_name,
                    count,
                    cancel,
                    |n| {
                        last = a as f64 + (b - a) as f64 * n as f64 / count as f64;
                        progress(weight(last).min(0.9499));
                    },
                );
                cancel.checkpoint()?;
                result.is_ok()
            } else {
                false
            };
            if pass == "video" && o.native_video {
                cancel.record_video_run(native_result);
            }
            let name = if native_result {
                native_name
            } else {
                run_with_tick(&mut c, cancel, || {
                    let seconds = (b - a) as f64 / p.settings.fps;
                    let encoded = encoder_progress(&report, (!sound).then_some(count), seconds);
                    let submitted = frames_in.as_ref().and_then(|file| {
                        // FFmpeg numbers submitted frames from zero.
                        encoder_progress(file, Some(count), seconds)
                            .map(|v| (v + 1. / count.max(1) as f64).min(1.))
                    });
                    if let Some(fraction) = encoded.into_iter().chain(submitted).reduce(f64::max) {
                        let frame = a as f64 + fraction * (b - a) as f64;
                        if frame > last {
                            // Only advance to the next pass once the encoder exits successfully.
                            let limit = if sound { audio_weight } else { 0.95 };
                            progress(weight(frame).min(limit - 0.0001));
                            last = frame;
                        }
                    }
                })?;
                name
            };
            if sound {
                files.push(format!("file '{name}'"));
            } else {
                files.push(format!(
                    "file '{name}'\nduration {:.9}",
                    count.max(1) as f64 / o.fps
                ));
            }
            a = b;
            progress(weight(a as f64));
        }
        fs::write(dir.join(format!("{pass}.txt")), files.join("\n"))?;
    }
    let dest = if mode == "png" {
        dir.join("chunk0.png")
    } else {
        let dest = dir.join(format!("result.{mode}"));
        let mut c = ff();
        c.current_dir(dir);
        if mode != "wav" {
            c.args(["-f", "concat", "-i", "video.txt"]);
        }
        c.args(["-f", "concat", "-i", "wav.txt"]);
        if mode == "wav" {
            c.args(["-c:a", "copy", "-rf64", "auto"]);
        } else {
            c.args([
                "-map",
                "0:v:0",
                "-c:v",
                "copy",
                "-map",
                "1:a:0",
                "-af",
                "asetpts=N/SR/TB",
                "-c:a",
                "aac",
                "-b:a",
                &format!("{}k", o.kbps),
                "-movflags",
                "+faststart",
            ]);
            if o.codec.contains("hevc") || o.codec == "libx265" {
                c.args(["-tag:v", "hvc1"]);
            }
        }
        let report = dir.join("finish.progress");
        c.args(["-stats_period", "0.1", "-progress"])
            .arg(&report)
            .arg(&dest);
        let seconds = (o.end - o.start) as f64 / p.settings.fps;
        let mut last = 0.;
        run_with_tick(&mut c, cancel, || {
            if let Some(fraction) = encoder_progress(&report, None, seconds)
                && fraction > last
            {
                last = fraction;
                progress(0.95 + 0.0499 * fraction);
            }
        })?;
        dest
    };
    publish(&dest, &path)?;
    progress(1.);
    Ok(())
}
fn publish(dest: &Path, path: &Path) -> Result<()> {
    if fs::hard_link(dest, path).is_err() {
        let mut src = fs::File::open(dest)?;
        let mut out = fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(path)?;
        std::io::copy(&mut src, &mut out)?;
        out.sync_all()?;
    }
    Ok(())
}
#[derive(Clone)]
pub struct PictureInput {
    pub decode: &'static str,
    pub media: String,
    pub start: i64,
    pub stop: i64,
    pub proxy: bool,
    pub still: bool,
    pub path: std::path::PathBuf,
}
pub struct Frames {
    pub inputs: Vec<PictureInput>,
    pub rgb: Vec<u8>,
    pub samples: Vec<f32>,
    pub size: [usize; 2],
    pub first: i64,
    pub count: usize,
}
// The monitor quality setting limits the long edge in either orientation.
pub fn monitor_width(p: &Project, edge: u32) -> u32 {
    let settings = &p.settings;
    if settings.height <= settings.width {
        return edge;
    }
    ((edge as f64 * settings.width as f64 / settings.height as f64 / 2.).round() as u32 * 2).max(16)
}

pub fn playback_chunk(p: &Project, width: u32) -> i64 {
    monitor_chunk(p, preview_size(p, width))
}
pub fn monitor_chunk(p: &Project, [w, h]: [u32; 2]) -> i64 {
    let bytes_per_frame = w as i64 * h as i64 * 3;
    let cap = if p.settings.battery { 12 } else { 32 } * 1024 * 1024;
    ((p.settings.fps * 0.8).ceil().clamp(4., 48.) as i64).min((cap / bytes_per_frame).max(1))
}
pub fn preview_size(p: &Project, width: u32) -> [u32; 2] {
    let width = width.min(
        ((1280.0 * p.settings.width as f64 / p.settings.height as f64 / 2.).round() as u32 * 2)
            .max(16),
    );
    let height = ((width as f64 * p.settings.height as f64 / p.settings.width as f64 / 2.).round()
        as u32
        * 2)
    .max(16);
    [width, height]
}
pub fn frames(
    s: &Store,
    p: &Project,
    start: i64,
    count: i64,
    width: u32,
    proxy: bool,
    audio: bool,
    cancel: &Cancel,
) -> Result<Frames> {
    let [width, height] = preview_size(p, width);
    let o = normalize(
        p,
        Output {
            start,
            end: start + count,
            width,
            height,
            preview: proxy,
            ..Default::default()
        },
    )?;
    let tmp = tempfile::tempdir()?;
    let dir = tmp.path();
    let mut c = ff();
    c.current_dir(dir).args([
        "-filter_complex_threads",
        if p.settings.battery { "2" } else { "4" },
    ]);
    let inputs = graph(
        s,
        p,
        &o,
        dir,
        &mut c,
        if audio { "both" } else { "png" },
        start,
    )?;
    if audio {
        c.args([
            "-map", "[v]", "-pix_fmt", "rgb24", "-f", "rawvideo", "pipe:1", "-map", "[a]", "-ac",
            "2", "-ar", "48000", "-f", "f32le", "a.raw",
        ]);
    } else {
        c.args(["-pix_fmt", "rgb24", "-f", "rawvideo", "pipe:1"]);
    }
    let expected = (count as usize)
        .checked_mul(width as usize * height as usize * 3)
        .context("preview frame buffer too large")?;
    let rgb = preview_rgb(&mut c, cancel, expected)?;
    let samples = if !audio {
        vec![]
    } else {
        fs::read(dir.join("a.raw"))?
            .chunks_exact(4)
            .map(|b| f32::from_le_bytes(b.try_into().unwrap()))
            .collect()
    };
    let size = [width as usize, height as usize];
    let count = count as usize;
    ensure!(
        rgb.len() == expected,
        "Incomplete preview at frame {start}. Expected {count} frames, received {}.",
        rgb.len() / (size[0] * size[1] * 3)
    );
    if audio {
        ensure!(
            samples.len() as i64 == 2 * sample_span(o.start, o.end, p.settings.fps, 48000.),
            "Incomplete audio at frame {start}"
        );
    }
    Ok(Frames {
        inputs,
        rgb,
        samples,
        size,
        first: start,
        count,
    })
}

#[cfg(test)]
mod animation_tests {
    use super::*;
    use serde_json::json;

    #[test]
    #[ignore = "read-only benchmark, set ADOVINCI_BENCH_PROJECT"]
    fn preview_benchmark() -> Result<()> {
        let s = Store::new(std::env::var("ADOVINCI_BENCH_PROJECT")?)?;
        let p = s.read()?;
        let token = Cancel::default();
        let fps = p.settings.fps;
        ensure!(p.end() > 0, "empty benchmark sequence");
        let width = monitor_width(&p, 640);
        let [w, h] = preview_size(&p, width);
        let chunk = playback_chunk(&p, width);
        for first in [0, 1, 3, 74, p.end() - 1] {
            if !(0..p.end()).contains(&first) {
                continue;
            }
            let start = std::time::Instant::now();
            let data = frames(&s, &p, first, 1, width, true, false, &token)?;
            println!(
                "frame {first} elapsed {:?} peak {}",
                start.elapsed(),
                data.rgb.iter().max().unwrap()
            );
        }
        let mut proxies = std::collections::HashSet::new();
        let mut originals = std::collections::HashSet::new();
        let mut timings = vec![];
        let mut audio = 0;
        let start = std::time::Instant::now();
        for first in (0..p.end()).step_by(chunk as usize) {
            let count = chunk.min(p.end() - first);
            let before = std::time::Instant::now();
            let data = frames(&s, &p, first, count, width, true, true, &token)?;
            audio += data.samples.len() / 2;
            for input in data.inputs.iter().filter(|i| !i.still) {
                if input.proxy {
                    proxies.insert(input.path.clone());
                } else {
                    originals.insert(input.path.clone());
                }
            }
            timings.push(before.elapsed());
            if first % (chunk * 10) == 0 {
                println!("frame {first}   {:?}", before.elapsed());
            }
        }
        assert_eq!(audio as i64, sample_span(0, p.end(), fps, 48000.));
        let startup = timings.iter().take(2).sum::<std::time::Duration>();
        timings.sort();
        println!(
            "{w}x{h}, {} frames, {audio} stereo pairs, {} proxies, {} originals, duration {:.2}s rendered in {:?}, startup {startup:?}, median {:?}, max {:?}",
            p.end(),
            proxies.len(),
            originals.len(),
            p.end() as f64 / fps,
            start.elapsed(),
            timings[timings.len() / 2],
            timings.last().unwrap()
        );
        Ok(())
    }

    #[test]
    fn encoder_rate_modes() -> Result<()> {
        let mut o: Output = serde_json::from_str(r#"{"mbps":12}"#)?;
        assert_eq!(o.mbps, 12.);
        assert!(!o.cbr);
        let args = |o: &Output| {
            let mut cmd = Command::new("ffmpeg");
            rate_control(&mut cmd, o);
            cmd.get_args()
                .map(|a| a.to_string_lossy())
                .collect::<Vec<_>>()
                .join(" ")
        };
        o.mbps = 12.5;
        o.max_mbps = 18.;
        assert!(args(&o).contains("-b:v 12500000 -maxrate:v 18000000 -bufsize:v 36000000"));
        o.end = 30;
        o.cbr = true;
        o.codec = "h264_nvenc".into();
        assert!(normalize(&Project::default(), o.clone()).is_err());
        o.max_mbps = 0.;
        assert!(normalize(&Project::default(), o.clone()).is_ok());
        assert!(args(&o).contains("-rc cbr -b:v 12500000 -maxrate:v 12500000 -bufsize:v 25000000"));
        o.cbr = false;
        o.mbps = 0.;
        assert!(args(&o).contains("-rc vbr -cq 18 -b:v 0"));
        Ok(())
    }

    #[test]
    fn exact_cuts_keep_the_first_frame_in_offset_preview_windows() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let store = Store::new(dir.path().join("cuts.ado"))?;
        let token = Cancel::default();
        let path = dir.path().join("red.mp4");
        run(
            ff().args(["-f", "lavfi", "-i", "color=red:s=160x90:r=30:d=2", "-c:v", "libx264"])
                .arg(&path),
            &token,
        )?;
        let asset = probe(&store, &path)?;
        let p = Project::default().apply(&[
            json!({"op":"settings","value":{"fps":30}}),
            json!({"op":"add_media","value":asset}),
            json!({"op":"place","value":{"track":"V1","media":asset.id,"start":1488,"len":23}}),
            json!({"op":"place","value":{"track":"V1","media":asset.id,"start":1511,"len":23}}),
            json!({"op":"place","value":{"track":"V1","media":asset.id,"start":1534,"len":2}}),
        ])?;
        for count in [24, 48] {
            let output = frames(&store, &p, 1488, count, 160, false, false, &token)?;
            for (i, frame) in output.rgb.chunks_exact(160 * 90 * 3).enumerate() {
                assert!(frame[0] > 200, "missing picture at frame {}", 1488 + i);
            }
        }
        Ok(())
    }

    #[test]
    fn preview_track_switches_and_proxy_fallback() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let store = Store::new(dir.path().join("switches.ado"))?;
        let token = Cancel::default();
        let path = dir.path().join("video.mp4");
        run(
            ff().args([
                "-f",
                "lavfi",
                "-i",
                "color=red:s=160x90:r=24000/1001:d=1",
                "-f",
                "lavfi",
                "-i",
                "sine=d=1",
                "-c:v",
                "libx264",
                "-c:a",
                "aac",
            ])
            .arg(&path),
            &token,
        )?;
        let mut asset = probe(&store, &path)?;
        fs::copy(&path, dir.path().join("proxy.mp4"))?;
        asset.proxy = "proxy.mp4".into();
        let p = Project::default().apply(&[
            json!({"op":"add_media","value":asset}),
            json!({"op":"place","value":{"track":"V1","media":asset.id,"len":24}}),
            json!({"op":"place","value":{"track":"A1","media":asset.id,"len":24}}),
        ])?;
        let patch = |id: &str, field: &str| {
            p.apply(&[json!({"op":"track","id":id,"value":{(field):true}})])
        };
        let preview = |q: &Project| frames(&store, q, 1, 1, 160, true, true, &token);
        let active = preview(&p)?;
        assert!(active.inputs[0].proxy);
        assert!(active.rgb[0] > 200);
        assert!(active.samples.iter().any(|x| x.abs() > 0.01));
        let hidden = preview(&patch("V1", "hidden")?)?;
        assert!(hidden.inputs.is_empty());
        assert!(hidden.rgb.iter().all(|v| *v < 5));
        assert_eq!(hidden.samples, active.samples);
        for (track, field) in [("A1", "mute"), ("A2", "solo")] {
            let silent = preview(&patch(track, field)?)?;
            assert!(silent.samples.iter().all(|v| *v == 0.));
            assert_eq!(silent.rgb, active.rgb);
        }
        assert_eq!(preview(&patch("A1", "solo")?)?.samples, active.samples);
        fs::remove_file(dir.path().join("proxy.mp4"))?;
        let fallback = preview(&p)?;
        assert!(!fallback.inputs[0].proxy);
        assert_eq!(fallback.rgb, active.rgb);
        Ok(())
    }

    #[test]
    fn adjustment_changes_pixels_only_when_active() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let store = Store::new(dir.path().join("grade.ado"))?;
        let mut p = Project::default().apply(&[json!({
            "op":"place","value":{"track":"FX","start":5,"len":10,
                "effects":[{"kind":"grade","params":{"brightness":0.5}}]}
        })])?;
        let pixels = |project: &Project, frame| -> Result<Vec<u8>> {
            Ok(frames(
                &store,
                project,
                frame,
                1,
                160,
                false,
                false,
                &Cancel::default(),
            )?
            .rgb)
        };
        let baseline = pixels(&p, 4)?;
        let graded = pixels(&p, 7)?;
        assert_eq!(graded.len(), baseline.len());
        assert!(
            graded
                .iter()
                .zip(&baseline)
                .all(|(a, b)| a.abs_diff(*b) > 60)
        );
        p.clips[0].effects[0].off = true;
        assert_eq!(pixels(&p, 7)?, baseline);
        p.clips[0].effects[0].off = false;
        p.tracks.iter_mut().find(|t| t.id == "FX").unwrap().hidden = true;
        assert_eq!(pixels(&p, 7)?, baseline);
        Ok(())
    }

    #[test]
    fn key_commands_survive_seek_and_are_accepted_by_ffmpeg() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let s = Store::new(dir.path().join("animation.ado"))?;
        let cancel = Default::default();
        let path = dir.path().join("media.mp4");
        run(
            ff().args([
                "-f",
                "lavfi",
                "-i",
                "color=size=160x80:r=30:d=1",
                "-f",
                "lavfi",
                "-i",
                "sine=d=1",
                "-c:v",
                "libx264",
                "-c:a",
                "aac",
            ])
            .arg(&path),
            &cancel,
        )?;
        let mut m = probe(&s, &path)?;
        m.spherical = true;
        let project = crate::api::source(&s.create()?, &m)?;
        let (audio, video) = (&project.clips[0].id, &project.clips[1].id);
        let keys = |a: f64, b: f64| json!([{"frame":0,"value":a},{"frame":20,"value":b}]);
        fs::write(
            dir.path().join("identity.cube"),
            "LUT_3D_SIZE 2\n0 0 0\n1 0 0\n0 1 0\n1 1 0\n0 0 1\n1 0 1\n0 1 1\n1 1 1\n",
        )?;
        let p=project.apply(&[
            json!({"op":"clip","id":audio,"value":{"effects":[{"kind":"eq","keys":{"hz":keys(800.,1000.),"amount":keys(0.,3.)}}]}}),
            json!({"op":"clip","id":video,"value":{
                "keys":{"left":keys(0.,0.2),"bottom":keys(0.,0.2),"yaw":keys(0.,20.),"flip_y":keys(-1.,1.),"perspective":keys(-1.,1.)},
                "effects":[
                    {"kind":"curves","keys":{"r50":keys(0.4,0.6)}},
                    {"kind":"grade","keys":{"hue":keys(0.,20.),"vibrance":keys(0.,0.5)}},
                    {"kind":"vignette","keys":{"amount":keys(0.,0.8)}},
                    {"kind":"sharpen","keys":{"amount":keys(0.,1.)}},
                    {"kind":"lut","file":"identity.cube","keys":{"amount":keys(0.,1.)}}
                ]
            }}),
            json!({"op":"place","value":{"track":"T1","len":30,"text":"Road","keys":{"shadow":keys(0.,24.),"size":keys(60.,120.),"outline":keys(0.,30.)}}})
        ])?;
        let mut c = ff();
        let o = Output {
            start: 6,
            end: 18,
            width: 160,
            height: 90,
            fps: 30.,
            ..Default::default()
        };
        c.current_dir(dir.path())
            .args(["-loglevel", "verbose", "-filter_complex_threads", "1"]);
        graph(&s, &p, &o, dir.path(), &mut c, "mp4", o.start)?;
        let graph = fs::read_to_string(dir.path().join("graph.txt"))?;
        assert!(graph.contains("perspective=x0=") && graph.contains("in*1+(6)"));
        let yaw = fs::read_to_string(dir.path().join("v360@cam1_flat.cmd"))?;
        assert_eq!(yaw.lines().count(), 11);
        assert!(yaw.lines().next().unwrap().contains("yaw '7.0000000000'"));
        let trace = dir.path().join("commands.log");
        let mut child = c
            .args(["-f", "null", "-"])
            .stderr(fs::File::create(&trace)?)
            .spawn()?;
        let start = std::time::Instant::now();
        let status = loop {
            if let Some(status) = child.try_wait()? {
                break status;
            }
            if start.elapsed().as_secs() > 10 {
                let _ = child.kill();
                break child.wait()?;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        };
        let logs = fs::read_to_string(trace)?;
        let errors: Vec<_> = logs
            .lines()
            .filter(|line| {
                !line.contains("Error number 0")
                    && (line.contains("Error")
                        || line.contains("Invalid")
                        || line.contains("Command reply") && !line.contains("Success"))
            })
            .take(12)
            .collect();
        assert!(
            status.success() && errors.is_empty(),
            "{errors:?}\n{}",
            logs.lines().rev().take(12).collect::<Vec<_>>().join("\n")
        );
        for target in [
            "equalizer@",
            "drawtext@",
            "curves@",
            "v360@",
            "vibrance@",
            "hue@",
        ] {
            assert!(
                logs.lines()
                    .any(|l| l.contains("Processing command") && l.contains(target)),
                "no timed command for {target}"
            );
        }
        Ok(())
    }
}
