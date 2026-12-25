use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use plumecord_manifest::{Rule, Toggle};
use plumecord_settings_ui::model::{Snapshot, ToggleState, page};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::convert::Chosen;
use crate::locate::Install;
use crate::plan::{Change, ENHANCED, LOGGER, Pending, Target, carry, keep, spread};
use crate::read::plain_dir;

pub const STATE_FILE: &str = "import.json";
pub const BACKUPS: &str = "import-backups";
pub const KEEP: usize = 3;

const PLUGINS_FILE: &str = "plugins.json";
const THEMES_FILE: &str = "themes.json";
const ADDED_THEMES: &str = "themes-added.json";
const REPLACED_THEMES: &str = "themes-replaced";
const SAVED: [&str; 3] = [PLUGINS_FILE, STATE_FILE, THEMES_FILE];
const OURS: &str = "plumecord-";
const OLD_EXT: &str = ".theme.css";
const MAX_SUFFIX: usize = 999;

static NEXT: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    pub prompted: bool,
    pub pending: Pending,
}

impl State {
    #[must_use]
    pub fn load(home: &Path) -> Self {
        fs::read(home.join(STATE_FILE))
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, home: &Path) -> io::Result<()> {
        write_atomic(&home.join(STATE_FILE), &self.bytes()?)
    }

    fn bytes(&self) -> io::Result<Vec<u8>> {
        serde_json::to_vec_pretty(self).map_err(io::Error::other)
    }
}

pub fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let name = path
        .file_name()
        .ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))?;
    let mut temp = OsString::from(".");
    temp.push(name);
    temp.push(format!(
        ".{}-{}.tmp",
        process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let temp = path.with_file_name(temp);
    let written = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temp)
        .and_then(|mut file| {
            file.write_all(bytes)?;
            file.sync_all()
        })
        .and_then(|()| fs::rename(&temp, path));
    if written.is_err() {
        fs::remove_file(&temp).ok();
    }
    written?;
    sync_dir(path.parent())
}

#[cfg(unix)]
fn sync_dir(dir: Option<&Path>) -> io::Result<()> {
    match dir.filter(|dir| !dir.as_os_str().is_empty()) {
        Some(dir) => fs::File::open(dir)?.sync_all(),
        None => Ok(()),
    }
}

#[cfg(not(unix))]
#[allow(clippy::unnecessary_wraps)]
const fn sync_dir(_: Option<&Path>) -> io::Result<()> {
    Ok(())
}

pub fn snapshot(home: &Path, taken: SystemTime) -> io::Result<PathBuf> {
    let backups = home.join(BACKUPS);
    fs::create_dir_all(&backups)?;
    let millis = taken.duration_since(UNIX_EPOCH).map_or(0, |since| {
        u64::try_from(since.as_millis()).unwrap_or(u64::MAX)
    });
    let stamp = stamps(&backups)
        .last()
        .map_or(millis, |newest| millis.max(newest.saturating_add(1)));
    let staging = backups.join(format!(".partial-{stamp}-{}", process::id()));
    let target = backups.join(stamp.to_string());
    let made = stage(home, &staging).and_then(|()| fs::rename(&staging, &target));
    if made.is_err() {
        fs::remove_dir_all(&staging).ok();
    }
    made?;
    sync_dir(Some(&backups))?;
    let stamps = stamps(&backups);
    for old in &stamps[..stamps.len().saturating_sub(KEEP)] {
        fs::remove_dir_all(backups.join(old.to_string())).ok();
    }
    Ok(target)
}

fn stage(home: &Path, staging: &Path) -> io::Result<()> {
    if fs::symlink_metadata(staging).is_ok() {
        fs::remove_dir_all(staging)?;
    }
    fs::create_dir(staging)?;
    for name in SAVED {
        if let Some(bytes) = existing(&home.join(name))? {
            write_atomic(&staging.join(name), &bytes)?;
        }
    }
    Ok(())
}

pub fn note_themes(backup: &Path, files: &[String]) -> io::Result<()> {
    let bytes = serde_json::to_vec(files).map_err(io::Error::other)?;
    write_atomic(&backup.join(ADDED_THEMES), &bytes)
}

#[must_use]
pub fn noted_themes(backup: &Path) -> Vec<String> {
    fs::read(backup.join(ADDED_THEMES))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

pub fn take_back_themes(backup: &Path, themes: &Path) -> io::Result<usize> {
    let noted = noted_themes(backup);
    if noted.is_empty() || !fs::symlink_metadata(themes).is_ok_and(|meta| plain_dir(&meta)) {
        return Ok(0);
    }
    let mut removed = 0;
    for file in noted {
        let lower = file.to_ascii_lowercase();
        if lower.starts_with('.')
            || lower.starts_with(OURS)
            || !Path::new(&file)
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("css"))
            || file.contains(['/', '\\', ':', '\0'])
        {
            continue;
        }
        let path = themes.join(&file);
        if fs::symlink_metadata(&path).is_ok_and(|meta| meta.file_type().is_file()) {
            fs::remove_file(&path)?;
            removed += 1;
        }
    }
    note_themes(backup, &[])?;
    Ok(removed)
}

