use super::*;
use std::{
    io::Read,
    sync::atomic::{AtomicU32, Ordering},
};

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Decode {
    Cuda,
    Qsv,
    Vaapi,
    VideoToolbox,
    Auto,
    Cpu,
}

// Only move the existing fit before the CPU filters when there is no
// source-space operation, aspect rounding, HDR conversion or rotation.
pub(super) fn can_scale(m: &Media, x: &Clip, w: u32, h: u32) -> bool {
    if m.raw
        || m.spherical
        || m.width <= w
        || m.height <= h
        || u64::from(m.width) * u64::from(h) != u64::from(m.height) * u64::from(w)
        || ["left", "right", "top", "bottom"]
            .iter()
            .any(|k| x.keys.contains_key(*k) || x.at(k, 0., 0.) != 0.)
    {
        return false;
    }
    let Some(v) = m.metadata["streams"]
        .as_array()
        .and_then(|a| a.iter().find(|v| v["codec_type"] == "video"))
    else {
        return false;
    };
    matches!(v["pix_fmt"].as_str(), Some("yuv420p" | "yuv420p10le"))
        && !matches!(v["color_range"].as_str(), Some("pc" | "jpeg"))
        && matches!(
            v["field_order"].as_str(),
            None | Some("unknown" | "progressive")
        )
        && matches!(
            v["codec_name"].as_str(),
            Some("h264" | "hevc" | "av1" | "vp9")
        )
        && !matches!(
            v["color_transfer"].as_str(),
            Some("smpte2084" | "arib-std-b67")
        )
        && v["tags"]["rotate"].is_null()
        && !v["side_data_list"]
            .as_array()
            .is_some_and(|a| a.iter().any(|d| !d["rotation"].is_null()))
}

// The filter list is a build capability, not evidence of a working driver.
// Try real media and retire failing scaler paths for this session.
static FAILED: AtomicU32 = AtomicU32::new(0);
impl Decode {
    pub(super) fn scaler(self) -> Option<(&'static str, &'static str, &'static str)> {
        match self {
            Self::Cuda => Some(("cuda", "scale_cuda", ":interp_algo=bicubic")),
            Self::Qsv => Some(("qsv", "scale_qsv", ":mode=hq")),
            Self::Vaapi => Some(("vaapi", "scale_vaapi", "")),
            Self::VideoToolbox => Some(("videotoolbox", "scale_vt", "")),
            _ => None,
        }
    }
}

fn preferred() -> Decode {
    static FILTERS: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    if std::env::var_os("ADOVINCI_CPU_PREVIEW").is_some() {
        return Decode::Cpu;
    }
    let filters = FILTERS.get_or_init(|| {
        ff().arg("-filters")
            .output()
            .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
            .unwrap_or_default()
    });
    let failed = FAILED.load(Ordering::Relaxed);
    for mode in [
        Decode::VideoToolbox,
        Decode::Cuda,
        Decode::Vaapi,
        Decode::Qsv,
    ] {
        if (mode == Decode::VideoToolbox) != cfg!(target_os = "macos")
            || (mode == Decode::Vaapi && !cfg!(target_os = "linux"))
            || failed & (1 << mode as u32) != 0
        {
            continue;
        }
        if let Some((_, filter, _)) = mode.scaler()
            && filters.contains(&format!(" {filter} "))
        {
            return mode;
        }
    }
    Decode::Auto
}

pub fn monitor_frames(
    s: &Store,
    p: &Project,
    start: i64,
    count: i64,
    size: [u32; 2],
    proxy: bool,
    audio: bool,
    use_native: bool,
    cancel: &Cancel,
) -> Result<Frames> {
    let mut result = None;
    stream_blocks(
        s,
        p,
        start,
        &[count],
        size,
        proxy,
        audio,
        use_native,
        cancel,
        |data| {
            result = Some(data);
            true
        },
    )?;
    result.context("Missing monitor frame")
}

