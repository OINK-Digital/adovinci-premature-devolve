pub fn analyze(s: &Store, m: &Media, cancel: &Cancel) -> Result<Value> {
    let dir = cache(s, m);
    fs::create_dir_all(&dir)?;
    let index = dir.join("index.json");
    let path = s.locate(m, true)?;
    let hash = fingerprint(&path)?;
    if let Ok(bytes) = fs::read(&index)
        && let Ok(v) = serde_json::from_slice::<Value>(&bytes)
        && v["fingerprint"] == hash
        && v["original"] == m.fingerprint
        && v["analysis_version"] == 2
        && (m.width == 0 || crate::board::complete(&dir, &v))
    {
        if m.audio && !dir.join("wave400.bin").is_file() {
            waveform(s, m, cancel)?;
        }
        return Ok(v);
    }
    let mut result = json!({"analysis_version":2,"fingerprint":hash,"original":m.fingerprint,"source":m.id,"inferred":{}});
    let mut video_scan = None;
    if m.width > 0 {
        let mut c = ff();
        c.arg("-ss")
            .arg(if m.still {
                "0".into()
            } else {
                (m.duration * 0.25).min(3.).to_string()
            })
            .arg("-i")
            .arg(&path)
            .args([
                "-frames:v",
                "1",
                "-vf",
                "scale=320:-2",
                "-f",
                "image2pipe",
                "-c:v",
                "mjpeg",
                "pipe:1",
            ]);
        let out = c.output()?;
        ensure!(out.status.success(), "thumbnail failed");
        write(&dir.join("thumb.jpg"), &out.stdout, true)?;
        let img = image::load_from_memory(&out.stdout)?.to_rgb8();
        let mut avg = [0.; 3];
        for p in img.pixels() {
            for i in 0..3 {
                avg[i] += p[i] as f64 / (img.width() * img.height()) as f64
            }
        }
        result["inferred"]["rgb"] = json!(avg);
        let mut board = crate::board::Board::new(&dir, &hash, img.width(), img.height());
        let mut colour = vec![];
        if !m.still {
            let mut reader = crate::segments::Scan::new(s, m, true, cancel)?;
            let mut pixels = vec![0u8; crate::board::BYTES];
            let mut prev = [0u8; 576];
            let mut scenes = vec![];
            let mut motion = vec![];
            let mut n = 0;
            loop {
                match reader.read_exact(&mut pixels) {
                    Ok(()) => {}
                    Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
                    Err(e) => return Err(e.into()),
                }
                cancel.checkpoint()?;
                let img = image::RgbImage::from_raw(256, 144, pixels).unwrap();
                let mut buf = [0u8; 576];
                for (i, v) in buf.iter_mut().enumerate() {
                    let [r, g, b] = img
                        .get_pixel((i % 32 * 8 + 4) as u32, (i / 32 * 8 + 4) as u32)
                        .0;
                    *v = ((54 * r as u32 + 183 * g as u32 + 19 * b as u32) / 256) as u8;
                }
                let diff = buf
                    .iter()
                    .zip(prev)
                    .map(|(a, b)| a.abs_diff(b) as usize)
                    .sum::<usize>()
                    / 576;
                if n == 0 || diff > 38 {
                    scenes.push(n as f64 / 2.)
                }
                if let Some(sample) = board.add(n, diff > 38, &img)? {
                    colour.push(sample);
                }
                pixels = img.into_raw();
                motion.push(if n == 0 { 0 } else { diff });
                prev = buf;
                n += 1
            }
            video_scan = Some(reader);
            result["inferred"]["scenes"] = json!(scenes);
            result["inferred"]["activity"] = crate::signals::activity(&motion, m.duration);
            result["inferred"]["motion_2hz"] = json!(motion);
        }
        if colour.is_empty() {
            let mut tile = image::RgbImage::new(256, 144);
            let scaled = image::DynamicImage::ImageRgb8(img)
                .thumbnail(256, 144)
                .into_rgb8();
            image::imageops::replace(
                &mut tile,
                &scaled,
                ((256 - scaled.width()) / 2).into(),
                ((144 - scaled.height()) / 2).into(),
            );
            if let Some(sample) = board.add(0, false, &tile)? {
                colour.push(sample);
            }
        }
        result["storyboard"] = board.finish()?;
        result["inferred"]["colour"] = json!(colour);
    }
    if m.audio {
        let audio = scan_audio(s, m, cancel, &mut result)?;
        write(&index, &serde_json::to_vec(&result)?, true)?;
        audio.clear();
    } else {
        write(&index, &serde_json::to_vec(&result)?, true)?;
    }
    if let Some(scan) = video_scan {
        scan.clear()
    }
    Ok(result)
}
pub fn waveform(s: &Store, m: &Media, cancel: &Cancel) -> Result<()> {
    let mut scratch = json!({"inferred":{}});
    scan_audio(s, m, cancel, &mut scratch)?.clear();
    Ok(())
}
fn scan_audio<'a>(
    s: &Store,
    m: &Media,
    cancel: &'a Cancel,
    result: &mut Value,
) -> Result<crate::segments::Scan<'a>> {
    let dir = cache(s, m);
    fs::create_dir_all(&dir)?;
    let mut reader = crate::segments::Scan::new(s, m, false, cancel)?;
    let mut buf = [0u8; 800];
    let mut power = vec![];
    let mut peaks = vec![];
    let mut detail = vec![];
    let mut beats = vec![];
    let mut silence = vec![];
    let mut quiet = 0;
    let mut sum = 0f64;
    let mut samples = 0usize;
    let mut max = 0f64;
    let mut mean = 0.;
    loop {
        let mut used = 0;
        while used < buf.len() {
            let n = reader.read(&mut buf[used..])?;
            if n == 0 {
                break;
            }
            used += n;
        }
        if used == 0 {
            break;
        }
        let buf = &buf[..used];
        for window in buf.chunks(40) {
            let (mut neg, mut pos) = (0i32, 0i32);
            for pair in window.chunks_exact(2) {
                let v = i16::from_le_bytes([pair[0], pair[1]]) as i32;
                neg = neg.max(-v);
                pos = pos.max(v);
            }
            detail.extend([(neg / 128).min(255) as u8, (pos / 128).min(255) as u8]);
        }
        cancel.checkpoint()?;
        let before = sum;
        for pair in buf.chunks_exact(2) {
            let v = i16::from_le_bytes([pair[0], pair[1]]) as f64 / 32768.;
            sum += v * v;
            max = max.max(v.abs());
            samples += 1
        }
        power.push((sum - before) / (buf.len() / 2).max(1) as f64);
        let peak = buf
            .chunks_exact(2)
            .map(|p| i16::from_le_bytes([p[0], p[1]]).unsigned_abs() / 129)
            .max()
            .unwrap_or(0);
        let i = peaks.len();
        if peak < 5 {
            quiet += 1
        } else {
            if quiet >= 10 {
                silence.push([(i - quiet) as f64 / 20., i as f64 / 20.])
            }
            quiet = 0
        }
        if peak as f64 > mean * 1.8
            && peak > 32
            && beats
                .last()
                .is_none_or(|t: &f64| i as f64 / 20. - *t > 0.22)
        {
            beats.push(i as f64 / 20.)
        }
        mean = mean * 0.9 + peak as f64 * 0.1;
        peaks.push(peak)
    }

    if quiet >= 10 {
        silence.push([(peaks.len() - quiet) as f64 / 20., m.duration])
    }
    result["peak_dbfs"] = json!(20. * max.max(0.000001).log10());
    result["rms_dbfs"] = json!(10. * (sum / samples.max(1) as f64).max(1e-12).log10());
    result["waveform_20hz"] = json!(peaks);
    result["inferred"]["silence"] = json!(silence);
    result["inferred"]["onsets"] = json!(beats);
    let db = |slice: &[f64]| {
        10. * (slice.iter().sum::<f64>() / slice.len().max(1) as f64)
            .max(1e-12)
            .log10()
    };
    let energy = power.chunks(20).map(db).collect::<Vec<_>>();
    let mut ordered = energy.clone();
    ordered.sort_by(f64::total_cmp);
    result["inferred"]["noise_floor_dbfs"] = json!(ordered.get(ordered.len() / 10));
    result["inferred"]["energy_dbfs_1hz"] = json!(energy);
    if m.width == 0 {
        result["inferred"]["music"] = crate::signals::music(&detail, &energy);
    }

    write(&dir.join("wave400.bin"), &detail, true)?;
    Ok(reader)
}
pub fn transcript(s: &Store, m: &Media, cancel: &Cancel) -> Result<Value> {
    crate::speech::transcribe(s, m, cancel, false)
}

