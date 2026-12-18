//! Portable, per-installation LUT catalogue. Only selected tables travel with a project.
use crate::{
    editorial::{store_cube, validate_cube},
    store::{Store, write},
};
use anyhow::{Context, Result, ensure};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    sync::OnceLock,
};

type Catalog = BTreeMap<String, String>;

#[cfg(target_os = "macos")]
fn directory() -> Result<PathBuf> {
    // Keep user changes outside the signed application bundle.
    Ok(PathBuf::from(std::env::var_os("HOME").context("missing home directory")?)
        .join("Library/Application Support/AdoVinci/LUTs"))
}

#[cfg(not(target_os = "macos"))]
fn directory() -> Result<PathBuf> {
    Ok(std::env::current_exe()?
        .parent()
        .context("missing app folder")?
        .join("LUTs"))
}

fn read_catalog(dir: &Path) -> Result<Catalog> {
    let path = dir.join("catalog.json");
    if !path.try_exists()? {
        return Ok(Catalog::new());
    }
    let entries: Catalog = serde_json::from_slice(&fs::read(path)?)?;
    for hash in entries.values() {
        blake3::Hash::from_hex(hash)?;
    }
    Ok(entries)
}

pub fn catalog() -> Result<&'static Catalog> {
    static LIBRARY: OnceLock<Catalog> = OnceLock::new();
    if LIBRARY.get().is_none() {
        let _ = LIBRARY.set(read_catalog(&directory()?)?);
    }
    Ok(LIBRARY.get().unwrap())
}

pub fn label(file: &str) -> Option<&'static str> {
    let stem = Path::new(file).file_stem()?.to_str()?;
    catalog()
        .ok()?
        .iter()
        .find_map(|(name, hash)| (hash == stem).then_some(name.as_str()))
}

pub fn select(store: &Store, name: &str) -> Result<String> {
    let hash = catalog()?.get(name).context("unknown library LUT")?;
    let bytes = fs::read(directory()?.join(format!("{hash}.cube")))
        .with_context(|| format!("cannot read library LUT {name}"))?;
    ensure!(
        blake3::hash(&bytes).to_hex().as_str() == hash,
        "library LUT changed"
    );
    let file = store_cube(&store.data().join("LUTs"), &bytes)?;
    Ok(store.relative(&file))
}

// Panasonic VLT 1.0 uses 17^3 RGB triplets of unsigned 12-bit values.
fn convert_vlt(text: &str) -> Result<Vec<u8>> {
    use std::fmt::Write;
    let mut out = String::new();
    for line in text.lines() {
        let line = line.split('#').next().unwrap().trim();
        if line.is_empty() {
            continue;
        }
        if out.is_empty() {
            ensure!(
                line.split_whitespace().eq(["LUT_3D_SIZE", "17"]),
                "unsupported VLT header"
            );
            out.push_str("LUT_3D_SIZE 17\n");
            continue;
        }
        for field in line.split_whitespace() {
            let value = field.parse::<u16>()?;
            ensure!(value <= 4095, "invalid VLT sample");
            write!(out, "{:.10} ", f64::from(value) / 4095.)?;
        }
        out.push('\n');
    }
    Ok(out.into_bytes())
}

pub fn install(root: &Path) -> Result<usize> {
    ensure!(root.is_dir(), "expected a LUT directory");
    let dir = directory()?;
    let mut entries = read_catalog(&dir)?;
    let mut count = 0;
    for entry in walkdir::WalkDir::new(root).into_iter().filter_entry(|e| {
        e.file_name() != "__MACOSX" && !e.file_name().to_string_lossy().starts_with("._")
    }) {
        let entry = entry?;
        let path = entry.path();
        let ext = path
            .extension()
            .and_then(|x| x.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if !entry.file_type().is_file() || !matches!(ext.as_str(), "cube" | "vlt") {
            continue;
        }
        ensure!(
            entry.metadata()?.len() <= 128 * 1024 * 1024,
            "oversized LUT {}",
            path.display()
        );
        let mut bytes = fs::read(path)?;
        if ext == "vlt" {
            bytes = convert_vlt(std::str::from_utf8(&bytes)?)
                .with_context(|| path.display().to_string())?;
        }
        validate_cube(&bytes).with_context(|| path.display().to_string())?;
        let target = store_cube(&dir, &bytes)?;
        let name = path
            .strip_prefix(root)?
            .to_str()
            .context("invalid LUT name")?
            .replace('\\', "/");
        entries.insert(
            name,
            target.file_stem().unwrap().to_string_lossy().into_owned(),
        );
        count += 1;
    }
    ensure!(count > 0, "no LUTs found");
    write(
        &dir.join("catalog.json"),
        &serde_json::to_vec_pretty(&entries)?,
        true,
    )?;
    Ok(count)
}
