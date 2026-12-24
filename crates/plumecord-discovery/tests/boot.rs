use std::fs;
use std::path::PathBuf;
use std::time::{Duration, SystemTime};

use plumecord_discovery::DiscordChannel::Stable;
use plumecord_discovery::boot::{Event, LIMITS, LastStart, Stage};
use plumecord_discovery::compat::{
    self, Boot, BuildStamp, CompatCache, Launch, Probe, Reason, boot_attempts, note_restart,
    take_restart,
};
use semver::Version;

const CLEAN: Launch = Launch::Clean {
    reason: Reason::BootGuard,
    notify: false,
};
const QUARANTINED: Launch = Launch::Clean {
    reason: Reason::Quarantined,
    notify: true,
};
const TASK_MANAGER: Event = Event::Exited {
    code: 1,
    signing_out: false,
};
const PLUMECORD_ENDED_IT: Event = Event::Exited {
    code: 0,
    signing_out: false,
};
const CRASH: Event = Event::Exited {
    code: 0xC000_0005,
    signing_out: false,
};

const fn secs(secs: u64) -> Duration {
    Duration::from_secs(secs)
}

struct Pc {
    dir: tempfile::TempDir,
    stamp: BuildStamp,
    logon: u64,
    pids: u32,
}

impl Pc {
    fn new() -> Self {
        let pc = Self {
            dir: tempfile::tempdir().unwrap(),
            stamp: BuildStamp {
                version: Version::new(2, 0, 101_989),
                exe_len: 1,
                exe_modified_ns: 1,
                engine: "0.1.0-beta.14".into(),
            },
            logon: 7,
            pids: 100,
        };
        fs::create_dir_all(pc.root().join("phoenix")).unwrap();
        fs::create_dir_all(pc.home()).unwrap();
        pc
    }

    fn home(&self) -> PathBuf {
        self.dir.path().join("Plumecord")
    }

    fn root(&self) -> PathBuf {
        self.dir.path().join("Discord")
    }

    fn exe(&self) -> PathBuf {
        self.root()
            .join(format!("phoenix-{}", self.stamp.version))
            .join("Discord.exe")
    }

    fn discord_tries(&self) {
        let attempts = boot_attempts(&self.root(), &self.stamp.version) + 1;
        fs::write(
            self.root().join("phoenix").join("boot-state"),
            format!(
                r#"{{"version":"{}","attempts":{attempts}}}"#,
                self.stamp.version
            ),
        )
        .unwrap();
    }

    fn discord_settles(&self) {
        let _ = fs::remove_file(self.root().join("phoenix").join("boot-state"));
    }

    fn click(&mut self) -> Launch {
        let home = self.home();
        let path = home.join("compat.json");
        let mut cache = CompatCache::load(&path);
        let last = LastStart::load(&home);
        let boot = Boot {
            attempts: boot_attempts(&self.root(), &self.stamp.version),
            intended: take_restart(&home, &self.stamp.version, SystemTime::now()),
            alive: false,
            last: last.as_ref(),
            logon: self.logon,
        };
        let launch = compat::decide(Stable, &self.stamp, &mut cache, &boot, || Probe::Supported);
        cache.save(&path).unwrap();
        if launch == Launch::Inject {
            self.pids += 1;
            LastStart::begin(last.as_ref(), &self.stamp, self.pids, 1, self.logon)
                .save(&home)
                .unwrap();
        } else {
            LastStart::forget(&home);
        }
        launch
    }

    fn see(&self, event: Event, age: u64) -> Stage {
        let home = self.home();
        let next = LastStart::load(&home)
            .unwrap()
            .after(event, secs(age), LIMITS);
        next.update(&home).unwrap();
        next.stage
    }

    fn healthy_session(&mut self) {
        assert_eq!(self.click(), Launch::Inject);
        assert_eq!(self.see(Event::Hooked, 1), Stage::Hooked);
        self.discord_tries();
        self.discord_settles();
        assert_eq!(self.see(Event::Steady, 46), Stage::Steady);
    }

    fn hung_start(&mut self) {
        assert_eq!(self.click(), Launch::Inject);
        assert_eq!(self.see(Event::Overdue, 90), Stage::Failed);
        assert_eq!(self.see(TASK_MANAGER, 300), Stage::Failed);
    }

