use std::collections::{HashMap, HashSet, VecDeque};
use std::fmt::Write;

use plumecord_sdk::percent_decoded;

const MOST_MESSAGES: usize = 300;
const MOST_FACES: usize = 2_000;
const MOST_PEOPLE: usize = 100;
pub const MOST_REACTIONS: f64 = 8.0;
pub const MOST_SHOWN: usize = 5;
pub const ASKED_FOR: usize = 10;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Emoji {
    pub id: Option<u64>,
    pub name: String,
    pub burst: bool,
}

impl Emoji {
    fn is(&self, other: &Self) -> bool {
        self.burst == other.burst && self.is_drawn_as(other)
    }

    fn is_drawn_as(&self, other: &Self) -> bool {
        match (self.id, other.id) {
            (None, None) => self.name == other.name,
            (one, two) => one == two,
        }
    }

    pub fn key(&self) -> String {
        let sign = if self.burst { "+" } else { "" };
        self.id.map_or_else(
            || format!("{sign}{}", self.name),
            |id| format!("{sign}{id}"),
        )
    }

    fn address(&self) -> String {
        let name = self.id.map_or_else(
            || self.name.clone(),
            |id| {
                let name = if self.name.is_empty() {
                    "_"
                } else {
                    &self.name
                };
                format!("{name}:{id}")
            },
        );
        let mut address = String::with_capacity(name.len() * 3);
        for byte in name.bytes() {
            if byte.is_ascii_alphanumeric() || byte == b'_' {
                address.push(char::from(byte));
            } else {
                let _ = write!(address, "%{byte:02X}");
            }
        }
        address
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Limits {
    pub reactions: f64,
    pub people: f64,
    pub only_where_i_write: bool,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            reactions: MOST_REACTIONS,
            people: 0.0,
            only_where_i_write: false,
        }
    }
}

fn fits(count: usize, most: f64) -> bool {
    u32::try_from(count).is_ok_and(|count| f64::from(count) <= most)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reaction {
    pub emoji: Emoji,
    pub count: usize,
    people: Vec<u64>,
    asked: bool,
}

impl Reaction {
    pub const fn new(emoji: Emoji, count: usize) -> Self {
        Self {
            emoji,
            count,
            people: Vec::new(),
            asked: false,
        }
    }

    fn faces<'a>(
        &self,
        faces: &'a HashMap<u64, String>,
        left_out: &HashSet<u64>,
    ) -> Vec<(u64, &'a str)> {
        self.people
            .iter()
            .filter(|person| !left_out.contains(*person))
            .filter_map(|person| Some((*person, faces.get(person)?.as_str())))
            .take(MOST_SHOWN)
            .collect()
    }

    fn is_within(&self, limits: Limits) -> bool {
        limits.people < 1.0 || fits(self.count, limits.people)
    }

    fn is_short(&self, faces: &HashMap<u64, String>, left_out: &HashSet<u64>) -> bool {
        !self.asked && self.faces(faces, left_out).len() < self.count.min(MOST_SHOWN)
    }
}

struct Message {
    channel: u64,
    reactions: Vec<Reaction>,
}

