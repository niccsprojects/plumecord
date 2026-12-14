#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Owner {
    Account(u64),
    Unknown,
}

impl From<Owner> for Option<u64> {
    fn from(owner: Owner) -> Self {
        match owner {
            Owner::Account(account) => Some(account),
            Owner::Unknown => None,
        }
    }
}

#[must_use]
pub const fn attribute(front: Option<u64>, channel_known_to_front: Option<bool>) -> Owner {
    match (front, channel_known_to_front) {
        (Some(front), Some(true)) => Owner::Account(front),
        _ => Owner::Unknown,
    }
}

#[must_use]
pub fn parse_ids(list: &str) -> Vec<u64> {
    list.split(|c: char| c == ',' || c.is_ascii_whitespace())
        .filter_map(|value| value.parse().ok())
        .collect()
}

pub struct Caps {
    pub rows: usize,
    pub bytes: usize,
}

pub const CAPS: Caps = Caps {
    rows: 2_000,
    bytes: 2_000_000,
};
pub const SAVE_EVERY_MS: u64 = 15_000;
pub const TEXT_MAX: usize = 4_000;

#[must_use]
pub fn keep(rows: &[(u64, usize)], caps: &Caps, cutoff: u64) -> Vec<usize> {
    let mut order = (0..rows.len())
        .filter(|&index| rows[index].0 >= cutoff)
        .collect::<Vec<_>>();
    order.sort_by_key(|&index| std::cmp::Reverse(rows[index].0));
    let mut total = 0;
    order.retain(|&index| {
        let size = rows[index].1;
        let fits = total + size <= caps.bytes;
        if fits {
            total += size;
        }
        fits
    });
    order.truncate(caps.rows);
    order
}

#[must_use]
pub fn read_back(saved_owner: Option<u64>, account: u64) -> Option<u64> {
    saved_owner
        .is_none_or(|owner| owner == account)
        .then_some(account)
}

#[must_use]
pub fn shown_to(owner: Option<u64>, front: Option<u64>) -> bool {
    owner.is_none_or(|owner| Some(owner) == front)
}

#[must_use]
pub fn released(logging: bool, kept: bool, owner: Option<u64>, front: Option<u64>) -> bool {
    !logging || (!kept && shown_to(owner, front))
}

#[must_use]
pub fn save_due(now: u64, last_save: u64, dirty: bool) -> bool {
    dirty
        && now
            .checked_sub(last_save)
            .is_none_or(|gap| gap >= SAVE_EVERY_MS)
}

#[must_use]
pub fn toggled(list: &str, id: u64) -> String {
    let mut ids = parse_ids(list);
    if ids.contains(&id) {
        ids.retain(|&known| known != id);
    } else {
        ids.push(id);
    }
    ids.iter().map(u64::to_string).collect::<Vec<_>>().join(",")
}

#[must_use]
pub fn clipped(text: &str) -> &str {
    text.char_indices()
        .nth(TEXT_MAX)
        .map_or(text, |(end, _)| &text[..end])
}

#[must_use]
pub fn export(account: u64, at: u64, rows_json: &str) -> String {
    format!(r#"{{"version":1,"account":"{account}","exported_at":{at},"messages":{rows_json}}}"#)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    All,
    Deleted,
    Edited,
    GhostPings,
}

#[must_use]
pub const fn in_tab(tab: Tab, deleted: bool, edited: bool, ghost: bool) -> bool {
    match tab {
        Tab::All => deleted || edited,
        Tab::Deleted => deleted,
        Tab::Edited => edited,
        Tab::GhostPings => ghost,
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Query {
    pub words: Vec<String>,
    pub from: Option<u64>,
    pub channel: Option<u64>,
    pub server: Option<u64>,
}

#[must_use]
pub fn parse_query(input: &str) -> Query {
    let mut query = Query::default();
    for word in input.split_whitespace() {
        let filter = word.split_once(':').and_then(|(key, id)| {
            let id = id.parse::<u64>().ok()?;
            match key {
                "from" => Some(&mut query.from),
                "in" => Some(&mut query.channel),
                "server" => Some(&mut query.server),
                _ => None,
            }
            .map(|slot| *slot = Some(id))
        });
        if filter.is_none() {
            query.words.push(word.to_lowercase());
        }
    }
    query
}

#[must_use]
pub fn matches(
    query: &Query,
    text: &str,
    author: Option<u64>,
    channel: Option<u64>,
    server: Option<u64>,
) -> bool {
    let fits =
        |wanted: Option<u64>, actual: Option<u64>| wanted.is_none_or(|id| actual == Some(id));
    if !(fits(query.from, author) && fits(query.channel, channel) && fits(query.server, server)) {
        return false;
    }
    let text = text.to_lowercase();
    query.words.iter().all(|word| text.contains(word.as_str()))
}

#[must_use]
pub fn ghost_ping(deleted: bool, mentions: &[u64], author: Option<u64>, me: Option<u64>) -> bool {
    deleted
        && me.is_some_and(|me| author.is_some_and(|author| author != me) && mentions.contains(&me))
}

pub const PAGE: usize = 50;

#[must_use]
pub const fn shown(matching: usize, pages: usize) -> usize {
    let room = pages.saturating_mul(PAGE);
    if matching < room { matching } else { room }
}
