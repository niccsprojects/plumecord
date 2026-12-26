use std::io;
use std::path::Path;
use std::time::Duration;

use semver::Version;

use crate::compat::{LaunchKind, Quarantine, Status};

pub const ACT_WINDOW: Duration = Duration::from_secs(20);
pub const SIGN_IN_WINDOW: Duration = Duration::from_mins(1);
pub const RATE_WINDOW: Duration = Duration::from_mins(30);
pub const RATE_LIMIT: usize = 2;
pub const PAUSE: Duration = Duration::from_mins(10);
pub const STARTS: &str = "starts.txt";
pub const ANSWERS: &str = "answers.txt";
const STOPS: &str = "helper-stops.txt";
const STOP_WINDOW: Duration = Duration::from_mins(10);
const STOP_LIMIT: usize = 3;
const KEEP: usize = 16;

#[derive(Debug, Clone, Copy)]
#[expect(clippy::struct_excessive_bools)]
pub struct Start<'a> {
    pub by_launcher: bool,
    pub plumecord_running: bool,
    pub plumecord_starting: bool,
    pub plain_in_use: bool,
    pub moved_off: bool,
    pub listed: bool,
    pub existing: bool,
    pub signing_in: bool,
    pub untouched: bool,
    pub quarantine: Quarantine,
    pub age: Duration,
    pub build: &'a Version,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Response {
    Ignore,
    Restart,
    Offer,
    TryAgain,
    Yield,
}

#[derive(Debug, Default)]
pub struct Backoff {
    acted: Vec<u64>,
    failed: Option<u64>,
}

impl Backoff {
    pub const fn failed(&mut self, now: u64) {
        self.failed = Some(now);
    }

    pub fn ran_well(&mut self) {
        self.acted.clear();
    }

    #[must_use]
    pub fn stopped(&self, now: u64) -> bool {
        self.failed
            .is_some_and(|at| now.saturating_sub(at) < PAUSE.as_secs())
    }
}

#[must_use]
pub fn decide(
    start: &Start<'_>,
    always: bool,
    last: Option<&Status>,
    backoff: &mut Backoff,
    now: u64,
) -> Response {
    let window = if start.untouched {
        Duration::MAX
    } else if start.signing_in || !start.existing {
        SIGN_IN_WINDOW
    } else {
        ACT_WINDOW
    };
    if start.plumecord_starting
        && !start.by_launcher
        && !start.plain_in_use
        && always
        && start.age <= window
    {
        return Response::Yield;
    }
    if start.plumecord_running || start.moved_off || backoff.stopped(now) {
        return Response::Ignore;
    }
    match start.quarantine {
        Quarantine::Unanswered if always || start.by_launcher || !start.existing => {
            return Response::TryAgain;
        }
        Quarantine::Unanswered | Quarantine::Declined => return Response::Ignore,
        Quarantine::None => {}
    }
    if start.by_launcher {
        return Response::Ignore;
    }
    let started_clean = |last: &Status| {
        let clean = match last.launch {
            LaunchKind::Unsupported => !start.listed,
            LaunchKind::Quarantined
            | LaunchKind::BootGuard
            | LaunchKind::Inject
            | LaunchKind::Asked => false,
        };
        clean && last.discord == *start.build
    };
    if last.is_some_and(started_clean) {
        return Response::Ignore;
    }
    if start.existing && !always {
        return Response::Ignore;
    }
    if !always || start.plain_in_use || start.age > window {
        return Response::Offer;
    }
    backoff
        .acted
        .retain(|at| now.saturating_sub(*at) < RATE_WINDOW.as_secs());
    if backoff.acted.len() >= RATE_LIMIT {
        return Response::Offer;
    }
    backoff.acted.push(now);
    Response::Restart
}

fn stops(home: &Path, now: u64) -> Vec<u64> {
    std::fs::read_to_string(home.join(STOPS))
        .unwrap_or_default()
        .lines()
        .filter_map(|at| at.parse().ok())
        .filter(|at| now.abs_diff(*at) < STOP_WINDOW.as_secs())
        .collect()
}

#[must_use]
pub fn may_return(home: &Path, now: u64) -> bool {
    let mut stops = stops(home, now);
    stops.push(now);
    let text = stops
        .iter()
        .map(u64::to_string)
        .collect::<Vec<_>>()
        .join("\n");
    crate::write_atomic(&home.join(STOPS), text.as_bytes()).is_ok() && stops.len() <= STOP_LIMIT
}

#[must_use]
pub fn rests(home: &Path, now: u64) -> bool {
    stops(home, now).len() > STOP_LIMIT
}

pub fn forget_stops(home: &Path) {
    let _ = std::fs::remove_file(home.join(STOPS));
}

