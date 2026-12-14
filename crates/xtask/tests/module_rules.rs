#[path = "../../../modules/privacy-shield/src/blocklog.rs"]
mod blocklog;

use blocklog::{BlockLog, FLUSH_MS, KEPT, Kind, WHAT_MAX, link_note};

const AT: u64 = 1_800_000_000_000;

#[test]
fn log_keeps_the_newest_200() {
    let mut log = BlockLog::new();
    for at in 0..=KEPT as u64 {
        log.record(AT + at, Kind::Analytics, &at.to_string());
    }

    let kept = log.entries().collect::<Vec<_>>();
    assert_eq!(kept.len(), KEPT);
    assert_eq!(kept[0].what, KEPT.to_string());
    assert_eq!(kept[0].at, AT + KEPT as u64);
    assert_eq!(kept[KEPT - 1].what, "1");
    assert!(kept.iter().all(|entry| entry.kind == Kind::Analytics));
}

#[test]
fn totals_outlive_the_ring() {
    let mut log = BlockLog::new();
    for at in 0..KEPT as u64 + 50 {
        log.record(AT + at, Kind::Metrics, "POST /metrics/v2");
    }
    log.record(AT, Kind::FileName, "1 upload renamed");

    assert_eq!(log.entries().count(), KEPT);
    assert_eq!(log.total(Kind::Metrics), KEPT as u64 + 50);
    assert_eq!(log.total(Kind::FileName), 1);
    assert_eq!(log.total(Kind::Analytics), 0);
}

#[test]
fn totals_round_trip() {
    let mut log = BlockLog::new();
    for (count, kind) in (1..).zip(Kind::ALL) {
        for _ in 0..count {
            log.record(AT, kind, "x");
        }
    }

    let read = BlockLog::with_totals(&log.totals_json());

    for (count, kind) in (1..).zip(Kind::ALL) {
        assert_eq!(read.total(kind), count, "{}", kind.label());
    }
    assert_eq!(read.entries().count(), 0);
}

#[test]
fn damaged_totals_read_as_zero() {
    for damaged in [
        "",
        "not json",
        "{\"analytics\":-3}",
        "{\"analytics\":\"7\"}",
    ] {
        let log = BlockLog::with_totals(damaged);
        assert!(
            Kind::ALL.iter().all(|kind| log.total(*kind) == 0),
            "{damaged}"
        );
    }

    let older = BlockLog::with_totals("{\"analytics\":4,\"metrics\":2}");
    assert_eq!(older.total(Kind::Analytics), 4);
    assert_eq!(older.total(Kind::Metrics), 2);
    assert_eq!(older.total(Kind::LinkReceived), 0);
}

#[test]
fn what_is_cut_at_120_characters() {
    let mut log = BlockLog::new();
    log.record(AT, Kind::LinkSent, &"ä".repeat(WHAT_MAX + 30));
    log.record(AT, Kind::LinkSent, "short");

    let whats = log
        .entries()
        .map(|entry| entry.what.chars().count())
        .collect::<Vec<_>>();
    assert_eq!(whats, [5, WHAT_MAX]);
}

#[test]
fn link_note_names_parameters_not_values() {
    assert_eq!(
        link_note("youtube.com", &["si", "utm_source"]),
        "youtube.com: si, utm_source"
    );
    assert_eq!(
        link_note("x.com", &["utm_source", "utm_source"]),
        "x.com: utm_source"
    );
    assert_eq!(link_note("amazon.de", &[]), "amazon.de");
}

#[test]
fn clear_resets_ring_and_totals() {
    let mut log = BlockLog::new();
    log.record(AT, Kind::LinkReceived, "x.com: s, t");
    log.record(AT, Kind::Analytics, "POST /science");

    log.clear();

    assert_eq!(log.entries().count(), 0);
    assert!(Kind::ALL.iter().all(|kind| log.total(*kind) == 0));
    assert_eq!(
        BlockLog::with_totals(&log.totals_json()).total(Kind::Analytics),
        0
    );
}

#[test]
fn flush_is_due_once_per_30_seconds() {
    let mut log = BlockLog::new();
    assert!(!log.flush_due(AT), "nothing to save yet");

    log.record(AT, Kind::Analytics, "POST /science");
    assert!(log.flush_due(AT));
    assert!(!log.flush_due(AT), "saved already");

    log.record(AT + 1, Kind::Analytics, "POST /science");
    assert!(!log.flush_due(AT + FLUSH_MS - 1));
    assert!(log.flush_due(AT + FLUSH_MS));
    assert!(!log.flush_due(AT + 3 * FLUSH_MS), "nothing new since");
}
