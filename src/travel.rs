//! Portable proxy workspaces. The manifest records the desktop baseline and never
//! contains source paths. Returning a timeline is a single guarded history edit.
use crate::{
    media::{self, Cancel},
    model::*,
    store::{Store, write},
};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    fs::{self, File},
    io::{Read, Write},
    path::{Path, PathBuf},
};

#[derive(Serialize, Deserialize)]
struct Baseline {
    revision: u64,
    hash: String,
}
fn hash(p: &Project) -> Result<String> {
    Ok(blake3::hash(&serde_json::to_vec(p)?).to_hex().to_string())
}

fn copy_file(source: &Path, dest: &Path, cancel: &Cancel) -> Result<()> {
    let mut src = File::open(source).with_context(|| format!("open {}", source.display()))?;
    let original = src.metadata()?;
    ensure!(
        original.is_file(),
        "not a regular file: {}",
        source.display()
    );
    fs::create_dir_all(dest.parent().context("missing destination")?)?;
    let mut out = File::create_new(dest)?;
    let mut buf = vec![0; 1024 * 1024];
    loop {
        cancel.checkpoint()?;
        let n = src.read(&mut buf)?;
        if n == 0 {
            break;
        }
        out.write_all(&buf[..n])?;
    }
    out.sync_all()?;
    ensure!(
        out.metadata()?.len() == original.len()
            && src.metadata()?.modified().ok() == original.modified().ok(),
        "source changed during copy"
    );
    Ok(())
}

fn copy_asset(
    from: &Store,
    to: &Store,
    path: &str,
    dir: &Path,
    role: &str,
    cancel: &Cancel,
) -> Result<String> {
    let source = from.resolve(path);
    let ext = source.extension().and_then(|v| v.to_str()).unwrap_or("bin");
    ensure!(
        ext.len() <= 16 && ext.bytes().all(|b| b.is_ascii_alphanumeric()),
        "invalid extension on {}",
        source.display()
    );
    let dest = dir.join(format!("{role}.{ext}"));
    copy_file(&source, &dest, cancel)?;
    Ok(to.relative(&dest))
}

fn luts(
    from: &Store,
    to: &Store,
    project: &mut Project,
    dir: &Path,
    cancel: &Cancel,
) -> Result<()> {
    let mut seen = HashMap::new();
    for e in project
        .clips
        .iter_mut()
        .flat_map(|c| c.effects.iter_mut())
        .chain(project.presets.values_mut().flatten())
    {
        if e.kind != "lut" || e.file.is_empty() {
            continue;
        }
        if !seen.contains_key(&e.file) {
            let target = copy_asset(
                from,
                to,
                &e.file,
                dir,
                &format!("lut-{}", seen.len()),
                cancel,
            )?;
            seen.insert(e.file.clone(), target);
        }
        e.file = seen[&e.file].clone();
    }
    Ok(())
}

fn index_files(from: &Store, to: &Store, m: &Media, cancel: &Cancel) -> Result<()> {
    let src_dir = media::cache(from, m);
    if src_dir.is_dir() {
        for entry in fs::read_dir(&src_dir)? {
            let entry = entry?;
            let name = entry.file_name();
            let text = name.to_string_lossy();
            if entry.file_type()?.is_file() && text.starts_with("board-") && text.ends_with(".jpg")
            {
                copy_file(&entry.path(), &media::cache(to, m).join(&name), cancel)?;
            }
        }
    }
    for name in ["thumb.jpg", "index.json", "transcript.json", "wave400.bin"] {
        let src = media::cache(from, m).join(name);
        if src.is_file() {
            copy_file(&src, &media::cache(to, m).join(name), cancel)?
        }
    }
    Ok(())
}

pub fn pack(
    s: &Store,
    revision: u64,
    parent: &Path,
    cancel: &Cancel,
    mut progress: impl FnMut(f64),
) -> Result<PathBuf> {
    let mut p = s.read()?;
    ensure!(p.revision == revision, "desktop revision conflict");
    ensure!(
        !s.data().join("travel.json").exists(),
        "open the desktop project to prepare a travel copy"
    );
    let base = Baseline {
        revision,
        hash: hash(&p)?,
    };
    let needs_proxy = |m: &Media| m.width > 0 && !m.still;
    let missing: Vec<_> = p
        .media
        .iter()
        .filter(|m| needs_proxy(m) && !s.resolve(&m.proxy).is_file())
        .map(|m| m.name.as_str())
        .collect();
    ensure!(
        missing.is_empty(),
        "generate or attach proxies first: {}",
        missing.join(", ")
    );
    let parent = std::path::absolute(parent)?;
    let stage = tempfile::tempdir_in(&parent)?;
    let to = Store::new(stage.path().join("Travel.ado"))?;
    fs::create_dir_all(to.data())?;
    let count = p.media.len();
    for (i, m) in p.media.iter_mut().enumerate() {
        cancel.checkpoint()?;
        let dir = media::cache(&to, m);
        if needs_proxy(m) {
            let role = if m.proxy.contains("/draft-") {
                "draft-travel"
            } else {
                "preview"
            };
            m.proxy = copy_asset(s, &to, &m.proxy, &dir, role, cancel)?;
            if !m.matte.is_empty() {
                m.matte = copy_asset(s, &to, &m.matte, &dir, "webcam-mask", cancel)?;
            }
            m.path = format!("Offline/{}/original", m.id);
        } else {
            let source = s.locate(m, false)?;
            ensure!(
                media::fingerprint(&source)? == m.fingerprint,
                "changed source {}",
                m.name
            );
            m.path = copy_asset(s, &to, &s.relative(&source), &dir, "source", cancel)?;
            m.proxy.clear();
        }
        m.sphere.clear();
        m.lens.clear();
        m.lrv.clear();
        index_files(s, &to, m, cancel)?;
        progress((i + 1) as f64 / (count + 1) as f64);
    }
    luts(s, &to, &mut p, &to.data().join("LUTs"), cancel)?;
    p.revision = 0;
    p.validate()?;
    write(
        &to.data().join("travel.json"),
        &serde_json::to_vec(&base)?,
        false,
    )?;
    write(&to.0, &serde_json::to_vec(&p)?, false)?;
    cancel.checkpoint()?;
    ensure!(
        hash(&s.read()?)? == base.hash,
        "desktop changed during packaging"
    );
    let dest = parent.join(format!("AdoVinci-Travel-{}", &uid()[..12]));
    ensure!(!dest.exists(), "travel destination already exists");
    fs::rename(stage.path(), &dest)?;
    let _ = stage.keep();
    progress(1.);
    Ok(dest.join("Travel.ado"))
}