#[must_use]
pub fn without_names(text: &str, names: &[String]) -> String {
    let plain = |word: &str| {
        let lower = word.to_lowercase();
        let bare = lower.trim_matches(|c: char| !c.is_alphanumeric());
        let known = names
            .iter()
            .any(|name| bare == name || name.len() > 2 && lower.contains(name));
        if word.contains(['\\', '/']) {
            "<path>".to_owned()
        } else if known {
            "<name>".to_owned()
        } else if word.chars().filter(char::is_ascii_digit).count() > 9 {
            "<number>".to_owned()
        } else {
            word.to_owned()
        }
    };
    text.split_whitespace()
        .take(40)
        .map(plain)
        .collect::<Vec<_>>()
        .join(" ")
}

fn line(pid: u32, created: u64) -> String {
    format!("{pid} {created}")
}

fn record(home: &Path, file: &str, pid: u32, created: u64) -> io::Result<()> {
    let path = home.join(file);
    let old = std::fs::read_to_string(&path).unwrap_or_default();
    let kept: Vec<&str> = old.lines().collect();
    let mut text = String::new();
    for kept in &kept[kept.len().saturating_sub(KEEP - 1)..] {
        text.push_str(kept);
        text.push('\n');
    }
    text.push_str(&line(pid, created));
    text.push('\n');
    crate::write_atomic(&path, text.as_bytes())
}

fn recorded(home: &Path, file: &str, pid: u32, created: u64) -> bool {
    let wanted = line(pid, created);
    std::fs::read_to_string(home.join(file))
        .is_ok_and(|text| text.lines().any(|line| line == wanted))
}

pub fn record_start(home: &Path, pid: u32, created: u64) -> io::Result<()> {
    record(home, STARTS, pid, created)
}

#[must_use]
pub fn started_by_launcher(home: &Path, pid: u32, created: u64) -> bool {
    recorded(home, STARTS, pid, created)
}

#[must_use]
pub fn answered(home: &Path, pid: u32, created: u64) -> bool {
    recorded(home, ANSWERS, pid, created)
}

pub fn record_answer(home: &Path, pid: u32, created: u64) -> io::Result<()> {
    record(home, ANSWERS, pid, created)
}

#[must_use]
pub fn first_offer(home: &Path, pid: u32, created: u64) -> bool {
    !answered(home, pid, created) && record_answer(home, pid, created).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compat::UpdateOutcome;

    #[test]
    fn after_three_returns_in_ten_minutes_the_helper_stays_away() {
        let home = tempfile::tempdir().unwrap();
        let home = home.path();
        for at in [1000, 1001, 1200] {
            assert!(may_return(home, at) && !rests(home, at));
        }
        assert!(!may_return(home, 1300) && rests(home, 1300));
        assert!(!rests(home, 1700) && may_return(home, 1700));
    }

    #[test]
    fn a_discord_in_use_is_asked_about_and_one_that_keeps_ending_is_left_open() {
        let build = Version::new(2, 0, 101_652);
        let start = Start {
            by_launcher: false,
            plumecord_running: false,
            plumecord_starting: false,
            plain_in_use: false,
            moved_off: false,
            listed: true,
            existing: false,
            signing_in: false,
            untouched: false,
            quarantine: Quarantine::None,
            age: Duration::from_secs(2),
            build: &build,
        };
        let last = |launch| Status {
            checked_at: 0,
            update: UpdateOutcome::Current,
            detail: String::new(),
            discord: build.clone(),
            launch,
            restart_pending: false,
        };
        let mut backoff = Backoff::default();
        let mut see = |start: &Start<'_>, launch, at| {
            decide(start, true, Some(&last(launch)), &mut backoff, at)
        };
        let in_use = Start {
            existing: true,
            age: ACT_WINDOW + Duration::from_secs(1),
            ..start
        };
        assert_eq!(see(&in_use, LaunchKind::Inject, 0), Response::Offer);
        assert_eq!(see(&start, LaunchKind::Inject, 10), Response::Restart);
        assert_eq!(see(&start, LaunchKind::BootGuard, 20), Response::Restart);
        let twice = Start {
            by_launcher: true,
            quarantine: Quarantine::Unanswered,
            ..start
        };
        assert_eq!(see(&twice, LaunchKind::Quarantined, 30), Response::TryAgain);
        let declined = Start {
            by_launcher: false,
            quarantine: Quarantine::Declined,
            ..start
        };
        assert_eq!(
            see(&declined, LaunchKind::Quarantined, 30),
            Response::Ignore
        );
        assert_eq!(see(&start, LaunchKind::Inject, 40), Response::Offer);
        let beside = Start {
            plain_in_use: true,
            ..start
        };
        assert_eq!(see(&beside, LaunchKind::Inject, 1000), Response::Offer);
        backoff.ran_well();
        assert_eq!(
            decide(&start, true, None, &mut backoff, 1000),
            Response::Restart
        );
        backoff.failed(1000);
        let mut after = |at| decide(&start, true, None, &mut backoff, at);
        assert_eq!(after(1001), Response::Ignore);
        assert_eq!(after(1000 + PAUSE.as_secs()), Response::Restart);
    }
}
