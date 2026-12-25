use std::cell::Cell;
use std::fs;
use std::path::Path;
use std::time::{Duration, SystemTime};

use plumecord_discovery::DiscordChannel::{self, Canary, Stable};
use plumecord_discovery::compat::{
    Boot, BuildStamp, ChannelEntry, CompatCache, Launch, LaunchKind, PROBE_UNFINISHED, Probe,
    RESTART, RESTART_WINDOW, Reason, Status, UpdateOutcome, boot_attempts, note_restart, notice,
    restart_needed, restart_question, take_restart,
};
use plumecord_discovery::{compat, data_dir};
use semver::Version;

fn stamp() -> BuildStamp {
    BuildStamp {
        version: Version::new(2, 0, 101_558),
        exe_len: 10,
        exe_modified_ns: 20,
        engine: "aa".into(),
    }
}

fn decide(
    channel: DiscordChannel,
    stamp: &BuildStamp,
    cache: &mut CompatCache,
    attempts: u32,
    intended: bool,
    alive: bool,
    probe: impl FnOnce() -> Probe,
) -> Launch {
    let boot = Boot {
        attempts,
        intended,
        alive,
        ..Boot::default()
    };
    compat::decide(channel, stamp, cache, &boot, probe)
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
        decide(Stable, &stamp(), &mut cache, 0, false, false, || {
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
    let launch = decide(Stable, &stamp(), &mut cache, 0, false, false, || {
        panic!("boom")
    });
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
            decide(Stable, &stamp(), &mut cache, attempts, false, false, probe);
        }
        assert!(cache.entry(Stable).unwrap().quarantined);
        let mut next = stamp();
        change(&mut next);
        assert_eq!(
            decide(Stable, &next, &mut cache, 0, false, false, probe),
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
fn crash_after_an_intended_restart_still_strikes() {
    let mut cache = CompatCache::default();
    let mut run = |attempts, intended| {
        decide(
            Stable,
            &stamp(),
            &mut cache,
            attempts,
            intended,
            false,
            supported,
        )
    };
    assert_eq!(run(0, false), Launch::Inject);
    assert_eq!(run(1, true), Launch::Inject);
    assert_eq!(run(1, false), clean(Reason::BootGuard, true));
    assert_eq!(run(0, false), Launch::Inject);
    assert_eq!(run(1, true), Launch::Inject);
    assert_eq!(run(1, false), clean(Reason::Quarantined, true));
}

#[test]
fn restart_marker_is_taken_once_when_fresh_and_matching() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    let version = Version::new(2, 0, 101_321);
    let exe = home.join("phoenix-2.0.101321").join("Discord.exe");
    let now = SystemTime::now();
    assert!(!take_restart(home, &version, now));
    note_restart(home, &exe, now).unwrap();
    assert!(take_restart(home, &version, now + Duration::from_secs(5)));
    assert!(!home.join(RESTART).exists());
    assert!(!take_restart(home, &version, now));
    assert!(note_restart(home, &home.join("Discord.exe"), now).is_err());
}

#[test]
fn stale_or_foreign_restart_marker_is_ignored_and_removed() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    let version = Version::new(2, 0, 101_321);
    let exe = home.join("phoenix-2.0.101321").join("Discord.exe");
    let now = SystemTime::now();
    note_restart(home, &exe, now).unwrap();
    assert!(!take_restart(
        home,
        &version,
        now + RESTART_WINDOW + Duration::from_secs(1)
    ));
    assert!(!home.join(RESTART).exists());
    note_restart(home, &exe, now).unwrap();
    assert!(!take_restart(home, &Version::new(2, 0, 101_322), now));
    assert!(!home.join(RESTART).exists());
    fs::write(home.join(RESTART), "garbage").unwrap();
    assert!(!take_restart(home, &version, now));
    assert!(!home.join(RESTART).exists());
}

#[test]
fn healthy_injected_session_clears_strikes() {
    let mut cache = CompatCache::default();
    let mut run = |attempts| {
        decide(
            Stable,
            &stamp(),
            &mut cache,
            attempts,
            false,
            false,
            supported,
        )
    };
    assert_eq!(run(0), Launch::Inject);
    assert_eq!(run(1), clean(Reason::BootGuard, true));
    assert_eq!(run(0), Launch::Inject);
    assert_eq!(run(0), Launch::Inject);
    assert_eq!(run(1), clean(Reason::BootGuard, true));
}

#[test]
fn starts_while_discord_is_alive_never_count_a_strike() {
    let mut cache = CompatCache::default();
    let mut run = |attempts, alive| {
        decide(
            Stable,
            &stamp(),
            &mut cache,
            attempts,
            false,
            alive,
            supported,
        )
    };
    assert_eq!(run(0, false), Launch::Inject);
    for _ in 0..4 {
        assert_eq!(run(1, true), Launch::Inject);
    }
    let entry = cache.entry(Stable).unwrap();
    assert_eq!(entry.strikes, 0);
    assert!(entry.last_injected && !entry.quarantined);
    assert_eq!(
        decide(Stable, &stamp(), &mut cache, 0, false, false, supported),
        Launch::Inject
    );
    assert_eq!(cache.entry(Stable).unwrap().strikes, 0);
}

#[test]
fn declined_restart_does_not_arm_a_strike() {
    let mut cache = CompatCache::default();
    let mut run = |attempts, alive| {
        decide(
            Stable,
            &stamp(),
            &mut cache,
            attempts,
            false,
            alive,
            supported,
        )
    };
    assert_eq!(run(1, false), clean(Reason::BootGuard, true));
    assert_eq!(run(0, true), Launch::Inject);
    assert!(!cache.entry(Stable).unwrap().last_injected);
    let mut run = |attempts, alive| {
        decide(
            Stable,
            &stamp(),
            &mut cache,
            attempts,
            false,
            alive,
            supported,
        )
    };
    assert_eq!(run(1, false), clean(Reason::BootGuard, true));
    assert_eq!(run(1, false), clean(Reason::BootGuard, true));
    assert_eq!(cache.entry(Stable).unwrap().strikes, 0);
}

#[test]
fn accepted_restart_arms_the_next_strike() {
    let mut cache = CompatCache::default();
    cache.mark_injected(Stable);
    assert_eq!(cache, CompatCache::default());
    assert_eq!(
        decide(Stable, &stamp(), &mut cache, 1, false, false, supported),
        clean(Reason::BootGuard, true)
    );
    assert_eq!(
        decide(Stable, &stamp(), &mut cache, 0, false, true, supported),
        Launch::Inject
    );
    cache.mark_injected(Stable);
    assert_eq!(
        decide(Stable, &stamp(), &mut cache, 1, false, false, supported),
        clean(Reason::BootGuard, true)
    );
    assert_eq!(cache.entry(Stable).unwrap().strikes, 1);
}

#[test]
fn alive_discord_still_starts_clean_on_a_blocked_build() {
    let mut cache = CompatCache::default();
    for attempts in [0, 1, 0, 1] {
        decide(
            Stable,
            &stamp(),
            &mut cache,
            attempts,
            false,
            false,
            supported,
        );
    }
    assert_eq!(
        decide(Stable, &stamp(), &mut cache, 0, false, true, supported),
        clean(Reason::Quarantined, false)
    );
    let unsupported = || Probe::Unsupported {
        missing: vec!["x".into()],
    };
    assert_eq!(
        decide(Canary, &stamp(), &mut cache, 0, false, true, unsupported),
        clean(Reason::Unsupported, true)
    );
}

#[test]
fn unfinished_probe_starts_clean_once_then_probes_again() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("compat.json");
    let mut cache = CompatCache::default();
    cache
        .provisional(Stable, &stamp())
        .unwrap()
        .save(&path)
        .unwrap();
    assert_eq!(cache, CompatCache::default());

    let mut aborted = CompatCache::load(&path);
    assert!(aborted.provisional(Stable, &stamp()).is_none());
    let launch = decide(Stable, &stamp(), &mut aborted, 0, false, false, || {
        panic!("probed again")
    });
    assert_eq!(launch, clean(Reason::Unfinished, true));
    let entry = aborted.entry(Stable).unwrap();
    assert_eq!(entry.missing, [PROBE_UNFINISHED]);
    let again = aborted.provisional(Stable, &stamp()).unwrap();
    assert!(!again.entry(Stable).unwrap().notified);
    assert_eq!(
        decide(Stable, &stamp(), &mut aborted, 0, false, false, supported),
        Launch::Inject
    );

    assert_eq!(
        decide(Stable, &stamp(), &mut cache, 0, false, false, supported),
        Launch::Inject
    );
    cache.save(&path).unwrap();
    assert!(CompatCache::load(&path).entry(Stable).unwrap().supported);
    let mut next = stamp();
    next.engine = "bb".into();
    let pending = cache.provisional(Stable, &next).unwrap();
    assert!(!pending.entry(Stable).unwrap().supported);
    assert!(pending.provisional(Canary, &stamp()).is_some());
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
fn reads_boot_state_from_the_data_dir_in_use() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("DiscordCanary");
    let old = root.join("phoenix").join("boot-state");
    let moved = dir
        .path()
        .join("DiscordCanary-PhoenixData")
        .join("boot-state");
    let version = Version::new(2, 0, 101_558);
    assert_eq!(boot_attempts(&root, &version), 0);
    write_state(&old, "2.0.101558", 3);
    assert_eq!(boot_attempts(&root, &version), 3);
    assert_eq!(boot_attempts(&root, &Version::new(2, 0, 1)), 0);
    fs::write(&old, r#"{"schema":2,"version":"2.0.101558","attempts":5}"#).unwrap();
    assert_eq!(boot_attempts(&root, &version), 5);
    write_state(&moved, "2.0.101558", 1);
    assert_eq!(boot_attempts(&root, &version), 1);
    fs::write(&moved, "garbage").unwrap();
    assert_eq!(boot_attempts(&root, &version), 0);
    fs::write(&moved, r#"{"schema":1,"version":"2.0.101558"}"#).unwrap();
    assert_eq!(boot_attempts(&root, &version), 0);
}

#[test]
fn data_dir_prefers_the_moved_folder_and_leaves_both_untouched() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("Discord");
    let old = root.join("phoenix");
    let moved = dir.path().join("Discord-PhoenixData");
    assert_eq!(data_dir(&root), old);
    assert!(!old.exists() && !moved.exists());
    fs::create_dir_all(old.join("plumecord")).unwrap();
    fs::write(old.join("plumecord").join("plugins.json"), "old").unwrap();
    assert_eq!(data_dir(&root), old);
    fs::create_dir_all(moved.join("plumecord")).unwrap();
    fs::write(moved.join("plumecord").join("plugins.json"), "new").unwrap();
    assert_eq!(data_dir(&root), moved);
    let read = |data: &std::path::Path| {
        fs::read_to_string(data.join("plumecord").join("plugins.json")).unwrap()
    };
    assert_eq!(read(&moved), "new");
    assert_eq!(read(&old), "old");
    fs::remove_dir_all(&old).unwrap();
    assert_eq!(data_dir(&root), moved);
    assert!(!old.exists());
    fs::write(dir.path().join("Discord-PhoenixData.move.lock"), "").unwrap();
    assert_eq!(data_dir(&root), moved);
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
    decide(Stable, &stamp(), &mut cache, 0, false, false, || {
        Probe::Unsupported {
            missing: vec!["a".into()],
        }
    });
    decide(Canary, &stamp(), &mut cache, 0, false, false, supported);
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
        restart_pending: true,
    };
    let json = serde_json::to_string(&status).unwrap();
    assert!(json.contains("\"boot-guard\""));
    assert_eq!(serde_json::from_str::<Status>(&json).unwrap(), status);
}

