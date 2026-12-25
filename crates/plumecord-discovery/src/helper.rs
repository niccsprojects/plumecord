use std::io;
use std::path::Path;
use std::time::Duration;

use semver::Version;

use crate::compat::{LaunchKind, Status};

pub const ACT_WINDOW: Duration = Duration::from_secs(20);
pub const SIGN_IN_WINDOW: Duration = Duration::from_mins(1);
pub const RATE_WINDOW: Duration = Duration::from_mins(5);
pub const RATE_LIMIT: usize = 2;
pub const STARTS: &str = "starts.txt";
pub const OFFERS: &str = "offers.txt";
const KEEP: usize = 16;

#[derive(Debug, Clone, Copy)]
#[expect(clippy::struct_excessive_bools)]
pub struct Start<'a> {
    pub by_launcher: bool,
    pub plumecord_running: bool,
    pub plumecord_starting: bool,
    pub moved_off: bool,
    pub listed: bool,
    pub existing: bool,
    pub signing_in: bool,
    pub age: Duration,
    pub build: &'a Version,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Response {
    Ignore,
    Restart,
    Offer,
    Yield,
}

#[derive(Debug, Default)]
pub struct Backoff {
    acted: Vec<u64>,
    stopped: bool,
}

impl Backoff {
    pub const fn failed(&mut self) {
        self.stopped = true;
    }

    #[must_use]
    pub const fn stopped(&self) -> bool {
        self.stopped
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
    let window = if start.signing_in {
        SIGN_IN_WINDOW
    } else {
        ACT_WINDOW
    };
    if start.plumecord_starting && !start.by_launcher && always && start.age <= window {
        return Response::Yield;
    }
    if start.by_launcher || start.plumecord_running || start.moved_off || backoff.stopped {
        return Response::Ignore;
    }
    let started_clean = |last: &Status| {
        let clean = match last.launch {
            LaunchKind::Unsupported => !start.listed,
            LaunchKind::BootGuard | LaunchKind::Quarantined => true,
            LaunchKind::Inject | LaunchKind::Asked => false,
        };
        clean && last.discord == *start.build
    };
    if last.is_some_and(started_clean) {
        return Response::Ignore;
    }
    if start.existing && !always {
        return Response::Ignore;
    }
    if !always || start.age > window {
        return Response::Offer;
    }
    backoff
        .acted
        .retain(|at| now.saturating_sub(*at) < RATE_WINDOW.as_secs());
    if backoff.acted.len() >= RATE_LIMIT {
        backoff.stopped = true;
        return Response::Ignore;
    }
    backoff.acted.push(now);
    Response::Restart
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
pub fn first_offer(home: &Path, pid: u32, created: u64) -> bool {
    !recorded(home, OFFERS, pid, created) && record(home, OFFERS, pid, created).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compat::UpdateOutcome;

    const NOW: u64 = 1_800_000_000;

    fn build() -> Version {
        Version::new(2, 0, 101_652)
    }

    fn vanilla(build: &Version, age: u64) -> Start<'_> {
        Start {
            by_launcher: false,
            plumecord_running: false,
            plumecord_starting: false,
            moved_off: false,
            listed: false,
            existing: false,
            signing_in: false,
            age: Duration::from_secs(age),
            build,
        }
    }

    fn status(launch: LaunchKind, discord: Version) -> Status {
        Status {
            checked_at: NOW,
            update: UpdateOutcome::Current,
            detail: String::new(),
            discord,
            launch,
            restart_pending: false,
        }
    }

    #[test]
    fn launcher_starts_and_hand_offs_are_left_alone() {
        let build = build();
        let mut backoff = Backoff::default();
        for start in [
            Start {
                by_launcher: true,
                ..vanilla(&build, 1)
            },
            Start {
                plumecord_running: true,
                ..vanilla(&build, 1)
            },
        ] {
            assert_eq!(
                decide(&start, true, None, &mut backoff, NOW),
                Response::Ignore
            );
            assert_eq!(
                decide(&start, false, None, &mut backoff, NOW),
                Response::Ignore
            );
        }
        assert!(!backoff.stopped());
    }

    #[test]
    fn a_vanilla_start_gives_way_to_a_plumecord_start_in_progress() {
        let build = build();
        let starting = Start {
            plumecord_running: true,
            plumecord_starting: true,
            ..vanilla(&build, 2)
        };
        let answer =
            |start: &Start<'_>, always| decide(start, always, None, &mut Backoff::default(), NOW);
        assert_eq!(answer(&starting, true), Response::Yield);
        assert_eq!(answer(&starting, false), Response::Ignore);
        for start in [
            Start {
                by_launcher: true,
                ..starting
            },
            Start {
                age: ACT_WINDOW + Duration::from_secs(1),
                ..starting
            },
            Start {
                plumecord_starting: false,
                ..starting
            },
        ] {
            assert_eq!(answer(&start, true), Response::Ignore);
        }
    }

    #[test]
    fn a_vanilla_start_in_the_window_restarts_and_a_late_one_is_offered() {
        let build = build();
        let mut backoff = Backoff::default();
        assert_eq!(
            decide(&vanilla(&build, 2), true, None, &mut backoff, NOW),
            Response::Restart
        );
        assert_eq!(
            decide(
                &vanilla(&build, ACT_WINDOW.as_secs()),
                true,
                None,
                &mut Backoff::default(),
                NOW
            ),
            Response::Restart
        );
        assert_eq!(
            decide(
                &vanilla(&build, ACT_WINDOW.as_secs() + 1),
                true,
                None,
                &mut Backoff::default(),
                NOW
            ),
            Response::Offer
        );
        for launch in [LaunchKind::Inject, LaunchKind::Asked] {
            let last = status(launch, build.clone());
            assert_eq!(
                decide(
                    &vanilla(&build, 1),
                    true,
                    Some(&last),
                    &mut Backoff::default(),
                    NOW
                ),
                Response::Restart
            );
        }
    }

    #[test]
    fn a_build_that_a_release_lists_since_gets_plumecord_back() {
        let build = build();
        let listed = Start {
            listed: true,
            ..vanilla(&build, 1)
        };
        let answer = |start: &Start<'_>, launch| {
            let last = status(launch, build.clone());
            decide(start, true, Some(&last), &mut Backoff::default(), NOW)
        };
        assert_eq!(answer(&listed, LaunchKind::Unsupported), Response::Restart);
        assert_eq!(answer(&listed, LaunchKind::Quarantined), Response::Ignore);
        assert_eq!(
            answer(&vanilla(&build, 1), LaunchKind::Unsupported),
            Response::Ignore
        );
    }

