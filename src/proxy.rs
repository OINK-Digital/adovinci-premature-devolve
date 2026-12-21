//! Generate a complete, validated H.264 proxy with one encoder configuration.
//! A driver failure restarts with a separate checkpoint key, never a mixed stream.
use crate::{media::*, model::*, store::Store};
use anyhow::{Result, ensure};
use std::{fs, path::Path, process::Command, sync::OnceLock};

#[derive(Clone, Copy, Debug, PartialEq)]
enum Encoder {
    Nvenc,
    Qsv,
    Amf,
    Apple,
    Cpu,
}

impl Encoder {
    fn name(self) -> &'static str {
        match self {
            Self::Nvenc => "h264_nvenc",
            Self::Qsv => "h264_qsv",
            Self::Amf => "h264_amf",
            Self::Apple => "h264_videotoolbox",
            Self::Cpu => "libx264",
        }
    }
    fn device(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Self::Nvenc => ("cuda", "cuda", "scale_cuda"),
            Self::Apple => ("videotoolbox", "videotoolbox_vld", "scale_vt"),
            Self::Qsv => ("qsv", "qsv", "scale_qsv"),
            Self::Amf => ("d3d11va", "d3d11", "scale_d3d11"),
            Self::Cpu => ("", "", ""),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Route {
    encoder: Encoder,
    surfaces: bool,
    width: u32,
    height: u32,
    kbps: u32,
    ten_bit: bool,
}

fn capabilities() -> &'static (String, String) {
    static AVAILABLE: OnceLock<(String, String)> = OnceLock::new();
    AVAILABLE.get_or_init(|| {
        let listing = |arg: &str| {
            ff().arg(arg)
                .output()
                .ok()
                .filter(|o| o.status.success())
                .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
                .unwrap_or_default()
        };
        (listing("-encoders"), listing("-filters"))
    })
}

fn routes(m: &Media, settings: &Settings, draft: bool) -> Vec<Route> {
    let stream = m.metadata["streams"]
        .as_array()
        .and_then(|a| a.iter().find(|v| v["codec_type"] == "video"));
    let rotated = stream.is_some_and(|v| {
        !v["tags"]["rotate"].is_null()
            || v["side_data_list"]
                .as_array()
                .is_some_and(|a| a.iter().any(|e| !e["rotation"].is_null()))
    });
    let ten_bit = stream.is_some_and(|v| v["pix_fmt"] == "yuv420p10le");
    let ordinary = !draft
        && !m.raw
        && !rotated
        && m.width > 0
        && m.height > 0
        && stream.is_some_and(|v| {
            matches!(
                v["codec_name"].as_str(),
                Some("hevc" | "h264" | "av1" | "vp9" | "prores")
            ) && matches!(
                v["pix_fmt"].as_str(),
                Some("yuv420p" | "yuv420p10le" | "nv12")
            ) && matches!(
                v["field_order"].as_str(),
                None | Some("unknown" | "progressive")
            )
        });
    let width = if draft {
        settings.proxy_width / 4 * 4
    } else {
        settings.proxy_width.min(m.width)
    };
    let height = if draft {
        width / 2
    } else {
        ((m.height as f64 * width as f64 / m.width.max(1) as f64 / 2.).round() as u32).max(1) * 2
    };
    // Hardware rate control is not x264 CRF. Use a size and frame-rate budget,
    // doubling the target per six quality steps. Keep lossless requests on x264.
    let fps = if (1.0..=240.).contains(&m.fps) {
        m.fps
    } else {
        30.
    };
    let kbps = (width as f64 * height as f64 * fps * 0.14 / 1000.0
        * 2_f64.powf((23. - settings.crf as f64) / 6.))
    .round()
    .clamp(128., 100_000.) as u32;
    let mut out = vec![];
    let base = Route {
        encoder: Encoder::Cpu,
        surfaces: false,
        width,
        height,
        kbps,
        ten_bit,
    };
    if settings.crf != 0 && std::env::var_os("ADOVINCI_CPU_PROXIES").is_none() {
        let (encoders, filters) = capabilities();
        let options: &[Encoder] = if cfg!(target_os = "macos") {
            &[Encoder::Apple]
        } else if cfg!(windows) {
            &[Encoder::Nvenc, Encoder::Qsv, Encoder::Amf]
        } else {
            &[]
        };
        for &encoder in options {
            if !encoders
                .split_ascii_whitespace()
                .any(|s| s == encoder.name())
            {
                continue;
            }
            if ordinary
                && width % 2 == 0
                && filters
                    .split_ascii_whitespace()
                    .any(|s| s == encoder.device().2)
            {
                out.push(Route {
                    encoder,
                    surfaces: true,
                    ..base
                });
            }
            // Unsupported decoder/format or CPU-only projections can still use a hardware encoder.
            out.push(Route { encoder, ..base });
        }
    }
    out.push(base);
    out
}
impl Route {
    pub fn key(self) -> String {
        format!(
            "video-v2-{}-{}-{}x{}-{}",
            self.encoder.name(),
            self.surfaces,
            self.width,
            self.height,
            self.kbps
        )
    }

