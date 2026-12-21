use super::*;

// Listing encoders alone also succeeds without a compatible driver or GPU.
pub(super) fn nvenc_available() -> bool {
    ff().args([
        "-f",
        "lavfi",
        "-i",
        "color=s=256x256:r=1",
        "-frames:v",
        "1",
        "-c:v",
        "h264_nvenc",
        "-preset",
        "p3",
        "-f",
        "null",
        "-",
    ])
    .output()
    .is_ok_and(|result| result.status.success())
}

pub(super) fn defaults(nvenc: bool) -> Output {
    let mut output = Output {
        mbps: 6.,
        max_mbps: 9.,
        ..Output::default()
    };
    if nvenc {
        output.codec = "h264_nvenc".into();
    }
    output
}

const ENCODERS: &[(&str, &str)] = &[
    ("h264_nvenc", "NVIDIA GPU / H.264"),
    ("hevc_nvenc", "NVIDIA GPU / HEVC"),
    ("libx264", "CPU / H.264"),
    ("libx265", "CPU / HEVC"),
    ("prores_ks", "ProRes / MOV"),
    ("h264_qsv", "Intel GPU / H.264"),
    ("hevc_qsv", "Intel GPU / HEVC"),
    ("h264_amf", "AMD GPU / H.264"),
    ("hevc_amf", "AMD GPU / HEVC"),
    ("h264_videotoolbox", "Apple / H.264"),
    ("hevc_videotoolbox", "Apple / HEVC"),
];

pub(super) fn encoder_name(codec: &str) -> &str {
    ENCODERS
        .iter()
        .find(|(id, _)| *id == codec)
        .map_or(codec, |(_, name)| *name)
}

fn choice(ui: &mut Ui, selected: bool, title: &str) -> bool {
    let button = if selected {
        Button::new(RichText::new(title).strong().color(BASE)).fill(MINT)
    } else {
        Button::new(title)
    };
    ui.add(button).clicked()
}

fn bitrate_controls(ui: &mut Ui, o: &mut Output, last_target: &mut f64) {
    let gpu = o.codec.ends_with("_nvenc");
    let variable = gpu || o.codec.starts_with("lib");
    if !gpu {
        o.cbr = false;
    }
    if !variable {
        o.max_mbps = 0.;
    }
    if o.codec == "prores_ks" {
        ui.small("ProRes controls bitrate automatically.");
        return;
    }
    ui.separator();
    label(ui, "BITRATE ENCODING");
    if ui
        .button(if variable {
            "VBR 6 Mbps"
        } else {
            "6 Mbps target"
        })
        .clicked()
    {
        o.mbps = 6.;
        o.max_mbps = if variable { 9. } else { 0. };
        o.cbr = false;
    }
    if variable {
        ui.horizontal_wrapped(|ui| {
            if choice(ui, o.mbps == 0., "Quality") {
                o.mbps = 0.;
                o.max_mbps = 0.;
                o.cbr = false;
            }
            if choice(ui, o.mbps > 0. && !o.cbr, "VBR, 1 pass") {
                if o.mbps == 0. {
                    o.mbps = *last_target;
                }
                o.cbr = false;
            }
            if gpu && choice(ui, o.cbr, "CBR   Constant") {
                if o.mbps == 0. {
                    o.mbps = *last_target;
                }
                o.max_mbps = 0.;
                o.cbr = true;
            }
        });
    } else if o.mbps == 0. {
        o.mbps = *last_target;
    }
    if o.mbps == 0. {
        ui.horizontal_wrapped(|ui| {
            ui.add(
                Slider::new(&mut o.crf, if gpu { 1..=51 } else { 0..=51 }).text(if gpu {
                    "CQ"
                } else {
                    "CRF"
                }),
            );
            ui.small("Quality scale only. Lower = higher quality");
        });
        return;
    }
    let slider = |ui: &mut Ui, title: &str, value: &mut f64, min: f64| {
        ui.horizontal(|ui| {
            ui.add_sized([130., 20.], Label::new(title));
            ui.spacing_mut().slider_width = 215.;
            ui.add(
                Slider::new(value, min..=1000.)
                    .logarithmic(true)
                    .step_by(0.1)
                    .fixed_decimals(1)
                    .suffix(" Mbps"),
            );
        });
    };
    slider(ui, "Target Bitrate", &mut o.mbps, 0.1);
    if variable && !o.cbr {
        if o.max_mbps == 0. {
            o.max_mbps = (o.mbps * 1.5).min(1000.);
        }
        o.max_mbps = o.max_mbps.max(o.mbps);
        slider(ui, "Maximum Bitrate", &mut o.max_mbps, 0.1);
        o.max_mbps = o.max_mbps.max(o.mbps);
    }
    *last_target = o.mbps;
}

