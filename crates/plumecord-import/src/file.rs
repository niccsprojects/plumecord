use std::collections::{BTreeMap, BTreeSet};

use plumecord_manifest::{Backend, Index, ModuleId, Status, ToggleId};
use plumecord_settings_ui::model::{Snapshot, ToggleRow, ToggleState, page};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::apply::{top, written};
use crate::convert::{Chosen, SettingKind, same};
use crate::plan::{Change, Section, Target};
use crate::read::{keyed_link, looks_secret, secret_key};

pub const MAX_FILE: usize = 16 << 20;

const FORMAT: u32 = 1;
const KEY_LENGTH: usize = 16;
const ID_DIGITS: std::ops::RangeInclusive<usize> = 17..=20;

pub const LEFT: &str = "Left as they are";
pub const ASKED: &str = "Needs your confirmation";
pub const ON: &str = "Turned on";
pub const OFF: &str = "Turned off";
pub const LOST: &str = "Can't be undone";
pub const THEMED: &str = "Themes";
pub const MISSING: &str = "Not in this version of Plumecord";
pub const TEXTS: &str = "Texts and addresses in this file";
pub const NOTICED: &str = "Others can notice this";
const NOTICES: [(&str, bool, &str); 14] = [
    ("SilentMessageToggle", false, "your messages ping again"),
    ("SilentTyping", false, "others see when you type"),
    ("NoReplyMention", false, "your replies ping again"),
    (
        "AnonymiseFileNames",
        false,
        "others see the names of your files",
    ),
    ("ClearUrls", false, "links you send keep their tracking"),
    ("NoRPC", false, "apps on this PC can show in your status"),
    ("NoTrack", false, "Discord gets its reports again"),
    ("TextReplace", true, "it changes words in what you send"),
    ("Translate", true, "it can translate what you send"),
    ("FixEmbeds", true, "it changes links you send"),
    ("GifNames", true, "it changes :name: in what you send"),
    ("CustomCommands", true, "its commands send messages"),
    ("KeywordNotify", true, "more messages ping you"),
    ("MusicRichPresence", true, "others see what you listen to"),
];
const LYRICS: &str = "Lyrics";
const EVERY_SONG: (&str, [&str; 2]) = ("music", ["sungLine", "lineAbove"]);
const LOG: &str = "message-logger";
const LOG_KEEPS: [&str; 10] = [
    "keepAcrossRestarts",
    "daysToKeep",
    "ignoreBots",
    "ignoreSelf",
    "ignoreMuted",
    "ignoreUsers",
    "ignoreChannels",
    "ignoreGuilds",
    "whitelistedIds",
    "blacklistedIds",
];
const LONGEST: usize = 200;
const MOST: usize = 10_000;

type Settings = BTreeMap<String, BTreeMap<String, Value>>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct List {
    pub plugin: &'static str,
    pub key: &'static str,
    pub title: &'static str,
    texts: &'static [&'static str],
    switches: &'static [&'static str],
    ids: &'static [&'static str],
}

pub const LISTS: [List; 2] = [
    List {
        plugin: "composer-commands",
        key: "customCommands",
        title: "Your own commands",
        texts: &["name", "message"],
        switches: &[],
        ids: &[],
    },
    List {
        plugin: "notifications-pings",
        key: "keywords",
        title: "Keywords",
        texts: &["text"],
        switches: &["ignore_case", "whole_words", "ignore_bots", "only_wins"],
        ids: &["only", "not"],
    },
];

impl List {
    #[must_use]
    pub fn id(&self) -> String {
        format!("{}/{}", self.plugin, self.key)
    }

    fn entries<'a>(&self, value: &'a Value) -> Option<&'a Vec<Value>> {
        let all = |entry: &Value, keys: &[&str], fits: fn(&Value) -> bool| {
            keys.iter().all(|key| entry.get(key).is_some_and(fits))
        };
        value.as_array().filter(|entries| {
            entries.iter().all(|entry| {
                all(entry, self.texts, Value::is_string)
                    && all(entry, self.switches, Value::is_boolean)
                    && all(entry, self.ids, holds_ids)
            })
        })
    }
}