    pub fn command(
        self,
        inputs: &[&Path],
        draft: Option<&str>,
        settings: &Settings,
        segment: Option<(i64, i64, f64)>,
    ) -> Command {
        let mut c = ff();
        if self.encoder != Encoder::Cpu {
            c.arg("-xerror");
        }
        for path in inputs {
            if self.surfaces {
                let (device, format, _) = self.encoder.device();
                c.args(["-hwaccel", device, "-hwaccel_output_format", format]);
            }
            if let Some((at, _, fps)) = segment {
                c.args(["-ss", &format!("{:.9}", at as f64 / fps)]);
            }
            c.arg("-i").arg(path);
        }
        let mut chain = if let Some(filter) = draft {
            filter.to_owned()
        } else if self.surfaces {
            let filter = self.encoder.device().2;
            let convert = match self.encoder {
                Encoder::Nvenc => ":format=nv12:interp_algo=bilinear",
                Encoder::Qsv => ":format=nv12",
                // scale_vt preserves the input depth. Convert only the reduced frame.
                Encoder::Apple | Encoder::Amf if self.ten_bit => {
                    ",hwdownload,format=p010le,format=nv12"
                }
                _ => "",
            };
            format!("{filter}=w={}:h={}{convert}", self.width, self.height)
        } else {
            format!(
                "scale='min(iw,{})':-2:flags=fast_bilinear",
                settings.proxy_width
            )
        };
        if let Some((_, _, fps)) = segment {
            chain += &format!(",fps={fps},tpad=stop_mode=clone:stop_duration=1");
        }
        if !self.surfaces {
            chain += if self.encoder == Encoder::Cpu {
                ",format=yuv420p"
            } else {
                ",format=nv12"
            };
        }
        if draft.is_some() {
            c.args(["-filter_complex", &format!("{chain}[v]"), "-map", "[v]"]);
        } else {
            c.args(["-map", "0:v:0", "-vf", &chain]);
        }
        if let Some((_, n, _)) = segment {
            c.args(["-an", "-frames:v", &n.to_string()]);
        } else {
            c.args(["-map", "0:a:0?", "-c:a", "aac", "-b:a", "160k"]);
        }
        c.args(["-c:v", self.encoder.name(), "-g", "12"]);
        if self.encoder == Encoder::Cpu {
            c.args([
                "-preset",
                "veryfast",
                "-crf",
                &settings.crf.to_string(),
                "-threads",
                if settings.battery { "1" } else { "3" },
            ]);
        } else {
            c.args(["-b:v", &format!("{}k", self.kbps)]);
            match self.encoder {
                Encoder::Nvenc => {
                    c.args(["-preset", "p4", "-rc", "vbr"]);
                }
                Encoder::Qsv => {
                    c.args(["-preset", "veryfast"]);
                }
                Encoder::Amf => {
                    c.args([
                        "-quality",
                        "balanced",
                        "-rc",
                        "vbr_peak",
                        "-maxrate",
                        &format!("{}k", self.kbps * 2),
                    ]);
                }
                Encoder::Apple => {
                    c.args(["-allow_sw", "0"]);
                }
                Encoder::Cpu => unreachable!(),
            }
        }
        c
    }
}

pub(crate) fn generate(
    s: &Store,
    m: &Media,
    settings: &Settings,
    inputs: &[&Path],
    draft: Option<&str>,
    out: &Path,
    cancel: &Cancel,
) -> Result<()> {
    let parent = out.parent().expect("private proxy staging directory");
    for route in routes(m, settings, draft.is_some()) {
        cancel.checkpoint()?;
        cancel.set_proxy_encoder(route.encoder.name(), route.surfaces);
        let attempt = tempfile::tempdir_in(parent)?;
        let file = attempt.path().join("video.mp4");
        let encode = (|| -> Result<()> {
            if m.duration > 15. {
                crate::segments::proxy(s, m, settings, inputs, draft, &file, cancel, route)?;
            } else {
                let mut cmd = route.command(inputs, draft, settings, None);
                if m.audio {
                    cmd.args(["-af", "aresample=async=1:first_pts=0"]);
                }
                encode_range(&mut cmd, &file, m.duration, cancel, 0., 1.)?;
            }
            let info = inspect(s, &file)?;
            ensure!(
                info.width > 0
                    && info.height > 0
                    && info.audio == m.audio
                    && (info.duration - m.duration).abs() < 0.25,
                "Proxy duration or audio mismatch"
            );
            ensure!(
                !route.surfaces || [info.width, info.height] == [route.width, route.height],
                "Unexpected hardware dimensions"
            );
            ensure!(
                draft.is_none() || info.width == 2 * info.height,
                "Invalid draft projection"
            );
            Ok(())
        })();
        cancel.checkpoint()?;
        match encode {
            Ok(()) => {
                fs::rename(&file, out)?;
                return Ok(());
            }
            Err(error) if route.encoder == Encoder::Cpu => return Err(error),
            Err(_) => cancel.set_progress(0.),
        }
    }
    unreachable!("CPU route always present")
}
