use anyhow::{Context, Result};
use fontdb::{Database, Family, ID, Query, Style, Weight};
use std::{collections::BTreeMap, fs, path::Path, sync::OnceLock};

pub struct Catalog {
    database: Database,
    families: Vec<(String, String)>,
}

pub fn installed() -> &'static Catalog {
    static CATALOG: OnceLock<Catalog> = OnceLock::new();
    CATALOG.get_or_init(|| {
        let mut database = Database::new();
        database.load_system_fonts();
        let mut families = BTreeMap::new();
        for face in database.faces() {
            if let Some((name, _)) = face.families.first() {
                families
                    .entry(name.to_lowercase())
                    .or_insert_with(|| name.clone());
            }
        }
        Catalog {
            database,
            families: families
                .into_iter()
                .map(|(key, name)| (name, key))
                .collect(),
        }
    })
}

impl Catalog {
    pub fn families(&self) -> &[(String, String)] {
        &self.families
    }

    pub fn face(&self, name: &str, bold: bool, italic: bool) -> Option<ID> {
        let key = name.to_lowercase();
        let name = self
            .families
            .binary_search_by(|(_, search)| search.cmp(&key))
            .map_or(name, |index| &self.families[index].0);
        self.database.query(&Query {
            families: &[Family::Name(name)],
            weight: if bold { Weight::BOLD } else { Weight::NORMAL },
            style: if italic { Style::Italic } else { Style::Normal },
            ..Query::default()
        })
    }

    pub fn with_face_data<T>(&self, id: ID, f: impl FnOnce(&[u8], u32) -> T) -> Option<T> {
        self.database.with_face_data(id, f)
    }
}

pub(crate) fn drawtext_font(dir: &Path, name: &str, bold: bool, italic: bool) -> Result<String> {
    let catalog = installed();
    if let Some(face) = catalog.face(name, bold, italic) {
        let key = blake3::hash(format!("{face:?}").as_bytes()).to_hex();
        let filename = format!("font_{key}.otf");
        let path = dir.join(&filename);
        if !path.is_file() {
            catalog
                .with_face_data(face, |bytes, index| -> Result<()> {
                    if bytes.starts_with(b"ttcf") {
                        let font = extract_face(bytes, index).context("Invalid font collection")?;
                        fs::write(&path, font)?;
                    } else {
                        fs::write(&path, bytes)?;
                    }
                    Ok(())
                })
                .with_context(|| format!("Could not read installed font {name}"))??;
        }
        return Ok(format!("fontfile={filename}"));
    }

    // Existing projects can reference a family by name even when it is absent here.
    let name = if !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_alphanumeric() || " -_".contains(c))
    {
        name
    } else {
        "sans-serif"
    };
    Ok(format!(
        "font='{name}{}{}'",
        if bold { " Bold" } else { "" },
        if italic { " Italic" } else { "" }
    ))
}

// Drawtext opens face zero. Give it a standalone sfnt with the chosen face's tables.
fn extract_face(data: &[u8], index: u32) -> Option<Vec<u8>> {
    let read_u32 = |offset: usize| {
        Some(u32::from_be_bytes(data.get(offset..offset + 4)?.try_into().ok()?) as usize)
    };
    let face = read_u32(12 + 4 * index as usize)?;
    let count = u16::from_be_bytes(data.get(face + 4..face + 6)?.try_into().ok()?) as usize;
    let mut font = data.get(face..face + 12 + count * 16)?.to_vec();
    let mut adjustment = None;
    for table in 0..count {
        let record = 12 + table * 16;
        let offset = read_u32(face + record + 8)?;
        let length = read_u32(face + record + 12)?;
        let start = font.len();
        font[record + 8..record + 12].copy_from_slice(&u32::try_from(start).ok()?.to_be_bytes());
        font.extend_from_slice(data.get(offset..offset + length)?);
        font.resize(font.len().next_multiple_of(4), 0);
        if &font[record..record + 4] == b"head" && length >= 12 {
            font[start + 8..start + 12].fill(0);
            adjustment = Some(start + 8);
        }
    }
    if let Some(offset) = adjustment {
        let checksum = font.chunks_exact(4).fold(0u32, |sum, word| {
            sum.wrapping_add(u32::from_be_bytes(word.try_into().unwrap()))
        });
        font[offset..offset + 4]
            .copy_from_slice(&0xB1B0AFBAu32.wrapping_sub(checksum).to_be_bytes());
    }
    Some(font)
}