pub(super) fn file_size(bytes: f64) -> String {
    if bytes >= 1e9 {
        format!("{:.2} GB", bytes / 1e9)
    } else if bytes >= 1e6 {
        format!("{:.1} MB", bytes / 1e6)
    } else if bytes >= 1e3 {
        format!("{:.1} KB", bytes / 1e3)
    } else {
        format!("{bytes:.0} bytes")
    }
}

// Duration is measured on the sequence grid even when output FPS differs.
fn size_from_rate(o: &Output, format: &str, fps: f64) -> Option<f64> {
    match format {
        "wav" => Some(sample_span(o.start, o.end, fps, o.rate as f64) as f64 * 6. + 44.),
        "mp4" | "mov" if o.mbps > 0. && o.codec != "prores_ks" => {
            let seconds = (o.end - o.start) as f64 / fps;
            Some((o.mbps * 1e6 + o.kbps as f64 * 1e3) * seconds / 8.)
        }
        _ => None,
    }
}

// Keep the API's create-only behavior. Only a desktop export can replace a file.
pub(super) fn render_file(
    store: &Store,
    project: &Project,
    output: Output,
    path: &std::path::Path,
    cancel: &Cancel,
    ctx: &Context,
) -> Result<()> {
    let path = std::path::absolute(path)?;
    if path.try_exists()? {
        let target = fs::canonicalize(&path)?;
        ensure!(path.is_file(), "Choose a file as the export destination");
        for media in &project.media {
            for source in [
                &media.path,
                &media.proxy,
                &media.matte,
                &media.sphere,
                &media.lrv,
                &media.lens,
            ] {
                if !source.is_empty() {
                    let resolved = store.resolve(source);
                    if resolved.try_exists()? {
                        ensure!(
                            fs::canonicalize(resolved)? != target,
                            "Cannot replace project media. Choose another export name."
                        );
                    }
                }
            }
        }
    }
    let staging = tempfile::tempdir_in(path.parent().unwrap())?;
    let file = staging.path().join(path.file_name().unwrap());
    adovinci::render::export(store, project, output, &file, cancel, |v| {
        cancel.set_progress(v);
        ctx.request_repaint();
    })?;
    cancel.checkpoint()?;
    fs::rename(file, &path).with_context(|| format!("Could not save {}", path.display()))?;
    Ok(())
}

