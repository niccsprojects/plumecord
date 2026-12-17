use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs::{self, File, Metadata, OpenOptions};
use std::io::{self, ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::process;
use std::sync::atomic::{AtomicU64, Ordering};

use phoenix_themes::ThemeSpec;
use phoenix_themes::css::parse_css;
use phoenix_themes::import::{ImportError, Imported, delete, save, source_name, theme_file_name};
use phoenix_themes::store::{read_contained_theme, valid_theme_file};
use serde::{Deserialize, Serialize};

use crate::convert::{ConvertError, Converted, convert, host, shown};
use crate::imports::{MAX_FILE, Outcome, Refused, allowed, css_text, emoji_set, flatten};
use crate::{Report, ThemeMode};

pub const LIBRARY: &str = "theme-sources.json";

const EXT: &str = ".theme.css";
const MAX_SUFFIX: usize = 999;
const MAX_LISTED: usize = 200;
const LIGHT: &str = "@light ";
const DARK: &str = "@dark ";

static NEXT: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind")]
pub enum From {
    Vencord { setup: String, file: String },
    Link { url: String },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub from: From,
    pub added: u64,
    pub report: Report,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Library {
    pub themes: BTreeMap<String, Entry>,
}

impl Library {
    pub fn read(home: &Path) -> io::Result<Self> {
        let bytes = match fs::read(home.join(LIBRARY)) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Self::default()),
            Err(error) => return Err(error),
        };
        let mut library: Self = serde_json::from_slice(&bytes)?;
        library.themes.retain(|file, _| valid_theme_file(file));
        Ok(library)
    }

    #[must_use]
    pub fn load(home: &Path) -> Self {
        Self::read(home).unwrap_or_default()
    }

    pub fn save(&self, home: &Path) -> io::Result<()> {
        let bytes = serde_json::to_vec_pretty(self).map_err(io::Error::other)?;
        write_atomic(&home.join(LIBRARY), &bytes)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VencordTheme {
    pub setup: String,
    pub file: String,
    pub name: String,
    pub emoji_set: Option<&'static str>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dirs {
    pub home: PathBuf,
    pub themes: PathBuf,
    pub vencord: Vec<(String, PathBuf)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Added {
    pub file: String,
    pub name: String,
    pub report: Report,
    pub replaced: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum AddError {
    #[error("Theme links start with https://")]
    NotHttps,
    #[error("Plumecord does not download from this computer or your local network")]
    Local,
    #[error("This is a GitHub page. Open the file there, press Raw and use that link")]
    GitHubPage,
    #[error("Could not download the theme from {host}")]
    Download { host: String },
    #[error("The theme is larger than 1 MB")]
    TooLarge,
    #[error("The link does not lead to a CSS file")]
    NotCss,
    #[error("Plumecord found no colors in this theme")]
    NoColors,
    #[error("This is the EmojiReplace emoji set ({0}). Pick it under Look & Feel, Emoji set")]
    EmojiSet(&'static str),
    #[error("The theme is no longer in Vencord's themes folder")]
    Missing,
    #[error("Plumecord does not know where this theme came from")]
    Gone,
    #[error("Could not save the theme")]
    Save,
    #[error("The link holds spaces or characters a web address cannot have")]
    Malformed,
    #[error("Plumecord could not read its list of added themes, so it changed nothing")]
    Library,
    #[error(
        "Some of the theme's files could not be downloaded, so Plumecord kept the saved version"
    )]
    Incomplete,
}

#[must_use]
pub fn vencord_themes(folders: &[(String, PathBuf)]) -> Vec<VencordTheme> {
    let mut out = Vec::new();
    for (setup, folder) in folders {
        if !plain_folder(folder) {
            continue;
        }
        let Ok(entries) = fs::read_dir(folder) else {
            continue;
        };
        let files = entries
            .flatten()
            .filter_map(|entry| entry.file_name().into_string().ok())
            .filter(|file| css_file(file))
            .take(MAX_LISTED);
        for file in files {
            let Ok(text) = read_css(&folder.join(&file)) else {
                continue;
            };
            out.push(VencordTheme {
                setup: setup.clone(),
                name: theme_name(&text, &file),
                emoji_set: emoji_set(&text),
                file,
            });
        }
    }
    out.sort_by(|a, b| (&a.name, &a.setup, &a.file).cmp(&(&b.name, &b.setup, &b.file)));
    out
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Peek {
    pub emoji_set: Option<&'static str>,
    pub hosts: Vec<String>,
}

#[must_use]
pub fn peek(folder: &Path, file: &str) -> Option<Peek> {
    if !css_file(file) || !plain_folder(folder) {
        return None;
    }
    let text = read_css(&folder.join(file)).ok()?;
    let mut hosts = Vec::new();
    let flat = flatten(&text, None, &mut |_| Err(String::new()));
    for walked in &flat.walked {
        let host = host(&walked.url);
        if matches!(walked.outcome, Outcome::Failed(_)) && !hosts.contains(&host) {
            hosts.push(host);
        }
    }
    Some(Peek {
        emoji_set: emoji_set(&text),
        hosts,
    })
}

#[must_use]
pub fn link_host(link: &str) -> Option<String> {
    let (_, _, url) = mode(link.trim());
    allowed(url).ok().map(|()| host(url))
}

pub fn add(
    from: &From,
    dirs: &Dirs,
    fetch: &mut dyn FnMut(&str) -> Result<Vec<u8>, String>,
    installed: &dyn Fn(&str) -> Option<String>,
    now: u64,
) -> Result<Added, AddError> {
    let (from, source, converted) = match from {
        From::Vencord { setup, file } => {
            let folder = dirs
                .vencord
                .iter()
                .find(|(name, _)| name == setup)
                .map(|(_, folder)| folder)
                .filter(|folder| css_file(file) && plain_folder(folder))
                .ok_or(AddError::Missing)?;
            let text = read_css(&folder.join(file))?;
            no_emoji_set(&text)?;
            let converted = convert(&flatten(&text, None, fetch), None, installed);
            (from.clone(), file.clone(), converted)
        }
        From::Link { url } => {
            let (_, only, url) = mode(url.trim());
            let url = url.split('#').next().unwrap_or_default();
            let text = download(url, fetch)?;
            no_emoji_set(&text)?;
            let converted = convert(&flatten(&text, Some(url), fetch), only, installed);
            let kept = url.split('?').next().unwrap_or_default();
            (stored(from), source_name(kept).to_owned(), converted)
        }
    };
    let converted = converted.map_err(|error| match error {
        ConvertError::EmojiSet(set) => AddError::EmojiSet(set),
        ConvertError::NoColors => AddError::NoColors,
    })?;
    store(from, &source, converted, dirs, now)
}

pub fn refresh(
    file: &str,
    dirs: &Dirs,
    fetch: &mut dyn FnMut(&str) -> Result<Vec<u8>, String>,
    installed: &dyn Fn(&str) -> Option<String>,
    now: u64,
) -> Result<Added, AddError> {
    let from = read_library(&dirs.home)?
        .themes
        .remove(file)
        .ok_or(AddError::Gone)?
        .from;
    add(&from, dirs, fetch, installed, now)
}

pub fn remove(file: &str, dirs: &Dirs) -> Result<(), AddError> {
    let mut library = read_library(&dirs.home)?;
    if library.themes.remove(file).is_none() {
        return Err(AddError::Gone);
    }
    match delete(&dirs.themes, file) {
        Ok(()) => {}
        Err(ImportError::Delete { source, .. }) if source.kind() == ErrorKind::NotFound => {}
        Err(_) => return Err(AddError::Save),
    }
    library.save(&dirs.home).map_err(|_| AddError::Save)
}

#[must_use]
pub fn held(from: &From, dirs: &Dirs) -> Option<(String, Vec<u8>)> {
    let from = stored(from);
    let (file, _) = Library::read(&dirs.home)
        .ok()?
        .themes
        .into_iter()
        .find(|(_, entry)| entry.from == from)?;
    let mut bytes = Vec::new();
    open(&dirs.themes.join(&file))
        .ok()?
        .read_to_end(&mut bytes)
        .ok()?;
    Some((file, bytes))
}

pub fn put_back(file: &str, bytes: &[u8], dirs: &Dirs) -> Result<(), AddError> {
    if !valid_theme_file(file) {
        return Err(AddError::Save);
    }
    fs::create_dir_all(&dirs.themes)
        .and_then(|()| write_atomic(&dirs.themes.join(file), bytes))
        .map_err(|_| AddError::Save)
}

fn stored(from: &From) -> From {
    match from {
        From::Link { url } => {
            let (prefix, _, url) = mode(url.trim());
            let kept = url.split(['#', '?']).next().unwrap_or_default();
            From::Link {
                url: format!("{prefix}{kept}"),
            }
        }
        From::Vencord { .. } => from.clone(),
    }
}

fn store(
    from: From,
    source: &str,
    converted: Converted,
    dirs: &Dirs,
    now: u64,
) -> Result<Added, AddError> {
    let mut library = read_library(&dirs.home)?;
    let held = library
        .themes
        .iter()
        .find(|(_, entry)| entry.from == from)
        .map(|(file, entry)| (file.clone(), entry.report.clone()));
    let previous = held
        .as_ref()
        .and_then(|(file, _)| read_contained_theme(&dirs.themes, file).ok());
    if previous.is_some()
        && let Some((_, before)) = &held
        && degraded(before, &converted.report)
    {
        return Err(AddError::Incomplete);
    }
    let file = match held {
        Some((file, _)) => file,
        None => free_name(
            &library,
            &dirs.themes,
            &base_name(source, &converted.meta.name),
        )?,
    };
    let name = if converted.meta.name.trim().is_empty() {
        file.strip_suffix(EXT).unwrap_or(&file).to_owned()
    } else {
        converted.meta.name.trim().to_owned()
    };
    let theme = Imported {
        file: file.clone(),
        spec: ThemeSpec::parse_css(&converted.css),
        text: converted.css,
    };
    let replaced = save(&dirs.themes, &theme).map_err(|_| AddError::Save)?;
    library.themes.insert(
        file.clone(),
        Entry {
            from,
            added: now,
            report: converted.report.clone(),
        },
    );
    if library.save(&dirs.home).is_err() {
        match previous {
            Some(text) => {
                let restored = Imported {
                    file,
                    spec: ThemeSpec::parse_css(&text),
                    text,
                };
                let _ = save(&dirs.themes, &restored);
            }
            None => {
                let _ = delete(&dirs.themes, &file);
            }
        }
        return Err(AddError::Save);
    }
    Ok(Added {
        file,
        name,
        report: converted.report,
        replaced,
    })
}

fn read_library(home: &Path) -> Result<Library, AddError> {
    Library::read(home).map_err(|_| AddError::Library)
}

fn degraded(before: &Report, after: &Report) -> bool {
    let failed = after
        .unreachable
        .iter()
        .any(|host| !before.unreachable.contains(host))
        || after.over_limit > before.over_limit;
    failed && carried(after) < carried(before)
}

fn carried(report: &Report) -> usize {
    report.colors
        + usize::from(report.roundness)
        + usize::from(report.font.is_some())
        + usize::from(report.code_font.is_some())
}

fn no_emoji_set(text: &str) -> Result<(), AddError> {
    emoji_set(text).map_or(Ok(()), |set| Err(AddError::EmojiSet(set)))
}

fn mode(url: &str) -> (&'static str, Option<ThemeMode>, &str) {
    [(LIGHT, ThemeMode::Light), (DARK, ThemeMode::Dark)]
        .into_iter()
        .find_map(|(prefix, mode)| {
            url.strip_prefix(prefix)
                .map(|rest| (prefix, Some(mode), rest.trim_start()))
        })
        .unwrap_or(("", None, url))
}

fn download(
    url: &str,
    fetch: &mut dyn FnMut(&str) -> Result<Vec<u8>, String>,
) -> Result<String, AddError> {
    allowed(url).map_err(|refused| match refused {
        Refused::Local => AddError::Local,
        Refused::Malformed => AddError::Malformed,
        Refused::NotHttps | Refused::Relative => AddError::NotHttps,
    })?;
    if github_page(url) {
        return Err(AddError::GitHubPage);
    }
    let bytes = fetch(url).map_err(|_| AddError::Download { host: host(url) })?;
    if bytes.len() > MAX_FILE {
        return Err(AddError::TooLarge);
    }
    let text = css_text(bytes).map_err(|_| AddError::NotCss)?;
    Ok(without_bom(text))
}

fn github_page(url: &str) -> bool {
    let host = host(url);
    let path = url
        .strip_prefix("https://")
        .and_then(|rest| rest.find(['/', '?', '#']).map(|at| &rest[at..]))
        .unwrap_or_default();
    matches!(host.trim_end_matches('.'), "github.com" | "www.github.com")
        && path
            .split(['?', '#'])
            .next()
            .unwrap_or_default()
            .split('/')
            .nth(3)
            == Some("blob")
}

fn base_name(source: &str, meta_name: &str) -> String {
    theme_file_name(strip_ext(source, ".json").unwrap_or(source), meta_name)
}

fn strip_ext<'a>(text: &'a str, ext: &str) -> Option<&'a str> {
    let at = text.len().checked_sub(ext.len())?;
    text.get(at..)
        .filter(|tail| tail.eq_ignore_ascii_case(ext))
        .map(|_| &text[..at])
}

fn free_name(library: &Library, themes: &Path, base: &str) -> Result<String, AddError> {
    let stem = base.strip_suffix(EXT).unwrap_or(base);
    (1..=MAX_SUFFIX)
        .map(|n| {
            if n == 1 {
                base.to_owned()
            } else {
                format!("{stem}-{n}{EXT}")
            }
        })
        .find(|name| {
            !library
                .themes
                .keys()
                .any(|held| held.eq_ignore_ascii_case(name))
                && matches!(fs::symlink_metadata(themes.join(name)), Err(error) if error.kind() == ErrorKind::NotFound)
        })
        .ok_or(AddError::Save)
}

fn theme_name(text: &str, file: &str) -> String {
    let name = shown(&parse_css(text).meta.name);
    if !name.is_empty() {
        return name;
    }
    strip_ext(file, EXT)
        .or_else(|| strip_ext(file, ".css"))
        .unwrap_or(file)
        .to_owned()
}

fn css_file(file: &str) -> bool {
    strip_ext(file, ".css").is_some_and(|stem| !stem.is_empty())
        && !file.contains(['/', '\\', ':', '\0'])
        && !file.contains("..")
}

fn read_css(path: &Path) -> Result<String, AddError> {
    let before = fs::symlink_metadata(path).map_err(|_| AddError::Missing)?;
    if !plain_file(&before) {
        return Err(AddError::Missing);
    }
    if before.len() > MAX_FILE as u64 {
        return Err(AddError::TooLarge);
    }
    let file = open(path)?;
    let mut bytes = Vec::new();
    file.take(MAX_FILE as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| AddError::Missing)?;
    if bytes.len() > MAX_FILE {
        return Err(AddError::TooLarge);
    }
    String::from_utf8(bytes)
        .map(without_bom)
        .map_err(|_| AddError::NotCss)
}

fn without_bom(text: String) -> String {
    text.strip_prefix('\u{feff}')
        .map(str::to_owned)
        .unwrap_or(text)
}

fn open(path: &Path) -> Result<File, AddError> {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
    }
    let file = options.open(path).map_err(|_| AddError::Missing)?;
    let opened = file.metadata().map_err(|_| AddError::Missing)?;
    if plain_file(&opened) {
        Ok(file)
    } else {
        Err(AddError::Missing)
    }
}

#[cfg(windows)]
const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;

#[cfg(windows)]
const UNSAFE_ATTRIBUTES: u32 = 0x0400 | 0x1000 | 0x0004_0000 | 0x0040_0000;

fn plain_folder(folder: &Path) -> bool {
    [Some(folder), folder.parent()].into_iter().all(|dir| {
        dir.and_then(|dir| fs::symlink_metadata(dir).ok())
            .is_some_and(|meta| plain_dir(&meta))
    })
}

#[cfg(windows)]
fn plain_dir(meta: &Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    meta.is_dir() && meta.file_attributes() & UNSAFE_ATTRIBUTES == 0
}

#[cfg(not(windows))]
fn plain_dir(meta: &Metadata) -> bool {
    meta.is_dir()
}

#[cfg(windows)]
fn plain_file(meta: &Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    meta.file_type().is_file() && meta.file_attributes() & UNSAFE_ATTRIBUTES == 0
}

#[cfg(not(windows))]
fn plain_file(meta: &Metadata) -> bool {
    meta.file_type().is_file()
}

fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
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
    written
}