    #[test]
    fn with_the_setting_off_every_vanilla_start_is_offered() {
        let build = build();
        let mut backoff = Backoff::default();
        for age in [0, 5, 3600] {
            assert_eq!(
                decide(&vanilla(&build, age), false, None, &mut backoff, NOW),
                Response::Offer
            );
        }
    }

    #[test]
    fn a_discord_older_than_the_helper_is_offered_and_never_restarted() {
        let build = build();
        let late = |age| Start {
            existing: true,
            ..vanilla(&build, age)
        };
        let answer = |start: &Start<'_>, always, last: Option<&Status>| {
            decide(start, always, last, &mut Backoff::default(), NOW)
        };
        for age in [ACT_WINDOW.as_secs() + 1, 60, 3600] {
            assert_eq!(answer(&late(age), true, None), Response::Offer);
            assert_eq!(answer(&late(age), false, None), Response::Ignore);
        }
        assert_eq!(answer(&late(5), true, None), Response::Restart);
        assert_eq!(answer(&late(5), false, None), Response::Ignore);

        for quiet in [
            Start {
                moved_off: true,
                ..late(60)
            },
            Start {
                by_launcher: true,
                ..late(60)
            },
            Start {
                plumecord_running: true,
                ..late(60)
            },
        ] {
            assert_eq!(answer(&quiet, true, None), Response::Ignore);
        }
        for launch in [
            LaunchKind::Quarantined,
            LaunchKind::BootGuard,
            LaunchKind::Unsupported,
        ] {
            let last = status(launch, build.clone());
            assert_eq!(answer(&late(60), true, Some(&last)), Response::Ignore);
        }
    }

    #[test]
    fn a_slow_sign_in_still_ends_up_with_plumecord_without_a_question() {
        let build = build();
        let answer = |existing, signing_in, age| {
            let start = Start {
                existing,
                signing_in,
                ..vanilla(&build, age)
            };
            decide(&start, true, None, &mut Backoff::default(), NOW)
        };
        for existing in [true, false] {
            assert_eq!(answer(existing, true, 45), Response::Restart);
            assert_eq!(answer(existing, false, 45), Response::Offer);
            assert_eq!(
                answer(existing, true, SIGN_IN_WINDOW.as_secs() + 1),
                Response::Offer
            );
        }
        let start = Start {
            existing: true,
            signing_in: true,
            ..vanilla(&build, 45)
        };
        assert_eq!(
            decide(&start, false, None, &mut Backoff::default(), NOW),
            Response::Ignore
        );
    }

    #[test]
    fn each_discord_is_offered_once() {
        let home = tempfile::tempdir().unwrap();
        assert!(first_offer(home.path(), 42, 7));
        assert!(!first_offer(home.path(), 42, 7));
        assert!(
            first_offer(home.path(), 42, 8),
            "the id belongs to a new one"
        );
        assert!(first_offer(home.path(), 43, 7));
        assert!(!first_offer(home.path(), 42, 7), "also after a while");
        assert!(!started_by_launcher(home.path(), 42, 7));
        assert!(
            !first_offer(&home.path().join("gone"), 1, 1),
            "or not at all"
        );
    }

    #[test]
    fn restarts_back_off_and_stop() {
        let build = build();
        let mut backoff = Backoff::default();
        for at in [NOW, NOW + 30] {
            assert_eq!(
                decide(&vanilla(&build, 1), true, None, &mut backoff, at),
                Response::Restart
            );
        }
        assert_eq!(
            decide(&vanilla(&build, 1), true, None, &mut backoff, NOW + 60),
            Response::Ignore
        );
        assert!(backoff.stopped());
        assert_eq!(
            decide(
                &vanilla(&build, 1),
                true,
                None,
                &mut backoff,
                NOW + RATE_WINDOW.as_secs() * 10
            ),
            Response::Ignore
        );
        assert_eq!(
            decide(&vanilla(&build, 999), false, None, &mut backoff, NOW),
            Response::Ignore
        );

        let mut spaced = Backoff::default();
        for step in 0..5 {
            assert_eq!(
                decide(
                    &vanilla(&build, 1),
                    true,
                    None,
                    &mut spaced,
                    NOW + step * RATE_WINDOW.as_secs()
                ),
                Response::Restart
            );
        }

        let mut failed = Backoff::default();
        failed.failed();
        assert_eq!(
            decide(&vanilla(&build, 1), true, None, &mut failed, NOW),
            Response::Ignore
        );
    }

    #[test]
    fn a_build_plumecord_starts_clean_is_not_restarted() {
        let build = build();
        for launch in [
            LaunchKind::Quarantined,
            LaunchKind::BootGuard,
            LaunchKind::Unsupported,
        ] {
            let same = status(launch, build.clone());
            for always in [true, false] {
                assert_eq!(
                    decide(
                        &vanilla(&build, 1),
                        always,
                        Some(&same),
                        &mut Backoff::default(),
                        NOW
                    ),
                    Response::Ignore
                );
            }
            let older = status(launch, Version::new(2, 0, 101_321));
            assert_eq!(
                decide(
                    &vanilla(&build, 1),
                    true,
                    Some(&older),
                    &mut Backoff::default(),
                    NOW
                ),
                Response::Restart
            );
        }
    }

    #[test]
    fn a_start_moved_off_plumecord_is_left_alone() {
        let build = build();
        let moved = Start {
            moved_off: true,
            ..vanilla(&build, 1)
        };
        for always in [true, false] {
            let mut backoff = Backoff::default();
            assert_eq!(
                decide(&moved, always, None, &mut backoff, NOW),
                Response::Ignore
            );
            assert!(!backoff.stopped());
        }
    }

    #[test]
    fn launcher_starts_are_marked_by_pid_and_creation_time() {
        let home = tempfile::tempdir().unwrap();
        assert!(!started_by_launcher(home.path(), 42, 7));
        record_start(home.path(), 42, 7).unwrap();
        assert!(started_by_launcher(home.path(), 42, 7));
        assert!(!started_by_launcher(home.path(), 42, 8));
        assert!(!started_by_launcher(home.path(), 4, 7));
        for pid in 100..140 {
            record_start(home.path(), pid, 1).unwrap();
        }
        assert!(!started_by_launcher(home.path(), 42, 7));
        assert!(started_by_launcher(home.path(), 139, 1));
        assert!(started_by_launcher(home.path(), 124, 1));
        assert!(!started_by_launcher(home.path(), 123, 1));
        let text = std::fs::read_to_string(home.path().join(STARTS)).unwrap();
        assert_eq!(text.lines().count(), KEEP);
        assert_eq!(std::fs::read_dir(home.path()).unwrap().count(), 1);
    }
}