#[test]
fn notice_names_the_build() {
    let v = Version::new(2, 0, 101_558);
    assert_eq!(
        notice(Reason::Unsupported, &v, &[]),
        "Plumecord does not support Discord 2.0.101558 yet, so Discord starts without it for now. You don't have to do anything. Keep opening Discord with the Plumecord icon, it looks for an update each time and comes back once there is one."
    );
    let older = [Version::new(2, 0, 101_321)];
    assert_eq!(
        notice(Reason::Unsupported, &v, &older),
        notice(Reason::Unsupported, &v, &[])
    );
    let newer = [Version::new(2, 0, 101_989), Version::new(2, 0, 102_170)];
    assert_eq!(
        notice(Reason::Unsupported, &v, &newer),
        "Discord 2.0.101558 is too old for this Plumecord, so it starts without Plumecord for now. Open Plumecord again once Discord has updated itself."
    );
    assert_eq!(
        notice(Reason::Quarantined, &v, &[]),
        "Discord 2.0.101558 did not start cleanly with Plumecord twice. Discord starts without Plumecord until either one updates."
    );
    assert_eq!(
        notice(Reason::BootGuard, &v, &[]),
        "Discord 2.0.101558 did not finish its last start, so it runs without Plumecord this time. To use Plumecord again, close Discord and open Plumecord."
    );
    assert_eq!(notice(Reason::Asked, &v, &[]), "");
}

