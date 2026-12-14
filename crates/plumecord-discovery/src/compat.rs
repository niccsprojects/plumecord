use std::io::Write;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use semver::Version;
use serde::{Deserialize, Serialize};

use crate::{DiscordChannel, PhoenixInstall};

pub const STRIKES_TO_QUARANTINE: u32 = 2;
pub const PROBE_UNFINISHED: &str = "probe did not finish";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BuildStamp {
    pub version: Version,
    pub exe_len: u64,
    pub exe_modified_ns: u128,
    pub engine: String,
}

impl BuildStamp {
    pub fn of(install: &PhoenixInstall, engine: &str) -> std::io::Result<Self> {
        let meta = std::fs::metadata(&install.exe)?;
        let exe_modified_ns = meta
            .modified()?
            .duration_since(UNIX_EPOCH)
            .map_err(std::io::Error::other)?
            .as_nanos();
        Ok(Self {
            version: install.version.clone(),
            exe_len: meta.len(),
            exe_modified_ns,
            engine: engine.to_owned(),
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Probe {
    Supported,
    Unsupported { missing: Vec<String> },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Reason {
    Unsupported,
    BootGuard,
    Quarantined,
    Asked,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Launch {
    Inject,
    Clean { reason: Reason, notify: bool },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[expect(clippy::struct_excessive_bools)]
pub struct ChannelEntry {
    pub stamp: BuildStamp,
    pub supported: bool,
    pub missing: Vec<String>,
    pub strikes: u32,
    pub quarantined: bool,
    pub notified: bool,
    pub last_injected: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CompatCache {
    stable: Option<ChannelEntry>,
    ptb: Option<ChannelEntry>,
    canary: Option<ChannelEntry>,
}

impl CompatCache {
    #[must_use]
    pub fn load(path: &Path) -> Self {
        std::fs::read(path)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        let mut tmp = path.as_os_str().to_owned();
        tmp.push(format!(".{}.tmp", std::process::id()));
        let tmp = PathBuf::from(tmp);
        let bytes = serde_json::to_vec_pretty(self).map_err(std::io::Error::other)?;
        let written = std::fs::File::create(&tmp).and_then(|mut file| {
            file.write_all(&bytes)?;
            file.sync_all()
        });
        written
            .and_then(|()| std::fs::rename(&tmp, path))
            .inspect_err(|_| {
                let _ = std::fs::remove_file(&tmp);
            })
    }

    #[must_use]
    pub const fn entry(&self, channel: DiscordChannel) -> Option<&ChannelEntry> {
        match channel {
            DiscordChannel::Stable => self.stable.as_ref(),
            DiscordChannel::Ptb => self.ptb.as_ref(),
            DiscordChannel::Canary => self.canary.as_ref(),
        }
    }

    #[must_use]
    pub fn provisional(&self, channel: DiscordChannel, stamp: &BuildStamp) -> Option<Self> {
        if self
            .entry(channel)
            .is_some_and(|entry| entry.stamp == *stamp)
        {
            return None;
        }
        let mut pending = self.clone();
        *pending.slot(channel) = Some(ChannelEntry {
            stamp: stamp.clone(),
            supported: false,
            missing: vec![PROBE_UNFINISHED.to_owned()],
            strikes: 0,
            quarantined: false,
            notified: false,
            last_injected: false,
        });
        Some(pending)
    }

    pub const fn mark_injected(&mut self, channel: DiscordChannel) {
        if let Some(entry) = self.slot(channel) {
            entry.last_injected = true;
        }
    }

    const fn slot(&mut self, channel: DiscordChannel) -> &mut Option<ChannelEntry> {
        match channel {
            DiscordChannel::Stable => &mut self.stable,
            DiscordChannel::Ptb => &mut self.ptb,
            DiscordChannel::Canary => &mut self.canary,
        }
    }
}

#[derive(Deserialize)]
struct BootState {
    version: Version,
    attempts: u32,
}

#[must_use]
pub fn boot_attempts(channel_root: &Path, version: &Version) -> u32 {
    let mut files = vec![channel_root.join("phoenix").join("boot-state")];
    if let (Some(parent), Some(name)) = (channel_root.parent(), channel_root.file_name()) {
        let mut data = name.to_owned();
        data.push("-PhoenixData");
        files.push(parent.join(data).join("boot-state"));
    }
    files
        .iter()
        .filter_map(|file| {
            let state: BootState = serde_json::from_slice(&std::fs::read(file).ok()?).ok()?;
            (state.version == *version).then_some(state.attempts)
        })
        .max()
        .unwrap_or(0)
}

pub fn decide(
    channel: DiscordChannel,
    stamp: &BuildStamp,
    cache: &mut CompatCache,
    attempts: u32,
    alive: bool,
    probe: impl FnOnce() -> Probe,
) -> Launch {
    let slot = cache.slot(channel);
    let entry = match slot {
        Some(entry) if entry.stamp == *stamp => entry,
        slot => {
            let (supported, missing) = match catch_unwind(AssertUnwindSafe(probe)) {
                Ok(Probe::Supported) => (true, Vec::new()),
                Ok(Probe::Unsupported { missing }) => (false, missing),
                Err(_) => (false, vec!["probe panicked".to_owned()]),
            };
            slot.insert(ChannelEntry {
                stamp: stamp.clone(),
                supported,
                missing,
                strikes: 0,
                quarantined: false,
                notified: false,
                last_injected: false,
            })
        }
    };
    let reason = if !entry.supported {
        Reason::Unsupported
    } else if entry.quarantined {
        Reason::Quarantined
    } else if alive {
        return Launch::Inject;
    } else if attempts >= 1 {
        let struck = entry.last_injected;
        entry.last_injected = false;
        if struck {
            entry.strikes += 1;
        }
        if entry.strikes < STRIKES_TO_QUARANTINE {
            return Launch::Clean {
                reason: Reason::BootGuard,
                notify: false,
            };
        }
        entry.quarantined = true;
        entry.notified = false;
        Reason::Quarantined
    } else {
        if entry.last_injected {
            entry.strikes = 0;
        }
        entry.last_injected = true;
        return Launch::Inject;
    };
    let notify = !entry.notified;
    entry.notified = true;
    Launch::Clean { reason, notify }
}

#[must_use]
pub fn notice(reason: Reason, version: &Version) -> String {
    match reason {
        Reason::Unsupported => format!(
            "Plumecord is waiting for support for this Discord build ({version}). Discord starts without Plumecord until an update arrives."
        ),
        Reason::Quarantined => format!(
            "Discord {version} did not start cleanly with Plumecord twice. Discord starts without Plumecord until either one updates."
        ),
        Reason::BootGuard | Reason::Asked => String::new(),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum UpdateOutcome {
    Current,
    Updated,
    Failed,
    Off,
    Unpinned,
    Unchecked,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum LaunchKind {
    Inject,
    Unsupported,
    BootGuard,
    Quarantined,
    Asked,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Status {
    pub checked_at: u64,
    pub update: UpdateOutcome,
    pub detail: String,
    pub discord: Version,
    pub launch: LaunchKind,
}