use crate::{model::*, store::*};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{
    fs::{self, File},
    io::{Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU32, Ordering},
    },
    thread,
    time::Duration,
};
#[derive(Default)]
pub struct Control {
    cancelled: AtomicBool,
    paused: AtomicBool,
    basis_points: AtomicU32,
    restored: AtomicU32,
    native_runs: AtomicU32,
    fallback_runs: AtomicU32,
}
pub type Cancel = Arc<Control>;
impl Control {
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Release)
    }
    pub fn cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Acquire)
    }
    pub fn pause(&self, value: bool) {
        self.paused.store(value, Ordering::Release)
    }
    pub fn paused(&self) -> bool {
        self.paused.load(Ordering::Acquire)
    }
    pub fn set_progress(&self, fraction: f64) {
        self.basis_points.store(
            (fraction * 10000.).clamp(0., 9999.) as u32,
            Ordering::Relaxed,
        );
    }
    pub(crate) fn record_video_run(&self, native: bool) {
        let count = if native {
            &self.native_runs
        } else {
            &self.fallback_runs
        };
        count.fetch_add(1, Ordering::Relaxed);
    }
    pub fn video_runs(&self) -> String {
        let n = self.native_runs.load(Ordering::Relaxed);
        let f = self.fallback_runs.load(Ordering::Relaxed);
        if n + f == 0 {
            String::new()
        } else {
            format!(" · {n} native sections · {f} standard sections")
        }
    }
    pub fn restored(&self) -> u32 {
        self.restored.load(Ordering::Relaxed)
    }
    pub(crate) fn reuse(&self) {
        self.restored.fetch_add(1, Ordering::Relaxed);
    }
    pub fn progress(&self) -> f64 {
        self.basis_points.load(Ordering::Relaxed) as f64 / 10000.
    }
    pub fn checkpoint(&self) -> Result<()> {
        while self.paused() && !self.cancelled() {
            thread::sleep(Duration::from_millis(25))
        }
        ensure!(!self.cancelled(), "cancelled");
        Ok(())
    }
}