    fn own_shortcut_and_helper(&mut self) -> Launch {
        self.discord_tries();
        note_restart(&self.home(), &self.exe(), SystemTime::now()).unwrap();
        self.click()
    }

    fn strikes(&self) -> u32 {
        CompatCache::load(&self.home().join("compat.json"))
            .entry(Stable)
            .unwrap()
            .strikes
    }
}

#[test]
fn discords_own_shortcut_never_strikes() {
    let mut pc = Pc::new();
    for _ in 0..4 {
        pc.healthy_session();
        assert_eq!(pc.own_shortcut_and_helper(), Launch::Inject);
        assert_eq!(pc.see(Event::Hooked, 1), Stage::Hooked);
        pc.discord_settles();
        assert_eq!(pc.see(Event::Steady, 46), Stage::Steady);
        assert_eq!(pc.strikes(), 0);
    }
}

#[test]
fn a_plain_discord_that_broke_is_not_blamed_on_plumecord() {
    let mut pc = Pc::new();
    for _ in 0..3 {
        pc.healthy_session();
        pc.discord_tries();
        assert_eq!(pc.click(), CLEAN);
        assert_eq!(pc.strikes(), 0);
        pc.discord_settles();
    }
}

#[test]
fn two_hangs_in_a_row_quarantine_with_a_message() {
    let mut pc = Pc::new();
    pc.healthy_session();
    pc.hung_start();
    assert_eq!(pc.click(), CLEAN);
    pc.hung_start();
    assert_eq!(pc.click(), QUARANTINED);
    let text = compat::notice(Reason::Quarantined, &pc.stamp.version, &[]);
    assert!(
        text.contains("twice") && text.contains("without Plumecord"),
        "{text}"
    );
    assert_eq!(
        pc.click(),
        Launch::Clean {
            reason: Reason::Quarantined,
            notify: false
        }
    );
}

#[test]
fn a_hang_ended_through_discords_own_shortcut_still_strikes() {
    let mut pc = Pc::new();
    pc.hung_start();
    assert_eq!(pc.own_shortcut_and_helper(), CLEAN);
    pc.discord_settles();
    pc.hung_start();
    assert_eq!(pc.own_shortcut_and_helper(), QUARANTINED);
}

#[test]
fn a_hang_cut_off_by_windows_still_strikes() {
    let mut pc = Pc::new();
    for expected in [CLEAN, QUARANTINED] {
        assert_eq!(pc.click(), Launch::Inject);
        assert_eq!(pc.see(Event::Overdue, 90), Stage::Failed);
        pc.logon += 1;
        assert_eq!(pc.click(), expected);
    }
}

#[test]
fn a_success_between_two_hangs_clears_the_strike() {
    let mut pc = Pc::new();
    for _ in 0..3 {
        pc.hung_start();
        assert_eq!(pc.click(), CLEAN);
        pc.healthy_session();
    }
    assert_eq!(pc.click(), Launch::Inject);
    assert_eq!(pc.strikes(), 0);
}

#[test]
fn a_slow_start_that_finishes_never_strikes() {
    let mut pc = Pc::new();
    for _ in 0..3 {
        assert_eq!(pc.click(), Launch::Inject);
        assert_eq!(pc.see(Event::Overdue, 90), Stage::Failed);
        assert_eq!(pc.see(Event::Hooked, 110), Stage::Hooked);
        pc.discord_tries();
        pc.discord_settles();
        assert_eq!(pc.see(Event::Steady, 155), Stage::Steady);
        assert_eq!(pc.strikes(), 0);
    }
}

#[test]
fn ending_a_slow_start_early_does_not_strike() {
    let mut pc = Pc::new();
    for _ in 0..2 {
        assert_eq!(pc.click(), Launch::Inject);
        assert_eq!(pc.see(TASK_MANAGER, 40), Stage::EndedEarly);
    }
    pc.healthy_session();
    assert_eq!(pc.strikes(), 0);
    assert_eq!(pc.click(), Launch::Inject);
    assert_eq!(LastStart::load(&pc.home()).unwrap().waited_ms, 0);
}

