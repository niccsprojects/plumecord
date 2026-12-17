use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs;
use std::path::Path;

use plumecord_themes::emoji::CATEGORIES;

use crate::{XtaskError, tokens};

const OUT: &str = "crates/plumecord-themes/src/emoji_names.rs";
const SOURCES: &str = "Themes/EmojiReplace/src/Apple";
const MAX_SURROGATES: u64 = 64;
const MAX_NAMES: u64 = 16;
const SECTION: usize = 40;

fn is_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name.bytes().all(|byte| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || b"_+-".contains(&byte)
        })
}

#[must_use]
pub fn css_names(css: &str, category: &str) -> Vec<String> {
    let needle = format!("emojis/Apple/{category}/");
    css.split(needle.as_str())
        .skip(1)
        .filter_map(|rest| rest.split_once(".png").map(|(name, _)| name))
        .filter(|name| is_name(name))
        .map(str::to_owned)
        .collect()
}

#[must_use]
pub fn stem(surrogates: &str) -> String {
    let joined = surrogates.contains('\u{200d}');
    surrogates
        .chars()
        .filter(|&point| joined || point != '\u{fe0f}')
        .map(|point| format!("{:x}", u32::from(point)))
        .collect::<Vec<_>>()
        .join("-")
}

struct Rdata<'a> {
    base: u64,
    bytes: &'a [u8],
}

impl<'a> Rdata<'a> {
    fn of(exe: &'a [u8]) -> Option<Self> {
        let u16_at = |at: usize| Some(u16::from_le_bytes(exe.get(at..at + 2)?.try_into().ok()?));
        let u32_at = |at: usize| Some(u32::from_le_bytes(exe.get(at..at + 4)?.try_into().ok()?));
        let pe = usize::try_from(u32_at(0x3c)?).ok()?;
        let image = u64::from_le_bytes(exe.get(pe + 48..pe + 56)?.try_into().ok()?);
        let first = pe + 24 + usize::from(u16_at(pe + 20)?);
        (0..usize::from(u16_at(pe + 6)?))
            .map(|index| first + index * SECTION)
            .find(|&at| exe.get(at..at + 8) == Some(b".rdata\0\0"))
            .and_then(|at| {
                let start = usize::try_from(u32_at(at + 20)?).ok()?;
                let len = usize::try_from(u32_at(at + 16)?).ok()?;
                Some(Self {
                    base: image + u64::from(u32_at(at + 12)?),
                    bytes: exe.get(start..start.checked_add(len)?)?,
                })
            })
    }

    fn word(&self, at: usize) -> Option<u64> {
        Some(u64::from_le_bytes(
            self.bytes.get(at..at + 8)?.try_into().ok()?,
        ))
    }

    fn text(&self, ptr: u64, len: u64) -> Option<&'a str> {
        let start = usize::try_from(ptr.checked_sub(self.base)?).ok()?;
        let end = start.checked_add(usize::try_from(len).ok()?)?;
        std::str::from_utf8(self.bytes.get(start..end)?).ok()
    }

    fn record(&self, at: usize) -> Option<(String, Vec<String>)> {
        let len = self.word(at + 8)?;
        let count = self.word(at + 24)?;
        if !(1..=MAX_SURROGATES).contains(&len) || !(1..=MAX_NAMES).contains(&count) {
            return None;
        }
        let surrogates = self.text(self.word(at)?, len)?;
        if surrogates.is_ascii() {
            return None;
        }
        let list = usize::try_from(self.word(at + 16)?.checked_sub(self.base)?).ok()?;
        let names = (0..usize::try_from(count).ok()?)
            .map(|index| {
                let slot = list + index * 16;
                self.text(self.word(slot)?, self.word(slot + 8)?)
                    .filter(|name| is_name(name))
                    .map(str::to_owned)
            })
            .collect::<Option<Vec<_>>>()?;
        Some((stem(surrogates), names))
    }
}

#[must_use]
pub fn records(exe: &[u8]) -> Vec<(String, Vec<String>)> {
    Rdata::of(exe).map_or_else(Vec::new, |rdata| {
        (0..rdata.bytes.len())
            .step_by(8)
            .filter_map(|at| rdata.record(at))
            .collect()
    })
}

#[must_use]
pub fn render(names: &BTreeMap<String, String>, records: &[(String, Vec<String>)]) -> String {
    let stems: BTreeMap<&str, &str> = records
        .iter()
        .filter_map(|(stem, known)| {
            let name = known.iter().find(|name| names.contains_key(*name))?;
            Some((stem.as_str(), name.as_str()))
        })
        .collect();
    let mut out = String::from("pub const NAMES: &[(&str, &str)] = &[");
    for (name, category) in names {
        let _ = write!(out, "({name:?}, {category:?}),");
    }
    out.push_str("];\npub const STEMS: &[(&str, &str)] = &[");
    for (stem, name) in stems {
        let _ = write!(out, "({stem:?}, {name:?}),");
    }
    out.push_str("];\n");
    out
}

pub fn generate(from: &Path, exe: Option<&Path>) -> Result<(), XtaskError> {
    let read = |path: &Path| {
        fs::read(path).map_err(|source| XtaskError::Io {
            context: path.display().to_string(),
            source,
        })
    };
    let mut names = BTreeMap::new();
    for category in CATEGORIES {
        let css = read(&from.join(SOURCES).join(format!("{category}.css")))?;
        for name in css_names(&String::from_utf8_lossy(&css), category) {
            names.insert(name, category.to_owned());
        }
    }
    let exe = match exe {
        Some(exe) => exe.to_path_buf(),
        None => tokens::newest_stable()?.0,
    };
    let records = records(&read(&exe)?);
    if names.is_empty() || records.is_empty() {
        return Err(XtaskError::Tokens(format!(
            "{} emoji names in {} and {} emoji in {}",
            names.len(),
            from.display(),
            records.len(),
            exe.display()
        )));
    }
    tokens::write(OUT, &render(&names, &records))?;
    println!(
        "Wrote {OUT} with {} names from {} emoji in Discord",
        names.len(),
        records.len()
    );
    Ok(())
}
