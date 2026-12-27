use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, HashSet};
pub fn uid() -> String {
    uuid::Uuid::new_v4().simple().to_string()
}
pub type Map<T> = BTreeMap<String, T>;
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct BrushStroke {
    pub mode: i8,
    pub radius: f32,
    pub softness: f32,
    pub points: Vec<[f32;2]>,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct RecordingPart {
    pub name: String,
    pub role: String,
    pub params: Map<f64>,
    pub paint: Vec<BrushStroke>,
    pub effects: Vec<Effect>,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Media {
    pub id: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub studio_take: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub recording: Option<RecordingPart>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub matte: String,
    pub path: String,
    pub proxy: String,
    pub sphere: String,
    pub lens: String,
    pub lrv: String,
    pub name: String,
    pub camera: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub profile: String,
    pub session: String,
    pub recorded: String,
    pub timestamp: i64,
    pub correction: i64,
    pub after: String,
    pub bin: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub color: String,
    pub rating: i32,
    pub tags: String,
    pub fingerprint: String,
    pub duration: f64,
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    pub audio: bool,
    pub still: bool,
    pub spherical: bool,
    pub raw: bool,
    pub metadata: Value,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub observations: Vec<Observation>,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Observation {
    pub from_ms: i64,
    pub to_ms: i64,
    pub picture: String,
    pub sound: String,
    pub tags: Vec<String>,
    pub view: Map<f64>,
}
impl Observation {
    pub fn text(&self) -> String {
        format!("{} {} {}", self.picture, self.sound, self.tags.join(" "))
    }
}
impl Media {
    pub fn matches(&self, query: &str) -> bool {
        query.is_empty()
            || format!(
                "{} {} {} {} {}",
                self.name, self.camera, self.bin, self.tags, self.session
            )
            .to_lowercase()
            .contains(query)
            || self
                .observations
                .iter()
                .any(|o| o.text().to_lowercase().contains(query))
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Track {
    pub id: String,
    pub kind: String,
    pub name: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub color: String,
    pub locked: bool,
    pub hidden: bool,
    pub mute: bool,
    pub solo: bool,
    pub height: f32,
    pub gain: f64,
    pub pan: f64,
}
impl Default for Track {
    fn default() -> Self {
        Self {
            id: uid(),
            kind: "video".into(),
            name: "Video".into(),
            color: String::new(),
            locked: false,
            hidden: false,
            mute: false,
            solo: false,
            height: 62.,
            gain: 0.,
            pan: 0.,
        }
    }
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Key {
    pub frame: i64,
    pub value: f64,
    pub ease: String,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Effect {
    pub kind: String,
    pub off: bool,
    pub params: Map<f64>,
    pub keys: Map<Vec<Key>>,
    pub file: String,
}
pub fn sample(keys: &[Key], f: f64, base: f64) -> f64 {
    let i = keys.partition_point(|k| k.frame as f64 <= f);
    if i == 0 {
        return keys.first().map_or(base, |k| k.value);
    }
    let a = &keys[i - 1];
    let Some(b) = keys.get(i) else { return a.value };
    let t = (f - a.frame as f64) / (b.frame - a.frame) as f64;
    a.value
        + (b.value - a.value)
            * match a.ease.as_str() {
                "smooth" => t * t * (3. - 2. * t),
                "in" => t * t,
                "out" => t * (2. - t),
                "hold" => 0.,
                _ => t,
            }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Clip {
    pub id: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub paint: Vec<BrushStroke>,
    pub track: String,
    pub media: String,
    pub start: i64,
    pub len: i64,
    pub source: f64,
    pub speed: f64,
    pub disabled: bool,
    pub group: String,
    pub link: String,
    pub text: String,
    pub font: String,
    pub color: String,
    pub background: String,
    pub align: String,
    pub bold: bool,
    pub italic: bool,
    pub params: Map<f64>,
    pub keys: Map<Vec<Key>>,
    pub effects: Vec<Effect>,
    pub transition: String,
    pub fade: i64,
    pub fade_out: i64,
    pub blend: String,
}
impl Default for Clip {
    fn default() -> Self {
        Self {
            id: uid(),
            paint: vec![],
            track: "V1".into(),
            media: String::new(),
            start: 0,
            len: 150,
            source: 0.,
            speed: 1.,
            disabled: false,
            group: String::new(),
            link: String::new(),
            text: String::new(),
            font: "Arial".into(),
            color: "ffffff".into(),
            background: String::new(),
            align: "center".into(),
            bold: false,
            italic: false,
            params: Map::new(),
            keys: Map::new(),
            effects: vec![],
            transition: "dissolve".into(),
            fade: 0,
            fade_out: 0,
            blend: "normal".into(),
        }
    }
}
impl Clip {
    pub(crate) fn default_motion(&mut self, media: &Media) {
        if media.spherical && !media.still && media.width > 0 && self.effects.is_empty() {
            self.effects.push(Effect {
                kind: "stabilize".into(),
                ..Default::default()
            });
        }
    }

    pub fn end(&self) -> i64 {
        self.start.saturating_add(self.len)
    }
    pub fn at(&self, p: &str, f: f64, default: f64) -> f64 {
        sample(
            self.keys.get(p).map_or(&[], Vec::as_slice),
            f,
            *self.params.get(p).unwrap_or(&default),
        )
    }
    pub fn slice(&self, a: i64, b: i64, fps: f64) -> Self {
        let mut c = self.clone();
        let delta = a - self.start;
        c.source += if c.speed < 0. {
            (self.end() - b) as f64 * -c.speed / fps
        } else {
            delta as f64 * c.speed / fps
        };
        c.start = a;
        c.len = b - a;
        for keys in c
            .keys
            .values_mut()
            .chain(c.effects.iter_mut().flat_map(|e| e.keys.values_mut()))
        {
            for key in keys {
                key.frame -= delta
            }
        }
        if a > self.start {
            c.fade = 0
        }
        if b < self.end() {
            c.fade_out = 0
        }
        c
    }
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Marker {
    pub frame: i64,
    pub label: String,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Settings {
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    pub proxy_width: u32,
    pub crf: u32,
    pub auto_proxy: bool,
    #[serde(skip_serializing_if = "enabled")]
    pub auto_transcribe: bool,
    pub battery: bool,
}
fn enabled(value: &bool) -> bool {
    *value
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            width: 1920,
            height: 1080,
            fps: 30.,
            proxy_width: 960,
            crf: 23,
            auto_proxy: true,
            auto_transcribe: true,
            battery: false,
        }
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Project {
    pub format: u32,
    pub revision: u64,
    pub title: String,
    pub settings: Settings,
    pub tracks: Vec<Track>,
    pub media: Vec<Media>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub media_refs: Vec<String>,
    #[serde(default, skip_serializing_if = "Map::is_empty")]
    pub brief: Map<Value>,
    #[serde(default, skip_serializing_if = "Map::is_empty")]
    pub notes: Map<Value>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bins: Vec<String>,
    pub clips: Vec<Clip>,
    pub markers: Vec<Marker>,
    pub offsets: Map<i64>,
    pub presets: Map<Vec<Effect>>,
    pub range: Option<[i64; 2]>,
}
impl Default for Project {
    fn default() -> Self {
        Self {
            format: 1,
            revision: 0,
            title: "Untitled".into(),
            settings: Settings::default(),
            tracks: [
                ("V1", "video"),
                ("V2", "video"),
                ("FX", "adjustment"),
                ("T1", "title"),
                ("A1", "audio"),
                ("A2", "audio"),
            ]
            .into_iter()
            .map(|(id, kind)| Track {
                id: id.into(),
                name: id.into(),
                kind: kind.into(),
                ..Default::default()
            })
            .collect(),
            media: vec![],
            media_refs: vec![],
            brief: Map::new(),
            notes: Map::new(),
            bins: vec![],
            clips: vec![],
            markers: vec![],
            offsets: Map::new(),
            presets: Map::new(),
            range: None,
        }
    }
}
pub fn patch<T: Serialize + serde::de::DeserializeOwned>(t: &mut T, v: &Value) -> Result<()> {
    let mut copy = serde_json::to_value(&*t)?;
    for (k, value) in v.as_object().context("expected object")? {
        ensure!(k != "id", "immutable id");
        copy[k] = value.clone()
    }
    *t = serde_json::from_value(copy)?;
    Ok(())
}
fn field<'a>(op: &'a Value, key: &str) -> Result<&'a str> {
    op[key].as_str().with_context(|| format!("expected {key}"))
}
fn number(op: &Value, key: &str) -> Result<i64> {
    let n = op[key]
        .as_i64()
        .with_context(|| format!("expected integer {key}"))?;
    ensure!((0..=1000000000).contains(&n), "frame outside range");
    Ok(n)
}
impl Project {
    pub fn register_refs(&mut self) {
        let known: HashSet<_> = self.media_refs.iter().map(String::as_str).collect();
        let missing: Vec<_> = self
            .media
            .iter()
            .filter(|m| !known.contains(m.id.as_str()))
            .map(|m| m.id.clone())
            .collect();
        self.media_refs.extend(missing);
    }
    pub fn media_bins(&self) -> BTreeSet<&str> {
        let mut bins = BTreeSet::new();
        for mut path in self
            .bins
            .iter()
            .map(String::as_str)
            .chain(self.media.iter().map(|m| m.bin.as_str()))
        {
            while !path.is_empty() && bins.insert(path) {
                path = path.rsplit_once('/').map_or("", |(parent, _)| parent);
            }
        }
        bins
    }

    pub fn end(&self) -> i64 {
        self.clips.iter().map(Clip::end).max().unwrap_or(0)
    }
    pub fn track(&self, id: &str) -> Result<&Track> {
        self.tracks
            .iter()
            .find(|t| t.id == id)
            .with_context(|| format!("unknown track {id}"))
    }
    pub fn asset(&self, id: &str) -> Result<&Media> {
        self.media
            .iter()
            .find(|m| m.id == id)
            .with_context(|| format!("unknown media {id}"))
    }
    pub fn index(&self, id: &str) -> Result<usize> {
        self.clips
            .iter()
            .position(|c| c.id == id)
            .with_context(|| format!("unknown clip {id}"))
    }
    fn unlocked(&self, id: &str) -> Result<()> {
        ensure!(!self.track(id)?.locked, "track {id} locked");
        Ok(())
    }
    pub fn chronology(&self) -> Result<Vec<&Media>> {
        let mut left: Vec<_> = self.media.iter().collect();
        left.sort_by_key(|m| {
            (
                m.timestamp
                    .saturating_add(m.correction)
                    .saturating_add(*self.offsets.get(&m.camera).unwrap_or(&0))
                    .saturating_add(*self.offsets.get(&m.session).unwrap_or(&0)),
                &m.name,
            )
        });
        if left.iter().all(|m| m.after.is_empty()) {
            return Ok(left);
        }
        let mut done = HashSet::new();
        let mut out = vec![];
        while !left.is_empty() {
            let i = left
                .iter()
                .position(|m| m.after.is_empty() || done.contains(&m.after))
                .context("cyclic or missing chronology reference")?;
            let m = left.remove(i);
            done.insert(m.id.clone());
            out.push(m)
        }
        Ok(out)
    }
    pub fn validate(&self) -> Result<()> {
        let s = &self.settings;
        ensure!(
            self.format == 1
                && (1.0..=240.).contains(&s.fps)
                && [s.width, s.height, s.proxy_width]
                    .iter()
                    .all(|v| (16..=16384).contains(v) && v % 2 == 0)
                && s.crf <= 51,
            "invalid format, rate or dimensions"
        );
        ensure!(
            self.markers
                .iter()
                .all(|m| (0..=1_000_000_000).contains(&m.frame)),
            "invalid marker"
        );
        ensure!(
            self.media_refs.iter().collect::<HashSet<_>>().len() == self.media_refs.len(),
            "duplicate media reference"
        );
        let mut ids = HashSet::new();
        for id in self
            .tracks
            .iter()
            .map(|t| &t.id)
            .chain(self.media.iter().map(|m| &m.id))
            .chain(self.clips.iter().map(|c| &c.id))
        {
            ensure!(
                !id.is_empty()
                    && id.len() <= 128
                    && id
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
                    && ids.insert(id),
                "invalid or duplicate ID {id}"
            )
        }
        for m in &self.media {
            for o in &m.observations {
                ensure!(
                    o.from_ms >= 0
                        && o.to_ms > o.from_ms
                        && o.to_ms <= (m.duration * 1000.).ceil() as i64
                        && (!o.picture.trim().is_empty() || !o.sound.trim().is_empty())
                        && o.view.keys().all(|k| matches!(
                            k.as_str(),
                            "yaw" | "pitch" | "roll" | "fov" | "zoom" | "perspective"
                        )),
                    "invalid observation for {}",
                    m.name
                );
            }
        }
        for t in &self.tracks {
            ensure!(
                matches!(t.kind.as_str(), "audio" | "video" | "title" | "adjustment")
                    && (24.0..=300.).contains(&t.height),
                "invalid track {}",
                t.id
            )
        }
        if let Some([a, b]) = self.range {
            ensure!(a >= 0 && b > a && b <= 1000000000, "invalid range")
        }
        if self.media.iter().any(|m| !m.after.is_empty()) {
            self.chronology()?;
        }
        for c in &self.clips {
            ensure!(
                c.start >= 0
                    && c.len > 0
                    && c.end() <= 1000000000
                    && c.source >= 0.
                    && c.speed.abs() <= 64.
                    && c.fade >= 0
                    && c.fade_out >= 0,
                "invalid timing {}",
                c.id
            );
            ensure!(
                matches!(
                    c.transition.as_str(),
                    "dissolve" | "wipe" | "slide" | "black" | "white"
                ) && matches!(
                    c.blend.as_str(),
                    "normal" | "multiply" | "screen" | "overlay" | "addition"
                ),
                "invalid transition or blend {}",
                c.id
            );
            let kind = &self.track(&c.track)?.kind;
            ensure!(
                (kind == "audio" || kind == "video") || c.media.is_empty(),
                "title/adjustment tracks do not accept media"
            );
            if kind == "audio" || kind == "video" {
                let m = self.asset(&c.media)?;
                ensure!(
                    if kind == "audio" {
                        m.audio
                    } else {
                        m.width > 0
                    },
                    "incompatible track {}",
                    c.id
                );
                ensure!(
                    m.still
                        || (c.source < m.duration
                            && c.source + c.len as f64 * c.speed.abs() / s.fps
                                <= m.duration + 0.5 / s.fps + 0.00001),
                    "source exhausted {}",
                    c.id
                )
            }
            for k in c
                .keys
                .values()
                .chain(c.effects.iter().flat_map(|e| e.keys.values()))
            {
                ensure!(
                    k.windows(2).all(|a| a[0].frame < a[1].frame)
                        && k.iter().all(|v| matches!(
                            v.ease.as_str(),
                            "" | "linear" | "smooth" | "in" | "out" | "hold"
                        ) && v.frame.unsigned_abs() <= 1000000000),
                    "invalid keyframes {}",
                    c.id
                )
            }
            for e in &c.effects {
                ensure!(
                    matches!(
                        e.kind.as_str(),
                        "grade"
                            | "blur"
                            | "sharpen"
                            | "vignette"
                            | "lut"
                            | "stabilize"
                            | "curves"
                            | "eq"
                            | "compress"
                            | "limit"
                            | "normalize"
                            | "duck"
                    ),
                    "unknown effect {}",
                    e.kind
                )
            }
        }
        Ok(())
    }
    pub fn apply(&self, ops: &[Value]) -> Result<Self> {
        let mut next = self.clone();
        next.register_refs();
        for (i, op) in ops.iter().enumerate() {
            next.edit(op)
                .and_then(|_| next.validate())
                .with_context(|| format!("operation {i} ({})", op["op"]))?
        }
        Ok(next)
    }
    pub(crate) fn edit(&mut self, op: &Value) -> Result<()> {
        let id = op["id"].as_str().unwrap_or("");
        let v = &op["value"];
        let fps = self.settings.fps;
        match field(op, "op")? {
            "place_recording" => {
                let parts=self.recording_parts(&self.asset(id)?.studio_take);
                let ops=self.place_recording(parts,field(op,"track")?,number(op,"start")?,
                    op["mode"].as_str().unwrap_or("place"),op["silent"]!=true)?;
                for operation in ops {self.edit(&operation)?}
            }
            "brief" => self.brief = serde_json::from_value(v.clone())?,
            "note" => {
                ensure!(
                    !id.trim().is_empty() && op.get("value").is_some(),
                    "note id and value required"
                );
                if v.is_null() {
                    self.notes.remove(id);
                } else {
                    self.notes.insert(id.into(), v.clone());
                }
            }
            "title" => self.title = field(op, "value")?.into(),
            "settings" => {
                let old = self.settings.fps;
                patch(&mut self.settings, v)?;
                ensure!(
                    old == self.settings.fps || self.clips.is_empty(),
                    "set project fps before editing"
                )
            }
            "offsets" => self.offsets = serde_json::from_value(v.clone())?,
            "presets" => self.presets = serde_json::from_value(v.clone())?,
            "range" => self.range = serde_json::from_value(v.clone())?,
            "markers" => self.markers = serde_json::from_value(v.clone())?,
            "marker" => self.markers.push(serde_json::from_value(v.clone())?),
            "add_track" => self.tracks.push(serde_json::from_value(v.clone())?),
            "track" => {
                let t = self
                    .tracks
                    .iter_mut()
                    .find(|t| t.id == id)
                    .context("unknown track")?;
                ensure!(v.get("kind").is_none(), "immutable track kind");
                patch(t, v)?
            }
            "order" => {
                let order: Vec<String> = serde_json::from_value(v.clone())?;
                ensure!(order.len() == self.tracks.len(), "incomplete order");
                self.tracks = order
                    .iter()
                    .map(|i| self.track(i).cloned())
                    .collect::<Result<_>>()?
            }
            "remove_track" => {
                self.unlocked(id)?;
                self.tracks.retain(|t| t.id != id)
            }
            "add_media" => {
                let m: Media = serde_json::from_value(v.clone())?;
                if !self.media_refs.contains(&m.id) {
                    self.media_refs.push(m.id.clone());
                }
                self.media.push(m);
            }
            "add_bin" => {
                let bin = field(op, "value")?;
                ensure!(
                    bin.split('/')
                        .all(|name| !name.trim().is_empty() && !name.chars().any(char::is_control)),
                    "invalid bin name"
                );
                if !self.bins.iter().any(|name| name == bin) {
                    self.bins.push(bin.into());
                }
            }
            "media" => patch(
                self.media
                    .iter_mut()
                    .find(|m| m.id == id)
                    .context("unknown media")?,
                v,
            )?,
            "observe" | "forget_observation" => {
                let m = self
                    .media
                    .iter_mut()
                    .find(|m| m.id == id)
                    .context("unknown media")?;
                let note: Observation = serde_json::from_value(v.clone())?;
                let same = |n: &Observation| {
                    n.from_ms == note.from_ms && n.to_ms == note.to_ms && n.view == note.view
                };
                if op["op"] == "forget_observation" {
                    let i = m
                        .observations
                        .iter()
                        .position(same)
                        .context("unknown observation")?;
                    m.observations.remove(i);
                } else {
                    m.observations.retain(|n| !same(n));
                    m.observations.push(note);
                    m.observations.sort_by_key(|v| v.from_ms);
                }
            }
            "remove_media" => {
                self.asset(id)?;
                ensure!(
                    self.clips.iter().all(|c| c.media != id),
                    "media is used on the timeline"
                );
                self.media.retain(|m| m.id != id);
                for media in self.media.iter_mut().filter(|m| m.after == id) {
                    media.after.clear();
                }
            }
            "extract" => {
                let track = field(op, "track")?;
                self.unlocked(track)?;
                let a = number(op, "start")?;
                let b = number(op, "end")?;
                ensure!(
                    a >= 0 && b > a && b <= 1_000_000_000,
                    "invalid extract interval"
                );
                let mut kept = Vec::with_capacity(self.clips.len());
                for mut x in self.clips.drain(..) {
                    if x.track != track || x.end() <= a {
                        kept.push(x);
                        continue;
                    }
                    if x.start >= b {
                        x.start -= b - a;
                        kept.push(x);
                        continue;
                    }
                    if x.start < a {
                        kept.push(x.slice(x.start, a, fps))
                    }
                    if x.end() > b {
                        let mut right = x.slice(b, x.end(), fps);
                        right.start = a;
                        if x.start < a {
                            right.id = uid();
                            right.link.clear();
                        }
                        kept.push(right)
                    }
                }
                self.clips = kept;
            }
            "resize" => {
                let i = self.index(id)?;
                let c = &self.clips[i];
                self.unlocked(&c.track)?;
                let a = number(op, "start")?;
                let b = number(op, "end")?;
                ensure!(
                    a >= 0 && b > a && b <= 1_000_000_000 && (a == c.start || b == c.end()),
                    "drag one edge at a time"
                );
                let mut resized = c.slice(a, b, fps);
                if resized.source.abs() < 1e-9 {
                    resized.source = 0.
                }
                if c.media.is_empty() || self.asset(&c.media)?.still {
                    resized.source = c.source
                }
                self.clips[i] = resized;
            }
            "broll" => crate::broll::place(self, op)?,
            mode @ ("place" | "append" | "insert" | "overwrite") => {
                let mut c: Clip = serde_json::from_value(v.clone())?;
                self.unlocked(&c.track)?;
                // Explicit effects (including []) preserve pasted clips and opt-outs.
                if v.get("effects").is_none() && self.track(&c.track)?.kind == "video" {
                    if let Ok(media) = self.asset(&c.media) {
                        c.default_motion(media);
                    }
                }
                ensure!(
                    c.start >= 0 && c.len > 0 && c.end() <= 1000000000,
                    "invalid interval"
                );
                if mode == "append" {
                    c.start = self
                        .clips
                        .iter()
                        .filter(|x| x.track == c.track)
                        .map(Clip::end)
                        .max()
                        .unwrap_or(0)
                }
                if mode == "insert" || mode == "overwrite" {
                    let mut out = vec![];
                    for x in self.clips.drain(..) {
                        if x.track != c.track || x.end() <= c.start {
                            out.push(x);
                            continue;
                        }
                        let cut = if mode == "insert" { c.start } else { c.end() };
                        if x.start < c.start {
                            out.push(x.slice(x.start, c.start, fps))
                        }
                        if x.end() > cut {
                            let mut right = x.slice(cut.max(x.start), x.end(), fps);
                            if x.start < c.start {
                                right.id = uid()
                            }
                            if mode == "insert" {
                                right.start += c.len
                            }
                            out.push(right)
                        }
                    }
                    self.clips = out;
                }
                self.clips.push(c)
            }
            "clip" | "split" | "trim" | "delete" | "ripple" | "duplicate" | "move" => {
                let i = self.index(id)?;
                let c = self.clips[i].clone();
                self.unlocked(&c.track)?;
                match field(op, "op")? {
                    "clip" => {
                        patch(&mut self.clips[i], v)?;
                        self.unlocked(&self.clips[i].track)?
                    }
                    "move" => {
                        self.clips[i].start = number(op, "start")?;
                        if let Some(t) = op["track"].as_str() {
                            self.unlocked(t)?;
                            self.clips[i].track = t.into()
                        }
                    }
                    "split" => {
                        let f = number(op, "frame")?;
                        ensure!(f > c.start && f < c.end(), "split outside clip");
                        self.clips[i] = c.slice(c.start, f, fps);
                        let mut r = c.slice(f, c.end(), fps);
                        r.id = op["new_id"].as_str().map(String::from).unwrap_or_else(uid);
                        r.link = op["new_link"].as_str().unwrap_or("").into();
                        self.clips.push(r)
                    }
                    "trim" => {
                        let (a, b) = (number(op, "start")?, number(op, "end")?);
                        ensure!(a >= c.start && b <= c.end() && b > a, "invalid trim");
                        self.clips[i] = c.slice(a, b, fps)
                    }
                    "duplicate" => {
                        let mut x = c.clone();
                        x.id = uid();
                        x.start = c.end();
                        x.link.clear();
                        self.clips.push(x)
                    }
                    mode => {
                        self.clips.remove(i);
                        if mode == "ripple" {
                            for x in &mut self.clips {
                                if x.track == c.track && x.start >= c.end() {
                                    x.start -= c.len
                                }
                            }
                        }
                    }
                }
            }
            _ => bail!("unknown operation {}", op["op"]),
        }
        Ok(())
    }
    /// Nearest edit boundary on the targeted track. A gap counts as an interval.
    pub fn ripple_to(&self, track: &str, frame: i64, previous: bool) -> Result<(Value, i64)> {
        self.unlocked(track)?;
        let edges = self
            .clips
            .iter()
            .filter(|c| c.track == track)
            .flat_map(|c| [c.start, c.end()]);
        let (a, b) = if previous {
            (edges.filter(|&f| f < frame).max().unwrap_or(0), frame)
        } else {
            (
                frame,
                edges
                    .filter(|&f| f > frame)
                    .min()
                    .context("No next edit on this track")?,
            )
        };
        ensure!(
            a >= 0
                && b > a
                && self
                    .clips
                    .iter()
                    .any(|c| c.track == track && c.end() >= frame),
            "No edit here on this track"
        );
        Ok((json!({"op":"extract","track":track,"start":a,"end":b}), a))
    }

    pub fn edge_bounds(&self, c: &Clip, left: bool) -> (i64, i64) {
        let mut lo = if left { 0 } else { c.start + 1 };
        let mut hi = if left { c.end() - 1 } else { 1_000_000_000 };
        if let Ok(m) = self.asset(&c.media)
            && !m.still
            && c.speed != 0.
        {
            let remaining = if left == (c.speed > 0.) {
                c.source
            } else {
                m.duration - c.source - c.len as f64 * c.speed.abs() / self.settings.fps
            };
            let extra = (remaining.max(0.) * self.settings.fps / c.speed.abs() + 1e-7)
                .floor()
                .min(1e9) as i64;
            if left {
                lo = lo.max(c.start - extra)
            } else {
                hi = hi.min(c.end() + extra)
            }
        }
        for x in self
            .clips
            .iter()
            .filter(|x| x.track == c.track && x.id != c.id)
        {
            if left && x.end() <= c.start {
                lo = lo.max(x.end())
            }
            if !left && x.start >= c.end() {
                hi = hi.min(x.start)
            }
        }
        (lo, hi)
    }

    pub fn place(
        &self,
        m: &Media,
        track: &str,
        start: i64,
        mode: &str,
        linked: bool,
    ) -> Result<Vec<Value>> {
        let mut ops = vec![];
        let mut c = Clip {
            media: m.id.clone(),
            track: track.into(),
            start,
            len: (m.duration * self.settings.fps).round().max(1.) as i64,
            ..Default::default()
        };
        if linked && m.audio && self.track(track)?.kind == "video" {
            c.link = uid();
            let mut a = c.clone();
            a.id = uid();
            a.track = self
                .tracks
                .iter()
                .find(|t| t.kind == "audio" && !t.locked)
                .context("no free audio track")?
                .id
                .clone();
            if mode == "append" {
                c.start = self
                    .clips
                    .iter()
                    .filter(|x| x.track == track)
                    .map(Clip::end)
                    .max()
                    .unwrap_or(0);
                a.start = c.start;
            }
            ops.push(json!({"op":if mode=="append"{"place"}else{mode},"value":a}))
        }
        // Apply after making the linked audio copy.
        if self.track(track)?.kind == "video" {
            c.default_motion(m);
        }
        ops.push(json!({"op":mode,"value":c}));
        Ok(ops)
    }
}
