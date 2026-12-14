#![allow(clippy::unnecessary_wraps)]

use std::cell::Cell;
use std::rc::Rc;

use plumecord_sdk::{Status, Switchboard, ToggleSet, Unavailable};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum T {
    A,
    B,
    C,
}

impl ToggleSet for T {
    const ALL: &'static [Self] = &[Self::A, Self::B, Self::C];

    fn id(self) -> &'static str {
        match self {
            Self::A => "A",
            Self::B => "B",
            Self::C => "C",
        }
    }

    fn default_on(self) -> bool {
        matches!(self, Self::A)
    }
}

type Counter = Rc<Cell<u32>>;

struct Probe(Counter);

impl Drop for Probe {
    fn drop(&mut self) {
        self.0.set(self.0.get() + 1);
    }
}

fn probe(drops: &Counter) -> Result<Probe, Unavailable> {
    Ok(Probe(drops.clone()))
}

#[test]
fn sync_enables_wanted_toggles_once() {
    let calls = Cell::new(0);
    let drops = Counter::default();
    let mut board = Switchboard::<T, Probe>::new();
    for _ in 0..2 {
        board.sync(
            |_| true,
            |_| {
                calls.set(calls.get() + 1);
                probe(&drops)
            },
        );
    }
    assert_eq!(calls.get(), 3);
    assert_eq!(drops.get(), 0);
}

#[test]
fn failed_toggle_leaves_the_others_held() {
    let drops = Counter::default();
    let mut board = Switchboard::<T, Probe>::new();
    let status = board.sync(
        |_| true,
        |t| {
            if t == T::B {
                Err("not-found-in-this-build".into())
            } else {
                probe(&drops)
            }
        },
    );
    assert!(board.is_on(T::A));
    assert!(board.is_on(T::C));
    assert!(!board.is_on(T::B));
    assert_eq!(
        status.unavailable,
        vec![("B", "not-found-in-this-build".to_owned())]
    );
}

#[test]
fn turning_a_toggle_off_drops_its_hook() {
    let drops = Counter::default();
    let mut board = Switchboard::<T, Probe>::new();
    board.sync(|_| true, |_| probe(&drops));
    board.sync(|t| t != T::A, |_| probe(&drops));
    assert_eq!(drops.get(), 1);
    assert!(board.held(T::A).is_none());
    assert!(board.held(T::B).is_some());
}

#[test]
fn unavailable_toggle_is_retried_and_clears() {
    let drops = Counter::default();
    let mut board = Switchboard::<T, Probe>::new();
    let first = board.sync(
        |_| true,
        |t| {
            if t == T::B {
                Err("missing".into())
            } else {
                probe(&drops)
            }
        },
    );
    assert_eq!(first.unavailable.len(), 1);
    let second = board.sync(|_| true, |_| probe(&drops));
    assert_eq!(second, Status::default());
    assert!(board.is_on(T::B));
}

#[test]
fn unwanted_failed_toggle_leaves_the_status() {
    let mut board = Switchboard::<T, Probe>::new();
    let first = board.sync(|_| true, |_| Err("missing".into()));
    assert_eq!(first.unavailable.len(), 3);
    let second = board.sync(|_| false, |_| Err("missing".into()));
    assert_eq!(second, Status::default());
}

#[test]
fn status_json_escapes_text() {
    let mut board = Switchboard::<T, Probe>::new();
    let status = board.sync(|t| t == T::B, |_| Err("say \"no\"\n".into()));
    assert_eq!(status.to_json(), "{\"B\":\"say \\\"no\\\"\\n\"}");
    let empty = board.sync(|_| false, |_| Err("x".into()));
    assert_eq!(empty.to_json(), "{}");
}
