use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::time::Duration;

use semver::Version;
use serde::{Deserialize, Serialize};

use crate::DiscordChannel;

pub const CHECK_EVERY: Duration = Duration::from_hours(1);
pub const SWITCH_VAR: &str = "DISCORD_DESKTOP_ENGINE_URL";
pub const SWITCH_VALUE: &str = "held-by-plumecord";
pub const CONF_KEY: &str = "hold_discord_updates";
pub const STATE: &str = "hold.json";
pub const SUPPORT_CHECK_ARG: &str = "--support-check";
const LOG_TAIL: u64 = 256 << 10;
const STARTED_MARK: &str = "\"updater: selected\"";
const EXPIRY_MARKS: [&str; 2] = ["Build expired", "desktop_access_gate_blocked"];

#[must_use]
pub fn feed_url(channel: DiscordChannel) -> String {
    format!(
        "https://updates.discord.com/distributions/phoenix/manifests/latest?channel={}&platform=win&arch=x64",
        channel.name()
    )
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Latest {
    pub version: Version,
    pub checked_at: u64,
}

#[must_use]
pub fn parse_latest(json: &[u8], checked_at: u64) -> Option<Latest> {
    #[derive(Deserialize)]
    struct Feed {
        full: Full,
    }
    #[derive(Deserialize)]
    struct Full {
        host_version: [u64; 3],
    }
    let feed: Feed = serde_json::from_slice(json).ok()?;
    let [major, minor, patch] = feed.full.host_version;
    Some(Latest {
        version: Version::new(major, minor, patch),
        checked_at,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Verdict {
    Off,
    Holding,
    Supported,
    Open,
    Expired,
    MovedOff,
}

impl Verdict {
    #[must_use]
    pub const fn holds(self) -> bool {
        matches!(self, Self::Holding | Self::Expired)
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Inputs<'a> {
    pub channel: DiscordChannel,
    pub enabled: bool,
    pub expired: bool,
    pub next: &'a Version,
    pub installed: &'a [Version],
    pub supported: &'a [Version],
    pub latest: Option<&'a Latest>,
    pub moved_off: Option<&'a Version>,
    pub door: Option<&'a Door>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    pub start: Version,
    pub verdict: Verdict,
    pub door: Option<Door>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Door {
    pub engine: String,
    pub seen: Version,
    pub open: bool,
    pub fits: Option<Version>,
    pub unfit: Option<Version>,
    #[serde(default)]
    pub expired: bool,
}

impl Door {
    #[must_use]
    pub fn at_start(
        saved: Option<&HoldState>,
        engine: &str,
        next: &Version,
        expired: bool,
    ) -> Self {
        let new = |open, fits: Option<Version>| Self {
            engine: engine.to_owned(),
            seen: next.clone(),
            open: open || expired,
            fits: fits.filter(|_| !expired),
            unfit: None,
            expired,
        };
        let Some(saved) = saved else {
            return new(false, None);
        };
        let Some(door) = &saved.door else {
            let fits = saved.held.then(|| saved.running.clone());
            return new(*next <= saved.running, fits);
        };
        if !engine.is_empty() && door.engine != engine {
            let moved = *next > saved.running && door.unfit.as_ref() != Some(next);
            return new(!moved, door.fits.clone());
        }
        let moved = door.open && *next > door.seen;
        Self {
            seen: if moved || expired { next } else { &door.seen }.clone(),
            open: expired || door.open && !moved,
            expired,
            fits: door.fits.clone().filter(|_| !expired),
            ..door.clone()
        }
    }

    pub fn works(&mut self, build: &Version) {
        self.fits = (!self.expired).then(|| build.clone());
    }

    pub fn refuse(&mut self, build: &Version) {
        if self.fits.as_ref() == Some(build) {
            self.fits = None;
        }
    }

    #[must_use]
    pub fn older(&self, next: &Version, installed: &[Version]) -> Option<&Version> {
        self.fits.as_ref().filter(|fits| {
            self.unfit.as_ref() == Some(next) && *fits < next && installed.contains(fits)
        })
    }
}

fn backstop<'a>(next: &'a Version, installed: &'a [Version], supported: &[Version]) -> &'a Version {
    if supported.contains(next) {
        return next;
    }
    installed
        .iter()
        .filter(|build| *build < next && supported.contains(build))
        .max()
        .unwrap_or(next)
}

fn still_moved_off(
    channel: DiscordChannel,
    left: &Version,
    running: &Version,
    supported: &[Version],
) -> bool {
    let unlisted = channel != DiscordChannel::Stable && supported.is_empty();
    running <= left || !(unlisted || supported.contains(running))
}

#[must_use]
pub fn moved_off(
    home: &Path,
    channel: DiscordChannel,
    running: &Version,
    supported: &[Version],
) -> bool {
    HoldState::load_for(home, channel)
        .and_then(|saved| saved.moved_off)
        .is_some_and(|left| still_moved_off(channel, &left, running, supported))
}

#[must_use]
pub fn plan(inputs: &Inputs<'_>) -> Plan {
    let held = inputs
        .door
        .and_then(|door| door.older(inputs.next, inputs.installed))
        .unwrap_or_else(|| backstop(inputs.next, inputs.installed, inputs.supported));
    let newer = inputs.latest.filter(|latest| latest.version > *held);
    let verdict = if inputs
        .moved_off
        .is_some_and(|left| still_moved_off(inputs.channel, left, inputs.next, inputs.supported))
    {
        Verdict::MovedOff
    } else if !inputs.enabled {
        Verdict::Off
    } else if let Some(door) = inputs.door {
        if door.open {
            Verdict::Open
        } else {
            Verdict::Holding
        }
    } else if newer.is_some_and(|latest| inputs.supported.contains(&latest.version)) {
        Verdict::Supported
    } else if inputs.expired && (newer.is_some() || inputs.latest.is_none()) {
        Verdict::Expired
    } else {
        Verdict::Holding
    };
    Plan {
        start: if verdict.holds() || verdict == Verdict::Open {
            held
        } else {
            inputs.next
        }
        .clone(),
        verdict,
        door: inputs.door.cloned(),
    }
}

pub const MOVED_OFF_NOTICE: &str = "You chose to update Discord before Plumecord supports the new version, so Discord opens without Plumecord for now. Plumecord looks for an update every hour and asks you when it is ready.";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Told {
    Chosen,
    Build(Version),
}

#[must_use]
pub fn remind(told: Option<Told>, build: &Version, opened: bool) -> (Told, bool) {
    match told {
        None => (Told::Chosen, false),
        Some(Told::Build(seen)) if seen == *build => (Told::Build(seen), false),
        Some(_) if opened => (Told::Build(build.clone()), true),
        Some(told) => (told, false),
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HoldState {
    pub channel: String,
    pub running: Version,
    pub verdict: Verdict,
    pub held: bool,
    pub latest: Option<Latest>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub moved_off: Option<Version>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub told: Option<Told>,
    #[serde(default = "listed")]
    pub listed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub door: Option<Door>,
}

const fn listed() -> bool {
    true
}

impl HoldState {
    #[must_use]
    pub fn load(home: &Path) -> Option<Self> {
        serde_json::from_slice(&std::fs::read(home.join(STATE)).ok()?).ok()
    }

    #[must_use]
    pub fn load_for(home: &Path, channel: DiscordChannel) -> Option<Self> {
        Self::load(home).filter(|saved| saved.channel == channel.name())
    }

    pub fn save(&self, home: &Path) -> std::io::Result<()> {
        let bytes = serde_json::to_vec_pretty(self).map_err(std::io::Error::other)?;
        crate::write_atomic(&home.join(STATE), &bytes)
    }

    #[must_use]
    pub fn newer(&self) -> Option<&Version> {
        self.latest
            .as_ref()
            .map(|latest| &latest.version)
            .filter(|newest| **newest > self.running)
    }

    #[must_use]
    pub fn waiting(&self) -> bool {
        self.held && (self.verdict == Verdict::Expired || self.newer().is_some())
    }

    pub fn move_off(home: &Path) -> std::io::Result<()> {
        let mut state = Self::load(home)
            .ok_or_else(|| std::io::Error::other("the launcher wrote no hold state"))?;
        state.moved_off = Some(state.running.clone());
        state.verdict = Verdict::MovedOff;
        state.held = false;
        state.told = None;
        state.save(home)
    }
}

#[must_use]
pub fn build_expired(channel_root: &Path) -> bool {
    log_tail(channel_root).is_some_and(|text| marks_expiry(&text))
}

#[must_use]
pub fn this_build_expired(channel_root: &Path, build: &Version, ran: bool) -> bool {
    log_tail(channel_root).is_some_and(|text| expired_in(&text, build, ran))
}

#[must_use]
pub fn expired_in(log: &str, build: &Version, ran: bool) -> bool {
    let mut its = ran;
    log.lines().any(|line| {
        if line.contains(STARTED_MARK)
            && let Some(started) = version_in(line)
        {
            its = started == *build;
        }
        its && marks_expiry(line)
    })
}

fn version_in(line: &str) -> Option<Version> {
    let (_, rest) = line.split_once("\"version\":\"")?;
    Version::parse(rest.split_once('"')?.0).ok()
}

fn marks_expiry(text: &str) -> bool {
    EXPIRY_MARKS.iter().any(|mark| text.contains(mark))
}

fn log_tail(channel_root: &Path) -> Option<String> {
    let log = crate::data_dir(channel_root)
        .join("logs")
        .join("discord-desktop.log");
    let mut file = std::fs::File::open(log).ok()?;
    let len = file.metadata().map_or(0, |meta| meta.len());
    let mut tail = Vec::new();
    file.seek(SeekFrom::Start(len.saturating_sub(LOG_TAIL)))
        .and_then(|_| file.take(LOG_TAIL).read_to_end(&mut tail))
        .ok()?;
    Some(String::from_utf8_lossy(&tail).into_owned())
}
