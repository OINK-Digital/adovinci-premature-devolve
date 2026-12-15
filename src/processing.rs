use crate::{
    model::Project,
    render::Output,
    store::{Store, write},
};
use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, VecDeque},
    fs,
    path::PathBuf,
};
#[derive(Clone, Serialize, Deserialize)]
pub enum Task {
    Transfer {
        pack: bool,
        revision: u64,
        path: PathBuf,
    },
    Scan(Vec<PathBuf>),
    Import(PathBuf),
    ScanInto(Vec<PathBuf>, String),
    ImportInto(PathBuf, String),
    Process(String, String),
    Measure(Output, u64),
    Export(Output, PathBuf, u64),
}

impl Task {
    pub fn label(k: &str) -> &str {
        match k {
            "Auto speech" => "Transcribe",
            "Rebuild" | "Draft 360" => "Proxy",
            x => x,
        }
    }
    pub fn description(&self, p: &Project) -> String {
        match self {
            Self::Process(id, k) => format!(
                "{}   {}",
                Self::label(k),
                p.asset(id).map_or(id.as_str(), |m| &m.name)
            ),
            Self::Scan(_) | Self::ScanInto(..) => "Scan folders".into(),
            Self::Import(path) | Self::ImportInto(path, _) => format!("Import {}", path.display()),
            Self::Measure(..) => "Measure audio".into(),
            Self::Export(_, path, _) => format!("Export {}", path.display()),
            Self::Transfer { pack, .. } => {
                if *pack {
                    "Prepare travel copy".into()
                } else {
                    "Import travel edits".into()
                }
            }
        }
    }
}
#[derive(Default, Serialize, Deserialize)]
pub struct Queue {
    pub tasks: VecDeque<Task>,
    pub finished: BTreeMap<String, String>,
}
impl Queue {
    pub fn load(s: &Store, p: &Project) -> Result<Self> {
        let path = s.data().join("processing.json");
        if !path.exists() {
            return Ok(Self::default());
        }
        let mut q: Self = serde_json::from_slice(&fs::read(path)?)?;
        let mut seen = std::collections::HashSet::new();
        q.tasks.retain(|task| {
            if let Task::Process(id, k) = task {
                let Ok(m) = p.asset(id) else { return false };
                let tag = Task::label(k);
                let key = format!("{id}/{tag}");
                if !seen.insert(key.clone()) {
                    return false;
                }
                if k == "Auto speech" && !p.settings.auto_transcribe {
                    q.finished.insert(key, "Skipped".into());
                    return false;
                }
                if (k == "Proxy" && s.resolve(&m.proxy).is_file())
                    || (tag == "Transcribe" && crate::speech::read_cues(s, m).is_ok())
                    || (tag == "Waveform"
                        && crate::media::cache(s, m).join("wave400.bin").is_file())
                {
                    q.finished.insert(key, "Finished".into());
                    return false;
                }
            }
            true
        });
        Ok(q)
    }
    pub fn save(&self, s: &Store, last: &mut Option<blake3::Hash>) -> Result<()> {
        let bytes = serde_json::to_vec(self)?;
        let hash = blake3::hash(&bytes);
        if *last != Some(hash) {
            fs::create_dir_all(s.data())?;
            write(&s.data().join("processing.json"), &bytes, true)?;
            *last = Some(hash)
        }
        Ok(())
    }
}
