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
pub mod test_build;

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

pub const CHANNELS: [(DiscordChannel, &str, &str); 3] = [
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

#[must_use]
pub fn install_of(exe: &Path) -> Option<PhoenixInstall> {
    let name = exe.file_name()?;
    let &(channel, ..) = CHANNELS
        .iter()
        .find(|(_, _, exe_name)| name.eq_ignore_ascii_case(exe_name))?;
    let dir = exe.parent()?;
    Some(PhoenixInstall {
        channel,
        version: build_version(dir)?,
        dir: dir.to_path_buf(),
        exe: exe.to_path_buf(),
    })
}

fn place_of(root: &Path, places: &[PathBuf]) -> Option<PathBuf> {
    let real = |path: &Path| path.canonicalize().ok();
    let name = root.file_name()?;
    places
        .iter()
        .find(|place| real(&place.join(name)).is_some_and(|known| Some(known) == real(root)))
        .cloned()
        .or_else(|| root.parent().map(Path::to_path_buf))
}

#[must_use]
pub fn noted_places(registry: &impl startup::Registry) -> Vec<PathBuf> {
    CHANNELS
        .iter()
        .filter_map(|(_, root, _)| {
            let key = format!(r"Software\Microsoft\Windows\CurrentVersion\Uninstall\{root}");
            let Some(startup::Value::Text(at)) = registry.get(&key, "InstallLocation") else {
                return None;
            };
            let at = PathBuf::from(at);
            let named = at.is_absolute() && at.file_name()?.eq_ignore_ascii_case(root);
            named.then(|| at.parent().map(Path::to_path_buf))?
        })
        .collect()
}

#[must_use]
pub fn base(places: &[PathBuf], chosen: Option<&Path>, running: &[PhoenixInstall]) -> PathBuf {
    let same = |a: &Path, b: &Path| a.as_os_str().eq_ignore_ascii_case(b.as_os_str());
    let named = |dir: &Path| {
        let place = dir.ancestors().skip(1).take(2).find(|place| {
            find_installs(place).iter().any(|found| {
                same(&found.dir, dir) || found.dir.parent().is_some_and(|r| same(r, dir))
            })
        });
        place.map(Path::to_path_buf)
    };
    if let Some(place) = chosen.and_then(named) {
        return place;
    }
    let first = |a: &PhoenixInstall, b: &PhoenixInstall| {
        a.channel
            .cmp(&b.channel)
            .then_with(|| b.version.cmp(&a.version))
    };
    if let Some(place) = running
        .iter()
        .min_by(|a, b| first(a, b))
        .and_then(|found| place_of(found.dir.parent()?, places))
    {
        return place;
    }
    let newest = places
        .iter()
        .filter_map(|place| Some((place, find_installs(place).into_iter().next()?)))
        .min_by(|(_, a), (_, b)| first(a, b))
        .map(|(place, _)| place);
    newest
        .or_else(|| {
            places
                .iter()
                .find(|place| old_app::still_loading(place).is_some())
        })
        .or_else(|| places.iter().find(|place| handover::any_old_app(place)))
        .or_else(|| places.iter().find(|place| old_app::has_discord(place)))
        .or_else(|| places.first())
        .cloned()
        .unwrap_or_default()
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

#[must_use]
pub fn is_phoenix_distribution(root: &Path) -> bool {
    let text = std::fs::read_to_string(root.join("launcher_settings.toml")).unwrap_or_default();
    string_value(&text, "distribution")
        .map_or_else(|| started_phoenix(root), |chosen| chosen == "phoenix")
}

fn started_phoenix(root: &Path) -> bool {
    std::fs::read(root.join("updater_launcher.log")).is_ok_and(|log| {
        String::from_utf8_lossy(&log)
            .lines()
            .rfind(|line| line.starts_with("selected "))
            .is_some_and(|line| line.contains("\\phoenix-"))
    })
}

fn pointer_version(root: &Path) -> Option<Version> {
    let text = std::fs::read_to_string(root.join("install-state").join("phoenix.toml")).ok()?;
    Version::parse(string_value(&text, "next")?).ok()
}
