#![forbid(unsafe_code)]

use std::ffi::OsStr;
use std::io::Write as _;
use std::path::{Path, PathBuf};

pub mod boot;
pub mod compat;
pub mod handover;
pub mod helper;
pub mod hold;
pub mod old_app;
pub mod startup;

use semver::Version;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum DiscordChannel {
    Stable,
    Ptb,
    Canary,
}

impl DiscordChannel {
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Stable => "stable",
            Self::Ptb => "ptb",
            Self::Canary => "canary",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PhoenixInstall {
    pub channel: DiscordChannel,
    pub version: Version,
    pub dir: PathBuf,
    pub exe: PathBuf,
}

const CHANNELS: [(DiscordChannel, &str, &str); 3] = [
    (DiscordChannel::Stable, "Discord", "Discord.exe"),
    (DiscordChannel::Ptb, "DiscordPTB", "DiscordPTB.exe"),
    (DiscordChannel::Canary, "DiscordCanary", "DiscordCanary.exe"),
];

#[must_use]
pub fn data_dir(channel_root: &Path) -> PathBuf {
    let mut moved = channel_root.as_os_str().to_owned();
    moved.push("-PhoenixData");
    let moved = PathBuf::from(moved);
    if moved.is_dir() {
        moved
    } else {
        channel_root.join("phoenix")
    }
}

fn data_places(local_app_data: &Path) -> impl Iterator<Item = PathBuf> {
    CHANNELS.iter().flat_map(|&(_, root, _)| {
        [
            local_app_data.join(format!("{root}-PhoenixData")),
            local_app_data.join(root).join("phoenix"),
        ]
    })
}

#[must_use]
pub fn data_dirs(local_app_data: &Path) -> Vec<PathBuf> {
    data_places(local_app_data)
        .filter(|dir| dir.is_dir())
        .collect()
}

#[must_use]
pub fn set_aside_dirs(local_app_data: &Path, folder: &str) -> Vec<PathBuf> {
    data_places(local_app_data)
        .flat_map(|data| set_aside(&data))
        .flat_map(|old| [old.join(folder), old.join(format!("{folder}.restored"))])
        .filter(|dir| is_own_dir(dir))
        .collect()
}

fn set_aside(data: &Path) -> Vec<PathBuf> {
    let (Some(parent), Some(name)) = (data.parent(), data.file_name().and_then(OsStr::to_str))
    else {
        return Vec::new();
    };
    std::fs::read_dir(parent)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| {
            entry.file_name().to_str().is_some_and(|found| {
                found
                    .strip_prefix(name)
                    .and_then(|rest| rest.strip_prefix(".unmerged"))
                    .is_some_and(is_count)
            })
        })
        .map(|entry| entry.path())
        .filter(|dir| is_own_dir(dir))
        .collect()
}

fn is_count(rest: &str) -> bool {
    rest.is_empty()
        || rest.strip_prefix('-').is_some_and(|count| {
            !count.is_empty() && count.bytes().all(|byte| byte.is_ascii_digit())
        })
}

fn is_own_dir(dir: &Path) -> bool {
    let real = |path: &Path| path.canonicalize().ok();
    std::fs::symlink_metadata(dir).is_ok_and(|found| found.is_dir() && !is_link(&found))
        && dir.parent().and_then(real).is_some_and(|parent| {
            real(dir).as_deref().and_then(Path::parent) == Some(parent.as_path())
        })
}

#[cfg(windows)]
fn is_link(found: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt as _;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
    found.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
}

#[cfg(not(windows))]
fn is_link(found: &std::fs::Metadata) -> bool {
    found.is_symlink()
}

#[must_use]
pub fn find_installs(local_app_data: &Path) -> Vec<PhoenixInstall> {
    CHANNELS
        .iter()
        .filter_map(|&(channel, root, exe)| find_channel(local_app_data, channel, root, exe))
        .collect()
}

fn find_channel(
    local_app_data: &Path,
    channel: DiscordChannel,
    root: &str,
    exe_name: &str,
) -> Option<PhoenixInstall> {
    let root = local_app_data.join(root);
    if !is_phoenix_distribution(&root) {
        return None;
    }
    let mut builds = builds_in(&root, channel, exe_name);
    let pointed = pointer_version(&root);
    let index = pointed
        .and_then(|v| builds.iter().position(|b| b.version == v))
        .or_else(|| {
            builds
                .iter()
                .enumerate()
                .max_by(|a, b| a.1.version.cmp(&b.1.version))
                .map(|(i, _)| i)
        })?;
    Some(builds.swap_remove(index))
}

fn builds_in(root: &Path, channel: DiscordChannel, exe_name: &str) -> Vec<PhoenixInstall> {
    std::fs::read_dir(root)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let dir = entry.path();
            let version = build_version(&dir)?;
            let exe = dir.join(exe_name);
            exe.is_file().then_some(PhoenixInstall {
                channel,
                version,
                dir,
                exe,
            })
        })
        .collect()
}

#[must_use]
pub fn installed_builds(install: &PhoenixInstall) -> Vec<PhoenixInstall> {
    let found = install
        .dir
        .parent()
        .zip(install.exe.file_name().and_then(|name| name.to_str()))
        .map_or_default(|(root, exe_name)| builds_in(root, install.channel, exe_name));
    if found.is_empty() {
        vec![install.clone()]
    } else {
        found
    }
}

#[must_use]
pub fn build_version(dir: &Path) -> Option<Version> {
    Version::parse(dir.file_name()?.to_str()?.strip_prefix("phoenix-")?).ok()
}

pub(crate) fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(format!(".{}.tmp", std::process::id()));
    let tmp = PathBuf::from(tmp);
    std::fs::File::create(&tmp)
        .and_then(|mut file| {
            file.write_all(bytes)?;
            file.sync_all()
        })
        .and_then(|()| std::fs::rename(&tmp, path))
        .inspect_err(|_| {
            let _ = std::fs::remove_file(&tmp);
        })
}

fn string_value<'a>(text: &'a str, wanted: &str) -> Option<&'a str> {
    text.lines().find_map(|line| {
        let (key, value) = line.split_once('=')?;
        if key.trim() != wanted {
            return None;
        }
        value.trim().strip_prefix('"')?.strip_suffix('"')
    })
}

fn is_phoenix_distribution(root: &Path) -> bool {
    std::fs::read_to_string(root.join("launcher_settings.toml"))
        .is_ok_and(|text| string_value(&text, "distribution") == Some("phoenix"))
}

fn pointer_version(root: &Path) -> Option<Version> {
    let text = std::fs::read_to_string(root.join("install-state").join("phoenix.toml")).ok()?;
    Version::parse(string_value(&text, "next")?).ok()
}
