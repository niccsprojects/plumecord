use std::collections::BTreeMap;
use std::fmt;
use std::fs::{self, File, Metadata};
use std::io::{ErrorKind, Read};
use std::path::Path;

use plumecord_manifest::{is_plain_key, is_secret_key};
use plumecord_themes::emoji::{set_in_css, set_in_link};
use plumecord_themes::store::{open_plain, plain_dir, plain_file};
use serde::de::{Deserializer, IgnoredAny, MapAccess, Visitor};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::locate::{Install, Kind};

pub const MAX_BYTES: u64 = 4 * 1024 * 1024;
const MAX_THEME: u64 = 1 << 20;

const HIDDEN: &str = "(hidden)";
const EMOJI_SET: &str = "EmojiReplace";
const CORE: [(&str, &str); 10] = [
    ("disableMinSize", "no minimum window size"),
    ("frameless", "no window frame"),
    ("mainWindowFrameless", "no window frame"),
    ("nativeTitleBar", "Windows title bar"),
    ("noRoundCorners", "no round corners"),
    ("transparent", "transparent window"),
    ("uiElements", "hidden chat and message buttons"),
    ("winCtrlQ", "Ctrl+Q to close Discord"),
    ("windowsMaterial", "window material"),
    ("winNativeTitleBar", "Windows title bar"),
];
const LINK_MODES: [&str; 2] = ["@light ", "@dark "];

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ReadError {
    #[error("The settings file is gone")]
    Missing,
    #[error("The settings file is not a plain file")]
    NotAFile,
    #[error("The settings file is larger than 4 MB")]
    TooLarge,
    #[error("The settings file is not valid JSON")]
    NotJson,
    #[error("The settings file has no plugins")]
    NoPlugins,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Setup {
    pub kind: Kind,
    pub plugins: BTreeMap<String, Plugin>,
    pub auto_update: Option<bool>,
    pub other_core: Vec<&'static str>,
    pub themes: usize,
    pub quick_css: bool,
    pub withheld: Vec<Withheld>,
}

impl Setup {
    #[must_use]
    pub fn enabled(&self) -> usize {
        self.plugins.values().filter(|plugin| plugin.on).count()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Plugin {
    pub on: bool,
    pub settings: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Withheld {
    pub plugin: Option<String>,
    pub key: String,
}

pub fn read(install: &Install) -> Result<Setup, ReadError> {
    let meta = fs::symlink_metadata(&install.settings).map_err(|_| ReadError::Missing)?;
    if !plain_file(&meta) {
        return Err(ReadError::NotAFile);
    }
    if meta.len() > MAX_BYTES {
        return Err(ReadError::TooLarge);
    }
    let file = open(&install.settings, &meta)?;
    let mut bytes = Vec::new();
    file.take(MAX_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| ReadError::Missing)?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err(ReadError::TooLarge);
    }
    let mut setup = parse(install.kind, &install.themes, &bytes)?;
    setup.quick_css &= fs::metadata(install.settings.with_file_name("quickCss.css"))
        .is_ok_and(|css| css.len() > 0);
    Ok(setup)
}

fn open(path: &Path, before: &Metadata) -> Result<File, ReadError> {
    let file = open_plain(path).map_err(|err| match err.kind() {
        ErrorKind::InvalidData => ReadError::NotAFile,
        _ => ReadError::Missing,
    })?;
    let opened = file.metadata().map_err(|_| ReadError::Missing)?;
    if same_file(before, &opened) {
        Ok(file)
    } else {
        Err(ReadError::NotAFile)
    }
}

#[cfg(unix)]
fn same_file(before: &Metadata, opened: &Metadata) -> bool {
    use std::os::unix::fs::MetadataExt;
    before.dev() == opened.dev() && before.ino() == opened.ino()
}

#[cfg(not(unix))]
const fn same_file(_: &Metadata, _: &Metadata) -> bool {
    true
}

pub fn parse(kind: Kind, themes: &Path, bytes: &[u8]) -> Result<Setup, ReadError> {
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    let mut top = match serde_json::from_slice::<Top>(bytes) {
        Ok(Top(top)) => top,
        Err(_)
            if bytes.trim_ascii_start().first() != Some(&b'{')
                && serde_json::from_slice::<IgnoredAny>(bytes).is_ok() =>
        {
            return Err(ReadError::NoPlugins);
        }
        Err(_) => return Err(ReadError::NotJson),
    };
    let Some(Value::Object(raw)) = top.remove("plugins") else {
        return Err(ReadError::NoPlugins);
    };

    let mut withheld = Vec::new();
    let mut plugins = BTreeMap::new();
    for (name, entry) in raw {
        if secret_text(&name) {
            withheld.push(Withheld {
                plugin: Some(HIDDEN.to_owned()),
                key: HIDDEN.to_owned(),
            });
        } else {
            let plugin = plugin(&name, entry, &mut withheld);
            plugins.insert(name, plugin);
        }
    }

    for (name, key, value) in unset(kind) {
        if let Some(plugin) = plugins.get_mut(name).filter(|plugin| plugin.on) {
            plugin.settings.entry(key.to_owned()).or_insert(value);
        }
    }

    top.remove("blockPhoenix");
    let auto_update = top.remove("autoUpdate").and_then(|value| value.as_bool());
    let quick_css = top.remove("useQuickCss").and_then(|value| value.as_bool()) == Some(true);
    let mut themes_on = 0;
    if let Some(names) = top.remove("enabledThemes") {
        for name in strings(&names) {
            if secret_text(name) {
                withhold_core(&mut withheld, "enabledThemes");
            } else if safe_theme_name(name) {
                match emoji_file(themes, name) {
                    Some(set) => {
                        plugins.insert(EMOJI_SET.to_owned(), emoji_plugin(set));
                    }
                    None => themes_on += 1,
                }
            }
        }
    }
    let every_link = top.remove("themeLinks");
    if let Some(links) = top.remove("enabledThemeLinks").or(every_link) {
        for link in strings(&links) {
            if let Some(set) = set_in_link(link) {
                plugins.insert(EMOJI_SET.to_owned(), emoji_plugin(set));
            } else if safe_link(link) {
                themes_on += 1;
            } else {
                withhold_core(&mut withheld, "themeLinks");
            }
        }
    }

    let mut other_core = Vec::new();
    for (name, value) in top {
        if secret_text(&name) {
            withhold_core(&mut withheld, HIDDEN);
        } else if let Some((_, label)) = CORE.iter().find(|(key, _)| *key == name)
            && chosen_core(&value)
        {
            other_core.push(*label);
        }
    }
    other_core.sort_unstable();
    other_core.dedup();

    Ok(Setup {
        kind,
        plugins,
        auto_update,
        other_core,
        themes: themes_on,
        quick_css,
        withheld,
    })
}

fn unset(kind: Kind) -> Vec<(&'static str, &'static str, Value)> {
    let mut unset = vec![("SilentMessageToggle", "persistState", json!("none"))];
    unset.extend(match kind {
        Kind::Vencord | Kind::Vesktop => vec![
            ("NewGuildSettings", "mobilePush", json!(false)),
            ("SilentTyping", "showIcon", json!(false)),
        ],
        Kind::Equicord | Kind::Equibop => vec![
            ("BetterForwards", "dontFollowForwards", json!(false)),
            ("ReadAllNotificationsButton", "compact", json!(false)),
            (
                "ShowMeYourName",
                "friendNameOnlyInDirectMessages",
                json!(false),
            ),
            (
                "ShowMeYourName",
                "includedNames",
                json!("{custom, friend, nick} [{display}] (@{user})"),
            ),
            ("SilentTyping", "chatIconLeftClickAction", json!("channel")),
        ],
    });
    unset
}

fn chosen_core(value: &Value) -> bool {
    match value {
        Value::Bool(on) => *on,
        Value::String(text) => !text.is_empty() && text != "none",
        Value::Object(bars) => bars
            .values()
            .filter_map(Value::as_object)
            .flat_map(Map::values)
            .any(|button| button.get("enabled") == Some(&Value::Bool(false))),
        _ => false,
    }
}

const PLAIN_TEXT_MAX: usize = 40;

#[must_use]
pub fn looks_secret(value: &Value) -> bool {
    secret_value("", "", value, false)
}

fn secret_value(plugin: &str, path: &str, value: &Value, plain: bool) -> bool {
    match value {
        Value::String(text) => secret_text(text) || plain && text.chars().count() > PLAIN_TEXT_MAX,
        Value::Array(items) => items
            .iter()
            .any(|item| secret_value(plugin, path, item, plain)),
        Value::Object(map) => map.iter().any(|(key, value)| {
            secret_text(key) || secret_entry(plugin, &format!("{path}.{key}"), key, value, plain)
        }),
        _ => false,
    }
}

fn secret_entry(plugin: &str, path: &str, key: &str, value: &Value, plain: bool) -> bool {
    let named = secret_key(key);
    let known = is_plain_key(plugin, path) && matches!(value, Value::Bool(_) | Value::Object(_));
    named && !known || secret_value(plugin, path, value, plain || named)
}

fn plugin(name: &str, entry: Value, withheld: &mut Vec<Withheld>) -> Plugin {
    let Value::Object(fields) = entry else {
        return Plugin::default();
    };
    let mut on = false;
    let mut settings = BTreeMap::new();
    for (key, value) in fields {
        let unset = value.is_null() || value == "" && secret_key(&key);
        if key == "isFavorite" || unset {
            continue;
        }
        if key == "enabled" {
            on = value.as_bool() == Some(true);
        } else if secret_text(&key) {
            withheld.push(Withheld {
                plugin: Some(name.to_owned()),
                key: HIDDEN.to_owned(),
            });
        } else if secret_entry(name, &key, &key, &value, false) {
            withheld.push(Withheld {
                plugin: Some(name.to_owned()),
                key,
            });
        } else {
            settings.insert(key, value);
        }
    }
    Plugin { on, settings }
}

fn withhold_core(withheld: &mut Vec<Withheld>, key: &str) {
    let entry = Withheld {
        plugin: None,
        key: key.to_owned(),
    };
    if !withheld.contains(&entry) {
        withheld.push(entry);
    }
}

fn strings(value: &Value) -> impl Iterator<Item = &str> {
    value
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
}

fn safe_theme_name(name: &str) -> bool {
    let stem = name
        .split('.')
        .next()
        .unwrap_or_default()
        .trim_end()
        .to_ascii_lowercase();
    let device = matches!(stem.as_str(), "con" | "prn" | "aux" | "nul")
        || (stem.len() == 4
            && (stem.starts_with("com") || stem.starts_with("lpt"))
            && stem.ends_with(|c: char| c.is_ascii_digit()));
    name.len() > 4
        && name.to_ascii_lowercase().ends_with(".css")
        && !device
        && !name.contains("..")
        && !name.contains(['/', '\\', ':', '\0'])
}

fn emoji_file(themes: &Path, name: &str) -> Option<&'static str> {
    let plain_folder = [Some(themes), themes.parent()].into_iter().all(|dir| {
        dir.and_then(|dir| fs::symlink_metadata(dir).ok())
            .is_some_and(|meta| plain_dir(&meta))
    });
    if !plain_folder {
        return None;
    }
    let path = themes.join(name);
    let meta = fs::symlink_metadata(&path)
        .ok()
        .filter(|meta| plain_file(meta) && meta.len() <= MAX_THEME)?;
    let mut bytes = Vec::new();
    open(&path, &meta)
        .ok()?
        .take(MAX_THEME + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&bytes);
    set_in_css(std::str::from_utf8(bytes).ok()?)
}

fn emoji_plugin(set: &str) -> Plugin {
    Plugin {
        on: true,
        settings: [("set".to_owned(), Value::String(set.to_owned()))].into(),
    }
}

pub fn keyed_link(link: &str) -> bool {
    let Some((_, rest)) = link.split_once("://") else {
        return false;
    };
    let (path, extra) = rest.split_once(['?', '#']).unwrap_or((rest, ""));
    path.split('/').next().unwrap_or_default().contains('@')
        || extra.split(['&', ';', '?', '#']).any(|pair| {
            pair.split_once('=')
                .is_some_and(|(key, value)| secret_key(key) && value.len() >= SHORTEST_KEY)
        })
}

fn safe_link(link: &str) -> bool {
    let link = LINK_MODES
        .iter()
        .find_map(|mode| link.strip_prefix(mode))
        .map_or(link, str::trim_start);
    let Some(rest) = link
        .strip_prefix("https://")
        .or_else(|| link.strip_prefix("http://"))
    else {
        return false;
    };
    let (path, extra) = rest.split_once(['?', '#']).unwrap_or((rest, ""));
    let host = path.split('/').next().unwrap_or_default();
    !host.is_empty()
        && !host.contains('@')
        && !extra.contains('%')
        && !path.split('/').any(secret_text)
        && !extra.split(['&', ';', '?', '#']).any(|pair| {
            let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
            secret_key(key) || secret_text(key) || secret_text(value)
        })
}

const SHORTEST_KEY: usize = 8;

const KEY_NAMES: &[&str] = &[
    "key",
    "auth",
    "refresh",
    "bearer",
    "pat",
    "sig",
    "signature",
];

const KEY_PARTS: &[&str] = &["accesskey", "signingkey", "bearer", "xamz"];

const PREFIXES: &[&str] = &[
    "ghp_",
    "gho_",
    "ghu_",
    "ghs_",
    "ghr_",
    "github_pat_",
    "sk-",
    "xoxa-",
    "xoxb-",
    "xoxp-",
    "xoxr-",
    "xoxs-",
    "AIza",
    "AKIA",
    "glpat-",
];

pub fn secret_key(key: &str) -> bool {
    let folded: String = key
        .chars()
        .filter(|c| !matches!(c, '_' | '-'))
        .flat_map(char::to_lowercase)
        .collect();
    is_secret_key(key)
        || KEY_NAMES.contains(&folded.as_str())
        || KEY_PARTS.iter().any(|part| folded.contains(part))
}

fn secret_text(text: &str) -> bool {
    webhook(text)
        || bearer(text)
        || text
            .split(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.')))
            .any(secret_word)
}

fn webhook(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    lower.contains("hooks.slack.com/services/")
        || lower
            .match_indices("/webhooks/")
            .any(|(at, found)| lower[at + found.len()..].starts_with(|c: char| c.is_ascii_digit()))
}

fn bearer(text: &str) -> bool {
    text.split_whitespace()
        .zip(text.split_whitespace().skip(1))
        .any(|(word, next)| word.eq_ignore_ascii_case("bearer") && next.len() >= 16)
}

fn secret_word(word: &str) -> bool {
    let parts: Vec<&str> = word.split('.').collect();
    if parts
        .windows(3)
        .any(|run| token_part(run[0], 20) && token_part(run[1], 5) && token_part(run[2], 20))
    {
        return true;
    }
    let mut start = 0;
    for part in parts {
        let rest = &word[start..];
        if (part == "mfa" && rest.len() > 40)
            || (part.contains("eyJ") && rest.matches('.').count() >= 2)
            || (rest.len() >= 20 && PREFIXES.iter().any(|prefix| part.starts_with(prefix)))
        {
            return true;
        }
        start += part.len() + 1;
    }
    false
}

fn token_part(part: &str, min: usize) -> bool {
    part.len() >= min
        && part
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
}

struct Top(Map<String, Value>);

impl<'de> Deserialize<'de> for Top {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_map(TopVisitor)
    }
}

struct TopVisitor;

impl<'de> Visitor<'de> for TopVisitor {
    type Value = Top;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("an object")
    }

    fn visit_map<A: MapAccess<'de>>(self, mut access: A) -> Result<Top, A::Error> {
        let mut map = Map::new();
        while let Some(key) = access.next_key::<String>()? {
            if key == "cloud" {
                access.next_value::<IgnoredAny>()?;
            } else {
                let value = access.next_value()?;
                map.insert(key, value);
            }
        }
        Ok(Top(map))
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn reparse_point_swapped_in_after_the_check_is_refused() {
        let root = tempfile::tempdir().unwrap();
        let real = root.path().join("real.json");
        fs::write(&real, br#"{"plugins":{}}"#).unwrap();
        let link = root.path().join("settings.json");
        if std::os::windows::fs::symlink_file(&real, &link).is_err() {
            return;
        }
        let checked = fs::symlink_metadata(&real).unwrap();
        assert!(plain_file(&checked));
        assert!(!plain_file(&fs::symlink_metadata(&link).unwrap()));
        assert_eq!(open(&link, &checked).err(), Some(ReadError::NotAFile));
        assert!(open(&real, &checked).is_ok());
    }
}
