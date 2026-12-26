use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process;
use std::time::{SystemTime, UNIX_EPOCH};

use plumecord_manifest::{Rule, Status, Toggle};
use plumecord_settings_ui::model::{Snapshot, ToggleState, page};
pub use plumecord_themes::store::write_atomic;
use plumecord_themes::store::{Worn, sync_dir};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::convert::Chosen;
use crate::locate::{Install, Kind};
use crate::plan::{Change, ENHANCED, LOGGER, Pending, Plan, Target, carry, keep, spread};

pub const STATE_FILE: &str = "import.json";
pub const BACKUPS: &str = "import-backups";
const KEEP: usize = 3;

const PLUGINS_FILE: &str = "plugins.json";
const THEMES_FILE: &str = "themes.json";
const NOTED: &str = "before.json";
const ADDED_THEMES: &str = "themes-added.json";
const SAVED: [&str; 3] = [PLUGINS_FILE, STATE_FILE, THEMES_FILE];

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    pub prompted: bool,
    pub pending: Pending,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub arrival: Option<Arrival>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Arrival {
    pub source: Kind,
    pub leaves_some: bool,
}

impl Arrival {
    #[must_use]
    pub fn text(self, on: usize) -> (String, String) {
        let mut body = match on {
            0 => "No feature is on".to_owned(),
            1 => "1 feature is on".to_owned(),
            on => format!("{on} features are on"),
        };
        if self.leaves_some {
            body.push_str(
                ". Not everything could come along. Import under General shows the list again",
            );
        }
        (format!("Your {} setup is here", self.source.name()), body)
    }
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

    pub fn arrive(home: &Path, plan: &Plan) -> io::Result<()> {
        let mut state = Self::load(home);
        state.arrival = Some(Arrival {
            source: plan.source,
            leaves_some: plan.leaves_some(),
        });
        state.save(home)
    }

    pub fn take_arrival(&mut self, home: &Path) -> io::Result<Option<Arrival>> {
        let arrival = self.arrival.take();
        if arrival.is_some() {
            self.save(home)?;
        }
        Ok(arrival)
    }

    fn bytes(&self) -> io::Result<Vec<u8>> {
        serde_json::to_vec_pretty(self).map_err(io::Error::other)
    }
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

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Before {
    #[default]
    Import,
    File,
    Off,
    Back,
    Config,
}

impl Before {
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Import => "the import",
            Self::File => "loading a file",
            Self::Off => "turning everything off",
            Self::Back => "the last Go Back",
            Self::Config => "the last switch",
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Noted {
    pub before: Before,
    pub lists: BTreeMap<String, Option<Value>>,
    pub theme: Option<String>,
    pub worn: Option<Worn>,
    pub in_use: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Backup {
    pub path: PathBuf,
    pub taken: u64,
    pub noted: Noted,
}

pub fn note(backup: &Path, noted: &Noted) -> io::Result<()> {
    let bytes = serde_json::to_vec_pretty(noted).map_err(io::Error::other)?;
    write_atomic(&backup.join(NOTED), &bytes)
}

#[must_use]
pub fn newest(home: &Path) -> Option<Backup> {
    let path = latest(home)?;
    let taken = path.file_name()?.to_str()?.parse().ok()?;
    let noted = noted(&path);
    Some(Backup { path, taken, noted })
}

pub fn noted(backup: &Path) -> Noted {
    fs::read(backup.join(NOTED))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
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

pub fn restore_from(home: &Path, backup: &Path) -> io::Result<()> {
    let saved: Vec<Option<Vec<u8>>> = SAVED
        .iter()
        .map(|name| existing(&backup.join(name)))
        .collect::<io::Result<_>>()?;
    let themed =
        fs::symlink_metadata(backup.join(ADDED_THEMES)).is_ok() || noted(backup).worn.is_some();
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
            if toggle.status != Status::Native {
                let side = if lit.is_some() {
                    &mut arrived.on
                } else {
                    &mut arrived.off
                };
                side.push(change(toggle, lit.is_some()));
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
