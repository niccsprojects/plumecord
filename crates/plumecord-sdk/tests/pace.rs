use plumecord_sdk::{Pacer, retry_after_ms};

const GAP: u64 = 1_000;
const AT: u64 = 1_800_000_000_000;

#[test]
fn pacer_spaces_requests() {
    let mut pacer = Pacer::new(GAP);
    assert_eq!(pacer.next(AT), Some(AT));
    pacer.done(AT + 300);
    assert_eq!(pacer.next(AT + 400), Some(AT + 300 + GAP));
    pacer.done(AT + 2_000);
    assert_eq!(pacer.next(AT + 60_000), Some(AT + 60_000));
}

#[test]
fn one_request_in_flight() {
    let mut pacer = Pacer::new(GAP);
    assert!(pacer.next(AT).is_some());
    assert_eq!(pacer.next(AT + 1), None);
    assert_eq!(pacer.next(AT + 3_600_000), None);
    pacer.done(AT + 3_600_000);
    assert!(pacer.next(AT + 3_600_001).is_some());
}

#[test]
fn failed_id_is_remembered() {
    let mut pacer = Pacer::new(GAP);
    assert!(!pacer.is_failed(7));
    pacer.failed(7);
    assert!(pacer.is_failed(7));
    assert!(!pacer.is_failed(8));
    let _ = pacer.next(AT);
    pacer.done(AT);
    pacer.pause_until(AT + 5_000);
    assert!(pacer.is_failed(7));
}

#[test]
fn pause_holds_until_its_time() {
    let mut pacer = Pacer::new(GAP);
    let _ = pacer.next(AT);
    pacer.pause_until(AT + 5_000);
    pacer.done(AT + 100);
    assert_eq!(pacer.next(AT + 200), Some(AT + 5_000));
    pacer.done(AT + 5_050);
    assert_eq!(pacer.next(AT + 5_060), Some(AT + 5_050 + GAP));
}

#[test]
fn a_shorter_pause_never_ends_a_longer_one() {
    let mut pacer = Pacer::new(GAP);
    pacer.pause_until(AT + 9_000);
    pacer.pause_until(AT + 2_000);
    assert_eq!(pacer.next(AT), Some(AT + 9_000));
}

#[test]
fn a_clock_that_went_back_cannot_stretch_the_gap() {
    let mut pacer = Pacer::new(GAP);
    let _ = pacer.next(AT);
    pacer.done(AT);
    assert_eq!(pacer.next(AT - 3_600_000), Some(AT - 3_600_000 + GAP));
}

#[test]
fn retry_after_is_whole_milliseconds_within_an_hour() {
    assert_eq!(retry_after_ms(Some(5.0)), 5_000);
    assert_eq!(retry_after_ms(Some(0.3)), 1_000);
    assert_eq!(retry_after_ms(Some(1.2345)), 1_235);
    assert_eq!(retry_after_ms(Some(1e12)), 3_600_000);
    for unnamed in [None, Some(f64::NAN), Some(-1.0), Some(f64::INFINITY)] {
        assert_eq!(retry_after_ms(unnamed), 60_000);
    }
}
