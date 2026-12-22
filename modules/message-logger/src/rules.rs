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

pub struct Rows {
    json: String,
    count: usize,
    caps: Caps,
}

impl Rows {
    #[must_use]
    pub fn new(caps: Caps, room: usize) -> Self {
        let mut json = String::with_capacity(room);
        json.push('[');
        Self {
            json,
            count: 0,
            caps,
        }
    }

    pub fn add(&mut self, write: impl FnOnce(&mut String)) {
        if self.count == self.caps.rows {
            return;
        }
        let start = self.json.len();
        if self.count > 0 {
            self.json.push(',');
        }
        write(&mut self.json);
        if self.json.len() > self.caps.bytes {
            self.json.truncate(start);
        } else {
            self.count += 1;
        }
    }

    #[must_use]
    pub fn finish(mut self) -> (usize, String) {
        self.json.push(']');
        (self.count, self.json)
    }
}

pub fn elements(array: &str) -> impl Iterator<Item = &str> {
    let mut rest = array.trim().strip_prefix('[').unwrap_or_default();
    std::iter::from_fn(move || {
        let (mut depth, mut quoted, mut escaped) = (0_usize, false, false);
        let end = rest.bytes().position(|byte| {
            match byte {
                _ if escaped => escaped = false,
                b'\\' if quoted => escaped = true,
                b'"' => quoted = !quoted,
                _ if quoted => {}
                b'{' | b'[' => depth += 1,
                b',' | b']' if depth == 0 => return true,
                b'}' | b']' => depth = depth.saturating_sub(1),
                _ => {}
            }
            false
        })?;
        let item = rest[..end].trim();
        rest = &rest[end + 1..];
        (!item.is_empty()).then_some(item)
    })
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
pub const fn owed(loaded: Option<u64>, account: Option<u64>) -> Option<u64> {
    match (loaded, account) {
        (Some(loaded), Some(account)) if loaded == account => None,
        _ => account,
    }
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

#[cfg(test)]
mod tests {
    use std::collections::{HashMap, HashSet};

    use super::{Caps, Rows, elements, keep, owed};

    const LIB: &str = include_str!("lib.rs");
    const BLOCKING: [&str; 4] = ["rewrite", "render", "action_visible", "menu_action_visible"];
    const WHOLE_LOG: [&str; 7] = [
        "load_saved",
        "kept_rows",
        "save",
        "save_held",
        "reconcile",
        "export_log",
        "clear_saved",
    ];

    fn ident(c: char) -> bool {
        c.is_alphanumeric() || c == '_'
    }

    fn bodies() -> HashMap<&'static str, String> {
        let mut found = HashMap::<&str, String>::new();
        for (at, _) in LIB.match_indices("fn ") {
            if LIB[..at].ends_with(ident) {
                continue;
            }
            let rest = &LIB[at + 3..];
            let name = &rest[..rest.find(|c| !ident(c)).unwrap_or(0)];
            let Some(open) = rest
                .find(['{', ';'])
                .filter(|&open| &rest[open..=open] == "{")
            else {
                continue;
            };
            let mut depth = 0;
            let end = rest[open..].char_indices().find_map(|(end, c)| {
                match c {
                    '{' => depth += 1,
                    '}' => depth -= 1,
                    _ => {}
                }
                (depth == 0).then_some(open + end + 1)
            });
            found
                .entry(name)
                .or_default()
                .push_str(&rest[open..end.unwrap_or(rest.len())]);
        }
        found
    }

    fn calls(body: &str, name: &str) -> bool {
        body.match_indices(&format!("{name}("))
            .any(|(at, _)| !body[..at].ends_with(ident))
    }

    fn reached(from: &[&'static str]) -> HashSet<&'static str> {
        let bodies = bodies();
        let mut seen = from.iter().copied().collect::<HashSet<_>>();
        let mut pending = from.to_vec();
        while let Some(name) = pending.pop() {
            let body = bodies.get(name).map_or("", String::as_str);
            for &callee in bodies.keys() {
                if calls(body, callee) && seen.insert(callee) {
                    pending.push(callee);
                }
            }
        }
        seen
    }

    #[test]
    fn blocking_hooks_never_load_or_write_the_whole_log() {
        let reached = reached(&BLOCKING);
        assert!(reached.contains("mark_deleted") && reached.contains("ensure_account"));
        for heavy in WHOLE_LOG {
            assert!(!reached.contains(heavy), "a blocking hook reaches {heavy}");
        }
    }

    #[test]
    fn saved_history_loads_once_per_account_switch() {
        assert_eq!(owed(None, None), None);
        assert_eq!(owed(Some(1), None), None);
        assert_eq!(owed(None, Some(1)), Some(1));
        assert_eq!(owed(Some(1), Some(1)), None);
        assert_eq!(owed(Some(1), Some(2)), Some(2));
    }

    #[test]
    fn a_saved_log_splits_into_the_rows_it_was_written_from() {
        let rows = [r#"{"a":"],[\\\"{","b":[1,{"c":2}]}"#, r#"{"ü":"\\"}"#, "3"];
        assert_eq!(
            elements(&format!(" [{}] ", rows.join(" , "))).collect::<Vec<_>>(),
            rows
        );
        for empty in ["", "[]", "[ ]", "{}", "null", "[{\"a\":1"] {
            assert_eq!(elements(empty).count(), 0, "{empty}");
        }
    }
}