fn injected(engine: Option<&str>) -> ChannelEntry {
    ChannelEntry {
        stamp: stamp(),
        supported: true,
        missing: Vec::new(),
        strikes: 0,
        quarantined: false,
        notified: false,
        last_injected: true,
        injected_engine: engine.map(str::to_owned),
    }
}

#[test]
fn no_running_discord_does_not_ask() {
    assert!(!restart_needed(Some(&injected(Some("aaa"))), "bbb", false));
}

#[test]
fn never_injected_does_not_ask() {
    assert!(!restart_needed(Some(&injected(None)), "bbb", true));
    assert!(!restart_needed(None, "bbb", true));
}

#[test]
fn mark_injected_records_the_engine() {
    let mut cache = CompatCache::default();
    decide(Stable, &stamp(), &mut cache, 0, false, false, supported);
    assert_eq!(cache.entry(Stable).unwrap().injected_engine, None);
    cache.mark_injected(Stable);
    let entry = cache.entry(Stable).unwrap();
    assert!(entry.last_injected);
    assert_eq!(entry.injected_engine.as_deref(), Some("aa"));
}

#[test]
fn new_stamp_keeps_the_running_engine() {
    let calls = Cell::new(0);
    let probe = || {
        calls.set(calls.get() + 1);
        supported()
    };
    let mut cache = CompatCache::default();
    decide(Stable, &stamp(), &mut cache, 0, false, false, probe);
    cache.mark_injected(Stable);
    let mut next = stamp();
    next.engine = "bb".into();
    let pending = cache.provisional(Stable, &next).unwrap();
    assert_eq!(
        pending.entry(Stable).unwrap().injected_engine.as_deref(),
        Some("aa")
    );
    assert_eq!(
        decide(Stable, &next, &mut cache, 0, false, true, probe),
        Launch::Inject
    );
    assert_eq!(calls.get(), 2);
    let entry = cache.entry(Stable).unwrap();
    assert_eq!(entry.stamp.engine, "bb");
    assert_eq!(entry.injected_engine.as_deref(), Some("aa"));
    assert!(restart_needed(Some(entry), "bb", true));
    cache.mark_injected(Stable);
    assert!(!restart_needed(cache.entry(Stable), "bb", true));
}

