use std::fs;

use plumecord_discovery::hold::{
    self, HoldState, Inputs, Latest, Plan, Told, Verdict, parse_latest, plan, remind,
};
use plumecord_discovery::{DiscordChannel, find_installs, installed_builds};
use semver::Version;

const NOW: u64 = 1_800_000_000;

const fn v(patch: u64) -> Version {
    Version::new(2, 0, patch)
}

const fn latest(patch: u64) -> Latest {
    Latest {
        version: v(patch),
        checked_at: NOW,
    }
}

struct Case {
    channel: DiscordChannel,
    enabled: bool,
    expired: bool,
    next: Version,
    installed: Vec<Version>,
    supported: Vec<Version>,
    latest: Option<Latest>,
    moved_off: Option<Version>,
}

impl Case {
    fn new() -> Self {
        Self {
            channel: DiscordChannel::Stable,
            enabled: true,
            expired: false,
            next: v(101_652),
            installed: vec![v(101_652)],
            supported: vec![v(101_652)],
            latest: Some(latest(101_700)),
            moved_off: None,
        }
    }

    fn plan(&self) -> Plan {
        plan(&Inputs {
            channel: self.channel,
            enabled: self.enabled,
            expired: self.expired,
            next: &self.next,
            installed: &self.installed,
            supported: &self.supported,
            latest: self.latest.as_ref(),
            moved_off: self.moved_off.as_ref(),
        })
    }
}

#[test]
fn holds_while_the_newest_build_is_not_listed() {
    let held = Case::new().plan();
    assert_eq!(held.verdict, Verdict::Holding);
    assert!(held.verdict.holds());
    assert_eq!(held.start, v(101_652));
    let unknown = Case {
        latest: None,
        ..Case::new()
    };
    assert_eq!(unknown.plan().verdict, Verdict::Holding);
}

#[test]
fn the_switch_turns_the_hold_off() {
    let case = Case {
        enabled: false,
        ..Case::new()
    };
    assert_eq!(case.plan().verdict, Verdict::Off);
}

#[test]
fn discord_updates_once_a_release_lists_the_newest_build() {
    let case = Case {
        supported: vec![v(101_652), v(101_700)],
        ..Case::new()
    };
    let listed = case.plan();
    assert_eq!(listed.verdict, Verdict::Supported);
    assert!(!listed.verdict.holds());
    assert_eq!(listed.start, v(101_652));
    let past_it = Case {
        supported: vec![v(101_652), v(101_700)],
        latest: Some(latest(101_800)),
        ..Case::new()
    };
    assert_eq!(past_it.plan().verdict, Verdict::Holding);
}

#[test]
fn an_expired_build_keeps_holding_and_says_so() {
    let case = Case {
        expired: true,
        ..Case::new()
    };
    let expired = case.plan();
    assert_eq!(expired.verdict, Verdict::Expired);
    assert!(expired.verdict.holds());
    assert_eq!(expired.start, v(101_652));
    let listed = Case {
        supported: vec![v(101_652), v(101_700)],
        ..case
    };
    assert_eq!(listed.plan().verdict, Verdict::Supported);
}

#[test]
fn the_mark_of_the_build_before_does_not_make_the_newest_one_expired() {
    let updated = Case {
        expired: true,
        next: v(101_700),
        installed: vec![v(101_652), v(101_700)],
        supported: vec![v(101_652), v(101_700)],
        ..Case::new()
    };
    assert_eq!(updated.plan().verdict, Verdict::Holding);
    let unknown = Case {
        latest: None,
        ..updated
    };
    assert_eq!(unknown.plan().verdict, Verdict::Expired);
}

#[test]
fn leaving_a_channel_without_a_list_ends_with_the_next_build() {
    let left = Case {
        channel: DiscordChannel::Ptb,
        supported: Vec::new(),
        moved_off: Some(v(101_652)),
        ..Case::new()
    };
    assert_eq!(left.plan().verdict, Verdict::MovedOff);
    let updated = Case {
        next: v(101_700),
        installed: vec![v(101_652), v(101_700)],
        ..left
    };
    assert_eq!(updated.plan().verdict, Verdict::Holding);
    assert_eq!(updated.plan().start, v(101_700));
    let unreadable = Case {
        channel: DiscordChannel::Stable,
        ..updated
    };
    assert_eq!(unreadable.plan().verdict, Verdict::MovedOff);
}

#[test]
fn starts_the_newest_supported_build_that_is_still_installed() {
    let case = Case {
        next: v(101_700),
        installed: vec![v(101_321), v(101_652), v(101_700)],
        supported: vec![v(101_321), v(101_652)],
        latest: Some(latest(101_700)),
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
        |case: &mut Case| case.moved_off = Some(v(101_652)),
        |case: &mut Case| case.supported.push(v(101_800)),
    ] {
        let mut case = Case {
            next: v(101_700),
            installed: vec![v(101_652), v(101_700)],
            latest: Some(latest(101_800)),
            ..Case::new()
        };
        release(&mut case);
        let released = case.plan();
        assert!(!released.verdict.holds());
        assert_eq!(released.start, v(101_700));
    }
}

