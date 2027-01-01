use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use semver::Version;
use serde::{Deserialize, Serialize};

use crate::boot::{LastStart, Stage};
use crate::{DiscordChannel, PhoenixInstall, write_atomic};

pub const STRIKES_TO_QUARANTINE: u32 = 2;
pub const TRY_AGAIN: &str = "Discord closed twice right after it started with Plumecord, so it's open without it now. Try Plumecord again with your features off? Discord restarts, and a call you are in ends.";
pub const PROBE_UNFINISHED: &str = "probe did not finish";
pub const UPDATES_BY_SETUP: &str = "New versions come as a setup file for now";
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Quarantine {
    None,
    Unanswered,
    Declined,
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
        let bytes = serde_json::to_vec_pretty(self).map_err(std::io::Error::other)?;
        write_atomic(path, &bytes)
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

    pub fn forgive(&mut self) {
        for entry in [&mut self.stable, &mut self.ptb, &mut self.canary]
            .into_iter()
            .flatten()
        {
            entry.strikes = 0;
            entry.quarantined = false;
            entry.notified = false;
        }
    }

    #[must_use]
    pub fn quarantine(&self, channel: DiscordChannel, stamp: &BuildStamp) -> Quarantine {
        match self
            .entry(channel)
            .filter(|entry| entry.quarantined && entry.stamp == *stamp)
        {
            None => Quarantine::None,
            Some(entry) if entry.notified => Quarantine::Declined,
            Some(_) => Quarantine::Unanswered,
        }
    }

    pub fn answer(&mut self, channel: DiscordChannel, again: bool) {
        let Some(entry) = self
            .slot(channel)
            .as_mut()
            .filter(|entry| entry.quarantined)
        else {
            return;
        };
        entry.quarantined = !again;
        entry.notified = !again;
        if again {
            entry.strikes = STRIKES_TO_QUARANTINE - 1;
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
    std::fs::read(crate::data_dir(channel_root).join("boot-state"))
        .ok()
        .and_then(|bytes| serde_json::from_slice::<BootState>(&bytes).ok())
        .filter(|state| state.version == *version)
        .map_or(0, |state| state.attempts)
}

#[derive(Serialize, Deserialize)]
struct Restart {
    version: Version,
    at: u64,
    #[serde(default)]
    asked: bool,
    #[serde(default)]
    here: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Restarted {
    Unasked,
    Asked,
    Here,
}

fn unix_secs(time: SystemTime) -> u64 {
    time.duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
}

pub fn note_restart(
    home: &Path,
    exe: &Path,
    at: SystemTime,
    how: Restarted,
) -> std::io::Result<()> {
    let version = exe
        .parent()
        .and_then(crate::build_version)
        .ok_or_else(|| std::io::Error::other("Discord's build folder has no version"))?;
    let bytes = serde_json::to_vec(&Restart {
        version,
        at: unix_secs(at),
        asked: how == Restarted::Asked,
        here: how == Restarted::Here,
    })
    .map_err(std::io::Error::other)?;
    std::fs::write(home.join(RESTART), bytes)
}

pub fn forget_restart(home: &Path) {
    let _ = std::fs::remove_file(home.join(RESTART));
}

#[must_use]
pub fn restarted_here(home: &Path) -> bool {
    std::fs::read(home.join(RESTART))
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Restart>(&bytes).ok())
        .is_some_and(|restart| restart.here)
}

#[must_use]
pub fn take_restart(home: &Path, versions: &[Version], now: SystemTime) -> Option<Restarted> {
    let path = home.join(RESTART);
    let Ok(bytes) = std::fs::read(&path) else {
        return None;
    };
    let _ = std::fs::remove_file(&path);
    let restart = serde_json::from_slice::<Restart>(&bytes).ok()?;
    let recent = versions.contains(&restart.version)
        && unix_secs(now).abs_diff(restart.at) <= RESTART_WINDOW.as_secs();
    recent.then_some(if restart.asked {
        Restarted::Asked
    } else if restart.here {
        Restarted::Here
    } else {
        Restarted::Unasked
    })
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Boot<'a> {
    pub attempts: u32,
    pub intended: bool,
    pub asked: bool,
    pub alive: bool,
    pub last: Option<&'a LastStart>,
    pub logon: u64,
}

struct Judged {
    failed: bool,
    healthy: bool,
    foreign: bool,
}

fn judge(boot: &Boot<'_>, stamp: &BuildStamp) -> Judged {
    let last = boot.last.filter(|last| last.stamp == *stamp);
    let tried = boot.attempts >= 1;
    let unasked = tried && !boot.intended;
    let judged = |failed, healthy, foreign| Judged {
        failed,
        healthy,
        foreign,
    };
    match last.map(|last| last.stage) {
        Some(Stage::Failed) => judged(true, false, false),
        Some(Stage::Quit) => judged(false, true, false),
        Some(Stage::Steady) => judged(false, true, unasked),
        Some(Stage::Starting | Stage::EndedEarly | Stage::KeptOut) => judged(false, false, unasked),
        Some(Stage::Dropped) => judged(tried, !tried, false),
        Some(Stage::Hooked) if last.is_some_and(|last| last.logon != boot.logon) => {
            judged(false, !tried, false)
        }
        Some(Stage::Hooked) | None => judged(unasked, !tried, false),
    }
}

pub fn decide(
    channel: DiscordChannel,
    stamp: &BuildStamp,
    cache: &mut CompatCache,
    boot: &Boot<'_>,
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
    let judged = judge(boot, stamp);
    let reason = if entry.unfinished() {
        Reason::Unfinished
    } else if !entry.supported {
        Reason::Unsupported
    } else if entry.quarantined {
        Reason::Quarantined
    } else if boot.alive {
        return Launch::Inject;
    } else {
        let injected = std::mem::replace(&mut entry.last_injected, false);
        if injected && judged.healthy {
            entry.strikes = 0;
        }
        if injected && judged.failed {
            entry.strikes += 1;
        }
        if boot.asked {
            entry.strikes = entry.strikes.min(STRIKES_TO_QUARANTINE - 1);
        }
        if entry.strikes >= STRIKES_TO_QUARANTINE {
            entry.quarantined = true;
            entry.notified = false;
            Reason::Quarantined
        } else if !boot.asked && (judged.failed || judged.foreign) {
            return Launch::Clean {
                reason: Reason::BootGuard,
                notify: true,
            };
        } else {
            entry.last_injected = true;
            return Launch::Inject;
        }
    };
    let notify = !entry.notified;
    entry.notified |= reason != Reason::Quarantined;
    Launch::Clean { reason, notify }
}

#[must_use]
pub fn notice(reason: Reason, version: &Version, supported: &[Version]) -> String {
    match reason {
        Reason::Unsupported
            if !supported.is_empty() && supported.iter().all(|build| build > version) =>
        {
            format!(
                "Discord {version} is too old for this Plumecord, so it starts without Plumecord for now. Open Discord again once it has updated itself."
            )
        }
        Reason::Unsupported => format!(
            "Plumecord does not support Discord {version} yet, so Discord starts without it for now. You don't have to do anything. Plumecord looks for an update by itself and comes back once there is one."
        ),
        Reason::Unfinished => format!(
            "Plumecord could not finish checking Discord {version}, so Discord starts without Plumecord this time. Start Discord again and Plumecord checks it once more."
        ),
        Reason::BootGuard => format!(
            "Discord {version} did not finish its last start, so it runs without Plumecord this time. To use Plumecord again, close Discord and open it again."
        ),
        Reason::Quarantined | Reason::Asked => String::new(),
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
