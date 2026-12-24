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
pub fn instant(iso: &str) -> Option<u64> {
    let (date, time) = iso.split_once('T')?;
    let mut date = date.splitn(3, '-').map(str::parse::<u64>);
    let (year, month, day) = (date.next()?.ok()?, date.next()?.ok()?, date.next()?.ok()?);
    let mut time = time.get(..8)?.splitn(3, ':').map(str::parse::<u64>);
    let (hour, minute, second) = (time.next()?.ok()?, time.next()?.ok()?, time.next()?.ok()?);
    if year < 1970 || !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let (year, month) = if month > 2 {
        (year, month - 3)
    } else {
        (year - 1, month + 9)
    };
    let days = 365 * year + year / 4 - year / 100 + year / 400 + (153 * month + 2) / 5 + day - 1;
    let seconds = days.checked_sub(719_468)? * 86_400 + hour * 3_600 + minute * 60 + second;
    Some(seconds * 1_000)
}

#[must_use]
pub fn parse_ids(list: &str) -> Vec<u64> {
    list.split(|c: char| c == ',' || c.is_ascii_whitespace())
        .filter_map(|value| value.parse().ok())
        .collect()
}

#[derive(Clone, Copy)]
pub struct Caps {
    pub rows: usize,
    pub bytes: usize,
}

impl Caps {
    #[must_use]
    pub const fn for_bots(self) -> Self {
        Self {
            rows: self.rows / 4,
            bytes: self.bytes / 4,
        }
    }
}

#[derive(Clone, Copy)]
pub struct Size {
    pub at: u64,
    pub bytes: usize,
    pub bot: bool,
}

pub const CAPS: Caps = Caps {
    rows: 2_000,
    bytes: 2_000_000,
};
pub const SAVE_EVERY_MS: u64 = 15_000;
pub const TEXT_MAX: usize = 4_000;

#[must_use]
pub fn keep(rows: &[Size], caps: &Caps, cutoff: u64) -> Vec<usize> {
    let mut order = (0..rows.len())
        .filter(|&index| rows[index].at >= cutoff)
        .collect::<Vec<_>>();
    order.sort_by_key(|&index| (rows[index].bot, std::cmp::Reverse(rows[index].at)));
    let mut whole = *caps;
    let mut bots = caps.for_bots();
    order.retain(|&index| {
        let Size { bytes, bot, .. } = rows[index];
        let fits = |left: &Caps| left.rows > 0 && left.bytes >= bytes;
        if !fits(&whole) || (bot && !fits(&bots)) {
            return false;
        }
        for left in [Some(&mut whole), bot.then_some(&mut bots)]
            .into_iter()
            .flatten()
        {
            left.rows -= 1;
            left.bytes -= bytes;
        }
        true
    });
    order
}

pub struct Rows {
    json: String,
    count: usize,
    whole: Caps,
    caps: Caps,
    full: bool,
}

impl Rows {
    #[must_use]
    pub fn new(caps: Caps, room: usize) -> Self {
        let mut json = String::with_capacity(room);
        json.push('[');
        Self {
            json,
            count: 0,
            full: caps.rows == 0,
            whole: caps,
            caps,
        }
    }

    pub fn add(&mut self, write: impl FnOnce(&mut String)) {
        if self.full {
            return;
        }
        let start = self.json.len();
        if self.count > 0 {
            self.json.push(',');
        }
        write(&mut self.json);
        if self.json.len() > self.caps.bytes {
            self.json.truncate(start);
            self.full = true;
        } else {
            self.count += 1;
            self.full = self.count == self.caps.rows;
        }
    }

    pub fn share(&mut self, more: Caps) {
        self.caps = Caps {
            rows: self.whole.rows.min(self.count + more.rows),
            bytes: self.whole.bytes.min(self.json.len() + more.bytes),
        };
        self.full = self.count >= self.caps.rows;
    }

    #[must_use]
    pub const fn full(&self) -> bool {
        self.full
    }

