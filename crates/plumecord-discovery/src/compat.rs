use std::io::Write;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use semver::Version;
use serde::{Deserialize, Serialize};

use crate::{DiscordChannel, PhoenixInstall};

pub const STRIKES_TO_QUARANTINE: u32 = 2;
pub const PROBE_UNFINISHED: &str = "probe did not finish";
pub const UPDATE_CHECK_FAILED: &str = "The update check did not finish";
pub const UPDATE_ROLLED_BACK: &str = "The update was rolled back";
pub const UPDATE_NOT_INSTALLED: &str = "The update could not be installed";
pub const RESTART: &str = "restart.json";
pub const RESTART_WINDOW: Duration = Duration::from_secs(120);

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
    Unfinished,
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
    #[serde(default)]
    pub injected_engine: Option<String>,
}

impl ChannelEntry {
    fn unfinished(&self) -> bool {
        self.missing == [PROBE_UNFINISHED]
    }

    fn settled(&self, stamp: &BuildStamp) -> bool {
        self.stamp == *stamp && !(self.notified && self.unfinished())
    }

    fn running_engine(self) -> Option<String> {
        self.injected_engine
            .or_else(|| self.last_injected.then_some(self.stamp.engine))
    }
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
            .is_some_and(|entry| entry.settled(stamp))
        {
            return None;
        }
        let mut pending = self.clone();
        let slot = pending.slot(channel);
        let injected_engine = slot.take().and_then(ChannelEntry::running_engine);
        *slot = Some(ChannelEntry {
            stamp: stamp.clone(),
            supported: false,
            missing: vec![PROBE_UNFINISHED.to_owned()],
            strikes: 0,
            quarantined: false,
            notified: false,
            last_injected: false,
            injected_engine,
        });
        Some(pending)
    }

    pub fn mark_injected(&mut self, channel: DiscordChannel) {
        if let Some(entry) = self.slot(channel) {
            entry.last_injected = true;
            entry.injected_engine = Some(entry.stamp.engine.clone());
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

#[derive(Serialize, Deserialize)]
struct Restart {
    version: Version,
    at: u64,
}

fn unix_secs(time: SystemTime) -> u64 {
    time.duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
}

pub fn note_restart(home: &Path, exe: &Path, at: SystemTime) -> std::io::Result<()> {
    let version = exe
        .parent()
        .and_then(crate::build_version)
        .ok_or_else(|| std::io::Error::other("Discord's build folder has no version"))?;
    let bytes = serde_json::to_vec(&Restart {
        version,
        at: unix_secs(at),
    })
    .map_err(std::io::Error::other)?;
    std::fs::write(home.join(RESTART), bytes)
}

#[must_use]
pub fn take_restart(home: &Path, version: &Version, now: SystemTime) -> bool {
    let path = home.join(RESTART);
    let Ok(bytes) = std::fs::read(&path) else {
        return false;
    };
    let _ = std::fs::remove_file(&path);
    serde_json::from_slice::<Restart>(&bytes).is_ok_and(|restart| {
        restart.version == *version
            && unix_secs(now).abs_diff(restart.at) <= RESTART_WINDOW.as_secs()
    })
}

pub fn decide(
    channel: DiscordChannel,
    stamp: &BuildStamp,
    cache: &mut CompatCache,
    attempts: u32,
    intended: bool,
    alive: bool,
    probe: impl FnOnce() -> Probe,
) -> Launch {
    let slot = cache.slot(channel);
    let entry = match slot {
        Some(entry) if entry.settled(stamp) => entry,
        slot => {
            let (supported, missing) = match catch_unwind(AssertUnwindSafe(probe)) {
                Ok(Probe::Supported) => (true, Vec::new()),
                Ok(Probe::Unsupported { missing }) => (false, missing),
                Err(_) => (false, vec!["probe panicked".to_owned()]),
            };
            let injected_engine = slot.take().and_then(ChannelEntry::running_engine);
            slot.insert(ChannelEntry {
                stamp: stamp.clone(),
                supported,
                missing,
                strikes: 0,
                quarantined: false,
                notified: false,
                last_injected: false,
                injected_engine,
            })
        }
    };
    let reason = if entry.unfinished() {
        Reason::Unfinished
    } else if !entry.supported {
        Reason::Unsupported
    } else if entry.quarantined {
        Reason::Quarantined
    } else if alive {
        return Launch::Inject;
    } else if attempts >= 1 && !intended {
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
        if entry.last_injected && attempts == 0 {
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
        Reason::Unfinished => format!(
            "Plumecord could not finish checking Discord {version}, so Discord starts without Plumecord this time. Start Discord again and Plumecord checks it once more."
        ),
        Reason::Quarantined => format!(
            "Discord {version} did not start cleanly with Plumecord twice. Discord starts without Plumecord until either one updates."
        ),
        Reason::BootGuard | Reason::Asked => String::new(),
    }
}

#[must_use]
pub fn restart_needed(
    entry: Option<&ChannelEntry>,
    installed_engine: &str,
    injected_alive: bool,
) -> bool {
    injected_alive
        && entry
            .and_then(|entry| entry.injected_engine.as_deref())
            .is_some_and(|running| running != installed_engine)
}

#[must_use]
pub fn restart_question(installed: &str) -> String {
    format!(
        "Plumecord was updated to {installed}. Restart Discord to finish the update? A call you are in will end."
    )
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
    #[serde(default)]
    pub restart_pending: bool,
}