/// Cache is optional. Publish each returned file atomically without replacing
/// a newer analysis the desktop may already have generated.
fn return_index(from: &Store, s: &Store, m: &Media) -> Result<()> {
    let src = media::cache(from, m);
    if !src.is_dir() {
        return Ok(());
    }
    let dst = media::cache(s, m);
    for name in ["index.json", "transcript.json", "thumb.jpg", "wave400.bin"] {
        let target = dst.join(name);
        if target.exists() || !src.join(name).is_file() {
            continue;
        }
        let bytes = fs::read(src.join(name))?;
        if name.ends_with(".json") {
            let v: serde_json::Value = serde_json::from_slice(&bytes)?;
            let fingerprint = v["fingerprint"]
                .as_str()
                .context("index has no source fingerprint")?;
            if fingerprint != m.fingerprint
                && media::fingerprint(&s.resolve(&m.proxy)).ok().as_deref() != Some(fingerprint)
            {
                continue;
            }
        }
        fs::create_dir_all(&dst)?;
        write(&target, &bytes, false)?;
    }
    Ok(())
}

pub fn bring_back(
    s: &Store,
    revision: u64,
    path: &Path,
    cancel: &Cancel,
    mut progress: impl FnMut(f64),
) -> Result<Project> {
    let from = Store::new(path)?;
    let base: Baseline = serde_json::from_slice(
        &fs::read(from.data().join("travel.json")).context("missing travel manifest")?,
    )?;
    let desktop = s.read()?;
    ensure!(
        desktop.revision == revision && revision == base.revision && hash(&desktop)? == base.hash,
        "conflict: desktop differs from travel baseline revision {}. No edits imported",
        base.revision
    );
    let mut trip = from.read()?;
    let trip_hash = hash(&trip)?;
    fs::create_dir_all(s.data())?;
    let imported = tempfile::Builder::new()
        .prefix("Returned-")
        .tempdir_in(s.data())?;
    let count = trip.media.len();
    for (i, m) in trip.media.iter_mut().enumerate() {
        cancel.checkpoint()?;
        if let Ok(orig) = desktop.asset(&m.id) {
            ensure!(
                m.fingerprint == orig.fingerprint,
                "source changed for {}",
                m.name
            );
            m.path = orig.path.clone();
            m.lens = orig.lens.clone();
            m.lrv = orig.lrv.clone();
            m.proxy = orig.proxy.clone();
            m.matte = orig.matte.clone();
            m.sphere = orig.sphere.clone();
            m.metadata = orig.metadata.clone();
        } else {
            let dir = imported.path().join(&m.id);
            let source = from.resolve(&m.path);
            ensure!(
                source.is_file() && media::fingerprint(&source)? == m.fingerprint,
                "bring the new original for {}",
                m.name
            );
            let role = if !m.studio_take.is_empty() && m.path.ends_with("Webcam.mkv") {
                "Webcam"
            } else {
                "source"
            };
            m.path = copy_asset(&from, s, &m.path, &dir, role, cancel)?;
            for (role, field) in [
                ("lens", &mut m.lens),
                ("lrv", &mut m.lrv),
                ("preview", &mut m.proxy),
                ("webcam-mask", &mut m.matte),
                ("sphere", &mut m.sphere),
            ] {
                if !field.is_empty() {
                    *field = copy_asset(&from, s, field, &dir, role, cancel)?
                }
            }
        }
        progress((i + 1) as f64 / (count + 1) as f64);
    }
    luts(&from, s, &mut trip, imported.path(), cancel)?;
    trip.validate()?;
    cancel.checkpoint()?;
    ensure!(
        hash(&from.read()?)? == trip_hash,
        "travel project changed while copying"
    );
    let restored = s.replace_from_trip(&desktop, trip)?;
    let _ = imported.keep();
    for m in &restored.media {
        if let Err(err) = return_index(&from, s, m) {
            eprintln!("Optional analysis for {} was not copied: {err}", m.name)
        }
    }
    progress(1.);
    Ok(restored)
}
