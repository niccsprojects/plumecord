#![forbid(unsafe_code)]

mod clock;
#[cfg(windows)]
mod watch;

pub use clock::{Clock, Report};
#[cfg(windows)]
pub use watch::Watch;

use std::sync::Arc;
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PlayerId(u32);

impl PlayerId {
    #[must_use]
    pub const fn number(self) -> u32 {
        self.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Press {
    Previous,
    Toggle,
    Next,
    Shuffle,
    Repeat,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Repeat {
    #[default]
    Off,
    All,
    One,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Modes {
    pub shuffle: bool,
    pub repeat: Repeat,
}

impl Modes {
    #[must_use]
    pub const fn pressed(self, press: Press) -> Self {
        match press {
            Press::Shuffle => Self {
                shuffle: !self.shuffle,
                ..self
            },
            Press::Repeat => Self {
                repeat: match self.repeat {
                    Repeat::Off => Repeat::All,
                    Repeat::All => Repeat::One,
                    Repeat::One => Repeat::Off,
                },
                ..self
            },
            Press::Previous | Press::Toggle | Press::Next => self,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub enum Wish {
    Press(PlayerId, Press),
    Seek {
        player: PlayerId,
        song: u64,
        to: Duration,
    },
    Pick(PlayerId),
    Browsers(bool),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Player,
    Browser,
    Ours,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Source {
    pub name: String,
    pub kind: Kind,
}

#[expect(
    clippy::struct_excessive_bools,
    reason = "what a player offers, one by one"
)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Offers {
    pub previous: bool,
    pub toggle: bool,
    pub next: bool,
    pub seek: bool,
    pub shuffle: bool,
    pub repeat: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Song {
    pub number: u64,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub cover: Option<Arc<[u8]>>,
    pub video: bool,
    pub ad: bool,
}

#[derive(Clone, Debug)]
pub struct Player {
    pub id: PlayerId,
    pub key: Arc<str>,
    pub app: String,
    pub kind: Kind,
    pub song: Song,
    pub clock: Clock,
    pub offers: Offers,
    pub modes: Modes,
}

#[derive(Clone, Debug, Default)]
pub struct Snapshot {
    pub players: Vec<Player>,
    pub shown: Option<usize>,
}

impl Snapshot {
    #[must_use]
    pub fn shown(&self) -> Option<&Player> {
        self.players.get(self.shown?)
    }

    #[must_use]
    pub fn player(&self, id: PlayerId) -> Option<&Player> {
        self.players.iter().find(|player| player.id == id)
    }
}

pub trait Host: 'static {
    type Ask: Send + 'static;

    fn source(&mut self, key: &str) -> Source;
    fn changed(&mut self, now: &Arc<Snapshot>);
    fn refused(&mut self, player: PlayerId);
    fn failed(&mut self, why: &str);
    fn asked(&mut self, ask: Self::Ask);
    fn wait(&mut self) -> Option<Duration>;
    fn woke(&mut self);
}
