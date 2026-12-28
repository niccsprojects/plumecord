use std::fs;
use std::path::PathBuf;
use std::time::{Duration, SystemTime};

use plumecord_discovery::DiscordChannel::Stable;
use plumecord_discovery::boot::{Event, LIMITS, LastStart, Stage};
use plumecord_discovery::compat::{
    self, Boot, BuildStamp, CompatCache, Launch, Probe, Quarantine, Reason, boot_attempts,
    take_restart,
};
use semver::Version;

const CLEAN: Launch = Launch::Clean {
    reason: Reason::BootGuard,
    notify: true,
};
const QUARANTINED: Launch = Launch::Clean {
    reason: Reason::Quarantined,
    notify: true,
};
const TASK_MANAGER: Event = Event::Exited {
    code: 1,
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
            intended: take_restart(
                &home,
                std::slice::from_ref(&self.stamp.version),
                SystemTime::now(),
            )
            .is_some(),
            asked: false,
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

    fn answer(&self, again: bool) {
        let path = self.home().join("compat.json");
        let mut cache = CompatCache::load(&path);
        cache.answer(Stable, again);
        cache.save(&path).unwrap();
    }

    fn quarantine(&self) -> Quarantine {
        CompatCache::load(&self.home().join("compat.json")).quarantine(Stable, &self.stamp)
    }

    fn strikes(&self) -> u32 {
        CompatCache::load(&self.home().join("compat.json"))
            .entry(Stable)
            .unwrap()
            .strikes
    }
}

#[test]
fn after_two_hangs_discord_opens_without_plumecord_and_a_yes_gives_one_try() {
    let mut pc = Pc::new();
    pc.healthy_session();
    pc.hung_start();
    assert_eq!(pc.click(), CLEAN);
    pc.hung_start();
    for _ in 0..2 {
        assert_eq!(pc.click(), QUARANTINED);
        assert_eq!(pc.quarantine(), Quarantine::Unanswered);
    }
    pc.answer(true);
    pc.hung_start();
    assert_eq!(pc.click(), QUARANTINED);
    pc.answer(false);
    assert!(matches!(pc.click(), Launch::Clean { .. }));
    assert_eq!(pc.quarantine(), Quarantine::Declined);
    pc.stamp.engine = "0.1.0-beta.15".into();
    assert_eq!(pc.quarantine(), Quarantine::None);
    assert_eq!(pc.click(), Launch::Inject);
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