pub fn command(program: &str) -> Command {
    #[cfg(target_os = "macos")]
    let absolute = [
        "/opt/homebrew/opt/ffmpeg-full/bin",
        "/opt/homebrew/bin",
        "/usr/local/bin",
    ]
    .iter()
    .map(|d| Path::new(d).join(program))
    .find(|p| p.is_file());
    #[cfg(target_os = "macos")]
    let program = absolute.as_deref().unwrap_or_else(|| Path::new(program));
    let mut c = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x08000000);
    }
    c
}
pub fn ff() -> Command {
    let mut c = command("ffmpeg");
    c.args(["-nostdin", "-hide_banner", "-loglevel", "error", "-n"]);
    c
}
pub fn run(c: &mut Command, cancel: &Cancel) -> Result<()> {
    run_with_tick(c, cancel, || {})
}
pub(crate) fn run_with_tick(c: &mut Command, cancel: &Cancel, tick: impl FnMut()) -> Result<()> {
    cancel.checkpoint()?;
    let f = tempfile::tempfile()?;
    let child = c.stdout(Stdio::null()).stderr(f.try_clone()?).spawn()?;
    wait_for_command(child, f, cancel, tick)
}

// Drain stdout concurrently so an interrupted seek can kill a decoder even
// when the pipe is blocked. The graph bounds this stream to the requested span.
pub(crate) fn preview_rgb(c: &mut Command, cancel: &Cancel, bytes: usize) -> Result<Vec<u8>> {
    preview_pipe(c, cancel, move |pipe| {
        let mut rgb = Vec::new();
        rgb.try_reserve_exact(bytes.saturating_add(1))?;
        pipe.take(bytes as u64 + 1).read_to_end(&mut rgb)?;
        Ok(rgb)
    })
}

pub(crate) fn preview_pipe<T: Send>(
    c: &mut Command,
    cancel: &Cancel,
    read: impl FnOnce(std::process::ChildStdout) -> Result<T> + Send,
) -> Result<T> {
    cancel.checkpoint()?;
    let f = tempfile::tempfile()?;
    let mut child = c.stdout(Stdio::piped()).stderr(f.try_clone()?).spawn()?;
    let pipe = child.stdout.take().context("missing preview pipe")?;
    thread::scope(|scope| {
        let reader = scope.spawn(move || read(pipe));
        let status = wait_for_command(child, f, cancel, || {});
        let result = reader
            .join()
            .map_err(|_| anyhow::anyhow!("preview reader stopped"))?;
        status?;
        result
    })
}

