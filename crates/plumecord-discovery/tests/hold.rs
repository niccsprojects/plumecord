use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use plumecord_discovery::hold::{
    self, HoldState, Inputs, Latest, MAX_HOLD, Plan, Verdict, parse_latest, plan,
};
use plumecord_discovery::{DiscordChannel, find_installs, installed_builds};
use semver::Version;

const NOW: u64 = 1_800_000_000;

const fn v(patch: u64) -> Version {
    Version::new(2, 0, patch)
}

const fn latest(patch: u64, required: bool) -> Latest {
    Latest {
        version: v(patch),
        required,
        checked_at: NOW,
    }
}

struct Case {
    enabled: bool,
    asked: bool,
    expired: bool,
    next: Version,
    installed: Vec<Version>,
    supported: Vec<Version>,
    latest: Option<Latest>,
    since: Option<u64>,
}

impl Case {
    fn new() -> Self {
        Self {
            enabled: true,
            asked: false,
            expired: false,
            next: v(101_652),
            installed: vec![v(101_652)],
            supported: vec![v(101_652)],
            latest: Some(latest(101_700, false)),
            since: Some(NOW - 60),
        }
    }

    fn plan(&self) -> Plan {
        plan(&Inputs {
            enabled: self.enabled,
            asked: self.asked,
            expired: self.expired,
            next: &self.next,
            installed: &self.installed,
            supported: &self.supported,
            latest: self.latest.as_ref(),
            since: self.since,
            now: NOW,
        })
    }
}

#[test]
fn the_switch_turns_the_hold_off() {
    let case = Case {
        enabled: false,
        ..Case::new()
    };
    assert_eq!(case.plan().verdict, Verdict::Off);
    assert!(!case.plan().verdict.holds());
}

#[test]
fn starts_the_newest_supported_build_that_is_still_installed() {
    let case = Case {
        next: v(101_700),
        installed: vec![v(101_321), v(101_652), v(101_700)],
        supported: vec![v(101_321), v(101_652)],
        latest: Some(latest(101_700, false)),
        ..Case::new()
    };
    assert_eq!(case.plan().start, v(101_652));
    assert_eq!(case.plan().verdict, Verdict::Holding);
    let gone = Case {
        installed: vec![v(101_700)],
        ..Case {
            next: v(101_700),
            supported: vec![v(101_321), v(101_652)],
            ..Case::new()
        }
    };
    assert_eq!(gone.plan().start, v(101_700));
    let supported = Case {
        next: v(101_700),
        installed: vec![v(101_652), v(101_700)],
        supported: vec![v(101_652), v(101_700)],
        ..Case::new()
    };
    assert_eq!(supported.plan().start, v(101_700));
}

#[test]
fn a_released_hold_starts_the_build_discord_points_at() {
    for release in [
        |case: &mut Case| case.enabled = false,
        |case: &mut Case| case.asked = true,
        |case: &mut Case| case.expired = true,
        |case: &mut Case| case.latest = Some(latest(101_700, true)),
        |case: &mut Case| case.since = Some(NOW - MAX_HOLD.as_secs()),
    ] {
        let mut case = Case {
            next: v(101_700),
            installed: vec![v(101_652), v(101_700)],
            ..Case::new()
        };
        release(&mut case);
        let released = case.plan();
        assert!(!released.verdict.holds());
        assert_eq!(released.start, v(101_700));
    }
}

#[test]
fn reads_the_newest_build_from_discords_feed() {
    let feed = br#"{"full":{"host_version":[2,0,101652],"package_sha256":"00","url":"https://stable.dl2.discordapp.net/distro/phoenix/stable/win/x64/2.0.101652/full.distro"},"deltas":[],"modules":{},"required_modules":[],"metadata_version":null,"required_update":true}"#;
    assert_eq!(parse_latest(feed, NOW), Some(latest(101_652, true)));
    let plain = br#"{"full":{"host_version":[2,0,101700]},"deltas":[]}"#;
    assert_eq!(parse_latest(plain, NOW), Some(latest(101_700, false)));
    assert_eq!(parse_latest(b"<html>", NOW), None);
    assert_eq!(
        parse_latest(br#"{"full":{"host_version":[2,0]}}"#, NOW),
        None
    );
    assert_eq!(
        hold::feed_url(DiscordChannel::Canary),
        "https://updates.discord.com/distributions/phoenix/manifests/latest?channel=canary&platform=win&arch=x64"
    );
}
