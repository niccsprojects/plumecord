use std::cell::Cell;
use std::fs;

use plumecord_discovery::DiscordChannel::{self, Canary, Stable};
use plumecord_discovery::compat::{
    Boot, BuildStamp, CompatCache, Launch, PROBE_UNFINISHED, Probe, Reason,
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
