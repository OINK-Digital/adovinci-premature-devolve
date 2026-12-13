use crate::model::*;
use anyhow::{Context, Result, ensure};
use serde_json::Value;
use std::{
    fs::{self, File, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
};
#[derive(Clone, Debug)]
pub struct Store(pub PathBuf);
pub fn write(path: &Path, data: &[u8], replace: bool) -> Result<()> {
    let mut f = tempfile::NamedTempFile::new_in(path.parent().context("invalid path")?)?;
    f.write_all(data)?;
    f.as_file().sync_all()?;
    if replace {
        f.persist(path)?;
    } else {
        f.persist_noclobber(path)?;
    }
    Ok(())
}
impl Store {
    pub fn new(p: impl AsRef<Path>) -> Result<Self> {
        let p = std::path::absolute(p)?;
        ensure!(
            p.extension().is_some_and(|e| e == "ado"),
            "expected .ado project"
        );
        Ok(Self(p))
    }
    pub fn root(&self) -> &Path {
        self.0.parent().unwrap()
    }
    pub fn data(&self) -> PathBuf {
        self.0.with_extension("ado.data")
    }
    pub fn history(&self) -> PathBuf {
        self.0.with_extension("ado.history")
    }
    pub fn resolve(&self, p: &str) -> PathBuf {
        self.root().join(p.replace('\\', "/"))
    }
    pub fn relative(&self, p: &Path) -> String {
        pathdiff::diff_paths(p, self.root())
            .unwrap_or_else(|| p.to_owned())
            .to_string_lossy()
            .replace('\\', "/")
    }
    fn lock(&self) -> Result<File> {
        let f = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(self.0.with_extension("ado.lock"))?;
        fs2::FileExt::lock_exclusive(&f)?;
        Ok(f)
    }
    pub fn create(&self) -> Result<Project> {
        let _lock = self.lock()?;
        let p = Project {
            title: self.0.file_stem().unwrap().to_string_lossy().into(),
            ..Default::default()
        };
        write(&self.0, &serde_json::to_vec(&p)?, false)?;
        Ok(p)
    }
    pub fn read(&self) -> Result<Project> {
        let p: Project = serde_json::from_slice(
            &fs::read(&self.0).with_context(|| format!("open {}", self.0.display()))?,
        )?;
        p.validate()?;
        Ok(p)
    }
    fn version(&self, n: u64) -> PathBuf {
        self.history().join(format!("{n:012}.json"))
    }
    fn save(
        &self,
        old: &Project,
        mut p: Project,
        undo: Vec<u64>,
        redo: Vec<u64>,
    ) -> Result<Project> {
        fs::create_dir_all(self.history())?;
        write(&self.version(old.revision), &serde_json::to_vec(old)?, true)?;
        p.revision = old.revision.checked_add(1).context("revision overflow")?;
        write(
            &self.history().join(format!("{}.stack", p.revision)),
            &serde_json::to_vec(&(undo, redo))?,
            true,
        )?;
        write(&self.0, &serde_json::to_vec(&p)?, true)?;
        Ok(p)
    }
    pub fn change(&self, rev: u64, action: &str, ops: &[Value]) -> Result<Project> {
        let _lock = self.lock()?;
        let old = self.read()?;
        ensure!(
            rev == old.revision,
            "conflict: expected {rev}, found {}",
            old.revision
        );
        let stack = self.history().join(format!("{rev}.stack"));
        let (mut undo, mut redo): (Vec<u64>, Vec<u64>) = if stack.exists() {
            serde_json::from_slice(&fs::read(stack)?)?
        } else {
            Default::default()
        };
        let next = match action {
            "undo" | "redo" | "restore" => {
                let n = match action {
                    "undo" => {
                        redo.push(rev);
                        undo.pop().context("nothing to undo")?
                    }
                    "redo" => {
                        undo.push(rev);
                        redo.pop().context("nothing to redo")?
                    }
                    _ => {
                        undo.push(rev);
                        redo.clear();
                        ops.first()
                            .and_then(Value::as_u64)
                            .context("expected revision")?
                    }
                };
                serde_json::from_slice(&fs::read(self.version(n))?)?
            }
            "apply" | "checkpoint" | "validate" => {
                let p = old.apply(ops)?;
                if action == "validate" {
                    return Ok(p);
                }
                undo.push(rev);
                redo.clear();
                p
            }
            _ => anyhow::bail!("unknown action"),
        };
        next.validate()?;
        self.save(&old, next, undo, redo)
    }
    pub fn clear_unused(&self, revision: u64) -> Result<u64> {
        let _lock = self.lock()?;
        let p = self.read()?;
        ensure!(revision == p.revision, "conflict");
        crate::media::clear_unused(self, &p)
    }
    pub fn locate(&self, m: &Media, proxy: bool) -> Result<PathBuf> {
        let original = self.resolve(&m.path);
        if proxy {
            let p = self.resolve(&m.proxy);
            if p.is_file() {
                return Ok(p);
            }
        }
        if m.raw {
            let sphere = self.resolve(&m.sphere);
            ensure!(
                !m.sphere.contains("/draft-") && sphere.is_file(),
                "{} needs a full spherical stitch",
                m.name
            );
            return Ok(sphere);
        }
        if original.is_file() {
            return Ok(original);
        }
        for path in [
            self.root().join(&m.name),
            self.root().join("Media").join(&m.name),
        ] {
            if path.is_file() && crate::media::fingerprint(&path)? == m.fingerprint {
                return Ok(path);
            }
        }
        anyhow::bail!("original offline: {}", m.name)
    }
}