impl Message {
    fn is_shown(&self, limits: Limits) -> bool {
        let different = self
            .reactions
            .iter()
            .enumerate()
            .filter(|(at, reaction)| {
                !self.reactions[..*at]
                    .iter()
                    .any(|before| before.emoji.is_drawn_as(&reaction.emoji))
            })
            .count();
        fits(different, limits.reactions)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Job {
    pub message: u64,
    pub emoji: Emoji,
    pub path: String,
}

#[derive(Default)]
pub struct Known {
    messages: HashMap<u64, Message>,
    order: VecDeque<u64>,
    faces: HashMap<u64, String>,
    on_screen: HashSet<u64>,
    limits: Limits,
    rooms: HashMap<u64, Option<bool>>,
    left_out: HashSet<u64>,
}

impl Known {
    pub fn is_met(&self, person: u64) -> bool {
        self.faces.contains_key(&person)
    }

    pub fn meet(&mut self, person: u64, avatar: Option<&str>) {
        if self.faces.len() >= MOST_FACES && !self.is_met(person) {
            let shown = self
                .messages
                .values()
                .flat_map(|message| &message.reactions)
                .flat_map(|reaction| reaction.people.iter().copied())
                .collect::<HashSet<_>>();
            self.faces.retain(|id, _| shown.contains(id));
        }
        self.faces
            .insert(person, plumecord_sdk::avatar(person, avatar, 40));
    }

    pub fn look(&mut self, id: u64, channel: u64, reactions: Vec<Reaction>) {
        if self.messages.contains_key(&id) {
            return;
        }
        self.order.push_back(id);
        if self.order.len() > MOST_MESSAGES
            && let Some(oldest) = self.order.pop_front()
        {
            self.messages.remove(&oldest);
        }
        self.messages.insert(id, Message { channel, reactions });
    }

    pub fn is_looked_at(&self, id: u64) -> bool {
        self.messages.contains_key(&id)
    }

    fn reaction(&mut self, id: u64, emoji: &Emoji) -> Option<&mut Reaction> {
        self.messages
            .get_mut(&id)?
            .reactions
            .iter_mut()
            .find(|reaction| reaction.emoji.is(emoji))
    }

    pub fn joined(&mut self, id: u64, emoji: &Emoji, person: u64) -> bool {
        let met = self.is_met(person);
        let Some(message) = self.messages.get_mut(&id) else {
            return false;
        };
        let at = message
            .reactions
            .iter()
            .position(|reaction| reaction.emoji.is(emoji))
            .unwrap_or_else(|| {
                message.reactions.push(Reaction::new(emoji.clone(), 0));
                message.reactions.len() - 1
            });
        let reaction = &mut message.reactions[at];
        if reaction.people.contains(&person) {
            return false;
        }
        reaction.count += 1;
        reaction.asked &= met;
        if reaction.people.len() < MOST_PEOPLE {
            reaction.people.push(person);
        }
        true
    }

    pub fn left(&mut self, id: u64, emoji: &Emoji, person: u64) -> bool {
        let Some(reaction) = self.reaction(id, emoji) else {
            return false;
        };
        let before = reaction.people.len();
        reaction.count = reaction.count.saturating_sub(1);
        reaction.people.retain(|known| *known != person);
        if reaction.people.len() != before {
            reaction.asked = false;
        }
        if reaction.count == 0 {
            self.cleared_of(id, emoji);
        }
        true
    }

    fn cleared_of(&mut self, id: u64, emoji: &Emoji) {
        if let Some(message) = self.messages.get_mut(&id) {
            message.reactions.retain(|known| !known.emoji.is(emoji));
        }
    }

    pub fn clear_emoji(&mut self, id: u64, emoji: &Emoji) -> bool {
        self.messages.get_mut(&id).is_some_and(|message| {
            let before = message.reactions.len();
            message
                .reactions
                .retain(|known| !known.emoji.is_drawn_as(emoji));
            message.reactions.len() != before
        })
    }

    pub fn clear(&mut self, id: u64) -> bool {
        self.messages
            .get_mut(&id)
            .is_some_and(|message| !std::mem::take(&mut message.reactions).is_empty())
    }

    pub fn delete(&mut self, id: u64) {
        self.order.retain(|known| *known != id);
        self.messages.remove(&id);
        self.on_screen.remove(&id);
    }

    pub fn answered(&mut self, id: u64, emoji: &Emoji, people: &[u64]) -> bool {
        let Some(reaction) = self.reaction(id, emoji) else {
            return false;
        };
        reaction.asked = true;
        let before = reaction.people.len();
        for person in people {
            if reaction.people.len() < MOST_PEOPLE && !reaction.people.contains(person) {
                reaction.people.push(*person);
            }
        }
        reaction.people.len() != before
    }

    pub fn limit(&mut self, limits: Limits) -> bool {
        std::mem::replace(&mut self.limits, limits) != limits
    }

    pub fn leave_out(&mut self, people: HashSet<u64>) -> bool {
        let changed = self.left_out != people;
        self.left_out = people;
        changed
    }

    pub fn unsure_room(&self, id: u64) -> Option<u64> {
        let channel = self.messages.get(&id)?.channel;
        (self.limits.only_where_i_write && !self.rooms.contains_key(&channel)).then_some(channel)
    }

    pub fn ask_room(&mut self, channel: u64) {
        self.rooms.insert(channel, None);
    }

    pub fn learn_room(&mut self, channel: u64, read_only: bool) {
        self.rooms.insert(channel, Some(read_only));
    }

    fn shows(&self, message: &Message) -> bool {
        message.is_shown(self.limits)
            && (!self.limits.only_where_i_write
                || self.rooms.get(&message.channel) == Some(&Some(false)))
    }

    pub fn mark_drawn(&mut self, id: u64) {
        self.on_screen.insert(id);
    }

    pub fn look_away(&mut self) {
        self.on_screen.clear();
    }

    pub fn has_work(&self) -> bool {
        self.next().is_some()
    }

    pub fn next(&self) -> Option<Job> {
        let (id, message, reaction) = self
            .on_screen
            .iter()
            .filter_map(|id| Some((*id, self.messages.get(id)?)))
            .filter(|(_, message)| self.shows(message))
            .filter_map(|(id, message)| {
                let short = message.reactions.iter().find(|known| {
                    known.is_within(self.limits) && known.is_short(&self.faces, &self.left_out)
                })?;
                Some((id, message, short))
            })
            .max_by_key(|(id, ..)| *id)?;
        Some(Job {
            message: id,
            emoji: reaction.emoji.clone(),
            path: format!(
                "/channels/{}/messages/{id}/reactions/{}?limit={ASKED_FOR}&type={}",
                message.channel,
                reaction.emoji.address(),
                u8::from(reaction.emoji.burst),
            ),
        })
    }

    pub fn faces(&self, id: u64) -> Vec<(String, Vec<(u64, &str)>)> {
        self.messages
            .get(&id)
            .filter(|message| self.shows(message))
            .map_or_default(|message| {
                message
                    .reactions
                    .iter()
                    .filter(|reaction| reaction.is_within(self.limits))
                    .map(|reaction| {
                        let faces = reaction.faces(&self.faces, &self.left_out);
                        (reaction.emoji.key(), faces)
                    })
                    .filter(|(_, faces)| !faces.is_empty())
                    .collect()
            })
    }
}

pub fn emoji_in(path: &str, burst: bool) -> Option<Emoji> {
    let (_, rest) = path.split_once("/reactions/")?;
    let text = percent_decoded(rest.split(['?', '/']).next()?)?;
    let custom = text
        .rsplit_once(':')
        .and_then(|(name, id)| Some((name.to_owned(), id.parse().ok()?)));
    let (name, id) = custom.map_or((text, None), |(name, id)| (name, Some(id)));
    (!name.is_empty()).then_some(Emoji { id, name, burst })
}
