use super::*;
use adovinci::{broll, speech};

type Reply<T> = mpsc::Receiver<Result<T>>;
fn background<T: Send + 'static>(
    ctx: Context,
    work: impl FnOnce() -> Result<T> + Send + 'static,
) -> Reply<T> {
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let _ = tx.send(work());
        ctx.request_repaint();
    });
    rx
}

#[derive(Default)]
pub(super) struct Dialogue {
    revision: Option<u64>,
    sources: bool,
    track: String,
    query: String,
    titles: String,
    load: Option<Reply<speech::Search>>,
    data: Option<speech::Search>,
    cue: Option<speech::Cue>,
    keywords: String,
    video: String,
    lookup: Option<Reply<Value>>,
    shots: Vec<Value>,
    error: String,
}

impl Dialogue {
    pub(super) fn invalidate(&mut self) {
        self.data = None;
        self.load = None;
        self.cue = None;
        self.lookup = None;
        self.shots.clear();
        self.error.clear();
    }
}

impl Editor {
    fn jump_to_line(&mut self, cue: &speech::Cue) {
        if let Some(frame) = cue.start {
            self.sequence();
            self.selected = cue.clip.iter().cloned().collect();
            self.player.seek(frame)
        } else if let Ok(source) = self
            .p
            .asset(&cue.media)
            .and_then(|m| api::source(&self.p, m))
        {
            self.assets.selected = cue.media.clone();
            self.selected.clear();
            self.player.source = Some(source);
            self.player
                .seek((cue.from_ms as f64 * self.p.settings.fps / 1000.).round() as i64);
        }
    }

