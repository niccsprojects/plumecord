#![forbid(unsafe_code)]

use std::path::{Path, PathBuf};

pub mod compat;

use semver::Version;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum DiscordChannel {
    Stable,
    Ptb,
    Canary,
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
    let mut builds: Vec<PhoenixInstall> = std::fs::read_dir(&root)
        .ok()?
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
        .collect();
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

fn build_version(dir: &Path) -> Option<Version> {
    Version::parse(dir.file_name()?.to_str()?.strip_prefix("phoenix-")?).ok()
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