pub fn put_back_themes(backup: &Path, old: &Path) -> io::Result<usize> {
    let kept = kept_themes(backup);
    if kept.is_empty() {
        return Ok(0);
    }
    fs::create_dir_all(old)?;
    if !fs::symlink_metadata(old).is_ok_and(|meta| plain_dir(&meta)) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    for (file, bytes) in &kept {
        let ext = if file.to_ascii_lowercase().ends_with(OLD_EXT) {
            OLD_EXT.len()
        } else {
            file.rfind('.').map_or(0, |at| file.len() - at)
        };
        let (stem, ext) = file.split_at(file.len() - ext);
        let target = (1..=MAX_SUFFIX)
            .map(|n| {
                if n == 1 {
                    old.join(file)
                } else {
                    old.join(format!("{stem}-{n}{ext}"))
                }
            })
            .find(|target| fs::symlink_metadata(target).is_err())
            .ok_or_else(|| io::Error::from(io::ErrorKind::AlreadyExists))?;
        write_atomic(&target, bytes)?;
    }
    forget_themes(backup)?;
    Ok(kept.len())
}

pub fn keep_theme(backup: &Path, file: &str, bytes: &[u8]) -> io::Result<()> {
    if file.is_empty() || file.starts_with('.') || file.contains(['/', '\\', ':', '\0']) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let folder = backup.join(REPLACED_THEMES);
    fs::create_dir_all(&folder)?;
    let path = folder.join(file);
    if fs::symlink_metadata(&path).is_ok() {
        return Ok(());
    }
    write_atomic(&path, bytes)
}

#[must_use]
pub fn kept_themes(backup: &Path) -> Vec<(String, Vec<u8>)> {
    let mut kept: Vec<(String, Vec<u8>)> = fs::read_dir(backup.join(REPLACED_THEMES))
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()))
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let bytes = fs::read(entry.path()).ok()?;
            (!name.starts_with('.')).then_some((name, bytes))
        })
        .collect();
    kept.sort_unstable();
    kept
}

pub fn forget_themes(backup: &Path) -> io::Result<()> {
    note_themes(backup, &[])?;
    match fs::remove_dir_all(backup.join(REPLACED_THEMES)) {
        Err(err) if err.kind() != io::ErrorKind::NotFound => Err(err),
        _ => Ok(()),
    }
}

fn existing(path: &Path) -> io::Result<Option<Vec<u8>>> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err),
    }
}

fn stamps(backups: &Path) -> Vec<u64> {
    let mut stamps: Vec<u64> = fs::read_dir(backups)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            name.bytes()
                .all(|byte| byte.is_ascii_digit())
                .then(|| name.parse().ok())
                .flatten()
        })
        .collect();
    stamps.sort_unstable();
    stamps
}

#[must_use]
pub fn latest(home: &Path) -> Option<PathBuf> {
    let backups = home.join(BACKUPS);
    stamps(&backups)
        .last()
        .map(|newest| backups.join(newest.to_string()))
}

pub fn restore(home: &Path) -> io::Result<()> {
    let backup = latest(home).ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))?;
    restore_from(home, &backup)
}

pub fn undo(home: &Path, backup: &Path) -> io::Result<()> {
    restore_from(home, backup)?;
    fs::remove_dir_all(backup)?;
    sync_dir(backup.parent())
}

fn restore_from(home: &Path, backup: &Path) -> io::Result<()> {
    let saved: Vec<Option<Vec<u8>>> = SAVED
        .iter()
        .map(|name| existing(&backup.join(name)))
        .collect::<io::Result<_>>()?;
    let themed = fs::symlink_metadata(backup.join(ADDED_THEMES)).is_ok();
    for (name, bytes) in SAVED.iter().zip(saved) {
        if *name == THEMES_FILE && !themed {
            continue;
        }
        let path = home.join(name);
        let bytes = if *name == STATE_FILE {
            Some(answered(bytes)?)
        } else {
            bytes
        };
        match bytes {
            Some(bytes) => write_atomic(&path, &bytes)?,
            None => match fs::remove_file(&path) {
                Err(err) if err.kind() != io::ErrorKind::NotFound => return Err(err),
                _ => {}
            },
        }
    }
    Ok(())
}

