use std::io;
use std::path::Path;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::compat::BuildStamp;

pub const LAST_START: &str = "last-start.json";
pub const UNCLEAN_STARTS: &str = "unclean-starts";
pub const SAFE_NEXT: &str = "safe-mode-next";
pub const AFTER_FAILED_STARTS: &str = "after failed starts";
pub const STILL_STARTING: &str =
    "Discord is still starting with Plumecord. The first start after an update can take a minute.";
pub const DID_NOT_FINISH: &str = "Discord did not finish starting with Plumecord.\n\nEnd it and start Discord without Plumecord this time?";

pub const KEPT_OUT: &str = "Windows or an antivirus kept Plumecord out of Discord, so Discord is open without it.\n\nAllow Plumecord in your antivirus, then close Discord and open it again. It can't run on a PC with Smart App Control on, or where the owner blocks unknown programs.";

const FIRST_CRASH_CODE: u32 = 0xC000_0000;
const CTRL_C_EXIT: u32 = 0xC000_013A;
const DLL_INIT_FAILED: u32 = 0xC000_0142;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    pub hung: Duration,
    pub steady: Duration,
}

pub const LIMITS: Limits = Limits {
    hung: Duration::from_secs(90),
    steady: Duration::from_secs(45),
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Stage {
    Starting,
    Hooked,
    Steady,
    Quit,
    EndedEarly,
    Dropped,
    Failed,
    KeptOut,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    Overdue,
    KeptOut,
    Hooked,
    Steady,
    Exited { code: u32, signing_out: bool },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LastStart {
    pub stamp: BuildStamp,
    pub pid: u32,
    pub created: u64,
    pub logon: u64,
    pub waited_ms: u64,
    pub stage: Stage,
}

const fn crashed(code: u32) -> bool {
    code >= FIRST_CRASH_CODE && code != CTRL_C_EXIT && code != DLL_INIT_FAILED
}

impl LastStart {
    #[must_use]
    pub fn begin(
        before: Option<&Self>,
        stamp: &BuildStamp,
        pid: u32,
        created: u64,
        logon: u64,
    ) -> Self {
        let waited_ms = before
            .filter(|last| {
                last.stamp == *stamp && matches!(last.stage, Stage::Starting | Stage::EndedEarly)
            })
            .map_or(0, |last| last.waited_ms);
        Self {
            stamp: stamp.clone(),
            pid,
            created,
            logon,
            waited_ms,
            stage: Stage::Starting,
        }
    }

    #[must_use]
    pub fn after(&self, event: Event, age: Duration, limits: Limits) -> Self {
        let mut next = self.clone();
        next.stage = match (self.stage, event) {
            (
                _,
                Event::Exited {
                    signing_out: true, ..
                },
            ) => self.stage,
            (Stage::Starting, Event::Overdue) => Stage::Failed,
            (Stage::Starting, Event::KeptOut) => Stage::KeptOut,
            (Stage::Starting | Stage::Failed, Event::Hooked) => Stage::Hooked,
            (Stage::Hooked, Event::Steady) => Stage::Steady,
            (Stage::Hooked, Event::Exited { code: 0, .. }) => Stage::Quit,
            (Stage::Hooked, Event::Exited { .. }) => Stage::Dropped,
            (Stage::Starting, Event::Exited { code, .. }) => {
                next.waited_ms = self
                    .waited_ms
                    .saturating_add(u64::try_from(age.as_millis()).unwrap_or(u64::MAX));
                if crashed(code) || Duration::from_millis(next.waited_ms) >= limits.hung {
                    Stage::Failed
                } else {
                    Stage::EndedEarly
                }
            }
            (stage, _) => stage,
        };
        next
    }

    #[must_use]
    pub fn load(home: &Path) -> Option<Self> {
        serde_json::from_slice(&std::fs::read(home.join(LAST_START)).ok()?).ok()
    }

    pub fn save(&self, home: &Path) -> io::Result<()> {
        let bytes = serde_json::to_vec_pretty(self).map_err(io::Error::other)?;
        crate::write_atomic(&home.join(LAST_START), &bytes)
    }

    pub fn update(&self, home: &Path) -> io::Result<()> {
        if Self::load(home).is_some_and(|now| (now.pid, now.created) == (self.pid, self.created)) {
            self.save(home)
        } else {
            Ok(())
        }
    }

    pub fn forget(home: &Path) {
        let _ = std::fs::remove_file(home.join(LAST_START));
    }
}