pub(crate) fn wait_for_command(
    mut child: std::process::Child,
    mut f: File,
    cancel: &Cancel,
    mut tick: impl FnMut(),
) -> Result<()> {
    let mut last = std::time::Instant::now();
    loop {
        if cancel.cancelled() {
            let _ = child.kill();
            let _ = child.wait();
            anyhow::bail!("cancelled")
        }
        if let Some(status) = child.try_wait()? {
            if !status.success() {
                let mut msg = String::new();
                f.rewind()?;
                f.take(8192).read_to_string(&mut msg)?;
                anyhow::bail!("{status} {msg}")
            }
            return cancel.checkpoint();
        }
        if last.elapsed() >= Duration::from_millis(100) {
            tick();
            last = std::time::Instant::now();
        }
        thread::sleep(Duration::from_millis(20))
    }
}
pub fn cache(s: &Store, m: &Media) -> PathBuf {
    s.data().join(&m.id)
}
pub fn fingerprint(path: &Path) -> Result<String> {
    let mut f = File::open(path)?;
    let len = f.metadata()?.len();
    let mut h = blake3::Hasher::new();
    h.update(&len.to_le_bytes());
    for pos in [0, len / 2, len.saturating_sub(65536)] {
        f.seek(SeekFrom::Start(pos))?;
        let mut buf = vec![0; 65536.min((len - pos) as usize)];
        f.read_exact(&mut buf)?;
        h.update(&buf);
    }
    Ok(h.finalize().to_hex().to_string())
}
fn ext(p: &Path) -> String {
    p.extension()
        .unwrap_or_default()
        .to_string_lossy()
        .to_lowercase()
}
pub fn files(paths: &[PathBuf]) -> Vec<PathBuf> {
    let mut list = vec![];
    for p in paths {
        if p.is_file() {
            list.push(p.clone());
            continue;
        }
        for entry in walkdir::WalkDir::new(p)
            .into_iter()
            .filter_entry(|e| !e.file_name().to_string_lossy().ends_with(".ado.data"))
            .flatten()
        {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy();
            if entry.file_type().is_file()
                && !name.starts_with("LRV_")
                && !name.ends_with(".proxy.mp4")
                && matches!(
                    ext(path).as_str(),
                    "mp4"
                        | "mov"
                        | "mkv"
                        | "m4v"
                        | "webm"
                        | "mp3"
                        | "wav"
                        | "aac"
                        | "m4a"
                        | "flac"
                        | "png"
                        | "jpg"
                        | "jpeg"
                        | "webp"
                        | "insv"
                        | "avi"
                        | "mts"
                )
            {
                if ext(path) == "insv"
                    && name.contains("_10_")
                    && path.with_file_name(name.replace("_10_", "_00_")).is_file()
                {
                    continue;
                }
                list.push(entry.into_path())
            }
        }
    }
    list.sort();
    list.dedup();
    list
}
fn tag(data: &Value, key: &str) -> String {
    data.as_object()
        .and_then(|obj| obj.iter().find(|(k, _)| k.eq_ignore_ascii_case(key)))
        .and_then(|(_, v)| v.as_str())
        .unwrap_or_default()
        .into()
}
fn decimal(v: &Value) -> f64 {
    v.as_str()
        .and_then(|s| s.parse().ok())
        .or_else(|| v.as_f64())
        .unwrap_or_default()
}
pub(crate) fn inspect(store: &Store, p: &Path) -> Result<Media> {
    let out = command("ffprobe")
        .args([
            "-v",
            "error",
            "-show_format",
            "-show_streams",
            "-of",
            "json",
        ])
        .arg(p)
        .output()
        .context("install ffprobe")?;
    ensure!(
        out.status.success(),
        "{}: {}",
        p.display(),
        String::from_utf8_lossy(&out.stderr)
    );
    let mut meta: Value = serde_json::from_slice(&out.stdout)?;
    if let Some(obj) = meta["format"].as_object_mut() {
        obj.remove("filename");
    }
    let streams = meta["streams"].as_array().context("no streams")?;
    let v = streams
        .iter()
        .find(|s| s["codec_type"] == "video" && s["disposition"]["attached_pic"] != 1)
        .unwrap_or(&Value::Null);
    let audio = streams.iter().any(|s| s["codec_type"] == "audio");
    let width = v["width"].as_u64().unwrap_or_default() as u32;
    let height = v["height"].as_u64().unwrap_or_default() as u32;
    ensure!(width > 0 || audio, "no video or audio");
    let still = matches!(ext(p).as_str(), "png" | "jpg" | "jpeg" | "webp");
    let duration = if still {
        5.
    } else {
        decimal(&meta["format"]["duration"]).max(decimal(&v["duration"]))
    };
    ensure!(duration > 0., "unknown duration");
    let rate = tag(v, "avg_frame_rate");
    let fps = rate
        .split_once('/')
        .map(|(a, b)| a.parse::<f64>().unwrap_or(0.) / b.parse::<f64>().unwrap_or(1.).max(1.))
        .unwrap_or(0.);
    let tags = &meta["format"]["tags"];
    let find = |keys: &[&str]| {
        keys.iter()
            .flat_map(|k| [tag(tags, k), tag(&v["tags"], k)])
            .find(|s| !s.is_empty())
            .unwrap_or_default()
    };
    let raw = ext(p) == "insv";
    let name = p
        .file_name()
        .context("file name")?
        .to_string_lossy()
        .to_string();
    let mut camera = find(&["com.apple.quicktime.model", "model", "camera_model", "make"]);
    if raw
        && meta
            .to_string()
            .to_ascii_lowercase()
            .contains("insta360 x4")
    {
        camera = "Insta360 X4".into()
    }
    if camera.is_empty() {
        camera = if raw {
            "Insta360".into()
        } else if name.starts_with("DJI") {
            "DJI".into()
        } else {
            "Unknown".into()
        }
    }
    let recorded = find(&["com.apple.quicktime.creationdate", "creation_time", "date"]);
    let timestamp = chrono::DateTime::parse_from_rfc3339(&recorded)
        .ok()
        .map(|d| d.timestamp())
        .or_else(|| {
            let stamp = name.strip_prefix("VID_")?.get(..15)?;
            chrono::NaiveDateTime::parse_from_str(stamp, "%Y%m%d_%H%M%S")
                .ok()
                .map(|d| d.and_utc().timestamp())
        })
        .unwrap_or_else(|| {
            fs::metadata(p)
                .ok()
                .and_then(|m| m.modified().ok())
                .map(|t| chrono::DateTime::<chrono::Utc>::from(t).timestamp())
                .unwrap_or_default()
        });
    Ok(Media {
        id: uid(),
        path: store.relative(p),
        name,
        camera,
        recorded,
        timestamp,
        duration,
        width,
        height,
        fps,
        audio,
        still,
        spherical: raw || meta.to_string().contains("Spherical Mapping"),
        raw,
        fingerprint: fingerprint(p)?,
        metadata: meta,
        ..Default::default()
    })
}
pub fn probe(store: &Store, path: &Path) -> Result<Media> {
    let canonical = fs::canonicalize(path)?;
    let p = dunce::simplified(&canonical);
    let mut m = inspect(store, p)?;
    let stem = p.file_stem().unwrap().to_string_lossy();
    if m.raw {
        let other = p.with_file_name(m.name.replace("_00_", "_10_"));
        if other != p && other.is_file() {
            m.lens = store.relative(&other)
        }
    }
    for base in [
        stem.to_string(),
        stem.replace("VID_", "LRV_").replace("_00_", "_11_"),
        stem.replace("VID_", "LRV_").replace("_00_", "_01_"),
    ] {
        for suffix in ["proxy.mp4", "lrv", "LRV", "insv"] {
            if suffix == "insv" && !base.starts_with("LRV_") {
                continue;
            }
            let candidate = p.with_file_name(format!("{base}.{suffix}"));
            if candidate == p || !candidate.is_file() {
                continue;
            }
            if suffix != "proxy.mp4" {
                m.lrv = store.relative(&candidate)
            }
            if let Ok(q) = inspect(store, &candidate) {
                if (q.duration - m.duration).abs() < 0.15
                    && (!m.audio || q.audio)
                    && (!m.spherical
                        || q.width == 2 * q.height
                            && (suffix == "proxy.mp4"
                                || q.metadata.to_string().contains("Spherical Mapping")))
                {
                    m.proxy = q.path;
                    return Ok(m);
                }
            }
        }
    }
    Ok(m)
}
/// Drain a fragmented MP4 into a private file. When the reader waits, the bounded
/// OS pipe fills and FFmpeg stops producing packets without losing encoder state.
fn encode_proxy(cmd: &mut Command, path: &Path, duration: f64, cancel: &Cancel) -> Result<()> {
    encode_range(cmd, path, duration, cancel, 0., 1.)
}
pub(crate) fn encode_range(
    cmd: &mut Command,
    path: &Path,
    duration: f64,
    cancel: &Cancel,
    base: f64,
    span: f64,
) -> Result<()> {
    cancel.checkpoint()?;
    let mut file = File::create_new(path)?;
    let report = path.with_extension("progress");
    let mut errors = tempfile::tempfile()?;
    let mut child = cmd
        .args([
            "-bf",
            "0",
            "-movflags",
            "+frag_keyframe+delay_moov+default_base_moof",
            "-use_editlist",
            "1",
            "-avoid_negative_ts",
            "disabled",
            "-frag_duration",
            "250000",
            "-progress",
        ])
        .arg(&report)
        .args(["-f", "mp4", "pipe:1"])
        .stdout(Stdio::piped())
        .stderr(errors.try_clone()?)
        .spawn()?;
    let mut pipe = child.stdout.take().context("missing proxy stream")?;
    let (status, copy) = thread::scope(|scope| -> Result<_> {
        let writer = scope.spawn(move || -> Result<()> {
            let mut buffer = [0u8; 65536];
            loop {
                cancel.checkpoint()?;
                let n = pipe.read(&mut buffer)?;
                if n == 0 {
                    break;
                }
                file.write_all(&buffer[..n])?;
            }
            file.sync_all()?;
            Ok(())
        });
        let mut sampled = std::time::Instant::now();
        let status = loop {
            // Dropping the reader closes the pipe on write failure.
            if cancel.cancelled() {
                let _ = child.kill();
            }
            if let Some(status) = child.try_wait()? {
                break status;
            }
            if sampled.elapsed() >= Duration::from_millis(400) {
                sampled = std::time::Instant::now();
                if let Ok(mut report) = File::open(&report) {
                    let size = report.metadata().map_or(0, |m| m.len());
                    let _ = report.seek(SeekFrom::Start(size.saturating_sub(2048)));
                    let mut tail = String::new();
                    let _ = report.read_to_string(&mut tail);
                    if let Some(us) = tail
                        .lines()
                        .rev()
                        .find_map(|line| line.strip_prefix("out_time_us=")?.parse::<f64>().ok())
                    {
                        cancel.set_progress(base + span * (us / 1e6 / duration).clamp(0., 1.));
                    }
                }
            }
            thread::sleep(Duration::from_millis(30));
        };
        Ok((
            status,
            writer
                .join()
                .map_err(|_| anyhow::anyhow!("proxy writer stopped"))?,
        ))
    })?;
    cancel.checkpoint()?;
    copy?;
    if !status.success() {
        errors.rewind()?;
        let mut msg = String::new();
        errors.take(8192).read_to_string(&mut msg)?;
        anyhow::bail!("proxy encoder {status} {msg}")
    }
    Ok(())
}
pub fn prepare(
    s: &Store,
    m: &Media,
    settings: &Settings,
    cancel: &Cancel,
    force: bool,
) -> Result<Value> {
    let dir = cache(s, m);
    fs::create_dir_all(&dir)?;
    let mut m = m.clone();
    if m.raw && !s.resolve(&m.sphere).is_file() {
        let sdk = std::env::var("INSTA360_SDK_CLI")
            .context("Set INSTA360_SDK_CLI to MediaSDKTest or attach a stitched 2:1 sphere")?;
        let tmp = tempfile::tempdir_in(&dir)?;
        let dest = tmp.path().join("sphere.mp4");
        let mut c = command(&sdk);
        c.arg("-inputs").arg(s.resolve(&m.path));
        if !m.lens.is_empty() {
            c.arg(s.resolve(&m.lens));
        }
        c.arg("-output").arg(&dest).args([
            "-stitch_type",
            "optflow",
            "-enable_flowstate",
            "-output_size",
            if m.width >= 3800 {
                "7680x3840"
            } else {
                "5760x2880"
            },
            "-enable_h265_encoder",
            "-bitrate",
            "142000000",
        ]);
        run(&mut c, cancel)?;
        let info = inspect(s, &dest)?;
        ensure!(
            info.width == 2 * info.height && (info.duration - m.duration).abs() < 0.25,
            "invalid SDK stitch"
        );
        let target = dir.join(format!("sphere-{}.mp4", uid()));
        fs::rename(dest, &target)?;
        m.sphere = s.relative(&target);
    }
    let source = s.locate(&m, false)?;
    if !force && s.resolve(&m.proxy).is_file() {
        return Ok(json!({"sphere":m.sphere,"proxy":m.proxy}));
    }
    let width = settings.proxy_width;
    let crf = settings.crf;
    let dest = dir.join(format!("p-{width}-{crf}-{}.mp4", uid()));
    let tmp = tempfile::tempdir_in(&dir)?;
    let output = tmp.path().join("preview.mp4");
    let mut c = ff();
    c.arg("-i").arg(&source).args([
        "-map",
        "0:v:0",
        "-map",
        "0:a:0?",
        "-vf",
        &format!("scale='min(iw,{width})':-2:flags=fast_bilinear,format=yuv420p"),
        "-c:v",
        "libx264",
        "-preset",
        "veryfast",
        "-crf",
        &crf.to_string(),
        "-g",
        "12",
        "-threads",
        if settings.battery { "1" } else { "3" },
        "-c:a",
        "aac",
        "-b:a",
        "160k",
    ]);
    if m.audio {
        c.args(["-af", "aresample=async=1:first_pts=0"]);
    }
    if m.duration > 15. {
        crate::segments::proxy(s, &m, settings, &[&source], None, &output, cancel)?;
    } else {
        encode_proxy(&mut c, &output, m.duration, cancel)?;
    }
    let info = inspect(s, &output)?;
    ensure!(
        info.audio == m.audio && (info.duration - m.duration).abs() < 0.25,
        "proxy has inconsistent duration or audio"
    );
    fs::rename(output, &dest)?;
    register_proxy(&dest)?;
    Ok(json!({"sphere":m.sphere,"proxy":s.relative(&dest)}))
}

