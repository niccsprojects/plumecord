use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::fs;
use std::path::Path;

use plumecord_themes::emoji::CATEGORIES;
pub use plumecord_themes::emoji::stem;

use crate::locators::{read_u16, read_u32, read_u64};
use crate::sunbird::io_err;
use crate::{XtaskError, tokens};

const OUT: &str = "crates/plumecord-themes/src/emoji_names.rs";
const CODES: &str = "crates/plumecord-themes/src/emoji_codes.rs";
const MAX_SURROGATES: u64 = 64;
const MAX_NAMES: u64 = 16;
const MIN_EMOJI: usize = 3900;
const SECTION: usize = 40;
const RECORD: usize = 48;
const CATEGORY: usize = 38;
const PREFERRED: &[&str] = &["flag_sark"];

pub const GAPS: &[&str] = &[
    "ballet_dancer*",
    "couple_with_heart_man_man_tone*",
    "couple_with_heart_person_person_tone*",
    "couple_with_heart_tone*",
    "couple_with_heart_woman_man_tone*",
    "couple_with_heart_woman_woman_tone*",
    "distorted_face",
    "family_adult*",
    "fight_cloud",
    "hairy_creature",
    "handshake_tone*",
    "kiss_man_man_tone*",
    "kiss_person_person_tone*",
    "kiss_tone*",
    "kiss_woman_man_tone*",
    "kiss_woman_woman_tone*",
    "landslide",
    "man_in_manual_wheelchair_facing_right*",
    "man_in_motorized_wheelchair_facing_right*",
    "man_kneeling_facing_right*",
    "man_running_facing_right*",
    "man_walking_facing_right*",
    "man_with_white_cane_facing_right*",
    "men_holding_hands_tone*",
    "men_with_bunny_ears_tone*",
    "men_wrestling_tone*",
    "orca",
    "people_holding_hands_tone*",
    "people_with_bunny_ears_tone*",
    "people_wrestling_tone*",
    "person_in_bed_tone*",
    "person_in_manual_wheelchair_facing_right*",
    "person_in_motorized_wheelchair_facing_right*",
    "person_kneeling_facing_right*",
    "person_running_facing_right*",
    "person_walking_facing_right*",
    "person_with_white_cane_facing_right*",
    "pi\u{f1}ata",
    "skin-tone-*",
    "snowboarder_tone*",
    "treasure_chest",
    "trombone",
    "woman_and_man_holding_hands_tone*",
    "woman_in_manual_wheelchair_facing_right*",
    "woman_in_motorized_wheelchair_facing_right*",
    "woman_kneeling_facing_right*",
    "woman_running_facing_right*",
    "woman_walking_facing_right*",
    "woman_with_white_cane_facing_right*",
    "women_holding_hands_tone*",
    "women_with_bunny_ears_tone*",
    "women_wrestling_tone*",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Emoji {
    pub stem: String,
    pub names: Vec<String>,
    pub category: Option<&'static str>,
    pub marked: bool,
}

fn is_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name.bytes().all(|byte| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || b"_+-".contains(&byte)
        })
}

#[must_use]
pub fn is_gap(gaps: &[&str], name: &str) -> bool {
    gap(gaps, name).is_some()
}

fn gap<'a>(gaps: &[&'a str], name: &str) -> Option<&'a str> {
    gaps.iter().copied().find(|gap| {
        gap.strip_suffix('*')
            .map_or(*gap == name, |start| name.starts_with(start))
    })
}

struct Rdata<'a> {
    base: u64,
    bytes: &'a [u8],
}

impl<'a> Rdata<'a> {
    fn of(exe: &'a [u8]) -> Option<Self> {
        let u16_at = |at| read_u16(exe, at);
        let u32_at = |at| read_u32(exe, at);
        let pe = usize::try_from(u32_at(0x3c)?).ok()?;
        let image = read_u64(exe, pe + 48)?;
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
        read_u64(self.bytes, at)
    }

    fn text(&self, ptr: u64, len: u64) -> Option<&'a str> {
        let start = usize::try_from(ptr.checked_sub(self.base)?).ok()?;
        let end = start.checked_add(usize::try_from(len).ok()?)?;
        std::str::from_utf8(self.bytes.get(start..end)?).ok()
    }

    fn record(&self, at: usize) -> Option<Emoji> {
        let len = self.word(at + 8)?;
        let count = self.word(at + 24)?;
        if !(1..=MAX_SURROGATES).contains(&len) || !(1..=MAX_NAMES).contains(&count) {
            return None;
        }
        let category = usize::from(*self.bytes.get(at + CATEGORY)?);
        let surrogates = self.text(self.word(at)?, len)?;
        if surrogates.is_ascii() || category > CATEGORIES.len() {
            return None;
        }
        let list = usize::try_from(self.word(at + 16)?.checked_sub(self.base)?).ok()?;
        let names = (0..usize::try_from(count).ok()?)
            .map(|index| {
                let slot = list + index * 16;
                self.text(self.word(slot)?, self.word(slot + 8)?)
                    .filter(|name| {
                        !name.is_empty()
                            && !name.contains(|c: char| c.is_whitespace() || c.is_control())
                    })
                    .map(str::to_owned)
            })
            .collect::<Option<Vec<_>>>()?;
        Some(Emoji {
            stem: stem(surrogates),
            marked: surrogates.contains('\u{fe0f}') && !surrogates.contains('\u{200d}'),
            names,
            category: CATEGORIES.get(category).copied(),
        })
    }
}