fn holds_ids(value: &Value) -> bool {
    let id =
        |id: &Value| id.is_u64() || id.as_str().is_some_and(|text| text.parse::<u64>().is_ok());
    value.as_array().is_some_and(|ids| ids.iter().all(id))
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Themes {
    pub own: Vec<String>,
    pub chosen: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Saved {
    pub plumecord_settings: u32,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub name: String,
    pub version: String,
    pub features: BTreeMap<String, bool>,
    pub settings: Settings,
    pub lists: BTreeMap<String, Value>,
    pub themes: Themes,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum FileError {
    #[error("This file has no Plumecord settings in it")]
    NotOurs,
    #[error("This file comes from a newer Plumecord. Update Plumecord, then load it again")]
    Newer,
    #[error("This file is too large to be Plumecord settings")]
    TooLarge,
}

impl Saved {
    pub fn parse(bytes: &[u8]) -> Result<Self, FileError> {
        if bytes.len() > MAX_FILE {
            return Err(FileError::TooLarge);
        }
        let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
        let value: Value = serde_json::from_slice(bytes).map_err(|_| FileError::NotOurs)?;
        let format = value
            .get("plumecord_settings")
            .and_then(Value::as_u64)
            .filter(|format| *format > 0)
            .ok_or(FileError::NotOurs)?;
        if format > u64::from(FORMAT) {
            return Err(FileError::Newer);
        }
        let saved: Self = serde_json::from_value(value).map_err(|_| FileError::NotOurs)?;
        let listed = saved.lists.values().filter_map(Value::as_array);
        if saved.features.len() > MOST || listed.map(Vec::len).any(|entries| entries > MOST) {
            return Err(FileError::TooLarge);
        }
        Ok(saved)
    }

    #[must_use]
    pub fn json(&self) -> Vec<u8> {
        serde_json::to_vec_pretty(self).unwrap_or_default()
    }

    #[must_use]
    pub fn turns_on(&self, toggle: &str) -> bool {
        self.features.get(toggle) == Some(&true)
    }

    #[must_use]
    pub fn on(&self) -> usize {
        self.features.values().filter(|on| **on).count()
    }

    #[must_use]
    pub fn open(mut self) -> Self {
        for settings in self.settings.values_mut() {
            settings.retain(|key, value| private(None, key, value).is_none());
        }
        for entries in self.lists.values_mut().filter_map(Value::as_array_mut) {
            entries.retain(|entry| private_entry(entry).is_none());
        }
        self
    }

    #[must_use]
    pub fn over(mut self, older: Self, choices: &[u8]) -> Self {
        let here = top(choices).remove("settings").unwrap_or_default();
        for (id, on) in older.features {
            self.features.entry(id).or_insert(on);
        }
        for (plugin, settings) in older.settings {
            let hidden = |key: &str| {
                here.get(&plugin)
                    .is_some_and(|here| here.get(key).is_some())
            };
            match self.settings.get_mut(&plugin) {
                None => {
                    self.settings.insert(plugin, settings);
                }
                Some(now) => {
                    for (key, value) in settings {
                        if hidden(&key) {
                            now.entry(key).or_insert(value);
                        }
                    }
                }
            }
        }
        for (list, entries) in older.lists {
            self.lists.entry(list).or_insert(entries);
        }
        self
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Private {
    Key,
    Place,
    Folder,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LeftOut {
    pub keys: usize,
    pub places: usize,
}

impl LeftOut {
    const fn count(&mut self, private: Private) {
        match private {
            Private::Key => self.keys += 1,
            Private::Place | Private::Folder => self.places += 1,
        }
    }
}

fn is_id(text: &str) -> bool {
    ID_DIGITS.contains(&text.len()) && text.bytes().all(|byte| byte.is_ascii_digit())
}

fn lists_ids(text: &str) -> bool {
    text.split(|c: char| {
        c.is_whitespace() || matches!(c, '"' | ',' | ';' | '|' | '(' | ')' | '[' | ']')
    })
    .any(is_id)
}

fn is_share(text: &str) -> bool {
    let word = |c: char| c.is_alphanumeric() || matches!(c, '-' | '_' | '.');
    [(r"\\\\", r"\\"), (r"\\", r"\")]
        .iter()
        .any(|(start, next)| {
            text.strip_prefix(start)
                .and_then(|rest| rest.split_once(next))
                .is_some_and(|(server, share)| {
                    !server.is_empty() && server.chars().all(word) && share.starts_with(word)
                })
        })
}

fn is_folder(text: &str) -> bool {
    let drive = match text.as_bytes() {
        [drive, b':', b'\\', ..] => drive.is_ascii_alphabetic(),
        [drive, b':', b'/', next, ..] => {
            drive.is_ascii_alphabetic() && next.is_ascii_alphanumeric()
        }
        _ => false,
    };
    drive
        || is_share(text)
        || ["/home/", "/Users/", "file:"]
            .iter()
            .any(|start| text.starts_with(start))
}

fn links(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| c.is_whitespace() || c == '"')
}

fn private(kind: Option<&SettingKind>, key: &str, value: &Value) -> Option<Private> {
    let (None | Some(SettingKind::Text), Value::String(text)) = (kind, value) else {
        return None;
    };
    if looks_secret(value)
        || links(text).any(keyed_link)
        || secret_key(key) && text.chars().count() >= KEY_LENGTH
    {
        return Some(Private::Key);
    }
    if lists_ids(text) {
        return Some(Private::Place);
    }
    links(text).any(is_folder).then_some(Private::Folder)
}

fn private_entry(entry: &Value) -> Option<Private> {
    let fields = || entry.as_object().into_iter().flat_map(Map::values);
    if looks_secret(entry)
        || fields()
            .filter_map(Value::as_str)
            .flat_map(links)
            .any(keyed_link)
    {
        return Some(Private::Key);
    }
    let id = |value: &Value| match value {
        Value::String(text) => is_id(text),
        Value::Number(number) => is_id(&number.to_string()),
        _ => false,
    };
    fields()
        .filter_map(Value::as_array)
        .flatten()
        .any(id)
        .then_some(Private::Place)
}

fn same_entries(left: &[Value], right: &[Value]) -> bool {
    left.len() == right.len() && left.iter().all(|entry| right.contains(entry))
}

struct Now<'a> {
    rows: Vec<(ToggleRow, &'a str)>,
    kinds: BTreeMap<&'a str, BTreeMap<String, Option<SettingKind>>>,
    settings: Map<String, Value>,
}

impl<'a> Now<'a> {
    fn read(target: &Target<'a>, choices: &[u8], file: Option<&Settings>) -> Self {
        let snapshot = Snapshot {
            index: target.index,
            plugins: target.plugins,
        };
        let mut rows = Vec::new();
        let mut kinds = BTreeMap::new();
        let settings = match top(choices).remove("settings") {
            Some(Value::Object(settings)) => settings,
            _ => Map::new(),
        };
        for module in &target.index.modules {
            let mut shown = page(&snapshot, module.id.as_str(), "").unwrap_or_default();
            for toggle in &module.toggles {
                if toggle.status != Status::Shipped {
                    continue;
                }
                let Some(at) = shown.iter().position(|row| row.id == toggle.id.as_str()) else {
                    continue;
                };
                let row = shown.swap_remove(at);
                let known = usable(&row);
                rows.push((row, module.id.as_str()));
                if !known {
                    continue;
                }
                let backing = toggle.backing(module);
                kinds.entry(backing).or_insert_with(|| {
                    let mut found = kinds_of(target, backing, &settings, file);
                    if toggle.backend == Backend::Module {
                        for toggle in &module.toggles {
                            found.remove(toggle.id.as_str());
                        }
                    }
                    found
                });
            }
        }
        Self {
            rows,
            kinds,
            settings,
        }
    }

    fn setting(&self, plugin: &str, key: &str) -> Option<&Value> {
        self.settings.get(plugin)?.get(key)
    }
}

fn kinds_of(
    target: &Target<'_>,
    backing: &str,
    settings: &Map<String, Value>,
    file: Option<&Settings>,
) -> BTreeMap<String, Option<SettingKind>> {
    let declared = target.specs.and_then(|specs| specs.get(backing));
    if let Some(declared) = declared.filter(|kinds| !kinds.is_empty()) {
        return declared
            .iter()
            .map(|(key, kind)| (key.clone(), Some(kind.clone())))
            .collect();
    }
    let here = settings.get(backing).and_then(Value::as_object);
    let there = file.and_then(|file| file.get(backing));
    here.into_iter()
        .flat_map(Map::keys)
        .chain(there.into_iter().flat_map(BTreeMap::keys))
        .map(|key| (key.clone(), None))
        .collect()
}

const fn usable(row: &ToggleRow) -> bool {
    !matches!(row.state, ToggleState::Blocked(_) | ToggleState::Missing)
}

#[must_use]
pub fn save(
    target: &Target<'_>,
    choices: &[u8],
    lists: &BTreeMap<String, Value>,
    themes: Themes,
    version: &str,
) -> (Saved, LeftOut) {
    let now = Now::read(target, choices, None);
    let mut left_out = LeftOut::default();
    let mut settings = Settings::new();
    for (plugin, kinds) in &now.kinds {
        let entry = settings.entry((*plugin).to_owned()).or_default();
        for (key, kind) in kinds {
            let Some(value) = now.setting(plugin, key) else {
                continue;
            };
            let hidden = private(kind.as_ref(), key, value);
            if let Some(private) = hidden {
                left_out.count(private);
            }
            if matches!(hidden, None | Some(Private::Folder)) {
                entry.insert(key.clone(), value.clone());
            }
        }
    }
    let mut kept = BTreeMap::new();
    for list in LISTS {
        let Some(entries) = lists.get(&list.id()).and_then(|value| list.entries(value)) else {
            continue;
        };
        let mut open = Vec::new();
        for entry in entries {
            match private_entry(entry) {
                Some(private) => left_out.count(private),
                None => open.push(entry.clone()),
            }
        }
        kept.insert(list.id(), Value::Array(open));
    }
    let saved = Saved {
        plumecord_settings: FORMAT,
        name: String::new(),
        version: version.to_owned(),
        features: now
            .rows
            .iter()
            .filter(|(row, _)| usable(row))
            .map(|(row, _)| (row.id.clone(), row.enabled))
            .collect(),
        settings,
        lists: kept,
        themes,
    };
    (saved, left_out)
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Loading {
    pub changes: Vec<Change>,
    pub confirm: Vec<Change>,
    pub settings: BTreeMap<String, BTreeMap<String, Chosen>>,
    pub reset: BTreeMap<String, BTreeSet<String>>,
    pub lists: BTreeMap<String, Value>,
    pub report: Vec<Section>,
}

impl Loading {
    #[must_use]
    pub fn leaves_some(&self) -> bool {
        self.report.iter().any(|section| section.title == LEFT)
    }

    #[must_use]
    pub fn turned(&self) -> (usize, usize) {
        let on = self.changes.iter().filter(|change| change.on).count();
        (on + self.confirm.len(), self.changes.len() - on)
    }

    #[must_use]
    pub fn ours(mut self) -> Self {
        self.changes.append(&mut self.confirm);
        let asked = self
            .report
            .iter()
            .position(|section| section.title == ASKED)
            .map(|at| self.report.remove(at));
        if let Some(asked) = asked {
            match self.report.iter_mut().find(|section| section.title == ON) {
                Some(on) => on.lines.extend(asked.lines),
                None => self.report.insert(
                    0,
                    Section {
                        title: ON,
                        note: None,
                        lines: asked.lines,
                    },
                ),
            }
        }
        self.report.retain(|section| section.title != TEXTS);
        self
    }

    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.changes.is_empty()
            && self.confirm.is_empty()
            && self.reset.is_empty()
            && self.lists.is_empty()
    }
}

fn title<'a>(index: &'a Index, plugin: &'a str) -> &'a str {
    index
        .toggle_for_plugin(plugin)
        .map(|(_, toggle)| toggle.title.as_str())
        .or_else(|| {
            index
                .modules
                .iter()
                .find(|module| module.id.as_str() == plugin)
                .map(|module| module.name.as_str())
        })
        .unwrap_or(plugin)
}

const fn hidden(c: char) -> bool {
    matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

fn words(value: &Value, into: &mut Vec<String>) {
    match value {
        Value::String(text) if !text.trim().is_empty() => into.push(text.clone()),
        Value::Array(values) => values.iter().for_each(|value| words(value, into)),
        Value::Object(fields) => fields.values().for_each(|value| words(value, into)),
        _ => {}
    }
}

fn readable(value: &Value) -> Option<String> {
    let mut found = Vec::new();
    words(value, &mut found);
    let text = found.join(", ");
    let mut line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    line.retain(|c| !c.is_control() && !hidden(c));
    if line.chars().count() > LONGEST {
        line = line.chars().take(LONGEST).chain(['\u{2026}']).collect();
    }
    (!line.is_empty()).then_some(line)
}

fn readable_text(text: &str) -> Option<String> {
    let value = serde_json::from_str(text)
        .ok()
        .filter(|value: &Value| value.is_array() || value.is_object())
        .unwrap_or_else(|| Value::String(text.to_owned()));
    readable(&value)
}

fn looks_up_every_song(now: &Now<'_>, saved: &Saved) -> Option<String> {
    let (plugin, keys) = EVERY_SONG;
    let (row, _) = now.rows.iter().find(|(row, _)| row.id == LYRICS)?;
    let yes = Some(&Value::Bool(true));
    let was = |key: &&str| now.setting(plugin, key) == yes;
    let will = |key: &&str| {
        saved
            .settings
            .get(plugin)
            .map_or_else(|| was(key), |settings| settings.get(*key) == yes)
    };
    let on = saved.features.get(LYRICS).copied().unwrap_or(row.enabled);
    let looks = keys.iter().any(will);
    let looked = row.enabled && keys.iter().any(was);
    (usable(row) && on && looks && !looked).then(|| {
        format!(
            "{} sends every song you play to lrclib.net, also while they're closed",
            row.title
        )
    })
}

fn counted(title: &str, count: usize, one: &str, many: &str) -> String {
    let what = if count == 1 { one } else { many };
    format!("{title}, {count} {what}")
}

#[expect(
    clippy::too_many_lines,
    reason = "one part of the list after the other"
)]
#[must_use]
pub fn load(
    saved: &Saved,
    target: &Target<'_>,
    choices: &[u8],
    lists: &BTreeMap<String, Value>,
    themes: Vec<String>,
) -> Loading {
    let now = Now::read(target, choices, Some(&saved.settings));
    let mut loading = Loading::default();
    let (mut texts, mut lost) = (Vec::new(), Vec::new());
    let (mut asked, mut on, mut off, mut changed, mut replaced, mut left, mut missing) = (
        Vec::new(),
        Vec::new(),
        Vec::new(),
        Vec::new(),
        Vec::new(),
        Vec::new(),
        Vec::new(),
    );
    for (row, module) in &now.rows {
        let Some(wanted) = saved.features.get(&row.id).copied() else {
            if usable(row) && row.enabled {
                left.push(row.title.clone());
            }
            continue;
        };
        if !usable(row) {
            if wanted {
                left.push(row.title.clone());
            }
            continue;
        }
        if wanted == row.enabled {
            continue;
        }
        let change = Change {
            module: ModuleId((*module).to_owned()),
            toggle: ToggleId(row.id.clone()),
            title: row.title.clone(),
            on: wanted,
        };
        match (wanted, &row.confirm) {
            (true, Some(_)) => {
                asked.push(row.title.clone());
                loading.confirm.push(change);
            }
            (true, None) => {
                on.push(row.title.clone());
                loading.changes.push(change);
            }
            (false, _) => {
                off.push(row.title.clone());
                loading.changes.push(change);
            }
        }
    }
    missing.extend(
        saved
            .features
            .iter()
            .filter(|(id, on)| **on && !now.rows.iter().any(|(row, _)| row.id == **id))
            .map(|(id, _)| id.clone()),
    );
    for (plugin, wanted) in &saved.settings {
        let Some(kinds) = now.kinds.get(plugin.as_str()) else {
            continue;
        };
        let name = title(target.index, plugin);
        let mut chosen = BTreeMap::new();
        let mut unknown = 0;
        for (key, value) in wanted {
            match kinds
                .get(key.as_str())
                .and_then(|kind| same(value, kind.as_ref()))
            {
                Some(value) => {
                    chosen.insert(key.clone(), value);
                }
                None => unknown += 1,
            }
        }
        if unknown > 0 {
            missing.push(counted(name, unknown, "setting", "settings"));
        }
        let mut keys = BTreeSet::new();
        for (key, kind) in kinds {
            let before = now.setting(plugin, key);
            let kind = kind.as_ref();
            let hidden = before.and_then(|value| private(kind, key, value));
            if hidden.is_some_and(|hidden| hidden != Private::Folder || !chosen.contains_key(key)) {
                if chosen.remove(key).is_some() {
                    left.push(format!("{name}, a setting that holds an ID or a key"));
                }
                continue;
            }
            if before.and_then(|value| same(value, kind)).as_ref() != chosen.get(key) {
                keys.insert(key.clone());
            }
        }
        texts.extend(keys.iter().filter_map(|key| {
            let Some(Chosen::Text(text)) = chosen.get(key) else {
                return None;
            };
            matches!(kinds.get(key), Some(None | Some(SettingKind::Text)))
                .then(|| readable_text(text))
                .flatten()
                .map(|text| format!("{name}: {text}"))
        }));
        if plugin == LOG
            && now.settings.contains_key(LOG)
            && keys.iter().any(|key| LOG_KEEPS.contains(&key.as_str()))
        {
            lost.push(
                "Your message log. What the new settings don't keep is deleted from it, and Go Back \
                 doesn't bring it back"
                    .to_owned(),
            );
        }
        if !keys.is_empty() {
            changed.push(counted(name, keys.len(), "setting", "settings"));
            chosen.retain(|key, _| keys.contains(key));
            loading.settings.insert(plugin.clone(), chosen);
            loading.reset.insert(plugin.clone(), keys);
        }
    }
    for list in LISTS {
        let id = list.id();
        let Some(value) = saved.lists.get(&id) else {
            let here = lists.get(&id).and_then(|here| list.entries(here));
            if here.is_some_and(|here| !here.is_empty()) {
                left.push(list.title.to_owned());
            }
            continue;
        };
        let Some(entries) = list.entries(value) else {
            left.push(list.title.to_owned());
            continue;
        };
        let before = lists
            .get(&id)
            .and_then(|before| list.entries(before))
            .map_or(&[][..], Vec::as_slice);
        let mut after = entries.clone();
        for entry in before {
            if private_entry(entry).is_some() && !after.contains(entry) {
                after.push(entry.clone());
            }
        }
        if same_entries(before, &after) {
            continue;
        }
        texts.extend(
            after
                .iter()
                .filter(|entry| !before.contains(entry))
                .filter_map(readable)
                .map(|text| format!("{}: {text}", list.title)),
        );
        replaced.push(if after.is_empty() {
            format!("{}, none are left", list.title)
        } else {
            counted(list.title, after.len(), "entry", "entries")
        });
        loading.lists.insert(id, Value::Array(after));
    }
    let noticed = loading
        .changes
        .iter()
        .chain(&loading.confirm)
        .filter_map(|change| {
            let (_, on, what) = NOTICES
                .iter()
                .find(|(id, on, _)| *id == change.toggle.as_str() && *on == change.on)?;
            let turns = if *on { "on" } else { "off" };
            Some(format!("{} turns {turns}, {what}", change.title))
        })
        .chain(looks_up_every_song(&now, saved))
        .collect();
    let section = |title, note, lines| Section { title, note, lines };
    loading.report = [
        section(NOTICED, None, noticed),
        section(LOST, None, lost),
        section(
            ASKED,
            Some("Plumecord asks about each one before it turns on"),
            asked,
        ),
        section(ON, None, on),
        section(OFF, None, off),
        section("Settings that change", None, changed),
        section("Lists that are replaced", None, replaced),
        section(
            TEXTS,
            Some("They can end up in what you send or decide which website opens"),
            texts,
        ),
        section(THEMED, None, themes),
        section(MISSING, None, missing),
        section(LEFT, None, left),
    ]
    .into_iter()
    .filter(|section| !section.lines.is_empty())
    .collect();
    loading
}

#[must_use]
pub fn log_may_shrink(now: &[u8], then: &[u8]) -> bool {
    let kept = |choices: &[u8]| {
        let top = top(choices);
        let log = top.get("settings").and_then(|settings| settings.get(LOG));
        LOG_KEEPS.map(|key| log.and_then(|log| log.get(key)).cloned())
    };
    kept(now) != kept(then)
}

#[must_use]
pub fn loaded(
    current: &[u8],
    loading: &Loading,
    confirmed: &BTreeSet<ToggleId>,
    index: &Index,
) -> Vec<u8> {
    let mut top = top(current);
    if let Some(Value::Object(settings)) = top.get_mut("settings") {
        for (plugin, keys) in &loading.reset {
            if let Some(Value::Object(entry)) = settings.get_mut(plugin) {
                entry.retain(|key, _| !keys.contains(key));
            }
        }
    }
    written(
        top,
        &loading.changes,
        &loading.confirm,
        &loading.settings,
        confirmed,
        index,
    )
}