/// A geometric preview only. Never publish this file as the original-quality sphere.
pub fn draft_sphere(s: &Store, m: &Media, settings: &Settings, cancel: &Cancel) -> Result<Value> {
    ensure!(m.raw, "draft projection requires an INSV recording");
    let mut input = s.resolve(&m.path);
    let compatible = |q: &Media| -> Option<String> {
        let tracks: Vec<_> = q.metadata["streams"]
            .as_array()?
            .iter()
            .filter(|v| v["codec_type"] == "video" && v["disposition"]["attached_pic"] != 1)
            .collect();
        if tracks.len() >= 2
            && tracks[0]["width"] == tracks[1]["width"]
            && tracks[0]["height"] == tracks[1]["height"]
            && q.width == q.height
        {
            Some("[0:v:0][0:v:1]hstack=inputs=2,".into())
        } else if q.width == q.height * 2 && q.width > 0 {
            Some("[0:v:0]".into())
        } else if q.height == q.width * 2 && q.width > 0 {
            Some("[0:v:0]split[top][bot];[top]crop=iw:ih/2:0:0[left];[bot]crop=iw:ih/2:0:ih/2[right];[left][right]hstack,".into())
        } else {
            None
        }
    };
    let mut layout = compatible(m);
    if !m.lrv.is_empty() {
        let lrv = s.resolve(&m.lrv);
        if let Ok(q) = inspect(s, &lrv) {
            if (q.duration - m.duration).abs() < 0.15
                && (!m.audio || q.audio)
                && compatible(&q).is_some()
            {
                input = lrv;
                layout = compatible(&q)
            }
        }
    }
    let mut cmd = ff();
    cmd.arg("-i").arg(&input);
    let second = layout.is_none() && !m.lens.is_empty() && m.width == m.height;
    if second {
        cmd.arg("-i").arg(s.resolve(&m.lens));
        layout = Some("[0:v:0][1:v:0]hstack=inputs=2,".into())
    }
    let layout =
        layout.context("Unknown lens layout. Attach a stitched 2:1 sphere or use MediaSDKTest")?;
    let width = (settings.proxy_width / 4) * 4;
    let height = width / 2;
    let dir = cache(s, m);
    fs::create_dir_all(&dir)?;
    let tmp = tempfile::tempdir_in(&dir)?;
    let dest = tmp.path().join("draft.mp4");
    cmd.args([
        "-filter_complex",
        &format!("{layout}v360=input=dfisheye:output=e:w={width}:h={height},format=yuv420p[v]"),
        "-map",
        "[v]",
        "-map",
        "0:a:0?",
        "-c:v",
        "libx264",
        "-threads",
        "2",
        "-preset",
        "veryfast",
        "-crf",
        &settings.crf.to_string(),
        "-g",
        "12",
        "-c:a",
        "aac",
    ]);
    if m.audio {
        cmd.args(["-af", "aresample=async=1:first_pts=0"]);
    }
    if m.duration > 15. {
        let lens = s.resolve(&m.lens);
        let mut inputs = vec![input.as_path()];
        if second {
            inputs.push(&lens)
        }
        let filter = format!("{layout}v360=input=dfisheye:output=e:w={width}:h={height}");
        crate::segments::proxy(s, m, settings, &inputs, Some(&filter), &dest, cancel)?;
    } else {
        encode_proxy(&mut cmd, &dest, m.duration, cancel)?;
    }
    let out = inspect(s, &dest)?;
    ensure!(
        (out.duration - m.duration).abs() < 0.25 && out.width == out.height * 2,
        "invalid draft sphere"
    );
    let path = dir.join(format!("draft-{}.mp4", uid()));
    fs::rename(dest, &path)?;
    register_proxy(&path)?;
    Ok(json!({"proxy":s.relative(&path)}))
}