fn answered(bytes: Option<Vec<u8>>) -> io::Result<Vec<u8>> {
    let parsed = bytes
        .as_deref()
        .and_then(|bytes| serde_json::from_slice::<Value>(bytes).ok());
    match (bytes, parsed) {
        (Some(bytes), Some(Value::Object(state)))
            if state.get("prompted") == Some(&Value::Bool(true)) =>
        {
            Ok(bytes)
        }
        (_, Some(Value::Object(mut state))) => {
            state.insert("prompted".to_owned(), Value::Bool(true));
            serde_json::to_vec_pretty(&state).map_err(io::Error::other)
        }
        _ => State {
            prompted: true,
            ..State::default()
        }
        .bytes(),
    }
}

#[must_use]
pub const fn should_prompt(state: &State, installs: &[Install]) -> bool {
    !state.prompted && !installs.is_empty()
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Arrived {
    pub on: Vec<Change>,
    pub off: Vec<Change>,
    pub settings: BTreeMap<String, BTreeMap<String, Chosen>>,
    pub names: Vec<String>,
}

#[must_use]
pub fn arrived(state: &State, target: &Target<'_>) -> Arrived {
    let snapshot = Snapshot {
        index: target.index,
        plugins: target.plugins,
    };
    let pending = &state.pending.plugins;
    let mut arrived = Arrived::default();
    let mut enhanced = false;
    for module in &target.index.modules {
        let rows = page(&snapshot, module.id.as_str(), "").unwrap_or_default();
        for toggle in &module.toggles {
            let present: Vec<&str> = toggle
                .vencord_names()
                .into_iter()
                .filter(|name| pending.contains_key(*name))
                .collect();
            let ready = |toggle: &Toggle| {
                rows.iter().any(|row| {
                    row.id == toggle.id.as_str()
                        && !matches!(row.state, ToggleState::Blocked(_) | ToggleState::Missing)
                })
            };
            let Some(first) = present.first().copied().filter(|_| ready(toggle)) else {
                continue;
            };
            arrived
                .names
                .extend(present.iter().map(|name| (*name).to_owned()));
            enhanced |= present.contains(&ENHANCED) && pending[ENHANCED].on;
            let lit = present.iter().copied().find(|name| pending[*name].on);
            let change = |toggle: &Toggle, on| Change {
                module: module.id.clone(),
                toggle: toggle.id.clone(),
                title: toggle.title.clone(),
                on,
            };
            if lit.is_some() {
                arrived.on.push(change(toggle, true));
            } else {
                arrived.off.push(change(toggle, false));
            }
            let supplier = lit.unwrap_or(first);
            let rules = toggle.import.get(supplier);
            for (key, value) in spread(&pending[supplier].settings, rules) {
                let rule = rules.and_then(|rules| rules.get(&key));
                let Some(receiver) = module.receiver(toggle, rule).filter(|toggle| ready(toggle))
                else {
                    continue;
                };
                if rule.is_some_and(Rule::switches) {
                    if lit.is_some() && value.as_bool() == Some(true) {
                        arrived.on.push(change(receiver, true));
                    }
                    continue;
                }
                let backing = receiver.backing(module);
                if let Ok((to, chosen)) = carry(rule, value, backing, target.specs) {
                    let settings = arrived.settings.entry(backing.to_owned()).or_default();
                    keep(settings, rule, &key, to, chosen);
                }
            }
        }
    }
    if enhanced {
        lift_logger(&mut arrived, &snapshot);
    }
    arrived
}

fn lift_logger(arrived: &mut Arrived, snapshot: &Snapshot<'_>) {
    let is_logger = |change: &Change| change.toggle.as_str() == LOGGER;
    if let Some(at) = arrived.off.iter().position(is_logger) {
        let mut change = arrived.off.remove(at);
        change.on = true;
        arrived.on.push(change);
        return;
    }
    if arrived.on.iter().any(is_logger) {
        return;
    }
    for module in &snapshot.index.modules {
        let Some(toggle) = module
            .toggles
            .iter()
            .find(|toggle| toggle.id.as_str() == LOGGER)
        else {
            continue;
        };
        let off = page(snapshot, module.id.as_str(), "")
            .unwrap_or_default()
            .iter()
            .any(|row| row.id == LOGGER && row.state == ToggleState::Off);
        if off {
            arrived.on.push(Change {
                module: module.id.clone(),
                toggle: toggle.id.clone(),
                title: toggle.title.clone(),
                on: true,
            });
        }
    }
}

pub fn settle(state: &mut State, arrived: &Arrived) {
    for name in &arrived.names {
        state.pending.plugins.remove(name);
    }
}

#[must_use]
pub fn and_list(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [one] => one.clone(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}
