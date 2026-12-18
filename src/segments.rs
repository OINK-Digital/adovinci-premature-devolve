//! Durable per-source checkpoints. Only finished, verified parts are published.
use crate::{media::*, model::*, store::*};
use anyhow::{Context, Result, ensure};
use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
};

fn digest(path: &Path) -> Result<String> {
    let mut h = blake3::Hasher::new();
    std::io::copy(&mut fs::File::open(path)?, &mut h)?;
    Ok(h.finalize().to_hex().to_string())
}
struct Parts {
    root: PathBuf,
    _lock: fs::File,
}
impl Parts {
    fn new(dir: &Path, key: &str) -> Result<Self> {
        let root = dir.join(format!("parts-{}", blake3::hash(key.as_bytes()).to_hex()));
        fs::create_dir_all(&root)?;
        let lock = fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .open(root.join("active.lock"))?;
        fs2::FileExt::try_lock_exclusive(&lock).context("Already processing this recording")?;
        Ok(Self { root, _lock: lock })
    }
    fn valid(&self, name: &str) -> bool {
        let file = self.root.join(name);
        fs::read_to_string(file.with_extension("hash"))
            .ok()
            .is_some_and(|saved| digest(&file).is_ok_and(|actual| saved == actual))
    }
    fn publish(&self, src: &Path, name: &str) -> Result<()> {
        let hash = digest(src)?;
        let dst = self.root.join(name);
        fs::rename(src, &dst)?;
        write(&dst.with_extension("hash"), hash.as_bytes(), true)
    }
    fn clear(&self, name: &str) {
        let path = self.root.join(name);
        let _ = fs::remove_file(path.with_extension("hash"));
        let _ = fs::remove_file(path);
    }
}

pub(crate) fn proxy(
    s: &Store,
    m: &Media,
    settings: &Settings,
    inputs: &[&Path],
    draft: Option<&str>,
    out: &Path,
    cancel: &Cancel,
) -> Result<()> {
    let fps = if (1.0..=240.).contains(&m.fps) {
        m.fps
    } else {
        30.
    };
    let total = (m.duration * fps).round().max(1.) as i64;
    let step = (fps * 15.).round() as i64;
    let keys = inputs
        .iter()
        .map(|v| fingerprint(v))
        .collect::<Result<Vec<_>>>()?;
    let key = serde_json::json!([
        "video-v1",
        keys,
        fps,
        total,
        settings.proxy_width,
        settings.crf,
        draft
    ]);
    let parts = Parts::new(&cache(s, m), &key.to_string())?;
    let mut files = vec![];
    let mut list = String::new();
    let mut at = 0;
    while at < total {
        cancel.checkpoint()?;
        let n = step.min(total - at);
        let name = format!("v{at}.mp4");
        if parts.valid(&name) {
            cancel.reuse()
        } else {
            let tmp = tempfile::tempdir_in(&parts.root)?;
            let file = tmp.path().join("part.mp4");
            let mut cmd = ff();
            for path in inputs {
                cmd.args(["-ss", &format!("{:.9}", at as f64 / fps), "-i"])
                    .arg(path);
            }
            let tail = format!("fps={fps},tpad=stop_mode=clone:stop_duration=1,format=yuv420p");
            if let Some(filter) = draft {
                cmd.args([
                    "-filter_complex",
                    &format!("{filter},{tail}[v]"),
                    "-map",
                    "[v]",
                ]);
            } else {
                cmd.args([
                    "-map",
                    "0:v:0",
                    "-vf",
                    &format!(
                        "scale='min(iw,{})':-2:flags=fast_bilinear,{tail}",
                        settings.proxy_width
                    ),
                ]);
            }
            cmd.args([
                "-an",
                "-frames:v",
                &n.to_string(),
                "-c:v",
                "libx264",
                "-preset",
                "veryfast",
                "-crf",
                &settings.crf.to_string(),
                "-g",
                "12",
                "-threads",
                if settings.battery { "1" } else { "3" },
            ]);
            encode_range(
                &mut cmd,
                &file,
                n as f64 / fps,
                cancel,
                at as f64 / total as f64 * 0.95,
                n as f64 / total as f64 * 0.95,
            )?;
            let info = inspect(s, &file)?;
            ensure!(
                info.width > 0 && (info.duration - n as f64 / fps).abs() < 0.5 / fps + 0.002,
                "proxy segment at frame {at} is incomplete"
            );
            parts.publish(&file, &name)?;
        }
        list += &format!("file '{name}'\nduration {:.9}\n", n as f64 / fps);
        files.push(name);
        at += n;
        cancel.set_progress(0.95 * at as f64 / total as f64);
    }
    write(&parts.root.join("sequence.txt"), list.as_bytes(), true)?;
    // A single audio encode avoids AAC priming between video parts.
    let mut join = ff();
    join.current_dir(&parts.root)
        .args(["-f", "concat", "-i", "sequence.txt"]);
    if m.audio {
        join.arg("-i").arg(inputs[0]);
    }
    join.args(["-map", "0:v:0", "-c:v", "copy"]);
    if m.audio {
        join.args([
            "-map",
            "1:a:0",
            "-af",
            "aresample=async=1:first_pts=0",
            "-c:a",
            "aac",
            "-b:a",
            "160k",
        ]);
    }
    run(join.args(["-movflags", "+faststart"]).arg(out), cancel)?;
    let info = inspect(s, out)?;
    ensure!(
        (info.duration - m.duration).abs() < 0.25 && info.audio == m.audio,
        "invalid assembled proxy"
    );
    for name in files {
        parts.clear(&name)
    }
    let _ = fs::remove_file(parts.root.join("sequence.txt"));
    Ok(())
}

