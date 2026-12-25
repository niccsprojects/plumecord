use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs;
use std::path::Path;

use crate::XtaskError;
use crate::sunbird::{io_err, list_patches, number};

const README: &str = "README.md";
const START: &str = "<!-- series -->";
const END: &str = "<!-- /series -->";
const AREAS: [(&str, &str); 14] = [
    ("crates/runtime-desktop/src/gpui/themes", "Themes"),
    ("crates/runtime-desktop/src/wallpaper", "Themes"),
    ("crates/runtime-desktop/src/mana_theme", "Themes"),
    ("crates/runtime-desktop/src/gpui/", "Settings"),
    ("crates/runtime-desktop/src/vencord_import", "Settings"),
    ("crates/inject", "Launcher"),
    ("crates/loader", "Launcher"),
    ("crates/sigs", "Locators"),
    ("crates/plugin-harness", "Test harness"),
    ("crates/stand-in", "Test harness"),
    ("crates/runtime-mobile", "Mobile"),
    ("crates/patcher", "Mobile"),
    ("plugins/", "Plugins"),
    ("crates/", "Engine"),
];

#[derive(Debug, PartialEq, Eq)]
pub struct Entry {
    pub number: u64,
    pub area: &'static str,
    pub subject: String,
    pub author: String,
    pub added: usize,
    pub removed: usize,
}

fn area(file: &str) -> &'static str {
    AREAS
        .iter()
        .find(|(start, _)| file.starts_with(start))
        .map_or("Other", |(_, name)| name)
}

fn header(head: &str, key: &str) -> Option<String> {
    let mut lines = head.lines().skip_while(|line| !line.starts_with(key));
    let mut value = lines.next()?.strip_prefix(key)?.trim().to_owned();
    for more in lines.take_while(|line| line.starts_with(' ')) {
        value.push(' ');
        value.push_str(more.trim());
    }
    Some(value)
}

#[must_use]
pub fn entry(number: u64, patch: &str) -> Option<Entry> {
    let (head, body) = patch.split_once("\n---\n")?;
    let subject = header(head, "Subject: ")?;
    let from = header(head, "From: ")?;
    let author = from.split(" <").next().unwrap_or(&from).trim_matches('"');
    let mut areas: BTreeMap<&'static str, usize> = BTreeMap::new();
    let (mut added, mut removed, mut here, mut hunk) = (0, 0, "Other", false);
    for line in body.lines() {
        if let Some(paths) = line.strip_prefix("diff --git a/") {
            let file = paths.split(" b/").next().unwrap_or(paths);
            here = if file.ends_with("Cargo.lock") {
                "Other"
            } else {
                area(file)
            };
            hunk = false;
        } else if line.starts_with("@@ ") {
            hunk = true;
        } else if hunk && line.starts_with(['+', '-']) {
            *areas.entry(here).or_default() += 1;
            if line.starts_with('+') {
                added += 1;
            } else {
                removed += 1;
            }
        }
    }
    areas.remove("Other");
    let area = areas
        .into_iter()
        .max_by_key(|&(name, lines)| (lines, std::cmp::Reverse(name)))
        .map_or("Other", |(name, _)| name);
    Some(Entry {
        number,
        area,
        subject: subject.trim_start_matches("[PATCH] ").to_owned(),
        author: author.to_owned(),
        added,
        removed,
    })
}

#[must_use]
pub fn table(entries: &[Entry]) -> String {
    let mut out =
        String::from("| Patch | Area | Subject | Author | Lines |\n|---|---|---|---|---|\n");
    for entry in entries {
        let _ = writeln!(
            out,
            "| {:04} | {} | {} | {} | +{} -{} |",
            entry.number,
            entry.area,
            entry.subject.replace('|', "\\|"),
            entry.author.replace('|', "\\|"),
            entry.added,
            entry.removed
        );
    }
    out
}

#[must_use]
pub fn filled(readme: &str, table: &str) -> Option<String> {
    let (before, rest) = readme.split_once(START)?;
    let (_, after) = rest.split_once(END)?;
    Some(format!("{before}{START}\n{table}{END}{after}"))
}

pub fn write(patch_dir: &Path) -> Result<(), XtaskError> {
    let path = patch_dir.join(README);
    let context = || path.display().to_string();
    let entries = list_patches(patch_dir)?
        .iter()
        .map(|file| {
            let text = fs::read(file).map_err(io_err(file.display().to_string()))?;
            let text = String::from_utf8_lossy(&text).replace("\r\n", "\n");
            entry(number(file), &text)
                .ok_or_else(|| XtaskError::Build(format!("{} is no patch", file.display())))
        })
        .collect::<Result<Vec<_>, XtaskError>>()?;
    let readme = fs::read_to_string(&path)
        .map_err(io_err(context()))?
        .replace("\r\n", "\n");
    let new = filled(&readme, &table(&entries))
        .ok_or_else(|| XtaskError::Build(format!("{} has no place for the table", context())))?;
    if new != readme {
        fs::write(&path, new).map_err(io_err(context()))?;
        println!("wrote {README}");
    }
    Ok(())
}