    pub(super) fn dialogue_ui(&mut self, ui: &mut Ui) {
        let mut d = std::mem::take(&mut self.dialogue);
        ui.set_min_width(520.);
        let revision = self.p.revision;
        if d.revision != Some(revision) {
            d.invalidate();
            d.revision = Some(revision);
            if self.p.track(&d.track).is_err() {
                d.track.clear()
            }
        }
        let old = (d.sources, d.track.clone());
        ui.horizontal(|ui| {
            ui.selectable_value(&mut d.sources, false, "Timeline");
            ui.selectable_value(&mut d.sources, true, "Sources");
            if !d.sources {
                ComboBox::from_id_salt("spoken track")
                    .selected_text(if d.track.is_empty() {
                        "All audible"
                    } else {
                        &d.track
                    })
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut d.track, String::new(), "All audible");
                        for t in self.p.tracks.iter().filter(|t| t.kind == "audio") {
                            ui.selectable_value(
                                &mut d.track,
                                t.id.clone(),
                                format!("{}  {}", t.id, t.name),
                            );
                        }
                    });
            }
            if ui.button("Refresh").clicked() {
                d.invalidate()
            }
        });
        if old != (d.sources, d.track.clone()) {
            d.invalidate()
        }
        if d.data.is_none() && d.load.is_none() && d.error.is_empty() {
            let s = self.store.clone().unwrap();
            let p = self.p.clone();
            let timeline = !d.sources;
            let track = if timeline {
                d.track.clone()
            } else {
                String::new()
            };
            d.load = Some(background(ui.ctx().clone(), move || {
                speech::search(&s, &p, timeline, &track, "")
            }));
        }
        if let Some(rx) = &d.load {
            match rx.try_recv() {
                Ok(r) => {
                    d.load = None;
                    match r {
                        Ok(data) => d.data = Some(data),
                        Err(e) => d.error = e.to_string(),
                    }
                }
                Err(mpsc::TryRecvError::Empty) => {
                    ui.spinner();
                }
                Err(_) => {
                    d.load = None;
                    d.error = "Search stopped. Refresh to try again.".into()
                }
            }
        }
        if let Some(data) = &d.data {
            let pending = data.missing.len() + data.invalid.len();
            if pending > 0 {
                ui.horizontal(|ui| {
                    ui.colored_label(CORAL, format!("{pending} sources need transcription"));
                    if ui.button("Queue transcription").clicked() {
                        for id in data.missing.iter().chain(&data.invalid) {
                            if !self.speech_running(id) && !self
                                .jobs
                                .iter()
                                .any(|j| matches!(j,Task::Process(m,k) if m==id && (k=="Transcribe"||k=="Auto speech")))
                            {
                                self.jobs
                                    .push_back(Task::Process(id.clone(), "Transcribe".into()))
                            }
                        }
                    }
                });
            }
            if !data.reverse.is_empty() {
                ui.weak(format!("Skipped {} reversed clips", data.reverse.len()));
            }
            let response = ui.add(
                TextEdit::singleline(&mut d.query)
                    .hint_text("Find words in the transcript")
                    .desired_width(f32::INFINITY),
            );
            let term = d.query.trim().to_lowercase();
            let matches: Vec<_> = data
                .cues
                .iter()
                .filter(|c| term.is_empty() || c.text.to_lowercase().contains(&term))
                .collect();
            if response.changed() {
                d.cue = None;
                d.lookup = None;
                d.shots.clear();
            }
            ui.horizontal(|ui| {
                ui.label(format!("{} matches", matches.len()));
                if !d.sources {
                    let titles: Vec<_> = self
                        .p
                        .tracks
                        .iter()
                        .filter(|t| t.kind == "title" && !t.locked && !t.hidden)
                        .map(|t| t.id.as_str())
                        .collect();
                    if !titles.contains(&d.titles.as_str()) {
                        d.titles = titles.first().copied().unwrap_or("").into()
                    }
                    combo(ui, "caption target", &mut d.titles, &titles);
                    let count = matches.iter().filter(|c| !c.partial).count();
                    if ui
                        .add_enabled(
                            !d.titles.is_empty() && count > 0,
                            Button::new(format!("Caption {count} complete lines")),
                        )
                        .on_hover_text(
                            "Creates editable titles in one undo step. Trimmed lines are skipped.",
                        )
                        .clicked()
                    {
                        let ops = speech::captions(&self.p, &d.titles, matches.iter().copied());
                        match ops {
                            Ok(ops) => self.change("apply", ops),
                            Err(e) => d.error = e.to_string(),
                        }
                    }
                }
            });
            let fps = self.p.settings.fps;
            ScrollArea::vertical()
                .id_salt("dialogue lines")
                .max_height(260.)
                .show_rows(ui, 44., matches.len(), |ui, range| {
                    for i in range {
                        let cue = matches[i];
                        let frame = cue
                            .start
                            .unwrap_or_else(|| (cue.from_ms as f64 * fps / 1000.).round() as i64);
                        let name = self
                            .p
                            .asset(&cue.media)
                            .map_or("?", |m| m.name.as_str())
                            .to_owned();
                        ui.push_id(i, |ui| {
                            ui.horizontal(|ui| {
                                if ui.link(tc(frame, fps)).clicked() {
                                    self.jump_to_line(cue)
                                }
                                if !d.sources && ui.small_button("B-roll").clicked() {
                                    d.cue = Some(cue.clone());
                                    d.shots.clear();
                                    d.lookup = None;
                                    d.keywords.clear();
                                    d.error.clear();
                                }
                                if cue.partial {
                                    ui.colored_label(CORAL, "Trimmed");
                                }
                                ui.add(Label::new(RichText::new(name).color(DIM)).truncate());
                            });
                            ui.add(Label::new(&cue.text).truncate())
                                .on_hover_text(&cue.text);
                        });
                    }
                });
        }
        if let Some(cue) = d.cue.clone() {
            ui.separator();
            ui.add(Label::new(RichText::new(&cue.text).color(MINT)).truncate());
            let start = cue.start.unwrap();
            let len = cue.end.unwrap() - start;
            ui.horizontal(|ui| {
                ui.add(
                    TextEdit::singleline(&mut d.keywords).hint_text("Tags, filenames or speech"),
                );
                if ui
                    .add_enabled(d.lookup.is_none(), Button::new("Find cutaways"))
                    .clicked()
                {
                    let s = self.store.clone().unwrap();
                    let p = self.p.clone();
                    let req = json!({"query":d.keywords,"exclude":cue.media,"len":len});
                    d.shots.clear();
                    d.error.clear();
                    d.lookup = Some(background(ui.ctx().clone(), move || {
                        broll::candidates(&s, &p, &req)
                    }));
                }
                let tracks: Vec<_> = self
                    .p
                    .tracks
                    .iter()
                    .filter(|t| t.kind == "video")
                    .skip(1)
                    .filter(|t| !t.locked && !t.hidden)
                    .map(|t| t.id.as_str())
                    .collect();
                if !tracks.contains(&d.video.as_str()) {
                    d.video = tracks.first().copied().unwrap_or("").into()
                }
                combo(ui, "cutaway track", &mut d.video, &tracks);
            });
            if let Some(rx) = &d.lookup {
                match rx.try_recv() {
                    Ok(r) => {
                        d.lookup = None;
                        match r {
                            Ok(result) => {
                                d.shots = result["items"].as_array().cloned().unwrap_or_default();
                                if d.shots.is_empty() {
                                    d.error =
                                        "No unused shots fit this line. Try fewer words.".into()
                                }
                            }
                            Err(e) => d.error = e.to_string(),
                        }
                    }
                    Err(mpsc::TryRecvError::Empty) => {
                        ui.spinner();
                    }
                    Err(_) => {
                        d.lookup = None;
                        d.error = "Search stopped".into()
                    }
                }
            }
            ScrollArea::vertical().max_height(140.).id_salt("cutaways").show(ui,|ui|{
                for shot in &d.shots{
                    ui.horizontal(|ui|{
                        let id=shot["media"].as_str().unwrap();
                        let seconds=shot["source"].as_f64().unwrap();
                        let view:Map<f64>=serde_json::from_value(shot["observation"]["view"].clone()).unwrap_or_default();
                        if ui.link(format!("{seconds:.2} s")).clicked()
                            && let Ok(mut src)=self.p.asset(id).and_then(|m|api::source(&self.p,m)){
                                for c in src.clips.iter_mut().filter(|c|c.track=="V1"){c.params=view.clone()}
                                self.player.invalidate();
                                self.assets.selected=id.into();
                                self.player.source=Some(src);
                                self.player.seek((seconds*self.p.settings.fps).round() as i64);
                        }
                        if ui.add_enabled(!d.video.is_empty(),Button::new("Add silent")).clicked(){
                            self.sequence();self.player.seek(start);
                            self.change("apply",vec![json!({"op":"broll","value":{"track":d.video,"media":id,"start":start,"len":len,"source":seconds,"params":view}})]);
                        }
                        ui.add(Label::new(shot["name"].as_str().unwrap_or("?")).truncate()).on_hover_text(format!("{} {}",shot["observation"]["picture"].as_str().unwrap_or(""),shot["observation"]["sound"].as_str().unwrap_or("")));
                    });
                }
            });
        }
        if !d.error.is_empty() {
            ui.colored_label(CORAL, &d.error);
        }
        self.dialogue = d;
    }
}