// A bounded reader feeds the same analysis code for new and restored blocks.
pub(crate) struct Scan<'a> {
    parts: Parts,
    path: PathBuf,
    video: bool,
    sec: u64,
    duration: f64,
    cancel: &'a Cancel,
    current: std::io::Cursor<Vec<u8>>,
}
impl<'a> Scan<'a> {
    pub fn new(s: &Store, m: &Media, video: bool, cancel: &'a Cancel) -> Result<Self> {
        let path = s.locate(m, true)?;
        let parts = Parts::new(
            &cache(s, m),
            &format!("scan2-{}-{video}-{}", fingerprint(&path)?, m.duration),
        )?;
        Ok(Self {
            parts,
            path,
            video,
            sec: 0,
            duration: m.duration,
            cancel,
            current: Default::default(),
        })
    }
    fn advance(&mut self) -> Result<bool> {
        self.cancel.checkpoint()?;
        if self.sec as f64 >= self.duration {
            return Ok(false);
        }
        let name = format!("s{}.bin", self.sec);
        if self.parts.valid(&name) {
            self.cancel.reuse()
        } else {
            let tmp = tempfile::tempdir_in(&self.parts.root)?;
            let file = tmp.path().join("samples.bin");
            let mut c = ff();
            c.args(["-ss", &self.sec.to_string(), "-t", "60", "-i"])
                .arg(&self.path);
            if self.video {
                c.args([
                    "-an",
                    "-vf",
                    "fps=2,scale=256:144:force_original_aspect_ratio=decrease,pad=256:144:(ow-iw)/2:(oh-ih)/2,setsar=1,format=rgb24",
                    "-f",
                    "rawvideo",
                ]);
            } else {
                c.args([
                    "-vn",
                    "-af",
                    "aresample=8000:async=1:first_pts=0",
                    "-ac",
                    "1",
                    "-ar",
                    "8000",
                    "-f",
                    "s16le",
                ]);
            }
            run(c.arg(&file), self.cancel)?;
            self.parts.publish(&file, &name)?;
        }
        self.current = std::io::Cursor::new(fs::read(self.parts.root.join(name))?);
        self.sec += 60;
        Ok(true)
    }
    pub fn clear(&self) {
        for sec in (0..self.sec).step_by(60) {
            self.parts.clear(&format!("s{sec}.bin"))
        }
    }
}
impl Read for Scan<'_> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        loop {
            let n = self.current.read(buf)?;
            if n != 0 || buf.is_empty() {
                return Ok(n);
            }
            if !self.advance().map_err(std::io::Error::other)? {
                return Ok(0);
            }
        }
    }
}
