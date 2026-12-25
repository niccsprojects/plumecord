use std::ffi::OsStr;
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};

use semver::Version;
use serde::Deserialize;

const LOADER_MAX: u64 = 64 * 1024;
const SETTINGS_MAX: u64 = 4 * 1024 * 1024;
const BUILD_MAX: u64 = 32 * 1024 * 1024;
const SETTING: &[u8] = b"blockPhoenix";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Blocker {
    Vencord,
    Equicord,
}

#[derive(Deserialize)]
struct Settings {
    #[serde(rename = "blockPhoenix")]
    block_phoenix: Option<bool>,
}

struct Files {
    settings: PathBuf,
    build: PathBuf,
}

impl Blocker {
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Vencord => "Vencord",
            Self::Equicord => "Equicord",
        }
    }

    #[must_use]
    pub fn note(self) -> String {
        let name = self.name();
        format!(
            "\"Block Discord Phoenix\" is on in {name}'s settings. If you open the old Discord \
             again, it starts instead from then on, without Plumecord."
        )
    }

    fn of(loader: &Path) -> Option<Self> {
        let text = loader.to_str()?.to_ascii_lowercase();
        [Self::Equicord, Self::Vencord]
            .into_iter()
            .find(|blocker| text.contains(&blocker.name().to_ascii_lowercase()))
    }
}

pub const NEEDS_PHOENIX_TITLE: &str = "You need the new Discord app first";

#[must_use]
pub fn needs_phoenix(local_app_data: &Path, blocker: Option<Blocker>, in_setup: bool) -> String {
    let old = has_discord(local_app_data);
    let found = if old {
        "This PC still uses the old one."
    } else {
        "Plumecord found no Discord on this PC."
    };
    let (nothing, again) = if in_setup {
        (" Nothing was installed.", "open this setup again")
    } else {
        ("", "open Plumecord again")
    };
    let first = blocker.map_or_else(String::new, |blocker| {
        let name = blocker.name();
        format!(
            "{name} keeps Discord on the old app while \"Block Discord Phoenix\" is on in {name}'s settings. Turn that off there first.\n\n"
        )
    });
    let place = if old {
        "In Discord"
    } else {
        "Install Discord and sign in. There"
    };
    format!(
        "Plumecord only works with Discord's new app, Phoenix. {found}{nothing}\n\n{first}{place}, open User Settings, type Phoenix in the search and choose Switch to Phoenix. Then {again}.\n\nIf there is no such switch, Discord hasn't opened Phoenix for your account yet. For now it's for people with full Nitro and a few others, and everybody gets it later. Until then there is nothing to do but wait."
    )
}

fn has_discord(local_app_data: &Path) -> bool {
    crate::CHANNELS
        .iter()
        .any(|(_, root, _)| local_app_data.join(root).join("Update.exe").is_file())
}

#[must_use]
pub fn blocker(channel_root: &Path) -> Option<Blocker> {
    let resources = newest_app(channel_root)?.join("resources");
    if !resources.join("_app.asar").exists() {
        return None;
    }
    let loader = loader(&read(&resources.join("app.asar"), LOADER_MAX)?)?;
    let blocker = Blocker::of(&loader)?;
    is_on(&files(&loader)?).then_some(blocker)
}

#[must_use]
pub fn any_blocker(local_app_data: &Path) -> Option<Blocker> {
    crate::CHANNELS
        .iter()
        .find_map(|(_, root, _)| blocker(&local_app_data.join(root)))
}

pub(crate) fn newest_app(channel_root: &Path) -> Option<PathBuf> {
    std::fs::read_dir(channel_root)
        .ok()?
        .flatten()
        .filter_map(|entry| {
            let version = Version::parse(entry.file_name().to_str()?.strip_prefix("app-")?).ok()?;
            Some((version, entry.path()))
        })
        .max_by(|a, b| a.0.cmp(&b.0))
        .map(|(_, dir)| dir)
}

fn loader(asar: &[u8]) -> Option<PathBuf> {
    let text = String::from_utf8_lossy(asar);
    let (_, rest) = text.split_once("require(")?;
    serde_json::Deserializer::from_str(rest)
        .into_iter::<String>()
        .next()?
        .ok()
        .map(PathBuf::from)
}

fn files(loader: &Path) -> Option<Files> {
    let folder = loader.parent()?;
    let base = if folder.file_name() == Some(OsStr::new("dist")) {
        folder.parent()?
    } else {
        folder
    };
    let packed = loader
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("asar"));
    Some(Files {
        settings: base.join("settings").join("settings.json"),
        build: if packed {
            loader.to_path_buf()
        } else {
            folder.join("renderer.js")
        },
    })
}

fn is_on(files: &Files) -> bool {
    read(&files.settings, SETTINGS_MAX)
        .and_then(|bytes| serde_json::from_slice::<Settings>(&bytes).ok())
        .and_then(|settings| settings.block_phoenix)
        .unwrap_or_else(|| {
            read(&files.build, BUILD_MAX)
                .is_some_and(|bytes| bytes.windows(SETTING.len()).any(|part| part == SETTING))
        })
}

pub(crate) fn read(path: &Path, most: u64) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    File::open(path)
        .ok()?
        .take(most + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    (bytes.len() as u64 <= most).then_some(bytes)
}
