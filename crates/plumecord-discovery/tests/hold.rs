use plumecord_discovery::DiscordChannel;
use plumecord_discovery::hold::{Inputs, Latest, Plan, Verdict, plan};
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
