use anyhow::{Context, Result, bail};
use cpal::{
    SampleFormat, Stream, StreamConfig,
    traits::{DeviceTrait, HostTrait, StreamTrait},
};
use std::{
    collections::VecDeque,
    fs::File,
    io::BufWriter,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};
#[derive(Default)]
pub struct Queue {
    pub pcm: VecDeque<f32>,
    pub played: usize,
    pub peak: f32,
    pub paused: bool,
    fraction: u32,
}
impl Queue {
    // Device callbacks request frames at their own rate. The transport clock
    // counts consumed stereo pairs at the timeline's fixed 48 kHz mix rate.
    pub(crate) fn fill(&mut self, data: &mut [f32], channels: usize, rate: u32) {
        if self.paused {
            return;
        }
        self.peak *= 0.9;
        for frame in data.chunks_exact_mut(channels) {
            if self.pcm.len() < 2 {
                break;
            }
            for (i, v) in frame.iter_mut().take(2).enumerate() {
                *v = self.pcm[i];
                self.peak = self.peak.max(v.abs());
            }
            self.fraction += 48000;
            while self.fraction >= rate && self.pcm.len() >= 2 {
                self.fraction -= rate;
                self.pcm.pop_front();
                self.pcm.pop_front();
                self.played += 1;
            }
        }
    }
}
pub struct Speaker {
    pub queue: Arc<Mutex<Queue>>,
    _stream: Option<Stream>,
    failed: Arc<std::sync::atomic::AtomicBool>,
}
impl Speaker {
    pub fn open() -> Result<Self> {
        let device = cpal::default_host()
            .default_output_device()
            .context("no audio output")?;
        let config = device.default_output_config()?;
        let cfg: StreamConfig = config.clone().into();
        let channels = cfg.channels as usize;
        let rate = cfg.sample_rate.0;
        let queue = Arc::new(Mutex::new(Queue::default()));
        let q = queue.clone();
        let failed = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let flag = failed.clone();
        let on_error = move |e| {
            flag.store(true, std::sync::atomic::Ordering::Release);
            eprintln!("{e}");
        };
        let fill = move |data: &mut [f32]| {
            data.fill(0.);
            if let Ok(mut state) = q.try_lock() {
                state.fill(data, channels, rate);
            }
        };
        let stream = match config.sample_format() {
            SampleFormat::F32 => {
                device.build_output_stream(&cfg, move |b: &mut [f32], _| fill(b), on_error, None)?
            }
            SampleFormat::I16 => {
                let mut tmp = vec![];
                device.build_output_stream(
                    &cfg,
                    move |b: &mut [i16], _| {
                        tmp.resize(b.len(), 0.);
                        fill(&mut tmp);
                        for (v, x) in b.iter_mut().zip(&tmp) {
                            *v = (*x * 32767.) as i16
                        }
                    },
                    on_error,
                    None,
                )?
            }
            _ => bail!("unsupported output format"),
        };
        stream.play()?;
        Ok(Self {
            queue,
            _stream: Some(stream),
            failed,
        })
    }
    pub fn failed(&self) -> bool {
        self.failed.load(std::sync::atomic::Ordering::Acquire)
    }
    #[cfg(test)]
    pub fn simulated() -> Self {
        Self {
            queue: Default::default(),
            _stream: None,
            failed: Default::default(),
        }
    }
    pub fn clear(&self) {
        *self.queue.lock().unwrap() = Queue::default()
    }
}
pub fn inputs() -> Vec<String> {
    cpal::default_host()
        .input_devices()
        .into_iter()
        .flatten()
        .filter_map(|d| d.name().ok())
        .collect()
}
type Writer = hound::WavWriter<BufWriter<File>>;
#[derive(Default)]
pub struct Mic {
    pub peak: f32,
    pub writer: Option<Writer>,
    pub error: Option<String>,
}
pub struct Recorder {
    pub state: Arc<Mutex<Mic>>,
    spec: hound::WavSpec,
    _stream: Stream,
    pub path: Option<PathBuf>,
}
impl Recorder {
    pub fn open(name: &str) -> Result<Self> {
        let host = cpal::default_host();
        let device = if name.is_empty() {
            host.default_input_device()
        } else {
            host.input_devices()?
                .find(|d| d.name().is_ok_and(|n| n == name))
        }
        .context("no input device")?;
        let config = device.default_input_config()?;
        let cfg: StreamConfig = config.clone().into();
        let state = Arc::new(Mutex::new(Mic::default()));
        let q = state.clone();
        let channels = cfg.channels as usize;
        let push = move |data: &[f32]| {
            let mut state = q.lock().unwrap();
            state.peak *= 0.9;
            for frame in data.chunks_exact(channels) {
                let x = frame.iter().sum::<f32>() / channels as f32;
                state.peak = state.peak.max(x.abs());
                if let Some(w) = &mut state.writer {
                    if let Err(e) = w.write_sample(x) {
                        state.error = Some(e.to_string());
                        break;
                    }
                }
            }
        };
        let errors = state.clone();
        let err = move |e: cpal::StreamError| errors.lock().unwrap().error = Some(e.to_string());
        let stream = match config.sample_format() {
            SampleFormat::F32 => {
                device.build_input_stream(&cfg, move |b: &[f32], _| push(b), err, None)?
            }
            SampleFormat::I16 => {
                let mut buf = vec![];
                device.build_input_stream(
                    &cfg,
                    move |b: &[i16], _| {
                        buf.clear();
                        buf.extend(b.iter().map(|v| *v as f32 / 32768.));
                        push(&buf)
                    },
                    err,
                    None,
                )?
            }
            _ => bail!("unsupported microphone format"),
        };
        stream.play()?;
        Ok(Self {
            state,
            spec: hound::WavSpec {
                channels: 1,
                sample_rate: cfg.sample_rate.0,
                bits_per_sample: 32,
                sample_format: hound::SampleFormat::Float,
            },
            _stream: stream,
            path: None,
        })
    }
    pub fn begin(&mut self, dir: &Path) -> Result<()> {
        std::fs::create_dir_all(dir)?;
        let path = dir.join(format!("Voice-{}.wav", adovinci::model::uid()));
        let file = File::create_new(&path)?;
        self.state.lock().unwrap().writer =
            Some(hound::WavWriter::new(BufWriter::new(file), self.spec)?);
        self.path = Some(path);
        Ok(())
    }
    pub fn finish(&mut self) -> Result<PathBuf> {
        let mut m = self.state.lock().unwrap();
        let w = m.writer.take().context("no recording")?;
        w.finalize()?;
        if let Some(e) = m.error.take() {
            bail!("{e}")
        }
        self.path.take().context("no path")
    }
}

#[cfg(test)]
mod playback_tests {
    use super::*;

    #[test]
    fn device_rate_changes_preserve_the_mix_clock() {
        for rate in [44100usize, 48000, 96000] {
            let mut q = Queue::default();
            q.pcm.extend(vec![0.25; 9600]);
            q.paused = true;
            let mut samples = vec![0.; rate / 5];
            q.fill(&mut samples, 2, rate as u32);
            assert_eq!(q.played, 0);
            assert!(samples.iter().all(|v| *v == 0.));
            q.paused = false;
            q.fill(&mut samples, 2, rate as u32);
            assert_eq!(q.played, 4800);
            assert!(q.pcm.is_empty());
            assert!(samples.iter().all(|v| *v == 0.25));
        }
    }
}