#[test]
fn first_update_after_an_injected_start_asks() {
    let old = |last_injected: bool| {
        let json = format!(
            r#"{{"stable":{{"stamp":{{"version":"2.0.101558","exe_len":10,"exe_modified_ns":20,"engine":"aa"}},"supported":true,"missing":[],"strikes":0,"quarantined":false,"notified":false,"last_injected":{last_injected}}}}}"#
        );
        serde_json::from_str::<CompatCache>(&json).unwrap()
    };
    let mut next = stamp();
    next.engine = "bb".into();
    let mut cache = old(true);
    let pending = cache.provisional(Stable, &next).unwrap();
    assert_eq!(
        pending.entry(Stable).unwrap().injected_engine.as_deref(),
        Some("aa")
    );
    decide(Stable, &next, &mut cache, 0, false, true, supported);
    let entry = cache.entry(Stable).unwrap();
    assert_eq!(entry.injected_engine.as_deref(), Some("aa"));
    assert!(restart_needed(Some(entry), "bb", true));
    let mut cache = old(false);
    let pending = cache.provisional(Stable, &next).unwrap();
    assert_eq!(pending.entry(Stable).unwrap().injected_engine, None);
    decide(Stable, &next, &mut cache, 0, false, true, supported);
    assert!(!restart_needed(cache.entry(Stable), "bb", true));
}
