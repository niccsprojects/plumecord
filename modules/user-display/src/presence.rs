use std::collections::{HashMap, HashSet, VecDeque};

pub const MOST_PEOPLE: usize = 50_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Client {
    Desktop,
    Web,
    Mobile,
    Embedded,
    Vr,
}

impl Client {
    pub const ALL: [Self; 5] = [
        Self::Desktop,
        Self::Web,
        Self::Mobile,
        Self::Embedded,
        Self::Vr,
    ];

    const fn rank(self) -> u8 {
        match self {
            Self::Mobile => 0,
            Self::Web => 1,
            Self::Embedded => 2,
            Self::Vr => 3,
            Self::Desktop => 4,
        }
    }

    #[must_use]
    pub fn named(name: &str) -> Option<Self> {
        Some(match name {
            "desktop" => Self::Desktop,
            "web" => Self::Web,
            "mobile" => Self::Mobile,
            "embedded" => Self::Embedded,
            "vr" => Self::Vr,
            _ => return None,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Dot {
    Invisible,
    DoNotDisturb,
    Idle,
    Online,
}

impl Dot {
    #[must_use]
    pub fn named(name: &str) -> Option<Self> {
        Some(match name {
            "online" => Self::Online,
            "idle" => Self::Idle,
            "dnd" => Self::DoNotDisturb,
            "invisible" => Self::Invisible,
            _ => return None,
        })
    }

    #[must_use]
    pub const fn argb(self) -> u32 {
        match self {
            Self::Online => 0xFF23_A55A,
            Self::Idle => 0xFFF0_B232,
            Self::DoNotDisturb => 0xFFF2_3F43,
            Self::Invisible => 0xFF80_848E,
        }
    }

    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Online => "Online",
            Self::Idle => "Idle",
            Self::DoNotDisturb => "Do Not Disturb",
            Self::Invisible => "Invisible",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Clients([Option<Dot>; Client::ALL.len()]);

impl Clients {
    #[must_use]
    pub fn read<T: AsRef<str>>(statuses: impl IntoIterator<Item = (T, T)>) -> Self {
        let mut clients = Self::default();
        for (client, status) in statuses {
            if let (Some(client), Some(dot)) =
                (Client::named(client.as_ref()), Dot::named(status.as_ref()))
            {
                let held = &mut clients.0[client as usize];
                *held = (*held).max(Some(dot));
            }
        }
        clients
    }

    pub fn shown(self) -> impl Iterator<Item = (Client, Dot)> {
        Client::ALL
            .into_iter()
            .filter_map(move |client| Some((client, self.0[client as usize]?)))
    }

    #[must_use]
    pub fn telling(self) -> Vec<(Client, Dot)> {
        let mut shown = self.shown().collect::<Vec<_>>();
        shown.sort_by_key(|(client, _)| client.rank());
        shown
    }

    #[must_use]
    pub fn is_empty(self) -> bool {
        self == Self::default()
    }
}

#[derive(Debug, Default)]
pub struct People {
    clients: HashMap<u64, Clients>,
    bots: HashMap<u64, bool>,
    drawn: HashSet<u64>,
    unsure: VecDeque<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Look {
    Nothing,
    Ask,
    Clients(Clients),
}

impl People {
    pub fn set(&mut self, user: u64, clients: Clients) -> bool {
        let before = if clients.is_empty() {
            self.clients.remove(&user)
        } else {
            if self.clients.len() >= MOST_PEOPLE && !self.clients.contains_key(&user) {
                return false;
            }
            self.clients.insert(user, clients)
        };
        before.unwrap_or_default() != clients && self.drawn.contains(&user)
    }

    #[must_use]
    pub fn knows(&self, user: u64) -> bool {
        self.clients.contains_key(&user)
    }

    pub fn look(&mut self, user: u64, bots: bool) -> Look {
        if self.drawn.len() >= MOST_PEOPLE {
            self.drawn.clear();
        }
        self.drawn.insert(user);
        let Some(&clients) = self.clients.get(&user) else {
            return Look::Nothing;
        };
        if bots {
            return Look::Clients(clients);
        }
        match self.bots.get(&user) {
            Some(true) => Look::Nothing,
            Some(false) => Look::Clients(clients),
            None => {
                if !self.unsure.contains(&user) {
                    self.unsure.push_back(user);
                }
                Look::Ask
            }
        }
    }

    pub fn unsure(&mut self, most: usize) -> Vec<u64> {
        let end = self.unsure.len().min(most);
        self.unsure.drain(..end).collect()
    }

    pub fn learn(&mut self, user: u64, bot: bool) {
        if self.bots.len() >= MOST_PEOPLE {
            self.bots.clear();
        }
        self.bots.insert(user, bot);
    }

    pub fn forget_statuses(&mut self) {
        self.clients.clear();
    }
}

#[derive(Debug, Default)]
pub struct Sessions {
    accounts: HashMap<String, u64>,
    clients: HashMap<u64, Clients>,
}

impl Sessions {
    pub fn signed_in(&mut self, user: u64, session: String, clients: Clients) -> bool {
        let again = self.accounts.values().any(|&known| known == user);
        self.accounts.retain(|_, known| *known != user);
        self.accounts.insert(session, user);
        self.clients.insert(user, clients);
        again
    }

    pub fn replace(&mut self, sessions: &[String], clients: Clients) -> Option<u64> {
        let user = sessions
            .iter()
            .find_map(|session| self.accounts.get(session))
            .copied()?;
        self.clients.insert(user, clients);
        Some(user)
    }

    #[must_use]
    pub fn of(&self, user: u64) -> Option<Clients> {
        self.clients.get(&user).copied()
    }
}