/// Mark generated preview files. Camera LRV, voice recordings, imported assets and full
/// stitches never receive a receipt and must not be considered for cleanup.
fn register_proxy(path: &Path) -> Result<()> {
    let receipt = path.with_extension("proxy-hash");
    write(&receipt, fingerprint(path)?.as_bytes(), false)
}
pub fn clear_unused(s: &Store, p: &Project) -> Result<u64> {
    clear_generated_proxies(s, p, p.media.iter().map(|m| m.id.as_str()), &[])
}

pub(crate) fn clear_generated_proxies<'a>(
    s: &Store,
    p: &Project,
    ids: impl IntoIterator<Item = &'a str>,
    protected: &[String],
) -> Result<u64> {
    let mut bytes = 0;
    let data = s.data();
    if !data.is_dir() {
        return Ok(0);
    }
    let data_root = fs::canonicalize(s.root())?.join(data.file_name().unwrap());
    if fs::canonicalize(&data)? != data_root {
        return Ok(0);
    }
    let referenced: std::collections::HashSet<_> = p
        .media
        .iter()
        .flat_map(|asset| {
            [
                &asset.path,
                &asset.proxy,
                &asset.matte,
                &asset.sphere,
                &asset.lens,
                &asset.lrv,
            ]
        })
        .chain(protected)
        .filter(|path| !path.is_empty())
        .filter_map(|path| fs::canonicalize(s.resolve(path)).ok())
        .collect();
    for id in ids {
        ensure!(
            !id.is_empty()
                && id
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b)),
            "invalid media ID"
        );
        let dir = data.join(id);
        if !dir.is_dir() || fs::canonicalize(&dir)? != data_root.join(id) {
            continue;
        }
        for entry in fs::read_dir(&dir)? {
            let path = entry?.path();
            if path.is_symlink() || ext(&path) != "proxy-hash" {
                continue;
            }
            let stem = path.file_stem().unwrap().to_string_lossy();
            if !stem.starts_with("p-") && !stem.starts_with("draft-") {
                continue;
            }
            let file = path.with_extension("mp4");
            if !file.is_file() || file.is_symlink() {
                continue;
            }
            let canonical = fs::canonicalize(&file)?;
            if canonical != data_root.join(id).join(file.file_name().unwrap())
                || referenced.contains(&canonical)
            {
                continue;
            }
            if fs::read_to_string(&path)? != fingerprint(&file)? {
                continue;
            }
            bytes += file.metadata()?.len();
            fs::remove_file(file)?;
            fs::remove_file(path)?;
        }
    }
    Ok(bytes)
}

