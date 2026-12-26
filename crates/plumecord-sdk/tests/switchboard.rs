#![allow(clippy::unnecessary_wraps)]

use std::cell::Cell;
use std::rc::Rc;

use plumecord_sdk::{Switchboard, ToggleSet, Unavailable};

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
