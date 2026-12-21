//! Contact sheets are derived cache entries. No observation is created here.
use crate::{
    editorial::short,
    media::*,
    model::*,
    store::{Store, write},
};
use anyhow::{Context, Result, ensure};
use image::{Rgb, RgbImage, imageops};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
};

const W: u32 = 256;
const H: u32 = 144;
const ROW: u32 = H + 24;
const PAGE: usize = 20;
pub const BYTES: usize = (W * H * 3) as usize;

// A small fixed bitmap alphabet keeps timestamps readable without a system font.
fn stamp(page: &mut RgbImage, x: u32, y: u32, text: &str) {
    for (i, ch) in text.bytes().enumerate() {
        let bitmap = match ch {
            b'0'..=b'9' => [
                0x7b6f, 0x2492, 0x73e7, 0x73cf, 0x5bc9, 0x79cf, 0x79ef, 0x7249, 0x7bef, 0x7bcf,
            ][(ch - b'0') as usize],
            b':' => 0x0410,
            b'.' => 2,
            b'#' => 0x5f7d,
            _ => 0,
        };
        for k in 0..15 {
            if bitmap & (1 << (14 - k)) != 0 {
                for dx in 0..3 {
                    for dy in 0..3 {
                        let px = x + 12 * i as u32 + (k % 3) * 3 + dx;
                        if px < page.width() {
                            page.put_pixel(px, y + (k / 3) * 3 + dy, Rgb([221, 236, 245]));
                        }
                    }
                }
            }
        }
    }
}
fn draw(page: &mut RgbImage, i: usize, img: &RgbImage, label: &str) {
    let x = i as u32 % 4 * W;
    let y = i as u32 / 4 * ROW;
    imageops::replace(page, img, x.into(), y.into());
    stamp(page, x + 8, y + 4 + H, label);
}
fn save(dir: &Path, name: &str, page: &RgbImage, n: usize) -> Result<PathBuf> {
    let path = dir.join(name);
    let mut bytes = vec![];
    let crop = imageops::crop_imm(page, 0, 0, W * 4, ROW * n.div_ceil(4) as u32).to_image();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut bytes, 90).encode_image(&crop)?;
    write(&path, &bytes, true)?;
    Ok(path)
}
pub struct Board {
    dir: PathBuf,
    page: RgbImage,
    pages: Vec<Value>,
    times: Vec<f64>,
    last: Option<usize>,
    key: String,
    active_size: [u32; 2],
}
impl Board {
    pub fn new(dir: &Path, hash: &str, w: u32, h: u32) -> Self {
        let scale = (W as f64 / w as f64).min(H as f64 / h as f64);
        Self {
            dir: dir.into(),
            page: RgbImage::new(W * 4, ROW * 5),
            pages: vec![],
            times: vec![],
            last: None,
            key: hash.into(),
            active_size: [
                (w as f64 * scale).round().clamp(1., W as f64) as u32,
                (h as f64 * scale).round().clamp(1., H as f64) as u32,
            ],
        }
    }
    fn flush(&mut self) -> Result<()> {
        if self.times.is_empty() {
            return Ok(());
        }
        let name = format!("board-{}-{}.jpg", self.key, self.pages.len());
        save(&self.dir, &name, &self.page, self.times.len())?;
        self.pages.push(json!({"file":name,"seconds":self.times}));
        self.times.clear();
        self.page.fill(0);
        Ok(())
    }
    pub fn add(&mut self, n: usize, scene: bool, img: &RgbImage) -> Result<Option<Value>> {
        if self
            .last
            .is_some_and(|a| n - a < if scene { 4 } else { 16 })
        {
            return Ok(None);
        }
        self.last = Some(n);
        let sec = n / 2;
        draw(
            &mut self.page,
            self.times.len(),
            img,
            &format!(
                "{:02}:{:02}:{:02}.{}",
                sec / 3600,
                sec / 60 % 60,
                sec % 60,
                (n % 2) * 5
            ),
        );
        self.times.push(n as f64 / 2.);
        if self.times.len() == PAGE {
            self.flush()?
        }
        // Ignore the contact sheet's letterbox bars when measuring exposure.
        let [w, h] = self.active_size;
        let active = imageops::crop_imm(img, (W - w) / 2, (H - h) / 2, w, h).to_image();
        let mut v = crate::measure::picture(n as i64, [w as usize, h as usize], active.as_raw());
        v.as_object_mut().unwrap().remove("frame");
        v["seconds"] = json!(n as f64 / 2.);
        Ok(Some(v))
    }
    pub fn finish(mut self) -> Result<Value> {
        self.flush()?;
        Ok(json!(self.pages))
    }
}
pub fn request(
    s: &Store,
    p: &Project,
    req: &Value,
    cancel: &Cancel,
    mut progress: impl FnMut(f64),
) -> Result<Value> {
    let id = req["id"].as_str().unwrap_or("");
    if req["action"] == "frame" {
        let m = p.asset(id)?;
        let t = req["seconds"].as_f64().unwrap_or(0.);
        ensure!(
            m.width > 0 && t >= 0. && t < m.duration,
            "select a frame inside the recording"
        );
        let path = s.locate(m, crate::api::prefer_proxy(req))?;
        let dir = cache(s, m);
        fs::create_dir_all(&dir)?;
        let out = dir.join(format!("frame-{}-{}.png", fingerprint(&path)?, t.to_bits()));
        if !out.exists() {
            let tmp = tempfile::tempdir_in(&dir)?;
            let file = tmp.path().join("frame.png");
            let mut c = ff();
            if !m.still {
                c.args(["-ss", &t.to_string()]);
            }
            run(
                c.arg("-i")
                    .arg(&path)
                    .args(["-frames:v", "1", "-an"])
                    .arg(&file),
                cancel,
            )?;
            write(&out, &fs::read(file)?, true)?;
        }
        return Ok(json!({"path":out,"seconds":t,"proxy":path == s.resolve(&m.proxy)}));
    }
    if !id.is_empty() {
        ensure!(p.asset(id)?.width > 0, "video required");
    }
    let bin = crate::editorial::BinFilter::new(req)?;
    let overview = req["density"] == "overview" && id.is_empty();
    let offset = req["offset"].as_u64().unwrap_or(0) as usize;
    let limit = req["limit"].as_u64().unwrap_or(8).min(100) as usize;
    let mut all = vec![];
    let mut unavailable = vec![];
    let items = p
        .chronology()?
        .into_iter()
        .filter(|m| bin.matches(m) && m.width > 0 && (id.is_empty() || id == m.id))
        .collect::<Vec<_>>();
    for (i, m) in items.iter().enumerate() {
        cancel.checkpoint()?;
        let dir = cache(s, m);
        let cached = fs::read(dir.join("index.json"))
            .ok()
            .and_then(|d| serde_json::from_slice::<Value>(&d).ok())
            .filter(|v| {
                if v["original"] != m.fingerprint || !complete(&dir, v) {
                    return false;
                }
                let preview = crate::api::prefer_proxy(req);
                if preview && !s.resolve(&m.proxy).is_file() {
                    // Existing sheets remain usable offline.
                    return true;
                }
                s.locate(m, preview)
                    .and_then(|path| fingerprint(&path))
                    .is_ok_and(|hash| v["fingerprint"] == hash)
            });
        let data = match cached {
            Some(v) => v,
            None => match analyze(s, m, cancel) {
                Ok(v) => v,
                Err(e) if id.is_empty() && !cancel.cancelled() => {
                    unavailable.push(json!([short(p, &m.id), e.to_string()]));
                    continue;
                }
                Err(e) => return Err(e),
            },
        };
        let sheets = data["storyboard"].as_array().context("no sheets")?;
        for (j, sheet) in sheets.iter().enumerate() {
            if overview && j != sheets.len() / 2 {
                continue;
            }
            let path = dir.join(sheet["file"].as_str().context("missing sheet")?);
            all.push(
                json!({"ref":short(p,&m.id),"name":m.name,"path":path,"seconds":sheet["seconds"]}),
            );
            if overview {
                break;
            }
        }
        progress((i + 1) as f64 / items.len() as f64);
    }
    let mut pages = vec![];
    let total = if overview {
        let dir = s.data().join("reviews");
        fs::create_dir_all(&dir)?;
        for chunk in all.chunks(PAGE).skip(offset).take(limit) {
            let mut page = RgbImage::new(W * 4, ROW * 5);
            let mut labels = vec![];
            for (i, v) in chunk.iter().enumerate() {
                let img = image::open(v["path"].as_str().unwrap())?.to_rgb8();
                let times = v["seconds"].as_array().context("missing timestamps")?;
                let k = times.len() / 2;
                let time = times
                    .get(k)
                    .and_then(Value::as_f64)
                    .context("missing timestamp")?;
                let sec = time as usize;
                let x = k as u32 % 4 * W;
                let y = k as u32 / 4 * ROW;
                ensure!(
                    x + W <= img.width() && y + H <= img.height(),
                    "incomplete sheet"
                );
                let tile = imageops::crop_imm(&img, x, y, W, H).to_image();
                draw(
                    &mut page,
                    i,
                    &tile,
                    &format!(
                        "#{} {:02}:{:02}:{:02}.{}",
                        v["ref"],
                        sec / 3600,
                        sec / 60 % 60,
                        sec % 60,
                        (time.fract() * 10.) as u32
                    ),
                );
                labels.push(json!([v["ref"], v["name"], time]));
            }
            let path = save(
                &dir,
                &format!("overview-{}.jpg", blake3::hash(page.as_raw()).to_hex()),
                &page,
                chunk.len(),
            )?;
            pages.push(json!({"path":path,"items":labels}));
        }
        all.len().div_ceil(PAGE)
    } else {
        let n = all.len();
        pages = all.into_iter().skip(offset).take(limit).collect();
        n
    };
    Ok(json!({"revision":p.revision,"total":total,"pages":pages,"unavailable":unavailable}))
}
pub fn complete(dir: &Path, v: &Value) -> bool {
    v["storyboard"].as_array().is_some_and(|a| {
        !a.is_empty()
            && a.iter().all(|x| {
                x["file"].as_str().is_some_and(|f| {
                    f.starts_with("board-") && !f.contains(['/', '\\']) && dir.join(f).is_file()
                })
            })
    })
}
