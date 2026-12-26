use plumecord_sdk::Pacer;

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
fn pause_holds_until_its_time() {
    let mut pacer = Pacer::new(GAP);
    let _ = pacer.next(AT);
    pacer.pause_until(AT + 5_000);
    pacer.done(AT + 100);
    assert_eq!(pacer.next(AT + 200), Some(AT + 5_000));
    pacer.done(AT + 5_050);
    assert_eq!(pacer.next(AT + 5_060), Some(AT + 5_050 + GAP));
}
