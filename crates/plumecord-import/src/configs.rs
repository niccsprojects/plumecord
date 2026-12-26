use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use plumecord_themes::store::{Worn, write_atomic};
use plumecord_themes::text::shown;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::file::{FileError, LISTS, MAX_FILE, Saved};
use crate::store::{BACKUPS, noted, restore_from};

const FOLDER: &str = "configs";
const PLACE: &str = "state.json";
const STORAGE: &str = "storage";
const LONGEST_NAME: usize = 60;
const UNNAMED: &str = "Config";

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Place {
    pub in_use: Option<String>,
    pub moving: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Config {
    #[serde(flatten)]
    pub saved: Saved,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub worn: Option<Worn>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Held {
    pub id: String,
    pub name: String,
    pub config: Result<Config, FileError>,
}

fn is_stamp(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit())
}

fn path(home: &Path, id: &str) -> io::Result<PathBuf> {
    if is_stamp(id) {
        Ok(home.join(FOLDER).join(format!("{id}.json")))
    } else {
        Err(io::ErrorKind::InvalidInput.into())
    }
}

pub fn place(home: &Path) -> io::Result<Place> {
    match fs::read(home.join(FOLDER).join(PLACE)) {
        Ok(bytes) => Ok(serde_json::from_slice(&bytes).unwrap_or_default()),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(Place::default()),
        Err(err) => Err(err),
    }
}

pub fn set_place(home: &Path, place: &Place) -> io::Result<()> {
    let bytes = serde_json::to_vec_pretty(place).map_err(io::Error::other)?;
    fs::create_dir_all(home.join(FOLDER))?;
    write_atomic(&home.join(FOLDER).join(PLACE), &bytes)
}

#[must_use]
pub fn clean_name(name: &str) -> String {
    let line = shown(name).split_whitespace().collect::<Vec<_>>().join(" ");
    let short: String = line.chars().take(LONGEST_NAME).collect();
    let short = short.trim_end();
    if short.is_empty() { UNNAMED } else { short }.to_owned()
}

#[must_use]
pub fn free_name(name: &str, taken: &[Held]) -> String {
    let name = clean_name(name);
    let free = |name: &str| {
        !taken
            .iter()
            .any(|held| held.name.to_lowercase() == name.to_lowercase())
    };
    if free(&name) {
        return name;
    }
    let mut at = 2;
    loop {
        let end = format!(" {at}");
        let start: String = name.chars().take(LONGEST_NAME - end.len()).collect();
        let next = format!("{}{end}", start.trim_end());
        if free(&next) {
            return next;
        }
        at += 1;
    }
}

fn read(path: &Path) -> io::Result<(String, Result<Config, FileError>)> {
    if fs::metadata(path)?.len() > MAX_FILE as u64 {
        return Ok((UNNAMED.to_owned(), Err(FileError::TooLarge)));
    }
    let bytes = fs::read(path)?;
    let mut value: Map<String, Value> = serde_json::from_slice(&bytes).unwrap_or_default();
    let name = value.get("name").and_then(Value::as_str);
    let name = clean_name(name.unwrap_or_default());
    let worn = value
        .remove("worn")
        .and_then(|worn| serde_json::from_value(worn).ok());
    Ok((
        name,
        Saved::parse(&bytes).map(|saved| Config { saved, worn }),
    ))
}

pub fn stored(home: &Path, id: &str) -> io::Result<Config> {
    let (_, config) = read(&path(home, id)?)?;
    config.map_err(io::Error::other)
}

#[must_use]
pub fn list(home: &Path) -> Vec<Held> {
    let mut held: Vec<Held> = fs::read_dir(home.join(FOLDER))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let file = entry.file_name().into_string().ok()?;
            let id = file.strip_suffix(".json").filter(|id| is_stamp(id))?;
            let (name, config) = read(&entry.path()).ok()?;
            Some(Held {
                id: id.to_owned(),
                name,
                config,
            })
        })
        .collect();
    held.sort_by_cached_key(|held| (held.name.to_lowercase(), held.id.clone()));
    held
}

pub fn put(home: &Path, id: &str, config: &Config) -> io::Result<()> {
    let bytes = serde_json::to_vec_pretty(config).map_err(io::Error::other)?;
    fs::create_dir_all(home.join(FOLDER))?;
    write_atomic(&path(home, id)?, &bytes)
}

pub fn add(home: &Path, config: &Config, now: SystemTime) -> io::Result<String> {
    let mut stamp = now
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_millis());
    while fs::symlink_metadata(path(home, &stamp.to_string())?).is_ok() {
        stamp += 1;
    }
    let id = stamp.to_string();
    put(home, &id, config)?;
    Ok(id)
}

pub fn rename(home: &Path, id: &str, name: String) -> io::Result<()> {
    let mut config = stored(home, id)?;
    config.saved.name = name;
    put(home, id, &config)
}

pub fn delete(home: &Path, id: &str) -> io::Result<()> {
    let mut place = place(home)?;
    if place.in_use.as_deref() == Some(id) {
        place.in_use = None;
        set_place(home, &place)?;
    }
    match fs::remove_file(path(home, id)?) {
        Err(err) if err.kind() != io::ErrorKind::NotFound => Err(err),
        _ => Ok(()),
    }
}

pub fn recover(home: &Path, wear: impl FnOnce(&Worn)) -> io::Result<bool> {
    let mut place = place(home)?;
    let Some(stamp) = place.moving.take() else {
        return Ok(false);
    };
    let backup = home.join(BACKUPS).join(&stamp);
    if is_stamp(&stamp) && backup.is_dir() {
        let noted = noted(&backup);
        restore_from(home, &backup)?;
        let listed = put_lists(home, &noted.lists);
        if let Some(worn) = &noted.worn {
            wear(worn);
        }
        place.in_use = noted.in_use;
        set_place(home, &place)?;
        listed?;
        fs::remove_dir_all(&backup)?;
        return Ok(true);
    }
    set_place(home, &place)?;
    Ok(false)
}

fn put_lists(home: &Path, lists: &BTreeMap<String, Option<Value>>) -> io::Result<()> {
    for list in LISTS {
        let Some(before) = lists.get(&list.id()) else {
            continue;
        };
        let path = home.join(STORAGE).join(format!("{}.json", list.plugin));
        let mut values: Map<String, Value> = match fs::read(&path) {
            Ok(bytes) => serde_json::from_slice(&bytes)?,
            Err(err) if err.kind() == io::ErrorKind::NotFound => Map::new(),
            Err(err) => return Err(err),
        };
        if values.get(list.key) == before.as_ref() {
            continue;
        }
        match before {
            Some(before) => values.insert(list.key.to_owned(), before.clone()),
            None => values.remove(list.key),
        };
        write_atomic(&path, &serde_json::to_vec(&values)?)?;
    }
    Ok(())
}
