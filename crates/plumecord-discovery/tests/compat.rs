use std::cell::Cell;
use std::fs;
use std::path::Path;

use plumecord_discovery::DiscordChannel::{Canary, Stable};
use plumecord_discovery::compat::{
    BuildStamp, CompatCache, Launch, LaunchKind, PROBE_UNFINISHED, Probe, Reason, Status,
    UpdateOutcome, boot_attempts, decide, notice,
};
use semver::Version;

fn stamp() -> BuildStamp {
    BuildStamp {
        version: Version::new(2, 0, 101_558),
        exe_len: 10,
        exe_modified_ns: 20,
        engine: "aa".into(),
    }
}

const fn supported() -> Probe {
    Probe::Supported
}

const fn clean(reason: Reason, notify: bool) -> Launch {
    Launch::Clean { reason, notify }
}

#[test]
fn unsupported_build_starts_clean() {
    let calls = Cell::new(0);
    let mut cache = CompatCache::default();
    let mut run = || {
        decide(Stable, &stamp(), &mut cache, 0, false, || {
            calls.set(calls.get() + 1);
            Probe::Unsupported {
                missing: vec!["x".into()],
            }
        })
    };
    assert_eq!(run(), clean(Reason::Unsupported, true));
    assert_eq!(run(), clean(Reason::Unsupported, false));
    assert_eq!(calls.get(), 1);
}

#[test]
fn probe_panic_counts_as_unsupported() {
    let mut cache = CompatCache::default();
    let launch = decide(Stable, &stamp(), &mut cache, 0, false, || panic!("boom"));
    assert_eq!(launch, clean(Reason::Unsupported, true));
    let entry = cache.entry(Stable).unwrap();
    assert_eq!(entry.missing, vec!["probe panicked".to_string()]);
    assert!(!entry.supported);
}

#[test]
fn new_engine_or_new_exe_probes_again() {
    let variants: [fn(&mut BuildStamp); 3] = [
        |s| s.engine = "bb".into(),
        |s| s.exe_len = 11,
        |s| s.exe_modified_ns = 21,
    ];
    for change in variants {
        let calls = Cell::new(0);
        let mut cache = CompatCache::default();
        let probe = || {
            calls.set(calls.get() + 1);
            supported()
        };
        for attempts in [0, 1, 0, 1] {
            decide(Stable, &stamp(), &mut cache, attempts, false, probe);
        }
        assert!(cache.entry(Stable).unwrap().quarantined);
        let mut next = stamp();
        change(&mut next);
        assert_eq!(
            decide(Stable, &next, &mut cache, 0, false, probe),
            Launch::Inject
        );
        assert_eq!(calls.get(), 2);
        let entry = cache.entry(Stable).unwrap();
        assert_eq!(entry.strikes, 0);
        assert!(!entry.quarantined);
        assert!(!entry.notified);
    }
}

#[test]
fn healthy_injected_session_clears_strikes() {
    let mut cache = CompatCache::default();
    let mut run = |attempts| decide(Stable, &stamp(), &mut cache, attempts, false, supported);
    assert_eq!(run(0), Launch::Inject);
    assert_eq!(run(1), clean(Reason::BootGuard, false));
    assert_eq!(run(0), Launch::Inject);
    assert_eq!(run(0), Launch::Inject);
    assert_eq!(run(1), clean(Reason::BootGuard, false));
}

#[test]
fn starts_while_discord_is_alive_never_count_a_strike() {
    let mut cache = CompatCache::default();
    let mut run =
        |attempts, alive| decide(Stable, &stamp(), &mut cache, attempts, alive, supported);
    assert_eq!(run(0, false), Launch::Inject);
    for _ in 0..4 {
        assert_eq!(run(1, true), Launch::Inject);
    }
    let entry = cache.entry(Stable).unwrap();
    assert_eq!(entry.strikes, 0);
    assert!(entry.last_injected && !entry.quarantined);
    assert_eq!(
        decide(Stable, &stamp(), &mut cache, 0, false, supported),
        Launch::Inject
    );
    assert_eq!(cache.entry(Stable).unwrap().strikes, 0);
}