#[cfg(test)]
mod proxy_tests {
    use super::*;
    use std::time::Instant;
    #[test]
    fn paused_encode_continues_in_place_and_cancel_releases_worker() -> Result<()> {
        for abort in [false, true] {
            let tmp = tempfile::tempdir()?;
            let dest = tmp.path().join("partial.mp4");
            let control = Cancel::default();
            let signal = control.clone();
            let target = dest.clone();
            let worker = thread::spawn(move || {
                let mut c = ff();
                c.args([
                    "-readrate",
                    "2",
                    "-f",
                    "lavfi",
                    "-i",
                    "testsrc2=size=320x180:r=30:d=4",
                    "-c:v",
                    "libx264",
                    "-preset",
                    "ultrafast",
                    "-threads",
                    "1",
                    "-g",
                    "6",
                    "-tune",
                    "zerolatency",
                ]);
                encode_proxy(&mut c, &target, 4., &signal)
            });
            let start = Instant::now();
            while control.progress() == 0. && !worker.is_finished() && start.elapsed().as_secs() < 8
            {
                thread::sleep(Duration::from_millis(20));
            }
            if worker.is_finished() || control.progress() == 0. {
                control.cancel();
                worker.join().unwrap()?;
                anyhow::bail!("missing intermediate proxy progress");
            }
            control.pause(true);
            thread::sleep(Duration::from_millis(200));
            let bytes = dest.metadata()?.len();
            thread::sleep(Duration::from_millis(250));
            let held = dest.metadata()?.len();
            if abort {
                control.cancel()
            } else {
                control.pause(false)
            }
            let result = worker.join().unwrap();
            assert!(bytes > 0);
            assert_eq!(bytes, held);
            if abort {
                assert!(result.unwrap_err().to_string().contains("cancelled"))
            } else {
                result?;
                assert!(dest.metadata()?.len() > held);
                let s = Store::new(tmp.path().join("test.ado"))?;
                assert!((inspect(&s, &dest)?.duration - 4.).abs() < 0.01);
            }
        }
        Ok(())
    }
}
