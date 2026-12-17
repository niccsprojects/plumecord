use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::time::Duration;

use semver::Version;
use serde::{Deserialize, Serialize};

use crate::DiscordChannel;
use crate::compat::RESTART_WINDOW;

pub const MAX_HOLD: Duration = Duration::from_hours(7 * 24);
pub const CHECK_EVERY: Duration = Duration::from_hours(1);
pub const SWITCH_VAR: &str = "DISCORD_DESKTOP_ENGINE_URL";
pub const SWITCH_VALUE: &str = "held-by-plumecord";
pub const CONF_KEY: &str = "hold_discord_updates";
pub const STATE: &str = "hold.json";
pub const RELEASE: &str = "hold-release.json";
const LOG_TAIL: u64 = 256 << 10;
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
    pub required: bool,
    pub checked_at: u64,
}

#[must_use]
pub fn parse_latest(json: &[u8], checked_at: u64) -> Option<Latest> {
    #[derive(Deserialize)]
    struct Feed {
        full: Full,
        #[serde(default)]
        required_update: bool,
    }
    #[derive(Deserialize)]
    struct Full {
        host_version: [u64; 3],
    }
    let feed: Feed = serde_json::from_slice(json).ok()?;
    let [major, minor, patch] = feed.full.host_version;
    Some(Latest {
        version: Version::new(major, minor, patch),
        required: feed.required_update,
        checked_at,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Verdict {
    Off,
    Holding,
    Offer,
    Asked,
    Required,
    Expired,
    TimedOut,
}

impl Verdict {
    #[must_use]
    pub const fn holds(self) -> bool {
        matches!(self, Self::Holding | Self::Offer)
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Inputs<'a> {
    pub enabled: bool,
    pub asked: bool,
    pub expired: bool,
    pub next: &'a Version,
    pub installed: &'a [Version],
    pub supported: &'a [Version],
    pub latest: Option<&'a Latest>,
    pub since: Option<u64>,
    pub now: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    pub start: Version,
    pub verdict: Verdict,
    pub since: u64,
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

#[must_use]
pub fn plan(inputs: &Inputs<'_>) -> Plan {
    let held = backstop(inputs.next, inputs.installed, inputs.supported);
    let newer = inputs.latest.filter(|latest| latest.version > *held);
    let current = inputs
        .latest
        .filter(|_| held == inputs.next && newer.is_none());
    let since = current
        .map(|latest| latest.checked_at)
        .or(inputs.since)
        .map_or(inputs.now, |since| since.min(inputs.now));
    let verdict = if !inputs.enabled {
        Verdict::Off
    } else if inputs.asked {
        Verdict::Asked
    } else if inputs.expired {
        Verdict::Expired
    } else if newer.is_some_and(|latest| latest.required) {
        Verdict::Required
    } else if inputs.now - since >= MAX_HOLD.as_secs() {
        Verdict::TimedOut
    } else if newer.is_some_and(|latest| inputs.supported.contains(&latest.version)) {
        Verdict::Offer
    } else {
        Verdict::Holding
    };
    Plan {
        start: if verdict.holds() { held } else { inputs.next }.clone(),
        verdict,
        since,
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HoldState {
    pub channel: String,
    pub running: Version,
    pub verdict: Verdict,
    pub held: bool,
    pub since: u64,
    pub latest: Option<Latest>,
}

impl HoldState {
    #[must_use]
    pub fn load(home: &Path) -> Option<Self> {
        serde_json::from_slice(&std::fs::read(home.join(STATE)).ok()?).ok()
    }

    pub fn save(&self, home: &Path) -> std::io::Result<()> {
        let bytes = serde_json::to_vec_pretty(self).map_err(std::io::Error::other)?;
        std::fs::write(home.join(STATE), bytes)
    }
}

#[derive(Serialize, Deserialize)]
struct Release {
    at: u64,
}

pub fn note_release(home: &Path, now: u64) -> std::io::Result<()> {
    let bytes = serde_json::to_vec(&Release { at: now }).map_err(std::io::Error::other)?;
    std::fs::write(home.join(RELEASE), bytes)
}

#[must_use]
pub fn take_release(home: &Path, now: u64) -> bool {
    let path = home.join(RELEASE);
    let Ok(bytes) = std::fs::read(&path) else {
        return false;
    };
    let _ = std::fs::remove_file(&path);
    serde_json::from_slice::<Release>(&bytes)
        .is_ok_and(|release| now.abs_diff(release.at) <= RESTART_WINDOW.as_secs())
}

#[must_use]
pub fn build_expired(channel_root: &Path) -> bool {
    let log = crate::data_dir(channel_root)
        .join("logs")
        .join("discord-desktop.log");
    let Ok(mut file) = std::fs::File::open(log) else {
        return false;
    };
    let len = file.metadata().map_or(0, |meta| meta.len());
    let mut tail = Vec::new();
    let read = file
        .seek(SeekFrom::Start(len.saturating_sub(LOG_TAIL)))
        .and_then(|_| file.take(LOG_TAIL).read_to_end(&mut tail));
    read.is_ok() && {
        let text = String::from_utf8_lossy(&tail);
        EXPIRY_MARKS.iter().any(|mark| text.contains(mark))
    }
}