    #[must_use]
    pub const fn bytes(&self) -> usize {
        self.json.len()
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

pub const AT_MOST: usize = 10;
const NAME_MAX: usize = 120;
const ADDRESS_MAX: usize = 2_048;
const DISCORD_FILES: [&str; 2] = [
    "https://cdn.discordapp.com/attachments/",
    "https://media.discordapp.net/attachments/",
];

#[must_use]
pub fn sane(id: u64, now: u64) -> bool {
    (1 << 32..1 << 63).contains(&id) && written_at(id) <= now
}

#[must_use]
pub fn plain_name(name: &str) -> String {
    name.chars()
        .filter(|c| !c.is_control())
        .take(NAME_MAX)
        .collect()
}

#[must_use]
pub fn discord_file(address: &str) -> bool {
    address.len() <= ADDRESS_MAX
        && address.bytes().all(|byte| byte.is_ascii_graphic())
        && !address.contains("..")
        && DISCORD_FILES.iter().any(|start| address.starts_with(start))
}

#[must_use]
pub fn copied(time: &str) -> Option<String> {
    let plain = time.len() <= 40
        && time
            .bytes()
            .all(|byte| byte.is_ascii_digit() || b"-:.+TZ".contains(&byte));
    (plain && instant(time).is_some()).then(|| time.to_owned())
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Read {
    pub added: usize,
    pub known: usize,
    pub left_out: usize,
    pub broken: usize,
}

#[must_use]
pub fn told(read: &Read) -> String {
    let Read {
        added,
        known,
        left_out,
        broken,
    } = *read;
    if added + known + left_out == 0 {
        return "That file holds no logged messages".to_owned();
    }
    let said = match added {
        0 => "Added no messages".to_owned(),
        1 => "Added 1 message".to_owned(),
        _ => format!("Added {added} messages"),
    };
    let rest = [
        (known, "already there"),
        (left_out, "ignored, too old or too many"),
        (broken, "not readable"),
    ]
    .into_iter()
    .filter(|(count, _)| *count > 0)
    .map(|(count, what)| format!("{count} {what}"));
    std::iter::once(said)
        .chain(rest)
        .collect::<Vec<_>>()
        .join(", ")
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Server,
    Channel,
    User,
    Message,
    Has,
    Before,
    After,
    Near,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Term {
    pub key: Key,
    pub value: String,
    pub not: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Query {
    pub words: Vec<String>,
    pub terms: Vec<Term>,
}

impl Query {
    #[must_use]
    pub fn asks(&self, key: Key) -> bool {
        self.terms.iter().any(|term| term.key == key)
    }
}

#[must_use]
pub fn parse_query(input: &str) -> Query {
    let mut query = Query::default();
    for word in input.split_whitespace() {
        let (not, term) = word
            .strip_prefix('!')
            .map_or((false, word), |term| (true, term));
        let term = term.split_once(':').and_then(|(key, value)| {
            let key = match key.to_lowercase().as_str() {
                "server" | "guild" => Key::Server,
                "channel" | "in" => Key::Channel,
                "user" | "from" => Key::User,
                "message" => Key::Message,
                "has" => Key::Has,
                "before" => Key::Before,
                "after" => Key::After,
                "around" | "near" | "during" => Key::Near,
                _ => return None,
            };
            (!value.is_empty()).then(|| Term {
                key,
                value: value.to_lowercase(),
                not,
            })
        });
        match term {
            Some(term) => query.terms.push(term),
            None => query.words.push(word.to_lowercase()),
        }
    }
    query
}

#[derive(Default)]
pub struct Subject {
    pub id: u64,
    pub text: String,
    pub author: Option<u64>,
    pub author_names: Vec<String>,
    pub channel: Option<u64>,
    pub channel_name: Option<String>,
    pub server: Option<u64>,
    pub server_name: Option<String>,
    pub has: Vec<&'static str>,
}

const DISCORD_EPOCH: u64 = 1_420_070_400_000;

#[must_use]
pub const fn written_at(id: u64) -> u64 {
    (id >> 22) + DISCORD_EPOCH
}

fn day_or_time(value: &str) -> Option<u64> {
    let value = value.to_uppercase();
    if value.contains('T') {
        return instant(&value).or_else(|| instant(&format!("{value}:00")));
    }
    instant(&format!("{value}T00:00:00"))
}

fn fits(term: &Term, subject: &Subject) -> bool {
    let named = |id: Option<u64>, names: &[String]| {
        id.is_some_and(|id| id.to_string() == term.value)
            || names
                .iter()
                .any(|name| name.to_lowercase().contains(&term.value))
    };
    let at = written_at(subject.id);
    let then = || day_or_time(&term.value);
    match term.key {
        Key::Server => named(subject.server, subject.server_name.as_slice()),
        Key::Channel => named(subject.channel, subject.channel_name.as_slice()),
        Key::User => named(subject.author, &subject.author_names),
        Key::Message => subject.id.to_string() == term.value,
        Key::Has => subject.has.contains(&term.value.as_str()),
        Key::Before => then().is_some_and(|then| at < then),
        Key::After => then().is_some_and(|then| at > then),
        Key::Near => then().is_some_and(|then| at.abs_diff(then) < DAY),
    }
}

const DAY: u64 = 86_400_000;

#[must_use]
pub fn matches(query: &Query, subject: &Subject) -> bool {
    if query
        .terms
        .iter()
        .any(|term| fits(term, subject) == term.not)
    {
        return false;
    }
    let text = subject.text.to_lowercase();
    query.words.iter().all(|word| text.contains(word.as_str()))
}

#[must_use]
pub fn ghost_ping(deleted: bool, mentions: &[u64], author: Option<u64>, me: Option<u64>) -> bool {
    deleted
        && me.is_some_and(|me| author.is_some_and(|author| author != me) && mentions.contains(&me))
}

pub const PAGE: usize = 50;

#[must_use]
pub const fn shown(matching: usize, pages: usize, page: usize) -> usize {
    let room = pages.saturating_mul(page);
    if matching < room { matching } else { room }
}

#[cfg(test)]
mod tests {
    use std::collections::{HashMap, HashSet};

    use super::{Caps, Rows, Size, elements, keep, owed};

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

    #[test]
    fn rows_are_written_until_the_first_one_over_a_cap() {
        let rows = ["aaaa", "bbbbbbbbb", "cc", "d", "ee", "f"];
        for bytes in 1..30 {
            for count in 0..7 {
                let mut written = Rows::new(Caps { rows: count, bytes }, 0);
                let mut wrote = 0;
                for row in rows {
                    written.add(|out| {
                        wrote += 1;
                        out.push_str(row);
                    });
                }
                let mut total = 0;
                let kept = rows
                    .into_iter()
                    .take(count)
                    .take_while(|row| {
                        total += row.len() + 1;
                        total <= bytes
                    })
                    .collect::<Vec<_>>();
                let over = usize::from(kept.len() < count.min(rows.len()));
                assert_eq!(wrote, kept.len() + over, "rows {count}, bytes {bytes}");
                assert_eq!(
                    written.finish(),
                    (kept.len(), format!("[{}]", kept.join(",")))
                );
            }
        }
    }

    #[test]
    fn bots_get_a_quarter_and_people_all_the_room() {
        let caps = Caps {
            rows: 100,
            bytes: 1_000,
        };
        let row = |at, bot| Size { at, bytes: 10, bot };
        let kept = |rows: &[Size]| {
            let kept = keep(rows, &caps, 0);
            let bots = kept.iter().filter(|&&index| rows[index].bot).count();
            (kept.len() - bots, bots)
        };
        let mut rows = vec![row(1, false)];
        rows.extend((2..2_002).map(|at| row(at, true)));
        assert_eq!(kept(&rows), (1, 25), "a person's old row outlives bots");
        assert_eq!(keep(&rows, &caps, 0)[1], 2_000, "the newest bot rows stay");
        rows.extend((0..90).map(|at| row(at, false)));
        assert_eq!(kept(&rows), (91, 9), "bots get what people leave");
        rows.extend((0..90).map(|at| row(at, false)));
        assert_eq!(kept(&rows), (100, 0));

        let mut written = Rows::new(caps, 0);
        for _ in 0..3 {
            written.add(|out| out.push_str("123456789"));
        }
        let people = written.bytes();
        written.share(caps.for_bots());
        while !written.full() {
            written.add(|out| out.push_str("123456789"));
        }
        assert!(written.bytes() - people <= caps.for_bots().bytes);
        assert_eq!(written.finish().0, 3 + 25);
    }

    #[test]
    fn hooks_on_discord_s_thread_leave_new_and_edited_messages_alone() {
        let reached = reached(&["rewrite"]);
        assert!(reached.contains("on_delete") && reached.contains("on_bulk"));
        for watched in ["on_create", "on_update", "remember"] {
            assert!(!reached.contains(watched), "rewrite reaches {watched}");
        }
    }
}
