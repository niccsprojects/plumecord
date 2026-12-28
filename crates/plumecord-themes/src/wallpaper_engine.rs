use std::cmp::Ordering;
use std::fs;
use std::io::{ErrorKind, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::scene;
use crate::store::{Dirs, MAX_IMAGE, open_plain, plain_dir, plain_file, read_plain};
use crate::text::capped;
use crate::video::{self, VideoError};
use crate::wallpaper::{self, Entry, ImageError, MAX_SOURCE, dimensions};

pub const APP: &str = "431960";
pub const MAX_ITEMS: usize = 500;
pub const MAX_PROJECT: usize = 64 << 10;
const MAX_VDF: usize = 1 << 20;
const MAX_LIBRARIES: usize = 32;
const MAX_DEPTH: usize = 8;
const MAX_TITLE: usize = 80;
const MAX_NAME: usize = 255;
const HEAD: u64 = 512 << 10;
const IMAGES: [&str; 5] = ["png", "jpg", "jpeg", "gif", "webp"];
const MOVING: [&str; 2] = ["gif", "webp"];
const LIVE: [&str; 2] = ["scene", "web"];
const NEVER: &str = "application";
const PROJECT: &str = "project.json";
const SCENE: &str = "scene.pkg";
const GLANCE: (u32, u32) = (192, 108);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Offer {
    Image,
    Preview,
    Still,
    Scene,
    Backdrop,
    Live,
    Later,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub id: u64,
    pub title: String,
    pub offer: Offer,
    pub size: Option<(u32, u32)>,
    file: Option<String>,
    span: Option<(u64, u64)>,
    preview: Option<String>,
    folder: PathBuf,
}

impl Item {
    pub fn bytes(&self) -> Result<Vec<u8>, ImageError> {
        let name = self.file.as_deref().ok_or(ImageError::Missing)?;
        if self.offer == Offer::Still
            || !fs::symlink_metadata(&self.folder).is_ok_and(|meta| plain_dir(&meta))
        {
            return Err(ImageError::Missing);
        }
        if let Some((at, len)) = self.span {
            let mut bytes = Vec::new();
            return open_plain(&self.folder.join(name))
                .and_then(|mut file| {
                    file.seek(SeekFrom::Start(at))?;
                    file.take(len).read_to_end(&mut bytes)
                })
                .map(|_| bytes)
                .map_err(|_| ImageError::Missing);
        }
        read_plain(&self.folder.join(name), MAX_SOURCE).map_err(|error| match error.kind() {
            ErrorKind::FileTooLarge => ImageError::TooLarge,
            _ => ImageError::Missing,
        })
    }

    #[must_use]
    pub fn glance(&self, dirs: &Dirs, live: &[PathBuf]) -> Option<Entry> {
        let name = self.preview.as_deref()?;
        if !fs::symlink_metadata(&self.folder).is_ok_and(|meta| plain_dir(&meta)) {
            return None;
        }
        let bytes = read_plain(&self.folder.join(name), MAX_IMAGE).ok()?;
        wallpaper::small(&bytes, GLANCE, dirs, live).ok()
    }

    #[must_use]
    pub fn live(&self) -> Option<PathBuf> {
        let path = matches!(self.offer, Offer::Scene | Offer::Backdrop | Offer::Live)
            .then(|| self.folder.join(PROJECT))?;
        is_live(&path).then_some(path)
    }

    #[must_use]
    pub fn video(&self) -> Option<PathBuf> {
        let name = self
            .file
            .as_deref()
            .filter(|_| self.offer == Offer::Still)?;
        fs::symlink_metadata(&self.folder)
            .is_ok_and(|meta| plain_dir(&meta))
            .then(|| self.folder.join(name))
    }
}

#[must_use]
pub fn is_live(path: &Path) -> bool {
    let mut parts = path.iter().rev().map(|part| part.to_str().unwrap_or(""));
    parts.next() == Some(PROJECT)
        && parts
            .next()
            .is_some_and(|id| !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit()))
        && parts.next() == Some(APP)
}

pub fn check(path: &Path) -> Result<(), VideoError> {
    let project = read_plain(path, MAX_PROJECT).map_err(|_| VideoError::Missing)?;
    let (_, kind) = parsed(&project).ok_or(VideoError::Missing)?;
    if !is_live(path) {
        Err(VideoError::Missing)
    } else if LIVE.contains(&kind.as_str()) {
        Ok(())
    } else {
        Err(VideoError::Program)
    }
}

