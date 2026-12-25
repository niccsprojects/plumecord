use std::collections::BTreeMap;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Rules {
    pub silenced: Option<Vec<u64>>,
    pub replies: Option<Replies>,
    pub one_ping: Option<OnePing>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Replies {
    pub always: bool,
    pub allowed: Vec<u64>,
    pub refused: Vec<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[expect(clippy::struct_excessive_bools, reason = "one per setting")]
pub struct OnePing {
    pub people: bool,
    pub groups: bool,
    pub mentions: bool,
    pub everyone: bool,
    pub never: Vec<u64>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    #[default]
    Server,
    Person,
    Group,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each is one fact about the message"
)]
pub struct Message {
    pub author: u64,
    pub own: bool,
    pub kind: Kind,
    pub mentions_me: bool,
    pub everyone: bool,
    pub answers_me: bool,
    pub keyword: bool,
    pub first_unread: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mention {
    #[default]
    Keep,
    Add,
    Remove,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Verdict {
    pub mention: Mention,
    pub silenced: bool,
    pub quiet: bool,
}

#[must_use]
pub fn decide(rules: &Rules, message: &Message) -> Verdict {
    if message.own {
        return Verdict::default();
    }
    let author = message.author;
    let silenced = rules
        .silenced
        .as_ref()
        .is_some_and(|silenced| silenced.contains(&author));
    let answered = rules.replies.as_ref().filter(|_| message.answers_me);
    let wanted = if message.keyword {
        true
    } else if silenced {
        false
    } else {
        answered.map_or(message.mentions_me, |replies| replies.ping(author))
    };
    let everyone = message.everyone && !silenced;
    let quiet = rules
        .one_ping
        .as_ref()
        .is_some_and(|rule| rule.holds_back(message, wanted, everyone));
    Verdict {
        mention: match (message.mentions_me, wanted) {
            (false, true) => Mention::Add,
            (true, false) => Mention::Remove,
            _ => Mention::Keep,
        },
        silenced,
        quiet,
    }
}

impl Replies {
    fn ping(&self, author: u64) -> bool {
        !self.refused.contains(&author) && (self.always || self.allowed.contains(&author))
    }
}

impl OnePing {
    fn holds_back(&self, message: &Message, mentions_me: bool, everyone: bool) -> bool {
        let affected = match message.kind {
            Kind::Server => false,
            Kind::Person => self.people,
            Kind::Group => self.groups,
        };
        let heard = message.first_unread
            || self.never.contains(&message.author)
            || self.mentions && mentions_me
            || self.everyone && everyone;
        affected && !heard
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Unread {
    first: BTreeMap<u64, u64>,
}

impl Unread {
    pub const fn new() -> Self {
        Self {
            first: BTreeMap::new(),
        }
    }

    pub fn arrived(&mut self, channel: u64, message: u64) -> bool {
        *self.first.entry(channel).or_insert(message) == message
    }

    pub fn read(&mut self, channel: u64, up_to: u64) {
        if self
            .first
            .get(&channel)
            .is_some_and(|&first| first <= up_to)
        {
            self.first.remove(&channel);
        }
    }

    pub fn marked_unread(&mut self, channel: u64, after: u64) {
        self.first.insert(channel, after.saturating_add(1));
    }

    pub fn left_over(&mut self, unread: impl IntoIterator<Item = (u64, u64)>) {
        for (channel, after) in unread {
            self.first
                .entry(channel)
                .or_insert_with(|| after.saturating_add(1));
        }
    }
}

#[must_use]
pub fn ids(list: &str) -> Vec<u64> {
    list.split(|c: char| c == ',' || c.is_ascii_whitespace())
        .filter_map(|id| id.parse().ok())
        .collect()
}

fn marks(marked: &str) -> impl Iterator<Item = (u64, bool)> {
    marked.split(' ').filter_map(|mark| {
        let (on, id) = mark
            .strip_prefix('+')
            .map(|id| (true, id))
            .or_else(|| mark.strip_prefix('-').map(|id| (false, id)))?;
        Some((id.parse().ok()?, on))
    })
}

#[must_use]
pub fn listed(typed: &str, marked: &str) -> Vec<u64> {
    let mut list = ids(typed);
    for (id, on) in marks(marked) {
        if !on {
            list.retain(|&known| known != id);
        } else if !list.contains(&id) {
            list.push(id);
        }
    }
    list
}

#[must_use]
pub fn mark(typed: &str, marked: &str, id: u64, on: bool) -> String {
    let typed = ids(typed);
    let mut kept = marks(marked)
        .filter(|&(known, _)| known != id)
        .collect::<Vec<_>>();
    kept.push((id, on));
    kept.iter()
        .filter(|&&(id, on)| typed.contains(&id) != on)
        .map(|&(id, on)| format!("{}{id}", if on { '+' } else { '-' }))
        .collect::<Vec<_>>()
        .join(" ")
}

#[must_use]
pub fn retyped(marked: &str) -> String {
    marks(marked)
        .filter(|&(_, on)| on)
        .map(|(id, _)| format!("+{id}"))
        .collect::<Vec<_>>()
        .join(" ")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Spot {
    pub author: u64,
    pub bot: bool,
    pub channel: u64,
    pub server: Option<u64>,
}

impl Spot {
    fn is_in(&self, list: &[u64]) -> bool {
        [Some(self.author), Some(self.channel), self.server]
            .into_iter()
            .flatten()
            .any(|id| list.contains(&id))
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Places<'a> {
    pub only: &'a [u64],
    pub not: &'a [u64],
    pub only_wins: bool,
    pub skip_bots: bool,
}

impl Places<'_> {
    #[must_use]
    pub fn take(&self, spot: &Spot) -> bool {
        let named = spot.is_in(self.only);
        let refused = spot.is_in(self.not);
        if self.skip_bots && spot.bot && !self.only.contains(&spot.author) {
            return false;
        }
        if named && refused {
            self.only_wins
        } else {
            !refused && (named || self.only.is_empty())
        }
    }
}

#[must_use]
pub fn clipped(text: &str, most: usize) -> &str {
    text.char_indices()
        .nth(most)
        .map_or(text, |(end, _)| &text[..end])
}