impl Editor {
    pub(super) fn rendering(&self, ctx: &Context, job: &Job) {
        let Task::Export(output, path, _) = &job.task else {
            return;
        };
        let v = job.progress;
        let (step, title, fraction) = match path.extension().and_then(|ext| ext.to_str()) {
            Some("png") => ("", "Rendering frame", v),
            Some("wav") if v < 0.95 => ("1 of 2", "Mixing audio", v / 0.95),
            Some("wav") => ("2 of 2", "Finishing file", (v - 0.95) / 0.05),
            _ if v < 0.15 => ("1 of 3", "Mixing audio", v / 0.15),
            _ if v < 0.95 => ("2 of 3", "Encoding video", (v - 0.15) / 0.80),
            _ => ("3 of 3", "Finishing file", (v - 0.95) / 0.05),
        };
        let elapsed = job.start.elapsed().as_secs();
        ctx.request_repaint_after(Duration::from_millis(100));
        CentralPanel::default().show(ctx, |ui| {
            ui.add_space(((ui.available_height() - 270.) / 2.).max(0.));
            ui.vertical_centered(|ui| {
                let width = ui.available_width().min(520.);
                ui.set_max_width(width);
                label(ui, &format!("EXPORT   {step}"));
                ui.add_space(10.);
                ui.heading(title);
                ui.label(
                    RichText::new(format!("{:.2}%", fraction * 100.))
                        .size(44.)
                        .strong()
                        .color(MINT),
                );
                ui.add(
                    ProgressBar::new(fraction as f32)
                        .desired_width(width)
                        .fill(MINT),
                );
                ui.add_space(10.);
                if let Some(ext @ ("mp4" | "mov")) = path.extension().and_then(|ext| ext.to_str()) {
                    if let Some(bytes) = size_from_rate(output, ext, self.p.settings.fps) {
                        ui.label(format!(
                            "{} {:.1} Mbps target  /  About {}",
                            if output.cbr {
                                "CBR"
                            } else if output.codec.starts_with("lib")
                                || output.codec.ends_with("_nvenc")
                            {
                                "VBR"
                            } else {
                                "Video"
                            },
                            output.mbps,
                            file_size(bytes)
                        ));
                    } else if output.codec != "prores_ks" {
                        ui.label("Quality mode  /  No bitrate target");
                    }
                }
                let idle = job.last_progress.elapsed().as_secs();
                if idle >= 3 {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(format!("Waiting for encoder progress ({idle}s)"));
                    });
                }
                ui.label(format!(
                    "Elapsed   {:02}:{:02}:{:02}",
                    elapsed / 3600,
                    elapsed / 60 % 60,
                    elapsed % 60
                ));
                ui.add(
                    Label::new(
                        path.file_name()
                            .unwrap_or_default()
                            .to_string_lossy()
                            .as_ref(),
                    )
                    .truncate(),
                )
                .on_hover_text(path.display().to_string());
                ui.add_space(16.);
                if job.cancel.cancelled() {
                    ui.label("Cancelling export...");
                } else if ui.button("Cancel export").clicked() {
                    job.cancel.cancel();
                }
            });
        });
    }

    fn size_ui(&self, ui: &mut Ui, o: &Output, fps: f64) {
        let calculated = (o.end > o.start && o.end <= self.p.end())
            .then(|| size_from_rate(o, &self.format, fps))
            .flatten();
        ui.separator();
        ui.horizontal(|ui| {
            ui.strong("Estimated file size");
            let value = calculated
                .map(file_size)
                .unwrap_or_else(|| "Unavailable".into());
            ui.label(RichText::new(value).size(21.).strong().color(MINT));
        });
        if o.end <= o.start || o.end > self.p.end() {
            ui.small("Select a valid frame range.");
            return;
        }
        if self.format == "wav" {
            ui.small("24-bit stereo PCM");
        } else if calculated.is_some() {
            let mode = if o.cbr {
                "CBR"
            } else if o.codec.starts_with("lib") || o.codec.ends_with("_nvenc") {
                "VBR"
            } else {
                "Target"
            };
            let peak = if o.max_mbps > 0. {
                format!("  /  Max {:.1} Mbps", o.max_mbps)
            } else {
                String::new()
            };
            ui.small(format!(
                "{mode} {:.1} Mbps{peak}  /  AAC {} kbps",
                o.mbps, o.kbps
            ));
        } else if self.format == "png" || o.codec == "prores_ks" {
            ui.small("File size depends on the picture content.");
        } else {
            ui.small("Choose a bitrate target to calculate file size. Quality mode has no fixed bitrate.");
        }
    }

    pub(super) fn export_ui(&mut self, ui: &mut Ui) {
        ui.set_min_width(510.);
        let height = (ui.available_height() - 76.).max(120.);
        ScrollArea::vertical()
            .max_height(height)
            .auto_shrink([false, false])
            .show(ui, |ui| self.export_settings(ui));
        let mut o = self.output.clone();
        if o.end == 0 {
            o.end = self.p.end();
        }
        self.size_ui(ui, &o, self.p.settings.fps);
    }

    fn export_settings(&mut self, ui: &mut Ui) {
        ui.set_min_width(490.);
        if self.voice.arm.is_some() || self.voice.mic.as_ref().is_some_and(|m| m.path.is_some()) {
            ui.label("Finish the voiceover before exporting.");
            return;
        }
        ui.spacing_mut().item_spacing = vec2(7., 7.);
        let o = &mut self.output;
        let settings = self.p.settings.clone();
        let end = self.p.end();
        let last = (end - 1).max(0);
        label(ui, "FILE TYPE");
        ui.horizontal_wrapped(|ui| {
            for (id, title) in [
                ("mp4", "MP4 video"),
                ("mov", "MOV video"),
                ("wav", "WAV audio"),
                ("png", "PNG frame"),
            ] {
                if choice(ui, self.format == id, title) {
                    self.format = id.into();
                    if id == "mp4" && o.codec == "prores_ks" {
                        o.codec = defaults(self.nvenc).codec;
                    }
                }
            }
        });
        let still = self.format == "png";
        let video = matches!(self.format.as_str(), "mp4" | "mov");
        let frame = self.player.sequence_frame().clamp(0, last);
        ui.separator();
        if still {
            ui.label(format!(
                "Playhead frame   {}   /   {}",
                frame,
                tc(frame, settings.fps)
            ));
        } else {
            label(ui, "RANGE");
            ui.horizontal_wrapped(|ui| {
                if choice(ui, o.start == 0 && o.end == 0, "Entire sequence") {
                    o.start = 0;
                    o.end = 0;
                }
                if let Some([a, b]) = self.p.range {
                    if choice(ui, [o.start, o.end] == [a, b], "In / out") {
                        o.start = a;
                        o.end = b;
                    }
                }
                if choice(
                    ui,
                    o.end != 0 && self.p.range != Some([o.start, o.end]),
                    "Custom",
                ) {
                    o.end = end;
                    o.start = 0;
                }
            });
            ui.horizontal(|ui| {
                let mut stop = if o.end == 0 { end } else { o.end };
                if ui
                    .add(
                        DragValue::new(&mut o.start)
                            .prefix("First frame  ")
                            .range(0..=last),
                    )
                    .changed()
                {
                    o.end = stop.max(o.start + 1);
                    stop = o.end;
                }
                if ui
                    .add(
                        DragValue::new(&mut stop)
                            .prefix("End (exclusive)  ")
                            .range(o.start + 1..=end.max(o.start + 1)),
                    )
                    .changed()
                {
                    o.end = stop;
                }
                ui.label(format!("{:.2} s", (stop - o.start) as f64 / settings.fps));
            });
        }
        if video || still {
            ui.separator();
            label(ui, "FRAME SIZE");
            ui.horizontal_wrapped(|ui| {
                for (name, w, h) in [
                    ("Sequence", 0, 0),
                    ("1080p", 1920, 1080),
                    ("1440p", 2560, 1440),
                    ("4K", 3840, 2160),
                    ("9:16", 1080, 1920),
                    ("Square", 1080, 1080),
                ] {
                    if choice(ui, (o.width, o.height) == (w, h), name) {
                        o.width = w;
                        o.height = h;
                    }
                }
            });
            let mut w = if o.width == 0 {
                settings.width
            } else {
                o.width
            };
            let mut h = if o.height == 0 {
                settings.height
            } else {
                o.height
            };
            ui.horizontal(|ui| {
                let width = ui.add(
                    DragValue::new(&mut w)
                        .range(16..=16384)
                        .speed(2.)
                        .prefix("W  "),
                );
                let height = ui.add(
                    DragValue::new(&mut h)
                        .range(16..=16384)
                        .speed(2.)
                        .prefix("H  "),
                );
                if width.changed() || height.changed() {
                    o.width = w;
                    o.height = h;
                }
                if video {
                    let mut fps = if o.fps == 0. { settings.fps } else { o.fps };
                    if ui
                        .add(
                            DragValue::new(&mut fps)
                                .range(1.0..=240.)
                                .speed(0.01)
                                .suffix(" fps"),
                        )
                        .changed()
                    {
                        o.fps = fps;
                    }
                    if choice(ui, o.fps == 0., "Match FPS") {
                        o.fps = 0.;
                    }
                }
            });
        }
        if video {
            ui.separator();
            label(ui, "VIDEO ENCODER");
            ui.horizontal_wrapped(|ui| {
                for id in ["h264_nvenc", "libx264"] {
                    if choice(ui, o.codec == id, encoder_name(id)) {
                        o.codec = id.into();
                    }
                }
                ComboBox::from_id_salt("encoder")
                    .selected_text(if matches!(o.codec.as_str(), "h264_nvenc" | "libx264") {
                        "More encoders"
                    } else {
                        encoder_name(&o.codec)
                    })
                    .show_ui(ui, |ui| {
                        for &(id, name) in ENCODERS {
                            if ui
                                .selectable_value(&mut o.codec, id.to_string(), name)
                                .clicked()
                                && id == "prores_ks"
                            {
                                self.format = "mov".into();
                            }
                        }
                    });
            });
            let gpu = o.codec.ends_with("_nvenc");
            if gpu {
                if self.nvenc {
                    ui.small("Fast NVENC preset (P3). Effects and compositing still use the CPU.");
                } else if self.gpu_probe.is_none() {
                    ui.colored_label(
                        CORAL,
                        "NVENC unavailable. Choose CPU or check the NVIDIA driver.",
                    );
                }
            }
            bitrate_controls(ui, o, &mut self.last_target);
            ui.horizontal(|ui| {
                ui.label("Audio bitrate");
                ui.add(
                    DragValue::new(&mut o.kbps)
                        .range(32..=512)
                        .suffix(" kbps AAC"),
                );
                for rate in [128, 192, 256, 320] {
                    ui.selectable_value(&mut o.kbps, rate, rate.to_string());
                }
            });
        }
        ui.collapsing("Advanced settings", |ui| {
            if video || still {
                ui.checkbox(&mut o.hw_decode, "Try hardware decoding");
                if video {
                    ui.add_enabled(native_available(),Checkbox::new(&mut o.native_video,"Experimental native video renderer"))
                        .on_hover_text("Use the monitor’s native FFmpeg graph and libplacebo scaling where supported. Other sections use standard export.");
                }
            }
            if !still {
                ui.horizontal(|ui| {
                    ui.label("Sample rate");
                    for rate in [44100, 48000, 96000] {
                        ui.selectable_value(&mut o.rate, rate, format!("{rate} Hz"));
                    }
                });
            }
            ui.checkbox(&mut o.preview, "Allow lower-resolution proxies");
        });
        let mut output = o.clone();
        if still {
            output.start = frame;
            output.end = frame + 1;
        }
        if !still {
            ui.collapsing("Check audio levels", |ui| self.mix_ui(ui));
        }
        ui.separator();
        let Ok(output) = normalize(&self.p, output) else {
            ui.colored_label(
                CORAL,
                "Check the frame range and use even pixel dimensions.",
            );
            return;
        };
        if video && output.codec == "h264_nvenc" && (output.width > 4096 || output.height > 4096) {
            ui.colored_label(
                CORAL,
                "For frames larger than 4096 pixels, choose HEVC or CPU encoding.",
            );
            return;
        }
        if output.end > end {
            ui.colored_label(CORAL, "Choose a range within the sequence.");
            return;
        }
        ui.group(|ui| {
            let summary = if video {
                format!(
                    "{} x {}   /   {} fps   /   {}",
                    output.width,
                    output.height,
                    output.fps,
                    encoder_name(&output.codec)
                )
            } else if still {
                format!("{} x {}   /   Frame {}", output.width, output.height, frame)
            } else {
                format!("Stereo PCM   /   {} Hz", output.rate)
            };
            ui.strong(format!("{}    {}", self.format.to_uppercase(), summary));
            if !still {
                ui.label(format!(
                    "{}  to  {}",
                    tc(output.start, settings.fps),
                    tc(output.end, settings.fps)
                ));
            }
            if video && output.mbps == 0. && output.codec != "prores_ks" {
                let mode = if output.codec.ends_with("_nvenc") {
                    "CQ"
                } else {
                    "CRF"
                };
                ui.small(format!(
                    "{mode} {}  /  AAC {} kbps",
                    output.crf, output.kbps
                ));
            }
            if output.preview {
                ui.colored_label(CORAL, "Proxies allowed");
            } else {
                ui.small("Original media");
            }
            let hidden = self
                .p
                .tracks
                .iter()
                .filter(|t| t.kind != "audio" && t.hidden)
                .map(|t| t.name.as_str())
                .collect::<Vec<_>>();
            if !hidden.is_empty() && (video || still) {
                ui.colored_label(
                    CORAL,
                    format!("Hidden layers excluded: {}", hidden.join(", ")),
                );
            }
        });
        let title = format!("Choose location and export {}", self.format.to_uppercase());
        if ui
            .add_sized(
                [ui.available_width(), 32.],
                Button::new(RichText::new(title).strong().color(BASE)).fill(MINT),
            )
            .clicked()
            && let Some(path) = FileDialog::new()
                .add_filter(self.format.to_uppercase(), &[self.format.as_str()])
                .set_file_name(format!("{}.{}", self.p.title, self.format))
                .save_file()
        {
            let path = path.with_extension(&self.format);
            self.jobs
                .push_front(Task::Export(output, path, self.p.revision));
            self.player.stop();
            self.dialog = "Processing".into();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn estimates_use_sequence_time_and_average_rate() {
        let mut o = Output {
            start: 90,
            end: 1794,
            fps: 60.,
            mbps: 12.5,
            max_mbps: 20.,
            kbps: 256,
            ..Output::default()
        };
        assert_eq!(size_from_rate(&o, "mp4", 30.), Some(90_567_600.));
        o.max_mbps = 30.;
        assert_eq!(
            file_size(size_from_rate(&o, "mov", 30.).unwrap()),
            "90.6 MB"
        );
        assert_eq!(size_from_rate(&o, "wav", 30.), Some(16_358_444.));
        assert_eq!(size_from_rate(&o, "png", 30.), None);
        o.codec = "prores_ks".into();
        assert_eq!(size_from_rate(&o, "mov", 30.), None);
        assert_eq!(size_from_rate(&Output::default(), "mp4", 30.), None);
    }
}
