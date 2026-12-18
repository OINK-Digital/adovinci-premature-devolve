//! Execute only embedded templates. Project files and props are data, never code.
use crate::{
    media::*,
    model::*,
    store::{Store, write},
};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{fs, path::PathBuf};
const CARD: &str = include_str!("graphic.jsx");
const RUNNER: &str = include_str!("graphic.cjs");
pub fn prepare_card(
    s: &Store,
    p: &Project,
    op: &Value,
    cancel: &Cancel,
    render: bool,
) -> Result<(Media, i64)> {
    let template = op["template"].as_str().context("template required")?;
    ensure!(
        matches!(template, "chapter" | "measurement_comparison"),
        "unknown graphic template"
    );
    let props = &op["props"];
    ensure!(
        props["title"]
            .as_str()
            .is_some_and(|x| !x.trim().is_empty() && x.chars().count() <= 70),
        "title must be 1 to 70 characters"
    );
    for (k, n) in [("unit", 5), ("label", 50), ("subtitle", 90)] {
        if let Some(v) = props.get(k) {
            ensure!(
                v.as_str().is_some_and(|x| x.chars().count() <= n),
                "invalid {k}"
            );
        }
    }
    if template == "measurement_comparison" {
        let value = |k: &str| {
            props[k]
                .as_f64()
                .with_context(|| format!("numeric {k} required"))
        };
        let (a, b) = (value("minimum")?, value("maximum")?);
        ensure!(
            a < b
                && [value("original")?, value("revised")?]
                    .iter()
                    .all(|x| (a..=b).contains(x)),
            "measurement outside scale"
        );
    }
    let target = &p.clips[p.index(op["target"].as_str().context("target required")?)?];
    let fps = p.settings.fps;
    let len = op
        .get("len")
        .map_or(Ok(target.len.min((4. * fps).round() as i64)), |n| {
            n.as_i64().context("frame length required")
        })?;
    ensure!(
        len > 0 && len <= target.len && len as f64 <= fps * 60.,
        "graphic must fit within target and be at most a minute"
    );
    let recipe = json!({"template":template,"props":props,"width":p.settings.width,"height":p.settings.height,"fps":fps,"len":len,"runtime":"4.0.539"});
    let key = blake3::hash(&serde_json::to_vec(&json!([recipe, CARD, RUNNER]))?)
        .to_hex()
        .to_string();
    let id = format!("graphic-{key}");
    let dir = s.data().join("graphics").join(&key);
    let file = dir.join("card.mp4");
    if let Ok(m) = p.asset(&id) {
        ensure!(m.metadata["recipe"] == recipe, "graphic identity mismatch");
        if !render || s.locate(m, true).is_ok() {
            return Ok((m.clone(), len));
        }
    }
    let mut m = if render {
        fs::create_dir_all(&dir)?;
        if !file.exists() {
            let runtime = PathBuf::from(
                std::env::var_os("LOCALAPPDATA").context("Windows graphics runtime required")?,
            )
            .join("AdoVinci/Graphics/4.0.539");
            ensure!(
                runtime
                    .join("node_modules/@remotion/renderer/package.json")
                    .is_file(),
                "install the local Remotion graphics runtime"
            );
            let browser = std::env::var_os("ADOVINCI_BROWSER")
                .map(PathBuf::from)
                .or_else(|| {
                    [
                        PathBuf::from(
                            "C:/Program Files (x86)/Microsoft/Edge/Application/msedge.exe",
                        ),
                        PathBuf::from("C:/Program Files/Google/Chrome/Application/chrome.exe"),
                    ]
                    .into_iter()
                    .find(|p| p.is_file())
                })
                .context("set ADOVINCI_BROWSER to a local Chromium browser")?;
            let tmp = tempfile::tempdir_in(runtime)?;
            for (name, bytes) in [
                ("graphic.jsx", CARD.to_string()),
                ("render.cjs", RUNNER.to_string()),
                ("recipe.json", recipe.to_string()),
            ] {
                fs::write(tmp.path().join(name), &bytes)?;
                write(&dir.join(name), bytes.as_bytes(), true)?;
            }
            let stage = tempfile::tempdir_in(&dir)?;
            let output = stage.path().join("card.mp4");
            run(
                command("node")
                    .current_dir(tmp.path())
                    .arg("render.cjs")
                    .arg(browser)
                    .arg(&output),
                cancel,
            )?;
            let info = probe(s, &output)?;
            ensure!(
                info.width == p.settings.width
                    && info.height == p.settings.height
                    && (info.duration * fps - len as f64).abs() < 0.51,
                "incomplete graphic"
            );
            fs::rename(output, &file)?;
        }
        probe(s, &file)?
    } else {
        Media {
            path: s.relative(&file),
            width: p.settings.width,
            height: p.settings.height,
            fps,
            duration: len as f64 / fps,
            ..Default::default()
        }
    };
    m.id = id;
    m.name = format!("{template}-{}.mp4", &key[..8]);
    m.bin = "Graphics".into();
    m.metadata["recipe"] = recipe;
    if render && p.settings.auto_proxy {
        let proxy = dir.join(format!(
            "proxy-{}-{}.mp4",
            p.settings.proxy_width, p.settings.crf
        ));
        if !proxy.is_file() {
            let stage = tempfile::tempdir_in(&dir)?;
            let output = stage.path().join("preview.mp4");
            run(
                ff().arg("-i")
                    .arg(&file)
                    .args([
                        "-an",
                        "-vf",
                        &format!("scale='min(iw,{})':-2", p.settings.proxy_width),
                        "-c:v",
                        "libx264",
                        "-g",
                        "12",
                        "-preset",
                        "veryfast",
                        "-crf",
                        &p.settings.crf.to_string(),
                    ])
                    .arg(&output),
                cancel,
            )?;
            fs::rename(output, &proxy)?;
        }
        m.proxy = s.relative(&proxy);
    }
    Ok((m, len))
}