// Counts are in timeline order. A failed device can be retried without
// submitting any already published video or PCM a second time.
pub fn stream_blocks(
    s: &Store,
    p: &Project,
    start: i64,
    counts: &[i64],
    size: [u32; 2],
    proxy: bool,
    audio: bool,
    use_native: bool,
    cancel: &Cancel,
    mut send: impl FnMut(Frames) -> bool + Send,
) -> Result<()> {
    ensure!(
        !counts.is_empty() && counts.iter().all(|&n| n > 0),
        "Invalid preview interval"
    );
    let [width, height] = size;
    let mut o = normalize(
        p,
        Output {
            start,
            end: start + counts.iter().sum::<i64>(),
            width,
            height,
            preview: proxy,
            ..Default::default()
        },
    )?;
    let dir = tempfile::tempdir()?;
    let fps = p.settings.fps;
    let samples_at = |at| 2 * sample_span(start, at, fps, 48000.) as usize;
    let pcm = if audio {
        monitor_pcm(s, p, &o, dir.path(), cancel)?
    } else {
        vec![]
    };
    let mut mode = preferred();
    let mut done = 0;
    let mut try_native = use_native && mode != Decode::Cpu && native::native_available();
    loop {
        cancel.checkpoint()?;
        let mut session = if try_native {
            native::open(s, p, &o, start, dir.path(), true, cancel).ok()
        } else {
            None
        };
        let mut c = ff();
        c.current_dir(dir.path()).args([
            "-filter_complex_threads",
            if p.settings.battery { "2" } else { "4" },
        ]);
        let inputs = if let Some(run) = &session {
            run.inputs.clone()
        } else {
            make_graph(s, p, &o, dir.path(), &mut c, "png", start, Some(mode), None)?
        };
        let scaled = c.get_args().any(|arg| arg == "-hwaccel_output_format");
        c.args([
            "-pix_fmt",
            "rgb24",
            "-threads:v",
            "1",
            "-f",
            "rawvideo",
            "pipe:1",
        ]);
        let size = [width as usize, height as usize];
        let mut collect = |reader: &mut dyn FnMut(&mut [u8]) -> Result<()>| -> Result<Frames> {
            let mut at = o.start;
            loop {
                let count = counts[done] as usize;
                let end = at + count as i64;
                let bytes = count
                    .checked_mul(size[0] * size[1] * 3)
                    .context("Monitor buffer too large")?;
                let mut rgb = Vec::new();
                rgb.try_reserve_exact(bytes)?;
                rgb.resize(bytes, 0);
                reader(&mut rgb)?;
                let samples = if audio {
                    pcm[4 * samples_at(at)..4 * samples_at(end)]
                        .chunks_exact(4)
                        .map(|b| f32::from_le_bytes(b.try_into().unwrap()))
                        .collect()
                } else {
                    vec![]
                };
                let data = Frames {
                    inputs: inputs.clone(),
                    rgb,
                    samples,
                    size,
                    first: at,
                    count,
                };
                if end == o.end {
                    return Ok(data);
                }
                cancel.checkpoint()?;
                ensure!(send(data), "Monitor closed");
                done += 1;
                at = end;
            }
        };
        let result = if let Some(run) = &mut session {
            let stride = size[0] * size[1] * 3;
            collect(&mut |buf| {
                for frame in buf.chunks_exact_mut(stride) {
                    run.next(frame)?;
                }
                Ok(())
            })
            .and_then(|last| {
                run.finish()?;
                Ok(last)
            })
        } else {
            preview_pipe(&mut c, cancel, |mut pipe| {
                let last = collect(&mut |buf| Ok(pipe.read_exact(buf)?))?;
                ensure!(pipe.read(&mut [0])? == 0, "Extra monitor picture");
                Ok(last)
            })
        };
        cancel.checkpoint()?;
        match result {
            Ok(last) => {
                ensure!(send(last), "Monitor closed");
                return Ok(());
            }
            Err(_) if session.is_some() => {
                try_native = false;
                o.start = start + counts[..done].iter().sum::<i64>();
            }
            Err(err) if mode == Decode::Cpu || inputs.iter().all(|i| i.still) => return Err(err),
            Err(_) => {
                mode = if scaled {
                    FAILED.fetch_or(1 << mode as u32, Ordering::Relaxed);
                    preferred()
                } else {
                    Decode::Cpu
                };
                o.start = start + counts[..done].iter().sum::<i64>();
            }
        }
    }
}

fn monitor_pcm(s: &Store, p: &Project, o: &Output, dir: &Path, cancel: &Cancel) -> Result<Vec<u8>> {
    let start = o.start;
    let expected = sample_span(start, o.end, p.settings.fps, 48000.) as usize * 8;
    let pcm = if !p.clips.iter().any(|x| {
        !x.disabled
            && x.start < o.end
            && x.end() > start
            && p.track(&x.track)
                .is_ok_and(|t| t.kind == "audio" && !t.mute)
    }) {
        vec![0; expected]
    } else {
        let mut c = ff();
        c.current_dir(dir).args(["-filter_complex_threads", "2"]);
        make_graph(s, p, o, dir, &mut c, "wav", start, Some(Decode::Cpu), None)?;
        let raw = preview_rgb(
            c.args(["-ac", "2", "-f", "f32le", "pipe:1"]),
            cancel,
            expected,
        )?;
        ensure!(raw.len() == expected, "Incomplete monitor audio at {start}");
        raw
    };
    Ok(pcm)
}
pub fn scrub_samples(
    s: &Store,
    p: &Project,
    start: i64,
    count: i64,
    proxy: bool,
    cancel: &Cancel,
) -> Result<Vec<f32>> {
    let dir = tempfile::tempdir()?;
    let o = Output {
        start,
        end: start + count,
        preview: proxy,
        ..Default::default()
    };
    Ok(monitor_pcm(s, p, &o, dir.path(), cancel)?
        .chunks_exact(4)
        .map(|bytes| f32::from_le_bytes(bytes.try_into().unwrap()))
        .collect())
}