#[test]
fn declined_restart_does_not_arm_a_strike() {
    let mut cache = CompatCache::default();
    let mut run =
        |attempts, alive| decide(Stable, &stamp(), &mut cache, attempts, alive, supported);
    assert_eq!(run(1, false), clean(Reason::BootGuard, false));
    assert_eq!(run(0, true), Launch::Inject);
    assert!(!cache.entry(Stable).unwrap().last_injected);
    let mut run =
        |attempts, alive| decide(Stable, &stamp(), &mut cache, attempts, alive, supported);
    assert_eq!(run(1, false), clean(Reason::BootGuard, false));
    assert_eq!(run(1, false), clean(Reason::BootGuard, false));
    assert_eq!(cache.entry(Stable).unwrap().strikes, 0);
}

#[test]
fn accepted_restart_arms_the_next_strike() {
    let mut cache = CompatCache::default();
    cache.mark_injected(Stable);
    assert_eq!(cache, CompatCache::default());
    assert_eq!(
        decide(Stable, &stamp(), &mut cache, 1, false, supported),
        clean(Reason::BootGuard, false)
    );
    assert_eq!(
        decide(Stable, &stamp(), &mut cache, 0, true, supported),
        Launch::Inject
    );
    cache.mark_injected(Stable);
    assert_eq!(
        decide(Stable, &stamp(), &mut cache, 1, false, supported),
        clean(Reason::BootGuard, false)
    );
    assert_eq!(cache.entry(Stable).unwrap().strikes, 1);
}

#[test]
fn alive_discord_still_starts_clean_on_a_blocked_build() {
    let mut cache = CompatCache::default();
    for attempts in [0, 1, 0, 1] {
        decide(Stable, &stamp(), &mut cache, attempts, false, supported);
    }
    assert_eq!(
        decide(Stable, &stamp(), &mut cache, 0, true, supported),
        clean(Reason::Quarantined, false)
    );
    let unsupported = || Probe::Unsupported {
        missing: vec!["x".into()],
    };
    assert_eq!(
        decide(Canary, &stamp(), &mut cache, 0, true, unsupported),
        clean(Reason::Unsupported, true)
    );
}

fn write_state(path: &Path, version: &str, attempts: u32) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(
        path,
        format!(r#"{{"schema":1,"version":"{version}","attempts":{attempts},"started_at":1}}"#),
    )
    .unwrap();
}

#[test]
fn damaged_cache_reads_as_empty() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("compat.json");
    assert_eq!(CompatCache::load(&path), CompatCache::default());
    fs::write(&path, "{nope").unwrap();
    assert_eq!(CompatCache::load(&path), CompatCache::default());
}

#[test]
fn cache_round_trips() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("compat.json");
    let mut cache = CompatCache::default();
    decide(Stable, &stamp(), &mut cache, 0, false, || {
        Probe::Unsupported {
            missing: vec!["a".into()],
        }
    });
    decide(Canary, &stamp(), &mut cache, 0, false, supported);
    cache.save(&path).unwrap();
    assert_eq!(CompatCache::load(&path), cache);
}

#[test]
fn status_round_trips() {
    let status = Status {
        checked_at: 5,
        update: UpdateOutcome::Updated,
        detail: "ok".into(),
        discord: Version::new(2, 0, 1),
        launch: LaunchKind::BootGuard,
    };
    let json = serde_json::to_string(&status).unwrap();
    assert!(json.contains("\"boot-guard\""));
    assert_eq!(serde_json::from_str::<Status>(&json).unwrap(), status);
}

#[test]
fn notice_names_the_build() {
    let v = Version::new(2, 0, 101_558);
    assert_eq!(
        notice(Reason::Unsupported, &v),
        "Plumecord is waiting for support for this Discord build (2.0.101558). Discord starts without Plumecord until an update arrives."
    );
    assert_eq!(
        notice(Reason::Quarantined, &v),
        "Discord 2.0.101558 did not start cleanly with Plumecord twice. Discord starts without Plumecord until either one updates."
    );
    assert_eq!(notice(Reason::BootGuard, &v), "");
    assert_eq!(notice(Reason::Asked, &v), "");
}