fn parsed(project: &[u8]) -> Option<(Value, String)> {
    let project = project.strip_prefix(b"\xef\xbb\xbf").unwrap_or(project);
    let json: Value = serde_json::from_slice(project).ok()?;
    let kind = json.get("type")?.as_str()?.to_ascii_lowercase();
    Some((json, kind))
}

#[derive(Debug, PartialEq, Eq)]
enum Token {
    Open,
    Close,
    Text(String),
}

fn tokens(text: &str) -> Vec<Token> {
    let mut out = Vec::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '{' => out.push(Token::Open),
            '}' => out.push(Token::Close),
            '"' => {
                let mut word = String::new();
                while let Some(c) = chars.next() {
                    match c {
                        '"' => break,
                        '\\' => match chars.next() {
                            Some('n') => word.push('\n'),
                            Some('t') => word.push('\t'),
                            Some(other) => word.push(other),
                            None => break,
                        },
                        other => word.push(other),
                    }
                }
                out.push(Token::Text(word));
            }
            '/' if chars.peek() == Some(&'/') => {
                for c in chars.by_ref() {
                    if c == '\n' {
                        break;
                    }
                }
            }
            c if c.is_whitespace() => {}
            c => {
                let mut word = String::from(c);
                while let Some(&next) = chars.peek() {
                    if next.is_whitespace() || matches!(next, '{' | '}' | '"') {
                        break;
                    }
                    word.push(next);
                    chars.next();
                }
                out.push(Token::Text(word));
            }
        }
    }
    out
}

#[must_use]
pub fn libraries(vdf: &str) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut depth = 0_usize;
    let mut key: Option<String> = None;
    for token in tokens(vdf) {
        match token {
            Token::Open => {
                depth += 1;
                key = None;
                if depth > MAX_DEPTH {
                    break;
                }
            }
            Token::Close => {
                let Some(up) = depth.checked_sub(1) else {
                    break;
                };
                depth = up;
                key = None;
            }
            Token::Text(text) => match key.take() {
                None => key = Some(text),
                Some(name) => {
                    if depth == 2 && name.eq_ignore_ascii_case("path") && !text.is_empty() {
                        found.push(PathBuf::from(text));
                        if found.len() == MAX_LIBRARIES {
                            break;
                        }
                    }
                }
            },
        }
    }
    found
}

#[must_use]
pub fn steam_roots(registry: Option<PathBuf>) -> Vec<PathBuf> {
    let mut roots: Vec<PathBuf> = registry.into_iter().collect();
    for var in ["ProgramFiles(x86)", "ProgramFiles"] {
        if let Some(base) = std::env::var_os(var) {
            roots.push(Path::new(&base).join("Steam"));
        }
    }
    roots
}

fn same(a: &Path, b: &Path) -> bool {
    a.to_string_lossy()
        .replace('\\', "/")
        .trim_end_matches('/')
        .eq_ignore_ascii_case(b.to_string_lossy().replace('\\', "/").trim_end_matches('/'))
}

#[must_use]
pub fn folders(roots: &[PathBuf]) -> Vec<PathBuf> {
    let mut libraries: Vec<PathBuf> = Vec::new();
    for root in roots {
        let listed = read_plain(&root.join("steamapps/libraryfolders.vdf"), MAX_VDF)
            .ok()
            .and_then(|bytes| String::from_utf8(bytes).ok())
            .map_or_else(Vec::new, |text| self::libraries(&text));
        for library in std::iter::once(root.clone()).chain(listed) {
            if !libraries.iter().any(|known| same(known, &library)) {
                libraries.push(library);
            }
        }
    }
    libraries
        .into_iter()
        .map(|library| library.join("steamapps/workshop/content").join(APP))
        .filter(|folder| fs::symlink_metadata(folder).is_ok_and(|meta| plain_dir(&meta)))
        .collect()
}

fn plain_name(name: &str, allowed: &[&str]) -> bool {
    !name.is_empty()
        && name.len() <= MAX_NAME
        && name != "."
        && name != ".."
        && !name
            .chars()
            .any(|c| c.is_control() || matches!(c, '/' | '\\' | ':'))
        && Path::new(name)
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| allowed.iter().any(|known| ext.eq_ignore_ascii_case(known)))
}

