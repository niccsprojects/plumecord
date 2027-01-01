use std::collections::HashSet;
use std::ffi::OsString;
use std::fmt;
use std::fs::{self, File, Metadata, OpenOptions};
use std::io::{self, ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::process;
use std::sync::atomic::{AtomicU64, Ordering};

use phoenix_themes::css::parse_css;
use phoenix_themes::store::valid_theme_file;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};

use crate::accounts::{EACH, rescue};
use crate::builtin::{BUILT_IN, built_in};
use crate::compile::{COMPILER, compile, header};
use crate::link::{Refused, allowed, github_page};
use crate::text::{capped, shown};
use crate::theme::{
    FORMAT, FormatError, MAX_FILE, MAX_TEXT, Theme, fits, merge, parse, write, write_shared,
};
use crate::wallpaper::{ImageError, Kind};

pub const DIR: &str = "plumecord-themes";
pub const WALLPAPERS: &str = "wallpapers";
pub const CACHE: &str = "cache";
pub const SHARED: &str = "shared";
pub const OLD: &str = "themes-old";
pub const ACTIVE: &str = "plumecord-active.theme.css";
pub const LOOK: &str = "look.toml";
pub const STATE: &str = "state.json";
pub const MIGRATED: &str = ".migrated-5b";
pub const MAX_IMAGE: usize = 12 << 20;
const IMAGE_EXTENSIONS: [&str; 4] = ["png", "jpg", "gif", "webp"];
const LOCAL: &str = "local";
const VIDEO: &str = "video";
const MAX_PATH: usize = 32 << 10;

const EXT: &str = ".theme.toml";
const TOML: &str = ".toml";
const HELD: &str = "config-";
const BACKUPS: &str = "import-backups";
const NOTED: &str = "before.json";
const BROKEN_LOOK: &str = "look-broken";
const BROKEN_STATE: (&str, &str) = ("state-broken", ".json");
const ODD_NAME: &str = "Its file name may only have small letters, numbers and single dashes";
const OLD_EXT: &str = ".theme.css";
const OURS: &str = "plumecord-";
const SOURCES: &str = "theme-sources.json";
const BUILT_IN_PREFIX: &str = "builtin/";
const MINE_PREFIX: &str = "mine/";
const MAX_SLUG: usize = 48;
const MAX_NAME: usize = 64;
const MAX_SUFFIX: usize = 999;
const MAX_LISTED: usize = 500;
const MAX_STATE: usize = 64 << 10;
const MAX_OLD: usize = 1 << 20;
const MINE: &str = " (mine)";
const COPY: &str = " copy";

static NEXT: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dirs {
    pub home: PathBuf,
    pub themes: PathBuf,
}

impl Dirs {
    pub(crate) fn store(&self) -> PathBuf {
        self.home.join(DIR)
    }

    pub(crate) fn mine(&self, slug: &str) -> PathBuf {
        self.store().join(format!("{slug}{EXT}"))
    }

    fn wallpapers(&self) -> PathBuf {
        self.store().join(WALLPAPERS)
    }