#[must_use]
pub fn records(exe: &[u8]) -> Vec<Emoji> {
    let Some(rdata) = Rdata::of(exe) else {
        return Vec::new();
    };
    let mut longest = Vec::new();
    let mut run = Vec::new();
    let mut at = 0;
    while at < rdata.bytes.len() {
        if let Some(emoji) = rdata.record(at) {
            run.push(emoji);
            at += RECORD;
            continue;
        }
        if run.len() > longest.len() {
            longest = std::mem::take(&mut run);
        }
        run.clear();
        at += 8;
    }
    if run.len() > longest.len() {
        run
    } else {
        longest
    }
}

pub fn render(records: &[Emoji], gaps: &[&str], build: &str) -> Result<String, XtaskError> {
    let fail = |text: String| Err(XtaskError::Build(text));
    let mut names = BTreeSet::new();
    let mut stems = BTreeMap::new();
    let mut unnamed = BTreeMap::new();
    let mut unused: BTreeSet<&str> = gaps.iter().copied().collect();
    for Emoji {
        stem,
        names: known,
        category,
        ..
    } in records
    {
        let first = known[0].as_str();
        let name = known
            .iter()
            .map(String::as_str)
            .find(|name| PREFERRED.contains(name))
            .unwrap_or(first);
        let twice = if let Some(gap) = gap(gaps, first) {
            unused.remove(gap);
            unnamed.insert(stem.as_str(), first).is_some()
        } else {
            let Some(category) = category
                .filter(|_| is_name(name))
                .and_then(|category| CATEGORIES.iter().position(|known| *known == category))
            else {
                return fail(format!(
                    "{stem} ({first}) has no usable name or category, add it to GAPS"
                ));
            };
            !names.insert(name) || stems.insert(stem.as_str(), (name, category)).is_some()
        };
        if twice {
            return fail(format!("{stem} ({first}) is listed twice"));
        }
    }
    if !unused.is_empty() {
        return fail(format!(
            "GAPS lists emoji Discord does not have: {unused:?}"
        ));
    }
    let mut out =
        format!("pub const BUILD: &str = {build:?};\npub const STEMS: &[(&str, &str, u8)] = &[");
    for (stem, (name, category)) in stems {
        let _ = write!(out, "({stem:?}, {name:?}, {category}),");
    }
    out.push_str("];\npub const UNNAMED: &[(&str, &str)] = &[");
    for (stem, name) in unnamed {
        let _ = write!(out, "({stem:?}, {name:?}),");
    }
    out.push_str("];\n");
    Ok(out)
}

#[must_use]
pub fn render_codes(records: &[Emoji], build: &str) -> String {
    let mut codes = BTreeMap::new();
    let mut marked = BTreeSet::new();
    for emoji in records {
        if emoji.marked {
            marked.insert(emoji.stem.as_str());
        }
        for name in &emoji.names {
            codes
                .entry(name.as_str())
                .or_insert_with(|| emoji.stem.as_str());
        }
    }
    let mut out = format!("pub const BUILD: &str = {build:?};\n");
    out.push_str("pub const CODES: &[(&str, &str)] = &[");
    for (name, stem) in codes {
        let _ = write!(out, "({name:?}, {stem:?}),");
    }
    out.push_str("];\npub const MARKED: &[&str] = &[");
    for stem in marked {
        let _ = write!(out, "{stem:?},");
    }
    out.push_str("];\n");
    out
}

pub fn generate(exe: Option<&Path>) -> Result<(), XtaskError> {
    let (exe, build) = tokens::exe_and_build(exe)?;
    let bytes = fs::read(&exe).map_err(io_err(exe.display().to_string()))?;
    let records = records(&bytes);
    if records.len() < MIN_EMOJI {
        return Err(XtaskError::Build(format!(
            "{} holds {} emoji in a row, expected at least {MIN_EMOJI}",
            exe.display(),
            records.len()
        )));
    }
    tokens::write(OUT, &render(&records, GAPS, &build)?)?;
    tokens::write(CODES, &render_codes(&records, &build))?;
    println!(
        "Wrote {OUT} and {CODES} from {} emoji in Discord {build}",
        records.len()
    );
    Ok(())
}