#[test]
fn a_hang_the_user_always_ends_early_is_still_found() {
    let mut pc = Pc::new();
    for expected in [CLEAN, QUARANTINED] {
        for stage in [Stage::EndedEarly, Stage::EndedEarly, Stage::Failed] {
            assert_eq!(pc.click(), Launch::Inject);
            assert_eq!(pc.see(TASK_MANAGER, 30), stage);
        }
        assert_eq!(pc.click(), expected);
    }
}

#[test]
fn windows_shutting_down_during_a_start_never_strikes() {
    let mut pc = Pc::new();
    for _ in 0..5 {
        assert_eq!(pc.click(), Launch::Inject);
        pc.logon += 1;
    }
    for code in [0, 1, 0xC000_0142, 0x4001_0004, 0xC000_0005] {
        assert_eq!(pc.click(), Launch::Inject);
        let event = Event::Exited {
            code,
            signing_out: true,
        };
        assert_eq!(pc.see(event, 60), Stage::Starting);
        assert_eq!(LastStart::load(&pc.home()).unwrap().waited_ms, 0);
        pc.logon += 1;
    }
    for _ in 0..5 {
        assert_eq!(pc.click(), Launch::Inject);
        assert_eq!(pc.see(Event::Hooked, 5), Stage::Hooked);
        pc.discord_tries();
        pc.logon += 1;
    }
    assert_eq!(pc.click(), Launch::Inject);
    assert_eq!(pc.strikes(), 0);
}

#[test]
fn a_discord_or_plumecord_update_starts_over() {
    let changes: [fn(&mut BuildStamp); 2] = [
        |stamp| stamp.version = Version::new(2, 0, 102_037),
        |stamp| stamp.engine = "0.1.0-beta.15".into(),
    ];
    for change in changes {
        let mut pc = Pc::new();
        pc.hung_start();
        assert_eq!(pc.click(), CLEAN);
        pc.hung_start();
        change(&mut pc.stamp);
        assert_eq!(pc.click(), Launch::Inject);
        assert_eq!(pc.strikes(), 0);
        assert_eq!(pc.see(TASK_MANAGER, 80), Stage::EndedEarly);
        change(&mut pc.stamp);
        pc.stamp.exe_len += 1;
        assert_eq!(pc.click(), Launch::Inject);
        assert_eq!(LastStart::load(&pc.home()).unwrap().waited_ms, 0);
    }
}

#[test]
fn a_crash_in_the_hooks_counts_at_once() {
    let mut pc = Pc::new();
    for expected in [CLEAN, QUARANTINED] {
        assert_eq!(pc.click(), Launch::Inject);
        assert_eq!(pc.see(CRASH, 2), Stage::Failed);
        assert_eq!(pc.click(), expected);
    }
}

#[test]
fn a_crash_after_the_hooks_counts_through_discords_boot_state() {
    let mut pc = Pc::new();
    for expected in [CLEAN, QUARANTINED] {
        assert_eq!(pc.click(), Launch::Inject);
        assert_eq!(pc.see(Event::Hooked, 1), Stage::Hooked);
        pc.discord_tries();
        assert_eq!(pc.see(CRASH, 10), Stage::Dropped);
        pc.logon += 1;
        assert_eq!(pc.own_shortcut_and_helper(), expected);
        pc.discord_settles();
    }
}

#[test]
fn quitting_discord_right_after_it_started_never_strikes() {
    let mut pc = Pc::new();
    for _ in 0..3 {
        assert_eq!(pc.click(), Launch::Inject);
        assert_eq!(pc.see(Event::Hooked, 1), Stage::Hooked);
        pc.discord_tries();
        assert_eq!(pc.see(PLUMECORD_ENDED_IT, 8), Stage::Quit);
        assert_eq!(pc.strikes(), 0);
    }
}

#[test]
fn a_watcher_writes_only_over_its_own_start() {
    let mut pc = Pc::new();
    pc.click();
    let old = LastStart::load(&pc.home()).unwrap();
    pc.click();
    let new = LastStart::load(&pc.home()).unwrap();
    old.after(CRASH, secs(1), LIMITS)
        .update(&pc.home())
        .unwrap();
    assert_eq!(LastStart::load(&pc.home()).unwrap(), new);
    LastStart::forget(&pc.home());
    old.update(&pc.home()).unwrap();
    assert_eq!(LastStart::load(&pc.home()), None);
}