fn measure(path: &Path) -> Option<(u32, u32)> {
    let meta = fs::symlink_metadata(path).ok()?;
    if !plain_file(&meta) || meta.len() > MAX_SOURCE as u64 {
        return None;
    }
    let mut head = Vec::new();
    open_plain(path)
        .ok()?
        .take(HEAD)
        .read_to_end(&mut head)
        .ok()?;
    dimensions(&head).ok()
}

fn title(value: Option<&Value>, id: u64) -> String {
    let text = capped(value.and_then(Value::as_str).unwrap_or_default(), MAX_TITLE);
    if text.is_empty() {
        format!("Workshop item {id}")
    } else {
        text
    }
}

#[must_use]
pub fn item(id: u64, folder: &Path, project: &[u8]) -> Option<Item> {
    if project.len() > MAX_PROJECT {
        return None;
    }
    let (json, kind) = parsed(project)?;
    if kind == NEVER {
        return None;
    }
    let name = |key: &str, allowed: &[&str]| {
        json.get(key)
            .and_then(Value::as_str)
            .filter(|name| plain_name(name, allowed))
            .map(str::to_owned)
    };
    let listed = [
        (Offer::Image, name("file", &IMAGES)),
        (Offer::Preview, name("preview", &MOVING)),
    ];
    let preview = name("preview", &IMAGES);
    if LIVE.contains(&kind.as_str()) {
        let found = (kind == "scene")
            .then(|| open_plain(&folder.join(SCENE)).ok())
            .flatten()
            .and_then(scene::background);
        return Some(Item {
            id,
            title: title(json.get("title"), id),
            offer: match &found {
                Some(found) if found.layers == 1 => Offer::Scene,
                Some(_) => Offer::Backdrop,
                None => Offer::Live,
            },
            size: found.as_ref().map(|found| found.size),
            file: found.as_ref().map(|_| SCENE.to_owned()),
            span: found.map(|found| (found.at, found.len)),
            preview,
            folder: folder.to_path_buf(),
        });
    }
    if kind == "video"
        && let Some(file) = name("file", &video::EXTENSIONS)
        && let Ok(size) = video::probe(&folder.join(&file))
    {
        return Some(Item {
            id,
            title: title(json.get("title"), id),
            offer: Offer::Still,
            size: Some(size),
            file: Some(file),
            span: None,
            preview,
            folder: folder.to_path_buf(),
        });
    }
    let area = |size: Option<(u32, u32)>| size.map_or(0, |(w, h)| u64::from(w) * u64::from(h));
    let mut best = None;
    let mut size = None;
    for (offer, file) in listed {
        let Some(file) = file else {
            continue;
        };
        let measured = measure(&folder.join(&file));
        if best.is_none() || area(measured) > area(size) {
            best = Some((offer, file));
            size = measured;
        }
    }
    let (offer, file) = match best {
        Some((offer, file)) => (offer, Some(file)),
        None if kind == "video" => (Offer::Later, None),
        None => return None,
    };
    Some(Item {
        id,
        title: title(json.get("title"), id),
        offer,
        size,
        file,
        span: None,
        preview,
        folder: folder.to_path_buf(),
    })
}

#[must_use]
pub fn scan(folders: &[PathBuf]) -> Vec<Item> {
    let mut items = Vec::new();
    'outer: for folder in folders {
        let Ok(entries) = fs::read_dir(folder) else {
            continue;
        };
        for entry in entries.flatten() {
            let Some(id) = entry
                .file_name()
                .to_str()
                .filter(|name| name.len() <= 20 && name.bytes().all(|b| b.is_ascii_digit()))
                .and_then(|name| name.parse::<u64>().ok())
            else {
                continue;
            };
            let path = entry.path();
            if !fs::symlink_metadata(&path).is_ok_and(|meta| plain_dir(&meta))
                || items.iter().any(|known: &Item| known.id == id)
            {
                continue;
            }
            let Ok(project) = read_plain(&path.join(PROJECT), MAX_PROJECT) else {
                continue;
            };
            if let Some(found) = item(id, &path, &project) {
                items.push(found);
                if items.len() == MAX_ITEMS {
                    break 'outer;
                }
            }
        }
    }
    items.sort_by(order);
    items
}

fn order(a: &Item, b: &Item) -> Ordering {
    (a.offer == Offer::Later)
        .cmp(&(b.offer == Offer::Later))
        .then_with(|| a.title.to_lowercase().cmp(&b.title.to_lowercase()))
        .then(a.id.cmp(&b.id))
}
