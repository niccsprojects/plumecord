use std::collections::{HashMap, VecDeque};

const CDN: &str = "https://cdn.discordapp.com";
const MOST_MESSAGES: usize = 300;
const MOST_FACES: usize = 1_000;
const MOST_PEOPLE: usize = 100;
const MOST_REACTIONS: usize = 20;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Emoji {
    pub id: Option<u64>,
    pub name: String,
}

impl Emoji {
    fn is(&self, other: &Self) -> bool {
        match (self.id, other.id) {
            (None, None) => self.name == other.name,
            (one, two) => one == two,
        }
    }

    pub fn picture(&self) -> Option<String> {
        Some(format!("{CDN}/emojis/{}.webp?size=32", self.id?))
    }
}

pub struct Reaction {
    pub emoji: Emoji,
    pub people: Vec<u64>,
}

#[derive(Default)]
pub struct Known {
    messages: HashMap<u64, Vec<Reaction>>,
    order: VecDeque<u64>,
    faces: HashMap<u64, String>,
}

impl Known {
    pub fn meet(&mut self, person: u64, avatar: Option<&str>) {
        if self.faces.len() >= MOST_FACES && !self.faces.contains_key(&person) {
            let shown = &self.messages;
            self.faces.retain(|id, _| {
                shown
                    .values()
                    .flatten()
                    .any(|reaction| reaction.people.contains(id))
            });
        }
        if self.faces.len() < MOST_FACES || self.faces.contains_key(&person) {
            self.faces.insert(person, avatar_url(person, avatar));
        }
    }

    pub fn add(&mut self, message: u64, emoji: &Emoji, person: u64) -> bool {
        if !self.faces.contains_key(&person) {
            return false;
        }
        if !self.messages.contains_key(&message) {
            self.order.push_back(message);
            if self.order.len() > MOST_MESSAGES
                && let Some(oldest) = self.order.pop_front()
            {
                self.messages.remove(&oldest);
            }
        }
        let reactions = self.messages.entry(message).or_default();
        let known = reactions
            .iter()
            .position(|reaction| reaction.emoji.is(emoji));
        let at = known.unwrap_or_else(|| {
            reactions.push(Reaction {
                emoji: emoji.clone(),
                people: Vec::new(),
            });
            reactions.len() - 1
        });
        if reactions.len() > MOST_REACTIONS {
            reactions.pop();
            return false;
        }
        let people = &mut reactions[at].people;
        let new = people.len() < MOST_PEOPLE && !people.contains(&person);
        if new {
            people.push(person);
        }
        new
    }

    pub fn remove(&mut self, message: u64, emoji: &Emoji, person: Option<u64>) -> bool {
        let Some(reactions) = self.messages.get_mut(&message) else {
            return false;
        };
        let Some(at) = reactions
            .iter()
            .position(|reaction| reaction.emoji.is(emoji))
        else {
            return false;
        };
        let people = &mut reactions[at].people;
        let before = people.len();
        people.retain(|known| person.is_some_and(|person| *known != person));
        let changed = people.len() != before;
        if people.is_empty() {
            reactions.remove(at);
        }
        if reactions.is_empty() {
            self.clear(message);
        }
        changed
    }

    pub fn clear(&mut self, message: u64) -> bool {
        self.order.retain(|known| *known != message);
        self.messages.remove(&message).is_some()
    }

    pub fn reactions(&self, message: u64) -> &[Reaction] {
        self.messages.get(&message).map_or(&[], Vec::as_slice)
    }

    pub fn face(&self, person: u64) -> Option<&str> {
        self.faces.get(&person).map(String::as_str)
    }
}

fn avatar_url(person: u64, avatar: Option<&str>) -> String {
    avatar.map_or_else(
        || format!("{CDN}/embed/avatars/{}.png", (person >> 22) % 6),
        |hash| format!("{CDN}/avatars/{person}/{hash}.webp?size=32"),
    )
}

pub fn emoji_in(path: &str) -> Option<Emoji> {
    let (_, rest) = path.split_once("/reactions/")?;
    let text = decoded(rest.split(['?', '/']).next()?)?;
    let custom = text
        .rsplit_once(':')
        .and_then(|(name, id)| Some((name.to_owned(), id.parse().ok()?)));
    let (name, id) = custom.map_or((text, None), |(name, id)| (name, Some(id)));
    (!name.is_empty()).then_some(Emoji { id, name })
}

fn decoded(text: &str) -> Option<String> {
    let mut bytes = Vec::with_capacity(text.len());
    let mut rest = text.bytes();
    while let Some(byte) = rest.next() {
        bytes.push(if byte == b'%' {
            let digit = |byte: Option<u8>| char::from(byte?).to_digit(16);
            let (high, low) = (digit(rest.next())?, digit(rest.next())?);
            u8::try_from(high * 16 + low).ok()?
        } else {
            byte
        });
    }
    String::from_utf8(bytes).ok()
}