#[test]
fn moving_off_lasts_until_a_release_lists_a_newer_running_build() {
    let left = Case {
        moved_off: Some(v(101_652)),
        ..Case::new()
    };
    assert_eq!(left.plan().verdict, Verdict::MovedOff);
    assert_eq!(left.plan().start, v(101_652));
    let updated = Case {
        next: v(101_700),
        installed: vec![v(101_652), v(101_700)],
        ..left
    };
    assert_eq!(updated.plan().verdict, Verdict::MovedOff);
    assert_eq!(updated.plan().start, v(101_700));
    let listed = Case {
        supported: vec![v(101_652), v(101_700)],
        ..updated
    };
    assert_eq!(listed.plan().verdict, Verdict::Holding);
    assert_eq!(listed.plan().start, v(101_700));
    let off_too = Case {
        enabled: false,
        moved_off: Some(v(101_652)),
        ..Case::new()
    };
    assert_eq!(off_too.plan().verdict, Verdict::MovedOff);
}

#[test]
fn a_later_plain_start_says_why_once_for_each_discord_build() {
    let start = |told, build, opened| remind(told, &v(build), opened);
    let (told, now) = start(None, 102_170, true);
    assert_eq!((&told, now), (&Told::Chosen, false), "he just chose it");
    let (told, now) = start(Some(told), 102_170, false);
    assert_eq!((&told, now), (&Told::Chosen, false), "nobody opened it");
    let (told, now) = start(Some(told), 102_170, true);
    assert!(now);
    let (told, now) = start(Some(told), 102_170, true);
    assert!(!now, "he knows");
    let (told, now) = start(Some(told), 102_300, false);
    assert!(!now);
    let (told, now) = start(Some(told), 102_300, true);
    assert!(now && told == Told::Build(v(102_300)));
}

#[test]
fn the_notice_waits_on_a_held_newer_or_expired_build() {
    let mut state = HoldState {
        channel: "stable".to_owned(),
        running: v(101_652),
        verdict: Verdict::Holding,
        held: true,
        latest: Some(latest(101_700)),
        moved_off: None,
        told: None,
        listed: true,
    };
    state.verdict = Verdict::Expired;
    assert!(state.waiting());
    state.held = false;
    assert!(!state.waiting());
}

#[test]
fn reads_the_newest_build_from_discords_feed() {
    let feed = br#"{"full":{"host_version":[2,0,101652],"package_sha256":"00","url":"https://stable.dl2.discordapp.net/distro/phoenix/stable/win/x64/2.0.101652/full.distro"},"deltas":[],"modules":{},"required_modules":[],"metadata_version":null,"required_update":true}"#;
    assert_eq!(parse_latest(feed, NOW), Some(latest(101_652)));
    let plain = br#"{"full":{"host_version":[2,0,101700]},"deltas":[]}"#;
    assert_eq!(parse_latest(plain, NOW), Some(latest(101_700)));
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

#[test]
fn the_hold_state_is_kept_per_channel_and_moved_off() {
    let tmp = tempfile::tempdir().unwrap();
    let local = tmp.path();
    let root = local.join("Discord");
    for build in ["2.0.101652", "2.0.101700"] {
        let dir = root.join(format!("phoenix-{build}"));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("Discord.exe"), build).unwrap();
    }
    fs::write(
        root.join("launcher_settings.toml"),
        "distribution = \"phoenix\"\n",
    )
    .unwrap();
    fs::create_dir_all(root.join("install-state")).unwrap();
    fs::write(
        root.join("install-state").join("phoenix.toml"),
        "next = \"2.0.101700\"\n",
    )
    .unwrap();
    let logs = local.join("Discord-PhoenixData").join("logs");
    fs::create_dir_all(&logs).unwrap();
    fs::write(logs.join("discord-desktop.log"), "updater: selected none\n").unwrap();
    let home = local.join("Plumecord");
    fs::create_dir_all(&home).unwrap();

    let install = find_installs(local).remove(0);
    assert_eq!(install.version, v(101_700));
    let mut builds: Vec<Version> = installed_builds(&install)
        .into_iter()
        .map(|build| build.version)
        .collect();
    builds.sort();
    assert_eq!(builds, [v(101_652), v(101_700)]);
    assert!(!hold::build_expired(&root));
    assert!(HoldState::move_off(&home).is_err());
    let state = HoldState {
        channel: install.channel.name().to_owned(),
        running: v(101_652),
        verdict: Verdict::Holding,
        held: true,
        latest: Some(latest(101_700)),
        moved_off: None,
        told: None,
        listed: true,
    };
    state.save(&home).unwrap();
    assert_eq!(HoldState::load(&home), Some(state.clone()));
    assert_eq!(
        HoldState::load_for(&home, DiscordChannel::Stable),
        Some(state)
    );
    assert_eq!(HoldState::load_for(&home, DiscordChannel::Canary), None);
    HoldState {
        told: Some(Told::Build(v(101_321))),
        ..HoldState::load(&home).unwrap()
    }
    .save(&home)
    .unwrap();
    HoldState::move_off(&home).unwrap();
    let moved = HoldState::load(&home).unwrap();
    assert_eq!(moved.told, None);
    assert_eq!(moved.moved_off, Some(v(101_652)));
    assert_eq!(moved.verdict, Verdict::MovedOff);
    assert!(!moved.held);
    assert!(hold::moved_off(
        &home,
        DiscordChannel::Stable,
        &v(101_700),
        &[v(101_652)]
    ));
    assert!(!hold::moved_off(
        &home,
        DiscordChannel::Stable,
        &v(101_700),
        &[v(101_700)]
    ));
    assert!(!hold::moved_off(
        &home,
        DiscordChannel::Canary,
        &v(101_700),
        &[v(101_652)]
    ));

    fs::write(
        logs.join("discord-desktop.log"),
        "gate: Build expired, update Discord\n",
    )
    .unwrap();
    assert!(hold::build_expired(&root));
}