    #[must_use]
    pub fn cache(&self) -> PathBuf {
        self.store().join(CACHE)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Id {
    BuiltIn(&'static str),
    Mine(String),
}

impl Id {
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        if let Some(slug) = text.strip_prefix(BUILT_IN_PREFIX) {
            return BUILT_IN
                .iter()
                .find(|built_in| built_in.slug == slug)
                .map(|built_in| Self::BuiltIn(built_in.slug));
        }
        text.strip_prefix(MINE_PREFIX)
            .filter(|slug| mine_slug(slug))
            .map(|slug| Self::Mine(slug.to_owned()))
    }
}

impl fmt::Display for Id {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BuiltIn(slug) => write!(f, "{BUILT_IN_PREFIX}{slug}"),
            Self::Mine(slug) => write!(f, "{MINE_PREFIX}{slug}"),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct State {
    pub theme: Option<Id>,
    pub advanced: bool,
    pub song: bool,
    pub each: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Listed {
    pub id: Id,
    pub theme: Theme,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OldTheme {
    pub file: String,
    pub name: String,
    pub from_vencord: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Broken {
    pub file: String,
    pub why: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Added {
    pub slug: String,
    pub name: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Migrated {
    pub moved: usize,
    pub active_was_old: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum StoreError {
    #[error("{0}")]
    Format(FormatError),
    #[error("Theme links start with https://")]
    NotHttps,
    #[error("Plumecord does not download from this computer or your local network")]
    Local,
    #[error("This link can't be used")]
    Malformed,
    #[error("This is a GitHub page. Open the file there, press Raw and use that link")]
    GitHubPage,
    #[error("Couldn't download the theme from {host}")]
    Download { host: String },
    #[error("Vencord and BetterDiscord themes don't work here. Pick or make a Plumecord theme")]
    Vencord,
    #[error("The wallpaper is not a PNG, JPEG, GIF or WebP image")]
    ImageType,
    #[error("The wallpaper is larger than 12 MB")]
    ImageTooLarge,
    #[error("The path to this video can't be saved")]
    VideoPath,
    #[error("Built-in themes can't be changed. Edit a copy instead")]
    BuiltIn,
    #[error("This theme is gone from Plumecord's themes folder")]
    Missing,
    #[error("Couldn't save the theme")]
    Save,
    #[error("The file is there but can't be opened")]
    Unreadable,
    #[error("This theme is too large to save. Remove some of its unknown entries")]
    TooLarge,
    #[error("Plumecord is still busy with another theme")]
    Busy,
}

impl From<FormatError> for StoreError {
    fn from(error: FormatError) -> Self {
        match error {
            FormatError::Vencord => Self::Vencord,
            error => Self::Format(error),
        }
    }
}

pub type Installed<'a> = &'a dyn Fn(&str) -> Option<String>;

#[must_use]
pub fn state(dirs: &Dirs) -> State {
    let raw: Map<String, Value> = read_plain(&dirs.store().join(STATE), MAX_STATE)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default();
    State {
        theme: raw.get("theme").and_then(Value::as_str).and_then(Id::parse),
        advanced: raw.get("advanced").and_then(Value::as_bool) == Some(true),
        song: raw.get("song").and_then(Value::as_bool) == Some(true),
        each: raw.get(EACH).and_then(Value::as_bool) == Some(true),
    }
}

pub fn set_advanced(on: bool, dirs: &Dirs) -> Result<(), StoreError> {
    let mut raw = raw_state(dirs)?;
    raw.insert("advanced".to_owned(), Value::Bool(on));
    save_state(&raw, dirs)
}

pub fn set_song(on: bool, dirs: &Dirs) -> Result<(), StoreError> {
    let mut raw = raw_state(dirs)?;
    raw.insert("song".to_owned(), Value::Bool(on));
    save_state(&raw, dirs)
}

pub fn list(dirs: &Dirs) -> Result<Vec<Listed>, StoreError> {
    let mut out: Vec<Listed> = BUILT_IN
        .iter()
        .filter_map(|entry| {
            built_in(entry.slug).map(|theme| Listed {
                id: Id::BuiltIn(entry.slug),
                theme,
            })
        })
        .collect();
    let mut mine: Vec<Listed> = mine_slugs(dirs)?
        .into_iter()
        .filter_map(|slug| {
            let id = Id::Mine(slug);
            load(&id, dirs).ok().map(|theme| Listed { id, theme })
        })
        .collect();
    mine.sort_by_cached_key(|listed| (listed.theme.name.to_lowercase(), listed.id.to_string()));
    out.extend(mine);
    Ok(out)
}

#[must_use]
pub fn old(dirs: &Dirs) -> Vec<OldTheme> {
    let folder = dirs.home.join(OLD);
    let sources: HashSet<String> = read_plain(&folder.join(SOURCES), MAX_FILE)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
        .and_then(|value| {
            value
                .get("themes")
                .and_then(Value::as_object)
                .map(|themes| themes.keys().cloned().collect())
        })
        .unwrap_or_default();
    let mut files = names(&folder).unwrap_or_default();
    files.retain(|file| old_file(file));
    files.sort();
    files.truncate(MAX_LISTED);
    files
        .into_iter()
        .map(|file| {
            let stem = &file[..file.len() - OLD_EXT.len()];
            let name = read_plain(&folder.join(&file), MAX_OLD)
                .ok()
                .map(|bytes| shown(&parse_css(&String::from_utf8_lossy(&bytes)).meta.name))
                .filter(|name| !name.is_empty())
                .unwrap_or_else(|| shown(stem));
            OldTheme {
                from_vencord: sources.contains(&file),
                name,
                file,
            }
        })
        .collect()
}

pub fn look(dirs: &Dirs) -> Result<Theme, StoreError> {
    match read_plain(&dirs.store().join(LOOK), MAX_TEXT) {
        Ok(bytes) => Ok(parse(&bytes)?),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(Theme::default()),
        Err(error) if error.kind() == ErrorKind::FileTooLarge => Err(FormatError::TooLarge.into()),
        Err(_) => Err(StoreError::Unreadable),
    }
}

fn replaceable_look(dirs: &Dirs) -> Result<Option<String>, StoreError> {
    match look(dirs) {
        Ok(look) => Ok(image_of(&look)),
        Err(StoreError::Unreadable) => Err(StoreError::Unreadable),
        Err(_) => set_aside(&dirs.store().join(LOOK), BROKEN_LOOK, dirs).map(|()| None),
    }
}

pub(crate) fn set_aside(from: &Path, stem: &str, dirs: &Dirs) -> Result<(), StoreError> {
    if is_gone(from) {
        return Ok(());
    }
    fs::rename(from, free_file(&dirs.store(), stem, TOML)?).map_err(|_| StoreError::Save)
}

fn free_file(folder: &Path, stem: &str, ext: &str) -> Result<PathBuf, StoreError> {
    (1..=MAX_SUFFIX)
        .map(|n| folder.join(numbered(stem, n) + ext))
        .find(|path| is_gone(path))
        .ok_or(StoreError::Save)
}

fn numbered(stem: &str, n: usize) -> String {
    if n == 1 {
        stem.to_owned()
    } else {
        format!("{stem}-{n}")
    }
}

#[must_use]
pub fn broken(dirs: &Dirs) -> Vec<Broken> {
    let mut files = names(&dirs.store()).unwrap_or_default();
    files.retain(|name| name.ends_with(EXT));
    files.sort();
    files.truncate(MAX_LISTED);
    let themes = files.into_iter().filter_map(|file| {
        let slug = file.strip_suffix(EXT)?;
        let why = if mine_slug(slug) {
            load(&Id::Mine(slug.to_owned()), dirs).err()?.to_string()
        } else {
            ODD_NAME.to_owned()
        };
        Some(Broken { file, why })
    });
    let look = look(dirs).err().map(|error| Broken {
        file: LOOK.to_owned(),
        why: error.to_string(),
    });
    themes.chain(look).collect()
}

pub fn set_look(look: &Theme, dirs: &Dirs, installed: Installed) -> Result<(), StoreError> {
    let mut look = look.clone();
    let taken = intake(&mut look, dirs)?;
    let store = folder(&dirs.store())?;
    let text = rendered(&look, taken, dirs)?;
    let before = replaceable_look(dirs)?;
    write_atomic(&store.join(LOOK), text.as_bytes()).map_err(|_| StoreError::Save)?;
    if before != image_of(&look) {
        release(before.as_deref(), dirs);
    }
    compile_active(dirs, installed)
}

pub fn select(id: Option<&Id>, dirs: &Dirs, installed: Installed) -> Result<(), StoreError> {
    if let Some(id) = id {
        load(id, dirs)?;
    }
    if matches!(look(dirs), Err(StoreError::Unreadable)) {
        return Err(StoreError::Unreadable);
    }
    let mut raw = raw_state(dirs)?;
    let before = raw.get("theme").and_then(Value::as_str).map(str::to_owned);
    let after = id.map(Id::to_string);
    let moved = before != after;
    match after {
        Some(after) => raw.insert("theme".to_owned(), Value::String(after)),
        None => raw.remove("theme"),
    };
    save_state(&raw, dirs)?;
    if moved {
        drop_look(dirs)?;
    }
    compile_active(dirs, installed)
}

#[must_use]
pub fn current(dirs: &Dirs) -> Option<Theme> {
    let theme = load(&state(dirs).theme?, dirs).ok()?;
    Some(merge(&theme, &look(dirs).unwrap_or_default()))
}

pub fn compile_active(dirs: &Dirs, installed: Installed) -> Result<(), StoreError> {
    let Some(theme) = current(dirs) else {
        return Ok(());
    };
    let css = compile(&theme, &fingerprint(&theme), installed);
    let themes = folder(&dirs.themes)?;
    write_atomic(&themes.join(ACTIVE), css.as_bytes()).map_err(|_| StoreError::Save)
}

#[must_use]
pub fn stale(dirs: &Dirs) -> bool {
    let Some(theme) = current(dirs) else {
        return false;
    };
    let compiled = read_plain(&dirs.themes.join(ACTIVE), MAX_FILE)
        .ok()
        .and_then(|bytes| header(&String::from_utf8_lossy(&bytes)));
    compiled != Some((FORMAT, COMPILER, fingerprint(&theme)))
}

pub fn save(theme: &Theme, slug: Option<&str>, dirs: &Dirs) -> Result<String, StoreError> {
    if let Some(slug) = slug {
        if is_built_in(slug) {
            return Err(StoreError::BuiltIn);
        }
        if !mine_slug(slug) {
            return Err(StoreError::Missing);
        }
    }
    let mut theme = theme.clone();
    let taken = intake(&mut theme, dirs)?;
    let text = rendered(&theme, taken, dirs)?;
    let store = folder(&dirs.store())?;
    let (slug, before) = match slug {
        Some(slug) => {
            if is_gone(&dirs.mine(slug)) {
                return Err(StoreError::Missing);
            }
            let before = load(&Id::Mine(slug.to_owned()), dirs).ok();
            (slug.to_owned(), before.as_ref().and_then(image_of))
        }
        None => (free_slug(&theme.name, dirs)?, None),
    };
    write_atomic(&store.join(format!("{slug}{EXT}")), text.as_bytes())
        .map_err(|_| StoreError::Save)?;
    if before != image_of(&theme) {
        release(before.as_deref(), dirs);
    }
    Ok(slug)
}

pub fn bake(dirs: &Dirs, installed: Installed) -> Result<String, StoreError> {
    let id = state(dirs).theme.ok_or(StoreError::Missing)?;
    let slug = save_over(&id, &look(dirs)?, dirs)?;
    select(Some(&Id::Mine(slug.clone())), dirs, installed)?;
    Ok(slug)
}

fn save_over(id: &Id, look: &Theme, dirs: &Dirs) -> Result<String, StoreError> {
    let theme = load(id, dirs)?;
    let mut baked = merge(&theme, look);
    baked.name = format!("{}{MINE}", capped(&theme.name, MAX_NAME - MINE.len()));
    save(&baked, None, dirs)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Safe {
    Nothing,
    Theme(String),
    Aside,
}

pub(crate) fn make_safe(
    theme: Option<&str>,
    from: &Path,
    stem: &str,
    dirs: &Dirs,
) -> Result<Safe, StoreError> {
    if is_gone(from) {
        return Ok(Safe::Nothing);
    }
    let saved = read_look(from).and_then(|text| {
        let look = parse(text.as_bytes())?;
        if look.wallpaper.is_none() && plain(&look) {
            return Ok(Safe::Nothing);
        }
        let id = theme.and_then(Id::parse).ok_or(StoreError::Missing)?;
        save_over(&id, &look, dirs).map(Safe::Theme)
    });
    match saved {
        Err(StoreError::Unreadable) if open_plain(from).is_err() => Err(StoreError::Unreadable),
        Err(StoreError::Save) => Err(StoreError::Save),
        Err(_) => set_aside(from, stem, dirs).map(|()| Safe::Aside),
        safe => safe,
    }
}

pub fn add_bytes(bytes: &[u8], dirs: &Dirs) -> Result<Added, StoreError> {
    let theme = parse(bytes)?;
    let slug = save(&theme, None, dirs)?;
    Ok(Added {
        slug,
        name: theme.name,
    })
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Carried {
    pub own: Vec<String>,
    pub chosen: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Brought {
    pub added: usize,
    pub chosen: Option<Id>,
}

fn without_picture(theme: &Theme) -> Option<String> {
    let theme = Theme {
        wallpaper: None,
        ..theme.clone()
    };
    Some(write_shared(&theme, None)).filter(|text| fits(text.as_bytes()))
}

fn plain(look: &Theme) -> bool {
    let look = Theme {
        name: String::new(),
        author: None,
        description: None,
        wallpaper: None,
        ..look.clone()
    };
    look == Theme::default()
}

fn own(dirs: &Dirs) -> Vec<(Id, String)> {
    list(dirs)
        .unwrap_or_default()
        .into_iter()
        .filter(|listed| matches!(listed.id, Id::Mine(_)))
        .filter_map(|listed| Some((listed.id, without_picture(&listed.theme)?)))
        .collect()
}

#[must_use]
pub fn carried(dirs: &Dirs) -> Carried {
    let chosen = state(dirs).theme.and_then(|id| {
        let look = look(dirs).unwrap_or_default();
        if plain(&look) {
            return match id {
                Id::BuiltIn(_) => Some(id.to_string()),
                Id::Mine(_) => without_picture(&load(&id, dirs).ok()?),
            };
        }
        let mut merged = current(dirs)?;
        if matches!(id, Id::BuiltIn(_)) || !merged.name.ends_with(MINE) {
            merged.name = format!("{}{MINE}", capped(&merged.name, MAX_NAME - MINE.len()));
        }
        without_picture(&merged)
    });
    Carried {
        own: own(dirs).into_iter().map(|(_, text)| text).collect(),
        chosen,
    }
}

#[must_use]
pub fn unchanged(dirs: &Dirs) -> bool {
    is_gone(&dirs.store().join(LOOK))
}

#[must_use]
pub fn missing(carried: &Carried, dirs: &Dirs) -> Vec<String> {
    let held = own(dirs);
    carried
        .own
        .iter()
        .take(MAX_LISTED)
        .filter(|text| !held.iter().any(|(_, have)| have == *text))
        .filter_map(|text| Some(shown(&parse(text.as_bytes()).ok()?.name)))
        .collect()
}

pub fn bring(carried: &Carried, choose: bool, dirs: &Dirs, installed: Installed) -> Brought {
    let mut held = own(dirs);
    let mut added = 0;
    let mut place = |text: &str| {
        if let Some((id, _)) = held.iter().find(|(_, have)| have == text) {
            return Some(id.clone());
        }
        let id = Id::Mine(add_bytes(text.as_bytes(), dirs).ok()?.slug);
        held.push((id.clone(), text.to_owned()));
        added += 1;
        Some(id)
    };
    for text in carried.own.iter().take(MAX_LISTED) {
        place(text);
    }
    let chosen = carried
        .chosen
        .as_deref()
        .filter(|_| choose)
        .and_then(|chosen| match Id::parse(chosen) {
            Some(id @ Id::BuiltIn(_)) => Some(id),
            _ => place(chosen),
        })
        .filter(|id| select(Some(id), dirs, installed).is_ok());
    Brought { added, chosen }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Worn {
    pub theme: Option<String>,
    pub look: Option<String>,
}

pub(crate) fn read_look(path: &Path) -> Result<String, StoreError> {
    read_plain(path, MAX_TEXT)
        .ok()
        .and_then(|bytes| String::from_utf8(bytes).ok())
        .ok_or(StoreError::Unreadable)
}

pub(crate) fn held(stem: &str, dirs: &Dirs) -> PathBuf {
    dirs.store().join(format!("{stem}{TOML}"))
}

pub(crate) fn live_look(dirs: &Dirs) -> Result<Option<String>, StoreError> {
    let path = dirs.store().join(LOOK);
    if is_gone(&path) {
        return Ok(None);
    }
    read_look(&path).map(Some)
}

pub(crate) fn sound_look(dirs: &Dirs) -> Result<Option<String>, StoreError> {
    replaceable_look(dirs)?;
    live_look(dirs)
}

pub fn worn(dirs: &Dirs) -> Result<Worn, StoreError> {
    Ok(Worn {
        theme: state(dirs).theme.map(|id| id.to_string()),
        look: live_look(dirs)?,
    })
}

pub fn wear(worn: &Worn, dirs: &Dirs, installed: Installed) -> Result<(), StoreError> {
    let id = match worn.theme.as_deref() {
        Some(theme) => Some(Id::parse(theme).ok_or(StoreError::Missing)?),
        None => None,
    };
    if let Some(look) = &worn.look {
        parse(look.as_bytes())?;
    }
    select(id.as_ref(), dirs, installed)?;
    match &worn.look {
        Some(look) => {
            let store = folder(&dirs.store())?;
            write_atomic(&store.join(LOOK), look.as_bytes()).map_err(|_| StoreError::Save)?;
        }
        None => drop_look(dirs)?,
    }
    compile_active(dirs, installed)
}

pub fn hold(config: &str, look: Option<&str>, dirs: &Dirs) -> Result<(), StoreError> {
    hold_as(&format!("{HELD}{config}"), look, dirs)
}

pub(crate) fn hold_as(stem: &str, look: Option<&str>, dirs: &Dirs) -> Result<(), StoreError> {
    let path = held(stem, dirs);
    let before = read_plain(&path, MAX_TEXT)
        .ok()
        .and_then(|bytes| image_of(&parse(&bytes).ok()?));
    if let Some(look) = look {
        folder(&dirs.store())?;
        write_atomic(&path, look.as_bytes()).map_err(|_| StoreError::Save)?;
    } else {
        match fs::remove_file(&path) {
            Err(error) if error.kind() != ErrorKind::NotFound => return Err(StoreError::Save),
            _ => {}
        }
    }
    release(before.as_deref(), dirs);
    Ok(())
}

#[must_use]
pub fn name_of(chosen: &str) -> Option<String> {
    let theme = match Id::parse(chosen) {
        Some(Id::BuiltIn(slug)) => built_in(slug),
        _ => parse(chosen.as_bytes()).ok(),
    };
    theme.map(|theme| shown(&theme.name))
}

pub fn add_file(path: &Path, dirs: &Dirs) -> Result<Added, StoreError> {
    let name = path
        .file_name()
        .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
    if ends_with(&name, ".css") {
        return Err(StoreError::Vencord);
    }
    let bytes = read_plain(path, MAX_FILE).map_err(|error| {
        if error.kind() == ErrorKind::FileTooLarge {
            FormatError::TooLarge
        } else {
            FormatError::NotText
        }
    })?;
    add_bytes(&bytes, dirs)
}

pub fn add_link(
    url: &str,
    dirs: &Dirs,
    fetch: &mut dyn FnMut(&str) -> Result<Vec<u8>, String>,
) -> Result<Added, StoreError> {
    let url = url.trim();
    let url = url.split('#').next().unwrap_or_default();
    let path = url.split('?').next().unwrap_or_default();
    if ends_with(path, ".css") {
        return Err(StoreError::Vencord);
    }
    if github_page(url) {
        return Err(StoreError::GitHubPage);
    }
    let host = allowed(url).map_err(|refused| match refused {
        Refused::Local => StoreError::Local,
        Refused::Malformed => StoreError::Malformed,
        Refused::NotHttps => StoreError::NotHttps,
    })?;
    let bytes = fetch(url).map_err(|_| StoreError::Download { host })?;
    add_bytes(&bytes, dirs)
}

pub fn keep_image(bytes: &[u8], dirs: &Dirs) -> Result<String, StoreError> {
    if bytes.len() > MAX_IMAGE {
        return Err(StoreError::ImageTooLarge);
    }
    let ext = match crate::wallpaper::sniff(bytes) {
        Some(Kind::Png) => "png",
        Some(Kind::Jpeg) => "jpg",
        Some(Kind::Gif) => "gif",
        Some(Kind::Webp) => "webp",
        None => return Err(StoreError::ImageType),
    };
    crate::wallpaper::dimensions(bytes).map_err(|error| match error {
        ImageError::TooLarge | ImageError::TooWide => StoreError::ImageTooLarge,
        _ => StoreError::ImageType,
    })?;
    let sha = hex(&Sha256::digest(bytes));
    let wallpapers = folder(&dirs.store()).and_then(|_| folder(&dirs.wallpapers()))?;
    let path = wallpapers.join(format!("{sha}.{ext}"));
    if read_plain(&path, MAX_IMAGE).is_ok_and(|held| held == bytes) {
        return Ok(sha);
    }
    write_atomic(&path, bytes).map_err(|_| StoreError::Save)?;
    Ok(sha)
}

pub fn keep_local_image(bytes: &[u8], dirs: &Dirs) -> Result<String, StoreError> {
    let sha = keep_image(bytes, dirs)?;
    write_atomic(&dirs.wallpapers().join(format!("{sha}.{LOCAL}")), &[])
        .map_err(|_| StoreError::Save)?;
    Ok(sha)
}

pub fn keep_video(still: &[u8], video: &Path, dirs: &Dirs) -> Result<String, StoreError> {
    let path = video.to_str().ok_or(StoreError::VideoPath)?;
    if !video.is_absolute() || path.len() > MAX_PATH {
        return Err(StoreError::VideoPath);
    }
    let sha = keep_local_image(still, dirs)?;
    write_atomic(
        &dirs.wallpapers().join(format!("{sha}.{VIDEO}")),
        path.as_bytes(),
    )
    .map_err(|_| StoreError::Save)?;
    Ok(sha)
}

#[must_use]
pub fn video_of(sha: &str, dirs: &Dirs) -> Option<PathBuf> {
    if !is_sha(sha) {
        return None;
    }
    let bytes = read_plain(&dirs.wallpapers().join(format!("{sha}.{VIDEO}")), MAX_PATH).ok()?;
    let path = PathBuf::from(String::from_utf8(bytes).ok()?);
    path.is_absolute().then_some(path)
}

#[must_use]
pub fn shareable(sha: &str, dirs: &Dirs) -> bool {
    is_sha(sha) && fs::symlink_metadata(dirs.wallpapers().join(format!("{sha}.{LOCAL}"))).is_err()
}

#[must_use]
pub fn image_path(sha: &str, dirs: &Dirs) -> Option<PathBuf> {
    if !is_sha(sha) {
        return None;
    }
    IMAGE_EXTENSIONS
        .iter()
        .map(|ext| dirs.wallpapers().join(format!("{sha}.{ext}")))
        .find(|path| fs::symlink_metadata(path).is_ok_and(|meta| plain_file(&meta)))
}

pub fn export(id: &Id, dirs: &Dirs, with_wallpaper: bool) -> Result<String, StoreError> {
    let mut theme = load(id, dirs)?;
    let image = image_of(&theme)
        .filter(|sha| with_wallpaper && shareable(sha, dirs))
        .and_then(|sha| image_path(&sha, dirs))
        .and_then(|path| read_plain(&path, MAX_IMAGE).ok());
    if image.is_none() {
        theme.wallpaper = None;
    }
    let text = write_shared(&theme, image.as_deref());
    if fits(text.as_bytes()) {
        Ok(text)
    } else {
        Err(StoreError::TooLarge)
    }
}

pub fn export_file(id: &Id, dirs: &Dirs, with_wallpaper: bool) -> Result<PathBuf, StoreError> {
    let text = export(id, dirs, with_wallpaper)?;
    let slug = match id {
        Id::BuiltIn(slug) => slug,
        Id::Mine(slug) => slug.as_str(),
    };
    let shared = folder(&dirs.store()).and_then(|store| folder(&store.join(SHARED)))?;
    let same = (1..=MAX_SUFFIX)
        .map(|n| shared.join(numbered(slug, n) + EXT))
        .take_while(|path| !is_gone(path))
        .find(|path| read_plain(path, MAX_FILE).is_ok_and(|held| held == text.as_bytes()));
    if let Some(path) = same {
        return Ok(path);
    }
    let path = free_file(&shared, slug, EXT)?;
    write_atomic(&path, text.as_bytes()).map_err(|_| StoreError::Save)?;
    Ok(path)
}

fn rendered(theme: &Theme, taken: bool, dirs: &Dirs) -> Result<String, StoreError> {
    let text = write(theme);
    if text.len() > MAX_TEXT {
        if taken {
            release(image_of(theme).as_deref(), dirs);
        }
        return Err(StoreError::TooLarge);
    }
    Ok(text)
}

pub fn duplicate(id: &Id, dirs: &Dirs) -> Result<String, StoreError> {
    let mut theme = load(id, dirs)?;
    theme.name = format!("{}{COPY}", capped(&theme.name, MAX_NAME - COPY.len()));
    save(&theme, None, dirs)
}

pub fn delete(slug: &str, dirs: &Dirs) -> Result<(), StoreError> {
    if is_built_in(slug) {
        return Err(StoreError::BuiltIn);
    }
    if !mine_slug(slug) {
        return Err(StoreError::Missing);
    }
    let path = dirs.mine(slug);
    if is_gone(&path) {
        return Err(StoreError::Missing);
    }
    let image = load(&Id::Mine(slug.to_owned()), dirs)
        .ok()
        .and_then(|theme| image_of(&theme));
    let mut raw = raw_state(dirs)?;
    let id = Id::Mine(slug.to_owned()).to_string();
    let selected = raw.get("theme").and_then(Value::as_str) == Some(id.as_str());
    if selected && matches!(look(dirs), Err(StoreError::Unreadable)) {
        return Err(StoreError::Unreadable);
    }
    rescue(&id, &mut raw, dirs)?;
    fs::remove_file(&path).map_err(|error| match error.kind() {
        ErrorKind::NotFound => StoreError::Missing,
        _ => StoreError::Save,
    })?;
    if selected {
        drop_look(dirs)?;
        raw.remove("theme");
        save_state(&raw, dirs)?;
    }
    release(image.as_deref(), dirs);
    Ok(())
}

pub fn delete_old(file: &str, dirs: &Dirs) -> Result<(), StoreError> {
    if !old_file(file) {
        return Err(StoreError::Missing);
    }
    let path = dirs.home.join(OLD).join(file);
    match fs::symlink_metadata(&path) {
        Ok(meta) if meta.is_file() || meta.is_symlink() => {
            fs::remove_file(&path).map_err(|_| StoreError::Save)
        }
        _ => Err(StoreError::Missing),
    }
}

#[must_use]
pub fn migrate(dirs: &Dirs, active: Option<&str>) -> Migrated {
    let store = dirs.store();
    if fs::symlink_metadata(store.join(MIGRATED)).is_ok() {
        return Migrated::default();
    }
    let Ok(old) = folder(&dirs.home.join(OLD)) else {
        return Migrated::default();
    };
    let mut moved = Vec::new();
    let mut complete = true;
    let listed = match fs::symlink_metadata(&dirs.themes) {
        Ok(meta) if plain_dir(&meta) => names(&dirs.themes),
        Ok(_) => Err(ErrorKind::InvalidData.into()),
        Err(error) => Err(error),
    };
    let candidates = match listed {
        Ok(names) => names,
        Err(error) => {
            complete = error.kind() == ErrorKind::NotFound;
            Vec::new()
        }
    };
    let candidates = candidates
        .into_iter()
        .filter(|name| old_candidate(name))
        .map(|name| (dirs.themes.join(&name), name))
        .chain([(dirs.home.join(SOURCES), SOURCES.to_owned())]);
    for (path, name) in candidates {
        match fs::symlink_metadata(&path) {
            Ok(meta) if meta.is_file() || meta.is_symlink() => {}
            Err(error) if error.kind() == ErrorKind::NotFound => continue,
            _ => {
                complete = false;
                continue;
            }
        }
        if move_into(&path, &old, &name).is_ok() {
            moved.push(name);
        } else {
            complete = false;
        }
    }
    if complete {
        let _ = folder(&store).and_then(|store| {
            write_atomic(&store.join(MIGRATED), b"").map_err(|_| StoreError::Save)
        });
    }
    let active_was_old = active.is_some_and(|active| {
        old_candidate(active)
            && (moved.iter().any(|name| name == active)
                || (is_gone(&dirs.themes.join(active)) && !is_gone(&old.join(active))))
    });
    Migrated {
        moved: moved.len(),
        active_was_old,
    }
}

pub fn open_plain(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
    }
    let file = options.open(path)?;
    if plain_file(&file.metadata()?) {
        Ok(file)
    } else {
        Err(ErrorKind::InvalidData.into())
    }
}

#[cfg(windows)]
const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;

#[cfg(windows)]
const UNSAFE_ATTRIBUTES: u32 = 0x0400 | 0x1000 | 0x0004_0000 | 0x0040_0000;

#[cfg(windows)]
const IN_CLOUD: u32 = 0x1000 | 0x0004_0000 | 0x0040_0000;

#[cfg(windows)]
#[must_use]
pub fn in_cloud(path: &Path) -> bool {
    use std::os::windows::fs::MetadataExt;
    fs::symlink_metadata(path)
        .is_ok_and(|meta| meta.is_file() && meta.file_attributes() & IN_CLOUD != 0)
}

#[cfg(not(windows))]
#[must_use]
pub const fn in_cloud(_: &Path) -> bool {
    false
}

#[cfg(windows)]
#[must_use]
pub fn plain_dir(meta: &Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    meta.is_dir() && meta.file_attributes() & UNSAFE_ATTRIBUTES == 0
}

#[cfg(not(windows))]
#[must_use]
pub fn plain_dir(meta: &Metadata) -> bool {
    meta.is_dir()
}

#[cfg(windows)]
#[must_use]
pub fn plain_file(meta: &Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    meta.file_type().is_file() && meta.file_attributes() & UNSAFE_ATTRIBUTES == 0
}

#[cfg(not(windows))]
#[must_use]
pub fn plain_file(meta: &Metadata) -> bool {
    meta.file_type().is_file()
}

pub fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let name = path
        .file_name()
        .ok_or_else(|| io::Error::from(ErrorKind::InvalidInput))?;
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
        let _ = fs::remove_file(&temp);
    }
    written?;
    sync_dir(path.parent())
}

#[cfg(unix)]
pub fn sync_dir(dir: Option<&Path>) -> io::Result<()> {
    match dir.filter(|dir| !dir.as_os_str().is_empty()) {
        Some(dir) => fs::File::open(dir)?.sync_all(),
        None => Ok(()),
    }
}

#[cfg(not(unix))]
#[allow(clippy::unnecessary_wraps)]
pub const fn sync_dir(_: Option<&Path>) -> io::Result<()> {
    Ok(())
}

pub(crate) fn read_plain(path: &Path, cap: usize) -> io::Result<Vec<u8>> {
    let meta = fs::symlink_metadata(path)?;
    if !plain_file(&meta) {
        return Err(ErrorKind::InvalidData.into());
    }
    if meta.len() > cap as u64 {
        return Err(ErrorKind::FileTooLarge.into());
    }
    let mut bytes = Vec::new();
    open_plain(path)?
        .take(cap as u64 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > cap {
        return Err(ErrorKind::FileTooLarge.into());
    }
    Ok(bytes)
}

pub(crate) fn folder(path: &Path) -> Result<PathBuf, StoreError> {
    fs::create_dir_all(path).map_err(|_| StoreError::Save)?;
    fs::symlink_metadata(path)
        .ok()
        .filter(plain_dir)
        .map(|_| path.to_path_buf())
        .ok_or(StoreError::Save)
}

fn names(dir: &Path) -> io::Result<Vec<String>> {
    Ok(fs::read_dir(dir)?
        .flatten()
        .filter_map(|entry| entry.file_name().into_string().ok())
        .collect())
}

pub fn each_on(dirs: &Dirs) -> Result<bool, StoreError> {
    match read_plain(&dirs.store().join(STATE), MAX_STATE) {
        Ok(_) => Ok(state(dirs).each),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(false),
        Err(error) if error.kind() == ErrorKind::FileTooLarge => Ok(false),
        Err(_) => Err(StoreError::Unreadable),
    }
}

pub(crate) fn raw_state(dirs: &Dirs) -> Result<Map<String, Value>, StoreError> {
    let store = dirs.store();
    let path = store.join(STATE);
    match read_plain(&path, MAX_STATE) {
        Ok(bytes) => {
            if let Ok(raw) = serde_json::from_slice(&bytes) {
                return Ok(raw);
            }
        }
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Map::new()),
        Err(error) if error.kind() == ErrorKind::FileTooLarge => {}
        Err(_) => return Err(StoreError::Save),
    }
    let (stem, ext) = BROKEN_STATE;
    fs::rename(path, free_file(&store, stem, ext)?).map_err(|_| StoreError::Save)?;
    Ok(Map::new())
}

pub(crate) fn save_state(raw: &Map<String, Value>, dirs: &Dirs) -> Result<(), StoreError> {
    let bytes = serde_json::to_vec_pretty(raw).map_err(|_| StoreError::Save)?;
    let store = folder(&dirs.store())?;
    write_atomic(&store.join(STATE), &bytes).map_err(|_| StoreError::Save)
}

fn drop_look(dirs: &Dirs) -> Result<(), StoreError> {
    let before = replaceable_look(dirs)?;
    match fs::remove_file(dirs.store().join(LOOK)) {
        Ok(()) => {}
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(()),
        Err(_) => return Err(StoreError::Save),
    }
    release(before.as_deref(), dirs);
    Ok(())
}

fn load(id: &Id, dirs: &Dirs) -> Result<Theme, StoreError> {
    match id {
        Id::BuiltIn(slug) => built_in(slug).ok_or(StoreError::Missing),
        Id::Mine(slug) => {
            if !mine_slug(slug) {
                return Err(StoreError::Missing);
            }
            let bytes = read_plain(&dirs.mine(slug), MAX_FILE).map_err(|_| StoreError::Missing)?;
            Ok(parse(&bytes)?)
        }
    }
}

fn mine_slugs(dirs: &Dirs) -> Result<Vec<String>, StoreError> {
    let mut slugs: Vec<String> = match names(&dirs.store()) {
        Ok(names) => names,
        Err(error) if error.kind() == ErrorKind::NotFound => Vec::new(),
        Err(_) => return Err(StoreError::Missing),
    }
    .into_iter()
    .filter_map(|name| name.strip_suffix(EXT).map(str::to_owned))
    .filter(|slug| mine_slug(slug))
    .collect();
    slugs.sort();
    slugs.truncate(MAX_LISTED);
    Ok(slugs)
}

fn intake(theme: &mut Theme, dirs: &Dirs) -> Result<bool, StoreError> {
    if let Some(wallpaper) = theme.wallpaper.as_mut()
        && let Some(data) = wallpaper.data.take()
    {
        wallpaper.image = Some(keep_image(&data, dirs)?);
        return Ok(true);
    }
    Ok(false)
}

fn image_of(theme: &Theme) -> Option<String> {
    theme.wallpaper.as_ref()?.image.clone()
}

pub fn forget_image(sha: &str, dirs: &Dirs) {
    release(Some(sha), dirs);
}

fn release(sha: Option<&str>, dirs: &Dirs) {
    let Some(sha) = sha.filter(|sha| is_sha(sha)) else {
        return;
    };
    if named(sha, dirs) {
        return;
    }
    for ext in IMAGE_EXTENSIONS.iter().chain([&LOCAL, &VIDEO]) {
        let _ = fs::remove_file(dirs.wallpapers().join(format!("{sha}.{ext}")));
    }
}

fn named(sha: &str, dirs: &Dirs) -> bool {
    let holds = |path: &Path| match read_plain(path, MAX_FILE) {
        Ok(bytes) => bytes
            .windows(sha.len())
            .any(|window| window == sha.as_bytes()),
        Err(error) => error.kind() != ErrorKind::NotFound,
    };
    names(&dirs.store()).map_or(true, |names| {
        names
            .iter()
            .filter(|name| name.ends_with(TOML))
            .any(|name| holds(&dirs.store().join(name)))
    }) || {
        let backups = dirs.home.join(BACKUPS);
        fs::read_dir(&backups)
            .into_iter()
            .flatten()
            .flatten()
            .any(|backup| holds(&backup.path().join(NOTED)))
    }
}

fn fingerprint(theme: &Theme) -> String {
    hex(&Sha256::digest(write(theme).as_bytes()))
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    bytes.iter().fold(String::new(), |mut out, byte| {
        let _ = write!(out, "{byte:02x}");
        out
    })
}

pub(crate) fn is_sha(text: &str) -> bool {
    text.len() == 64
        && text
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn is_built_in(slug: &str) -> bool {
    BUILT_IN.iter().any(|entry| entry.slug == slug)
}

fn mine_slug(slug: &str) -> bool {
    !slug.is_empty()
        && slug.len() <= MAX_SLUG + 4
        && !slug.starts_with('-')
        && !slug.ends_with('-')
        && !slug.contains("--")
        && slug
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

fn slug(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars() {
        if c.is_ascii_alphanumeric() {
            if out.len() == MAX_SLUG {
                break;
            }
            out.push(c.to_ascii_lowercase());
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    let out = out.trim_matches('-');
    if out.is_empty() {
        "theme".to_owned()
    } else {
        out.to_owned()
    }
}

fn free_slug(name: &str, dirs: &Dirs) -> Result<String, StoreError> {
    let base = slug(name);
    (1..=MAX_SUFFIX)
        .map(|n| numbered(&base, n))
        .find(|candidate| !is_built_in(candidate) && is_gone(&dirs.mine(candidate)))
        .ok_or(StoreError::Save)
}

pub(crate) fn is_gone(path: &Path) -> bool {
    matches!(fs::symlink_metadata(path), Err(error) if error.kind() == ErrorKind::NotFound)
}

fn ends_with(text: &str, ext: &str) -> bool {
    text.len() >= ext.len()
        && text
            .get(text.len() - ext.len()..)
            .is_some_and(|tail| tail.eq_ignore_ascii_case(ext))
}

fn old_file(file: &str) -> bool {
    valid_theme_file(file) && ends_with(file, OLD_EXT)
}

fn old_candidate(file: &str) -> bool {
    old_file(file)
        && !file
            .get(..OURS.len())
            .is_some_and(|head| head.eq_ignore_ascii_case(OURS))
}

fn move_into(from: &Path, dir: &Path, name: &str) -> io::Result<()> {
    let ext = if ends_with(name, OLD_EXT) {
        &name[name.len() - OLD_EXT.len()..]
    } else {
        name.rfind('.').map_or("", |at| &name[at..])
    };
    let stem = &name[..name.len() - ext.len()];
    let target = (1..=MAX_SUFFIX)
        .map(|n| {
            if n == 1 {
                name.to_owned()
            } else {
                format!("{stem}-{n}{ext}")
            }
        })
        .map(|file| dir.join(file))
        .find(|target| is_gone(target))
        .ok_or_else(|| io::Error::from(ErrorKind::AlreadyExists))?;
    fs::rename(from, target)
}
