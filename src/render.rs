use crate::{media::*, model::*, store::*};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{fs, path::Path, process::Command};
#[derive(Clone, Debug, Serialize, Deserialize)]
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
    pub mbps: u32,
    pub kbps: u32,
    pub rate: u32,
    pub hw_decode: bool,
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
            mbps: 0,
            kbps: 256,
            rate: 48000,
            hw_decode: false,
        }
    }
}
fn expr(c: &Clip, key: &str, default: f64, offset: i64, fps: f64, var: &str) -> String {
    let Some(keys) = c.keys.get(key).filter(|k| !k.is_empty()) else {
        return c.at(key, 0., default).to_string();
    };
    let x = format!("({var}*{fps}+{offset})");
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
    let file = format!("{name}.cmd");
    let mut data = String::new();
    for i in 0..len {
        let opts = vals(i)
            .into_iter()
            .map(|(k, v)| format!("{name} {k} {v:.6}"))
            .collect::<Vec<_>>()
            .join(",");
        data.push_str(&format!(
            "{:.8} {opts};\n",
            ((i as f64 - 0.1) / fps).max(0.)
        ))
    }
    fs::write(dir.join(&file), data)?;
    Ok(format!(",sendcmd=f={file}"))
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
        match e.kind.as_str() {
            "blur" => {
                if !e.keys.is_empty() {
                    filters += &commands(dir, &format!("gblur@{id}"), len, fps, |f| {
                        vec![("sigma", at("amount", 2., f))]
                    })?
                }
                filters += &format!(",gblur@{id}=sigma={}:planes=7", p("amount", 2.))
            }
            "sharpen" => filters += &format!(",unsharp=5:5:{}", p("amount", 1.)),
            "vignette" => filters += &format!(",vignette=angle={}", p("amount", 0.5)),
            "stabilize" => filters += ",deshake",
            "lut" => {
                let file = format!("{id}.cube");
                fs::copy(s.resolve(&e.file), dir.join(&file))?;
                let a = p("amount", 1.).clamp(0., 1.);
                filters += &format!(
                    ",split[base{id}][lut{id}];[lut{id}]lut3d=file={file}[graded{id}];[base{id}][graded{id}]blend=all_expr='A*(1-{a})+B*{a}'"
                )
            }
            "curves" => {
                let mut curves = vec![];
                for ch in ["r", "g", "b"] {
                    curves.push(format!(
                        "{ch}='0/0 0.25/{} 0.5/{} 0.75/{} 1/1'",
                        p(&format!("{ch}25"), 0.25),
                        p(&format!("{ch}50"), 0.5),
                        p(&format!("{ch}75"), 0.75)
                    ))
                }
                filters += &format!(",curves={}", curves.join(":"))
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
                filters += ",format=gbrap16le";
                if !e.keys.is_empty() {
                    filters += &commands(dir, &format!("exposure@{id}"), len, fps, |f| {
                        vec![("exposure", at("exposure", 0., f))]
                    })?;
                    filters += &commands(dir, &format!("colorbalance@{id}"), len, fps, balance)?;
                    filters += &commands(dir, &format!("eq@{id}"), len, fps, eq)?;
                    filters += &commands(dir, &format!("vibrance@{id}"), len, fps, |f| {
                        vec![("intensity", at("vibrance", 0., f))]
                    })?;
                    filters += &commands(dir, &format!("hue@{id}"), len, fps, |f| {
                        vec![("h", at("hue", 0., f))]
                    })?;
                }
                filters += &format!(
                    ",exposure@{id}=exposure={},colorbalance@{id}={},vibrance@{id}=intensity={},eq@{id}={},hue@{id}=h={}",
                    p("exposure", 0.),
                    opts(balance(0)),
                    p("vibrance", 0.),
                    opts(eq(0)),
                    p("hue", 0.)
                );
            }
            _ => {}
        }
    }
    Ok(filters)
}
fn graph(
    s: &Store,
    p: &Project,
    o: &Output,
    dir: &Path,
    c: &mut Command,
    mode: &str,
) -> Result<()> {
    let fps = p.settings.fps;
    let (w, h) = (o.width, o.height);
    let duration = (o.end - o.start) as f64 / fps;
    let video = mode != "wav";
    let audio = mode != "png";
    let mut lines = vec![];
    if video {
        lines.push(format!(
            "color=black:s={w}x{h}:r={fps}:d={duration},format=rgba[v0]"
        ))
    }
    if audio {
        lines.push(format!("anullsrc=r={}:cl=stereo:d={duration}[a0]", o.rate))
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
            let mut f: String;
            if sound || t.kind == "video" {
                let m = p.asset(&x.media)?;
                let path = s.locate(m, o.preview)?;
                if sound && x.speed == 0. {
                    continue;
                }
                if m.still {
                    c.args(["-loop", "1", "-framerate", &fps.to_string()]);
                } else {
                    if o.hw_decode && !sound {
                        c.args(["-hwaccel", "auto"]);
                    }
                    c.args(["-ss", &clip.source.to_string()]);
                }
                let take = if m.still {
                    d
                } else if x.speed == 0. {
                    0.5
                } else {
                    d * x.speed.abs()
                };
                c.args(["-t", &take.to_string(), "-i"]).arg(path);
                let idx = input;
                input += 1;
                if sound {
                    f = format!(
                        "[{idx}:a:0]aresample={},aformat=sample_fmts=fltp:channel_layouts=stereo,asetpts=PTS-STARTPTS",
                        o.rate
                    );
                    if x.speed < 0. {
                        f += ",areverse"
                    }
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
                    for e in x.effects.iter().filter(|e| !e.off) {
                        let amount = e.params.get("amount").copied().unwrap_or(0.);
                        match e.kind.as_str() {
                            "eq" => {
                                f += &format!(
                                    ",equalizer=f={}:width_type=o:w=1:g={amount}",
                                    e.params.get("hz").unwrap_or(&1000.)
                                )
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
                        ",atrim=duration={d},adelay={}S:all=1[a{idx}x]",
                        (delay * o.rate as f64).round() as u64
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
                    let name = format!("v360@cam{n}");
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
                    if ["yaw", "pitch", "roll", "fov", "zoom"]
                        .iter()
                        .any(|k| x.keys.contains_key(*k))
                    {
                        f += &commands(dir, &name, clip.len, fps, values)?
                    }
                    f += &format!(
                        ",{name}=input=e:output={}:w={w}:h={h}",
                        if param("perspective", 0.) > 0. {
                            "sg"
                        } else {
                            "flat"
                        }
                    );
                    for (k, v) in values(0) {
                        f += &format!(":{k}={v}")
                    }
                }
                let [l, r, u, b] =
                    ["left", "right", "top", "bottom"].map(|k| param(k, 0.).clamp(0., 0.49));
                f += &format!(
                    ",crop=iw*{}:ih*{}:iw*{l}:ih*{u},scale={w}:{h}:force_original_aspect_ratio=decrease,format=gbrap16le",
                    1. - l - r,
                    1. - u - b
                );
                if param("flip_x", 0.) > 0. {
                    f += ",hflip"
                }
                if param("flip_y", 0.) > 0. {
                    f += ",vflip"
                }
            } else if t.kind == "title" {
                let name = format!("title{n}.txt");
                fs::write(dir.join(&name), &x.text)?;
                ensure!(
                    x.font
                        .chars()
                        .all(|v| v.is_alphanumeric() || " -_".contains(v)),
                    "invalid font"
                );
                let align = match x.align.as_str() {
                    "left" => "0",
                    "right" => "w-text_w",
                    _ => "(w-text_w)/2",
                };
                let size = h as f64 / p.settings.height as f64;
                f = format!(
                    "color=black@0:s={w}x{h}:r={fps}:d={d},format=rgba,drawtext=textfile={name}:expansion=none:font='{}{}{}':fontsize={}:fontcolor=0x{}:x={align}:y=(h-text_h)/2:borderw={}:shadowx={}:shadowy={}",
                    x.font,
                    if x.bold { " Bold" } else { "" },
                    if x.italic { " Italic" } else { "" },
                    param("size", 80.) * size,
                    color(&x.color)?,
                    param("outline", 0.) * size,
                    param("shadow", 0.) * size,
                    param("shadow", 0.) * size
                );
                if !x.background.is_empty() {
                    f += &format!(":box=1:boxcolor=0x{}:boxborderw=10", color(&x.background)?)
                }
            } else {
                lines.push(format!("[v{top}]split[under{n}][fx{n}]"));
                f = format!("[fx{n}]trim=start={delay}:duration={d},setpts=PTS-STARTPTS")
            }
            let chain = effects(dir, s, x, n, offset, clip.len, fps)?;
            if chain.is_empty() {
                f += ",format=rgba"
            } else {
                // Some grading filters negotiate formats without alpha. Carry coverage independently.
                f += &format!(
                    ",format=gbrap16le,split[coverage{n}][pixels{n}];[coverage{n}]alphaextract,format=gray[alpha{n}];[pixels{n}]null{chain},format=rgb24[processed{n}];[processed{n}][alpha{n}]alphamerge,format=rgba"
                );
            }
            if param("scale", 1.) != 1. || x.keys.contains_key("scale") {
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
            f += &format!(",colorchannelmixer@op{n}=aa={}", param("opacity", 1.));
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
            f += &format!(",setpts=PTS+{delay}/TB[layer{n}]");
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
            let end = delay + d;
            if matches!(
                x.blend.as_str(),
                "screen" | "multiply" | "overlay" | "addition"
            ) {
                lines.push(format!("[{base}]split[orig{n}][copy{n}];[copy{n}][layer{n}]overlay={xy}:format=auto:eof_action=pass[over{n}];[orig{n}][over{n}]blend=all_mode={}:enable='gte(t,{delay})*lt(t,{end})'[v{top}]",x.blend))
            } else {
                lines.push(format!("[{base}][layer{n}]overlay={xy}:format=auto:eof_action=pass:enable='gte(t,{delay})*lt(t,{end})'[v{top}]"))
            }
        }
    }
    if video {
        lines.push(format!("[v{top}]fps={},setsar=1[v]", o.fps))
    }
    if audio {
        lines.push(format!(
            "{}amix=inputs={}:normalize=0:duration=first[main]",
            aud.concat(),
            aud.len()
        ));
        if duck.is_empty() {
            lines.push("[main]anull[a]".into())
        } else {
            lines.push(format!("{}amix=inputs={}:normalize=0[music];[main]asplit[voice][key];[music][key]sidechaincompress=threshold=0.025:ratio=8:release=450[bed];[voice][bed]amix=inputs=2:normalize=0:duration=first[a]",duck.concat(),duck.len()))
        }
    }
    fs::write(dir.join("graph.txt"), lines.join(";\n"))?;
    c.args(["-filter_complex_script", "graph.txt"]);
    if mode == "both" {
        return Ok(());
    }
    if video {
        c.args(["-map", "[v]"]);
    }
    if audio {
        c.args(["-map", "[a]"]);
    }
    Ok(())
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
    Ok(o)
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
    let tmp = tempfile::tempdir_in(path.parent().unwrap())?;
    let dir = tmp.path();
    let mut files = vec![];
    let mut a = o.start;
    while a < o.end {
        let mut b = (a + (p.settings.fps * 30.).round() as i64).min(o.end);
        let mut starts: Vec<_> = p
            .clips
            .iter()
            .filter(|x| x.start > a && x.start < b)
            .map(|x| x.start)
            .collect();
        starts.sort();
        if starts.len() > 24 {
            b = starts[24]
        }
        // Reverse buffers decoded frames. Bound memory per source instead of retaining 30 seconds of 8K.
        for clip in &p.clips {
            if clip.speed >= 0. || clip.disabled || clip.start >= b || clip.end() <= a {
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
        let chunk = Output {
            start: a,
            end: b,
            ..o.clone()
        };
        let mut c = ff();
        c.current_dir(dir).args(["-filter_complex_threads", "2"]);
        graph(s, p, &chunk, dir, &mut c, mode)?;
        let name = format!(
            "chunk{}.{}",
            files.len(),
            if mode == "png" { "png" } else { "mkv" }
        );
        match mode {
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
                if o.codec.starts_with("lib") {
                    c.args(["-preset", if o.preview { "ultrafast" } else { "medium" }]);
                    if o.mbps == 0 {
                        c.args(["-crf", &o.crf.to_string()]);
                    }
                }
                if o.mbps > 0 || !o.codec.starts_with("lib") && o.codec != "prores_ks" {
                    c.args([
                        "-b:v",
                        &format!("{}M", if o.mbps > 0 { o.mbps } else { 20 }),
                    ]);
                }
                c.args(["-c:a", "pcm_s24le"]);
            }
        }
        c.arg(&name);
        run(&mut c, cancel)?;
        files.push(format!(
            "file '{name}'\nduration {:.9}",
            (b - a) as f64 / p.settings.fps
        ));
        a = b;
        progress((a - o.start) as f64 / (o.end - o.start) as f64 * 0.95)
    }
    let dest = if mode == "png" {
        dir.join("chunk0.png")
    } else {
        fs::write(dir.join("list.txt"), files.join("\n"))?;
        let dest = dir.join(format!("result.{mode}"));
        let mut c = ff();
        c.current_dir(dir)
            .args(["-f", "concat", "-i", "list.txt", "-c:v", "copy"]);
        if mode == "wav" {
            c.args(["-c:a", "copy"]);
        } else {
            c.args([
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
        run(c.arg(&dest), cancel)?;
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
pub struct Frames {
    pub rgb: Vec<u8>,
    pub samples: Vec<f32>,
    pub size: [usize; 2],
    pub first: i64,
    pub count: usize,
}
pub fn frames(
    s: &Store,
    p: &Project,
    start: i64,
    count: i64,
    width: u32,
    proxy: bool,
    cancel: &Cancel,
) -> Result<Frames> {
    let width = width.min(
        ((1280.0 * p.settings.width as f64 / p.settings.height as f64 / 2.).round() as u32 * 2)
            .max(16),
    );
    let height = ((width as f64 * p.settings.height as f64 / p.settings.width as f64 / 2.).round()
        as u32
        * 2)
    .max(16);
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
    c.current_dir(dir).args(["-filter_complex_threads", "2"]);
    graph(
        s,
        p,
        &o,
        dir,
        &mut c,
        if count == 1 { "png" } else { "both" },
    )?;
    if count > 1 {
        c.args([
            "-map", "[v]", "-pix_fmt", "rgb24", "-f", "rawvideo", "v.raw", "-map", "[a]", "-ac",
            "2", "-ar", "48000", "-f", "f32le", "a.raw",
        ]);
    } else {
        c.args(["-pix_fmt", "rgb24", "-f", "rawvideo", "v.raw"]);
    }
    run(&mut c, cancel)?;
    let rgb = fs::read(dir.join("v.raw"))?;
    let samples = if count == 1 {
        vec![]
    } else {
        fs::read(dir.join("a.raw"))?
            .chunks_exact(4)
            .map(|b| f32::from_le_bytes(b.try_into().unwrap()))
            .collect()
    };
    let size = [width as usize, height as usize];
    let count = rgb.len() / (size[0] * size[1] * 3);
    ensure!(count > 0, "no preview frame");
    Ok(Frames {
        rgb,
        samples,
        size,
        first: start,
        count,
    })
}
