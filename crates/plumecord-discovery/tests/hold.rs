use plumecord_discovery::DiscordChannel;
use plumecord_discovery::hold::{Door, HoldState, Inputs, Latest, Plan, Verdict, expired_in, plan};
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
            door: None,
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

#[derive(Default)]
struct Canary {
    saved: Option<HoldState>,
}

impl Canary {
    fn start(
        &mut self,
        plumecord: &str,
        installed: &[u64],
        works: &[u64],
        expired: bool,
    ) -> (u64, bool) {
        let installed: Vec<Version> = installed.iter().map(|build| v(*build)).collect();
        let next = installed.iter().max().unwrap();
        let works = |build: &Version| works.contains(&build.patch);
        let planned = plan(&Inputs {
            channel: DiscordChannel::Canary,
            enabled: true,
            expired,
            next,
            installed: &installed,
            supported: &[],
            latest: None,
            moved_off: None,
            door: Some(&Door::at_start(
                self.saved.as_ref(),
                plumecord,
                next,
                expired,
            )),
        });
        let mut door = planned.door.unwrap();
        let mut running = planned.start;
        if !works(&running) {
            door.unfit = Some(running.clone());
            door.refuse(&running);
            if let Some(older) = door.older(&running, &installed) {
                if works(older) {
                    running = older.clone();
                } else {
                    let older = older.clone();
                    door.refuse(&older);
                }
            }
        }
        if works(&running) {
            door.works(&running);
        }
        let held = planned.verdict.holds() && works(&running);
        let started = (running.patch, held);
        self.saved = Some(HoldState {
            channel: "canary".to_owned(),
            running,
            verdict: planned.verdict,
            held,
            latest: None,
            moved_off: None,
            told: None,
            listed: false,
            door: Some(door),
        });
        started
    }
}

#[test]
fn canary_moves_on_once_with_each_plumecord_update_and_never_gets_stuck() {
    let mut pc = Canary::default();
    assert_eq!(pc.start("1", &[10], &[10], false), (10, true));
    assert_eq!(pc.start("2", &[10], &[10, 12], false), (10, false));
    assert_eq!(pc.start("2", &[10], &[10, 12], false), (10, false));
    assert_eq!(pc.start("2", &[10, 12], &[10, 12], false), (12, true));
    assert_eq!(pc.start("2", &[12], &[10, 12], false), (12, true));

    assert_eq!(pc.start("3", &[12], &[12], false), (12, false));
    for _ in 0..2 {
        assert_eq!(pc.start("3", &[12, 15], &[12], false), (12, true));
    }
    assert_eq!(pc.start("4", &[12, 15], &[12, 18], false), (12, false));
    assert_eq!(pc.start("4", &[12, 18], &[12, 18], false), (18, true));

    assert_eq!(pc.start("4", &[18], &[18], true), (18, false));
    assert_eq!(pc.start("4", &[18, 30], &[18], false), (30, false));
    assert_eq!(pc.start("4", &[30, 31], &[18, 31], false), (31, true));

    assert_eq!(pc.start("4", &[31, 40], &[31], false), (31, true));
    for _ in 0..3 {
        assert_eq!(pc.start("5", &[31, 40], &[], false), (40, false));
    }
    assert_eq!(pc.start("5", &[40, 41], &[41], false), (41, true));
    assert_eq!(pc.start("6", &[41, 50], &[41, 50], false), (50, true));

    let log = |build: u64, more: &str| {
        format!(r#"{{"message":"updater: selected","fields":{{"version":"2.0.{build}"}}}}{more}"#)
    };
    let old = format!("{}\n{}\n", log(50, "\nBuild expired"), log(51, ""));
    assert!(
        !expired_in(&old, &v(51), true),
        "the mark is from the one before"
    );
    assert!(expired_in(&format!("{old}Build expired"), &v(51), true));
    let written_differently = old.replace("version", "build");
    assert!(expired_in(&written_differently, &v(51), true));
    assert!(
        expired_in("Build expired", &v(51), true) && !expired_in("Build expired", &v(51), false)
    );
}
