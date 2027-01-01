use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::rc::Rc;

use plumecord_sdk::{Unavailable, written_at};

use crate::exports::sunbird::plugin::ui_handler::Event as UiEvent;
use crate::name_colors::{Person, face, people};
use crate::parts::{self, hint};
use crate::sunbird::plugin::host::{current_user, defer, local_offset, now, sleep};
use crate::sunbird::plugin::json::{Kind, Value as Json};
use crate::sunbird::plugin::log::{Level, write};
use crate::sunbird::plugin::settings::Spec;
use crate::sunbird::plugin::storage;
use crate::sunbird::plugin::stores::{Cell as Field, drawn_message, sql};
use crate::sunbird::plugin::types::Icon;
use crate::sunbird::plugin::ui::{
    Action, Align, ButtonStyle, Component, Decorator, Dialog, DialogSize, Glyph, GlyphArt,
    MenuTarget, Mounted, Node, Piece, ProfileTab, Rendered, Scroll, Space, TextStyle, UiError,
    add_profile_section, add_profile_tab, decorate, mount, open_dialog, toast,
};
use crate::{Hook, Toggle, fields, is_on, rows};

pub const LIST: &str = "timeZoneList";
pub const BESIDE: &str = "timeInMessages";
pub const PLACES: u32 = 1 << 13;
pub const PEOPLE: u32 = 1 << 14;
const KEPT: &str = "timeZones";
const TITLE: &str = "Your time zones";
const TOLD: &str = "Only you see them, on this PC";
const ONLY_YOU: &str = "Only you see it, on this PC";
const EMPTY: &str = "No time zones yet. Right-click someone and pick Time Zone";
const NOT_OPENED: &str = "Couldn't open the time zones";
const BESIDE_NAME: &str = "sunbird:beside";
const LOCAL_TIME: &str = "Local Time";
const BOTS: &str = "SELECT k FROM users WHERE json_extract(CAST(v AS TEXT), '$.bot') = 1";
const HEIGHT: u32 = 480;
const MOST: usize = 50;
const AT_ONCE: usize = 50;
const STEP_MS: u32 = 15;
const LONGEST_MS: u32 = 10_000;
const MINUTE_MS: u64 = 60_000;
const DAY: i64 = 86_400;
const DAYS: [&str; 7] = ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"];
const BIG: [&str; 22] = [
    "Pacific/Honolulu",
    "America/Los_Angeles",
    "America/Denver",
    "America/Mexico_City",
    "America/Chicago",
    "America/New_York",
    "America/Sao_Paulo",
    "Europe/London",
    "Africa/Lagos",
    "Europe/Berlin",
    "Europe/Paris",
    "Africa/Cairo",
    "Europe/Istanbul",
    "Europe/Moscow",
    "Asia/Dubai",
    "Asia/Calcutta",
    "Asia/Bangkok",
    "Asia/Shanghai",
    "Asia/Manila",
    "Asia/Tokyo",
    "Australia/Sydney",
    "Pacific/Auckland",
];
const TODAY: [(&str, &str); 12] = [
    ("Asmera", "Asmara"),
    ("Calcutta", "Kolkata"),
    ("Coral_Harbour", "Atikokan"),
    ("Enderbury", "Kanton"),
    ("Faeroe", "Faroe Islands"),
    ("Godthab", "Nuuk"),
    ("Katmandu", "Kathmandu"),
    ("Kiev", "Kyiv"),
    ("Ponape", "Pohnpei"),
    ("Rangoon", "Yangon"),
    ("Saigon", "Ho Chi Minh City"),
    ("Truk", "Chuuk"),
];
const ALSO: [(&str, &str); 22] = [
    (
        "America/Chicago",
        "texas houston dallas austin illinois minnesota",
    ),
    ("America/Denver", "colorado utah salt lake city"),
    ("America/Edmonton", "alberta calgary"),
    (
        "America/Los_Angeles",
        "california san francisco seattle washington oregon nevada las vegas",
    ),
    (
        "America/New_York",
        "florida miami boston atlanta georgia washington dc philadelphia",
    ),
    ("America/Phoenix", "arizona"),
    ("America/Sao_Paulo", "rio de janeiro brasilia"),
    ("America/Toronto", "ontario quebec montreal ottawa"),
    ("America/Vancouver", "british columbia"),
    ("America/Winnipeg", "manitoba"),
    ("Asia/Calcutta", "mumbai delhi bangalore chennai"),
    ("Asia/Dubai", "uae abu dhabi"),
    ("Asia/Karachi", "lahore islamabad"),
    ("Asia/Shanghai", "beijing shenzhen guangzhou"),
    ("Asia/Tokyo", "osaka kyoto"),
    ("Australia/Sydney", "canberra new south wales"),
    ("Europe/Berlin", "munich hamburg cologne frankfurt"),
    ("Europe/Istanbul", "turkey ankara izmir"),
    ("Europe/London", "uk england scotland wales manchester bst"),
    ("Europe/Madrid", "barcelona"),
    ("Europe/Rome", "milan naples"),
    ("Europe/Zurich", "geneva bern"),
];

struct Place {
    id: String,
    city: String,
    country: String,
    detail: String,
    words: String,
    big: bool,
}

struct Saved {
    zones: BTreeMap<u64, String>,
    whole: bool,
}

struct Told {
    text: String,
    offset: i64,
}

struct Picking {
    user: u64,
    name: String,
    typed: String,
    from_list: bool,
    list: Node,
    rows: Node,
    ids: Vec<usize>,
}

struct Window {
    _page: Mounted,
    root: Node,
    footer: Node,
    drawn: Vec<Node>,
    ends: Vec<Node>,
    listed: Vec<u64>,
    picking: Option<Picking>,
}

struct Shown {
    card: Option<Decorator>,
    _tab: Option<ProfileTab>,
    beside: Option<Decorator>,
}

thread_local! {
    static KNOWN: RefCell<Option<Rc<Vec<Place>>>> = const { RefCell::new(None) };
    static ZONES: RefCell<Option<Saved>> = const { RefCell::new(None) };
    static SHOWN: RefCell<Option<Shown>> = const { RefCell::new(None) };
    static TICKING: RefCell<BTreeSet<u64>> = const { RefCell::new(BTreeSet::new()) };
    static WINDOW: RefCell<Option<Window>> = const { RefCell::new(None) };
    static ASKED: Cell<u32> = const { Cell::new(0) };
    static BOTS_KNOWN: RefCell<BTreeSet<u64>> = const { RefCell::new(BTreeSet::new()) };
    static LOOKED: RefCell<BTreeSet<u64>> = const { RefCell::new(BTreeSet::new()) };
}

pub fn settings() -> Vec<Spec> {
    vec![
        fields::switch(
            BESIDE,
            "Next to their messages",
            "What time it was for them. Nothing where the clock is the same as yours",
            true,
        ),
        fields::button(LIST, TITLE, "The people you set a time zone for"),
    ]
}

pub fn enable() -> Result<Action, Unavailable> {
    if told("Europe/London", seconds(now())).is_none() {
        return Err("this version of Windows has no list of time zones".into());
    }
    let row = rows::menu(Hook::ZoneRow, MenuTarget::User, "Time Zone", "Clock")?;
    let card = add_profile_section(Hook::ZoneCard.into(), LOCAL_TIME, 1)
        .inspect_err(|err| warn("no card on profiles", *err))
        .ok();
    let tab = card.as_ref().and_then(|_| {
        add_profile_tab(Hook::ZoneTab.into(), LOCAL_TIME, 0)
            .inspect_err(|err| warn("the card on profiles opens nothing", *err))
            .ok()
    });
    SHOWN.set(Some(Shown {
        card,
        _tab: tab,
        beside: None,
    }));
    defer(Hook::ZoneBots.into(), 0);
    Ok(row)
}

pub fn sync() {
    if !is_on(Toggle::Timezones) {
        close();
        SHOWN.take();
        ZONES.take();
        BOTS_KNOWN.take();
        LOOKED.take();
        return;
    }
    SHOWN.with_borrow_mut(|shown| {
        let Some(shown) = shown else {
            return;
        };
        if !fields::is_on(BESIDE) {
            shown.beside = None;
        } else if shown.beside.is_none() {
            let tag = Hook::ZoneBeside.into();
            shown.beside = decorate(tag, "message-time", 0)
                .or_else(|_| decorate(tag, "message-header", 0))
                .inspect_err(|err| warn("no times next to messages", *err))
                .ok();
        }
    });
}

pub fn switched() {
    close();
    LOOKED.take();
    if is_on(Toggle::Timezones) {
        defer(Hook::ZoneBots.into(), 0);
    }
}

pub async fn learn_bots(only: u64) {
    let query = if only == 0 {
        BOTS.to_owned()
    } else {
        format!("{BOTS} AND k = '{only:020}'")
    };
    let found = sql(query, Vec::new())
        .await
        .inspect_err(|err| write(Level::Warn, &format!("time zones: reading bots: {err}")))
        .map_or_default(|found| found.rows);
    BOTS_KNOWN.with_borrow_mut(|bots| {
        bots.extend(found.iter().filter_map(|row| match row.first()? {
            Field::Text(key) => key.parse::<u64>().ok(),
            _ => None,
        }));
    });
}

fn is_bot(user: u64) -> bool {
    BOTS_KNOWN.with_borrow(|bots| bots.contains(&user))
}

pub fn fits(user: u64) -> bool {
    let bot = is_bot(user);
    if !bot && LOOKED.with_borrow_mut(|looked| looked.insert(user)) {
        defer(Hook::ZoneBots.into(), user);
    }
    !bot || zone_of(user).is_some()
}

fn warn(what: &str, err: UiError) {
    write(Level::Warn, &format!("time zones: {what} ({})", err.name()));
}

fn seconds(ms: u64) -> i64 {
    i64::try_from(ms / 1000).unwrap_or_default()
}

fn told(zone: &str, at: i64) -> Option<Told> {
    let answer = Json::parse(&storage::get(&format!("sunbird:zone:t:{at}:{zone}"))?)?.items();
    Some(Told {
        text: answer.first()?.text()?,
        offset: answer.get(1)?.integer()?,
    })
}

fn here(at: i64) -> i64 {
    u64::try_from(at)
        .ok()
        .and_then(|at| local_offset(at * 1000))
        .map_or(0, i64::from)
}

fn clock(told: &Told, at: i64) -> String {
    let day = (at + told.offset).div_euclid(DAY);
    if day == (at + here(at)).div_euclid(DAY) {
        return told.text.clone();
    }
    let name = usize::try_from(day.rem_euclid(7)).map_or("", |day| DAYS[day]);
    format!("{name} {}", told.text)
}

fn apart(seconds: i64, own: bool) -> String {
    let minutes = seconds.abs() / 60;
    let (hours, rest) = (minutes / 60, minutes % 60);
    let way = if seconds < 0 { "behind" } else { "ahead" };
    match (hours, rest) {
        (0, 0) if own => "same as this PC".to_owned(),
        (0, 0) => "same as you".to_owned(),
        (0, rest) => format!("{rest} minutes {way}"),
        (1, 0) => format!("1 hour {way}"),
        (hours, 0) => format!("{hours} hours {way}"),
        (hours, rest) => format!("{hours} h {rest} min {way}"),
    }
}

fn load() -> Saved {
    let Some(kept) = storage::get(KEPT) else {
        return Saved {
            zones: BTreeMap::new(),
            whole: true,
        };
    };
    let kept = Json::parse(&kept).filter(|kept| kept.kind() == Kind::Object);
    let whole = kept.is_some();
    let entries = kept.map_or_default(|kept| kept.entries());
    let zones = entries
        .into_iter()
        .filter_map(|(user, zone)| Some((user.parse().ok()?, zone.text()?)))
        .collect();
    Saved { zones, whole }
}

fn saved<T>(read: impl FnOnce(&mut Saved) -> T) -> T {
    ZONES.with_borrow_mut(|saved| read(saved.get_or_insert_with(load)))
}

fn zones<T>(read: impl FnOnce(&mut BTreeMap<u64, String>) -> T) -> T {
    saved(|saved| read(&mut saved.zones))
}

fn readable() -> bool {
    let whole = saved(|saved| saved.whole);
    if !whole {
        toast("Your saved time zones can't be read, so nothing was changed");
    }
    whole
}

fn zone_of(user: u64) -> Option<String> {
    zones(|zones| zones.get(&user).cloned())
}

fn keep(user: u64, zone: Option<&str>) -> bool {
    if !readable() {
        return false;
    }
    let mut next = zones(|zones| zones.clone());
    match zone {
        Some(zone) => next.insert(user, zone.to_owned()),
        None => next.remove(&user),
    };
    let list = next
        .iter()
        .map(|(user, zone)| format!("\"{user}\":{}", plumecord_sdk::quoted(zone)))
        .collect::<Vec<_>>()
        .join(",");
    if storage::set(KEPT, &format!("{{{list}}}")).is_err() {
        toast("Couldn't save the time zone");
        return false;
    }
    zones(|zones| *zones = next);
    SHOWN.with_borrow(|shown| {
        let Some(shown) = shown else {
            return;
        };
        if let Some(card) = &shown.card {
            card.invalidate(Some(user));
        }
        if let Some(beside) = &shown.beside {
            beside.invalidate(None);
        }
    });
    true
}

pub fn render(tag: Hook, id: u64) -> Option<Rendered> {
    let (text, icons) = if tag == Hook::ZoneCard {
        (on_card(id)?, Vec::new())
    } else {
        let beside = Glyph {
            art: GlyphArt::Svg(String::new()),
            color: None,
            uri: Some(BESIDE_NAME.to_owned()),
        };
        (by_message(id)?, vec![beside])
    };
    Some(Rendered {
        pieces: vec![Piece {
            text,
            color: None,
            icons,
        }],
        tint: None,
    })
}

fn on_card(user: u64) -> Option<String> {
    let zone = zone_of(user)?;
    let at = seconds(now());
    let told = told(&zone, at)?;
    if TICKING.with_borrow_mut(|ticking| ticking.insert(user)) {
        defer(Hook::ZoneTick.into(), user);
    }
    let apart = apart(told.offset - here(at), current_user() == Some(user));
    Some(format!("{}, {apart}", clock(&told, at)))
}

fn by_message(message: u64) -> Option<String> {
    if zones(|zones| zones.is_empty()) {
        return None;
    }
    let author = drawn_message(message)?.author()?.id()?;
    let zone = zone_of(author)?;
    let at = seconds(written_at(message));
    let told = told(&zone, at)?;
    if told.offset == here(at) {
        return None;
    }
    let clock = clock(&told, at);
    Some(if current_user() == Some(author) {
        format!("({clock} in {})", city(&zone))
    } else {
        format!("({clock} their time)")
    })
}

pub async fn tick(user: u64) {
    let left = MINUTE_MS - now() % MINUTE_MS;
    sleep(u32::try_from(left).unwrap_or_default().saturating_add(50)).await;
    TICKING.with_borrow_mut(|ticking| ticking.remove(&user));
    SHOWN.with_borrow(|shown| {
        if let Some(card) = shown.as_ref().and_then(|shown| shown.card.as_ref()) {
            card.invalidate(Some(user));
        }
    });
}

fn plain(text: &str) -> String {
    text.chars()
        .flat_map(char::to_lowercase)
        .map(|letter| match letter {
            'á' | 'à' | 'â' | 'ã' | 'ä' | 'å' => 'a',
            'ç' => 'c',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'í' | 'ì' | 'î' | 'ï' => 'i',
            'ñ' => 'n',
            'ó' | 'ò' | 'ô' | 'õ' | 'ö' => 'o',
            'ú' | 'ù' | 'û' | 'ü' => 'u',
            '_' | '/' | '’' | '\'' | '-' => ' ',
            letter => letter,
        })
        .filter(|letter| *letter != '\u{307}')
        .collect()
}

fn city(id: &str) -> String {
    let last = id.rsplit('/').next().unwrap_or(id);
    TODAY
        .iter()
        .find(|(old, _)| *old == last)
        .map_or_else(|| last.replace('_', " "), |&(_, new)| new.to_owned())
}

fn place(entry: &Json) -> Option<Place> {
    let entry = entry.items();
    let text = |at: usize| entry.get(at)?.text();
    let (id, country, name) = (text(0)?, text(1)?, text(2)?);
    let offset = entry.get(3)?.integer()?;
    let city = city(&id);
    let short = name
        .split(' ')
        .filter_map(|word| word.chars().next())
        .collect::<String>();
    let mut words = format!("{city} {country} {name} {short} {id}");
    if name.contains("Standard Time") {
        let start = short.strip_suffix("ST").unwrap_or(&short);
        let _ = write!(words, " {start}T {start}DT");
    }
    if let Some((_, also)) = ALSO.iter().find(|(known, _)| *known == id) {
        let _ = write!(words, " {also}");
    }
    let sign = if offset < 0 { "minus" } else { "+" };
    let mut words = plain(&words);
    let minutes = offset.abs() / 60;
    for zone in ["utc", "gmt"] {
        let _ = write!(words, " {zone}{sign}{}", minutes / 60);
        if minutes % 60 != 0 {
            let _ = write!(words, ":{:02}", minutes % 60);
        }
    }
    let detail = [country.as_str(), name.as_str()]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(", ");
    Some(Place {
        big: BIG.contains(&id.as_str()),
        country: plain(&country),
        id,
        city,
        detail,
        words,
    })
}

async fn learn_places() -> bool {
    if KNOWN.with_borrow(Option::is_some) {
        return true;
    }
    let mut waited = 0;
    let zones = loop {
        if let Some(zones) = storage::get("sunbird:zones") {
            break zones;
        }
        if waited >= LONGEST_MS {
            return false;
        }
        sleep(STEP_MS).await;
        waited += STEP_MS;
    };
    let zones = Json::parse(&zones).map_or_default(|zones| zones.items());
    let mut places = Vec::with_capacity(zones.len());
    for some in zones.chunks(AT_ONCE) {
        places.extend(some.iter().filter_map(place));
        sleep(1).await;
    }
    places.sort_by(|one, other| one.city.cmp(&other.city));
    KNOWN.set(Some(Rc::new(places)));
    true
}

fn places() -> Rc<Vec<Place>> {
    KNOWN.with_borrow(|known| known.as_ref().map_or_default(Rc::clone))
}

fn hits(places: &[Place], typed: &str) -> Vec<usize> {
    let typed = typed
        .to_lowercase()
        .replace("utc-", "utcminus")
        .replace("gmt-", "gmtminus");
    let typed = plain(&typed);
    let wanted = typed.split_whitespace().collect::<Vec<_>>();
    let mut found = places
        .iter()
        .enumerate()
        .filter_map(|(at, place)| {
            let has = |word: &&str| place.words.split(' ').any(|part| part.starts_with(*word));
            let typed = typed.trim();
            let named = plain(&place.city).starts_with(typed) || place.country == typed;
            wanted.iter().all(has).then_some((!named, !place.big, at))
        })
        .collect::<Vec<_>>();
    found.sort_unstable();
    found.into_iter().map(|(_, _, at)| at).collect()
}

fn create(component: &Component) -> Result<Node, UiError> {
    Node::create(Hook::ZonePart.into(), component)
}

fn text(value: &str, style: TextStyle, hints: &[&str]) -> Result<Node, UiError> {
    Ok(hint(create(&parts::text(value, style, None))?, hints))
}

fn muted(value: &str) -> Result<Node, UiError> {
    text(value, TextStyle::Muted, &["text-sm"])
}

fn plain_line(value: &Node) -> Result<Node, UiError> {
    let line = hint(create(&parts::row(Space::None, false))?, &["row"]);
    line.insert(value, None);
    Ok(line)
}

fn place_line(index: usize, place: &Place, at: i64) -> Result<Node, UiError> {
    let index = u32::try_from(index).unwrap_or_default();
    let line = Node::create(
        Hook::Row(PLACES + index).into(),
        &parts::row(Space::Md, false),
    )?;
    let words = create(&parts::column(Space::Xs, Align::Stretch))?;
    words.insert(&text(&place.city, TextStyle::Body, &["row"])?, None);
    words.insert(&muted(&place.detail)?, None);
    line.insert(&words, None);
    if let Some(told) = told(&place.id, at) {
        line.insert(&muted(&clock(&told, at))?, None);
    }
    Ok(hint(line, &["press", "row"]))
}

fn place_rows(user: u64, typed: &str) -> Result<(Node, Vec<usize>), UiError> {
    let places = places();
    let at = seconds(now());
    let rows = create(&parts::column(Space::None, Align::Stretch))?;
    let mut shown = Vec::new();
    if !typed.trim().is_empty() {
        let hits = hits(&places, typed);
        for &hit in hits.iter().take(MOST) {
            rows.insert(&place_line(shown.len(), &places[hit], at)?, None);
            shown.push(hit);
        }
        let note = if hits.is_empty() {
            Some("Nothing found. Try the country or a bigger city nearby")
        } else if hits.len() > MOST {
            Some("Keep typing to find more")
        } else {
            None
        };
        if let Some(note) = note {
            rows.insert(&plain_line(&muted(note)?)?, None);
        }
        return Ok((rows, shown));
    }
    let set = zone_of(user);
    let others = zones(|zones| zones.values().cloned().collect::<BTreeSet<_>>());
    let groups = [
        ("Now", set.iter().map(String::as_str).collect::<Vec<_>>()),
        ("Used before", others.iter().map(String::as_str).collect()),
        ("Big cities", BIG.to_vec()),
    ];
    for (title, ids) in groups {
        let mut titled = false;
        for id in ids {
            let Some(found) = places.iter().position(|place| place.id == id) else {
                continue;
            };
            if shown.contains(&found) || (title == "Used before" && shown.len() >= MOST) {
                continue;
            }
            if !titled {
                let title = text(title, TextStyle::Body, &["text-sm", "bold"])?;
                rows.insert(&plain_line(&title)?, None);
                titled = true;
            }
            rows.insert(&place_line(shown.len(), &places[found], at)?, None);
            shown.push(found);
        }
    }
    Ok((rows, shown))
}

fn person_line(index: u32, person: &Person, at: i64) -> Result<Node, UiError> {
    let line = Node::create(
        Hook::Row(PEOPLE + index).into(),
        &parts::row(Space::Md, false),
    )?;
    let line = hint(line, &["press", "row"]);
    line.insert(&face(person)?, None);
    let words = create(&parts::column(Space::Xs, Align::Start))?;
    words.insert(&text(&person.name, TextStyle::Body, &["row"])?, None);
    if let Some(zone) = zone_of(person.id) {
        let city = city(&zone);
        let detail = told(&zone, at).map_or_else(
            || city.clone(),
            |told| format!("{city}, {}", clock(&told, at)),
        );
        words.insert(&muted(&detail)?, None);
    }
    line.insert(&words, None);
    let arrow = Component::Icon(Icon::Mana("ChevronSmallRight".to_owned()));
    line.insert(&create(&arrow)?, None);
    Ok(line)
}

fn scroll() -> Result<Node, UiError> {
    let list = create(&Component::Scroll(Scroll {
        max_height: Some(HEIGHT),
        columns: 1,
    }))?;
    Ok(hint(list, &["row"]))
}

fn open(title: &str, told: &str) -> Result<Window, UiError> {
    let root = Node::create(
        Hook::ZoneDialog.into(),
        &parts::column(Space::Md, Align::Stretch),
    )?;
    let footer = create(&parts::row(Space::Sm, false))?;
    let dialog = Dialog {
        title: title.to_owned(),
        subtitle: Some(told.to_owned()),
        size: DialogSize::Small,
    };
    Ok(Window {
        _page: open_dialog(&dialog, &root, Some(&footer))?,
        root,
        footer,
        drawn: Vec::new(),
        ends: Vec::new(),
        listed: Vec::new(),
        picking: None,
    })
}

impl Window {
    fn show(&mut self, title: &str, told: &str, drawn: Vec<Node>, ends: Vec<Node>) {
        for old in self.drawn.drain(..) {
            self.root.remove(&old);
        }
        for old in self.ends.drain(..) {
            self.footer.remove(&old);
        }
        for new in &drawn {
            self.root.insert(new, None);
        }
        for new in &ends {
            self.footer.insert(new, None);
        }
        self.drawn = drawn;
        self.ends = ends;
        let _ = mount(&format!("title:{title}\n{told}"), &self.root);
    }
}

fn draw_one(person: &Person, from_list: bool) -> Result<(), UiError> {
    let title = format!("Time zone for {}", person.name);
    let mut drawn = Vec::new();
    if from_list {
        let back = parts::button(TITLE, ButtonStyle::Pill);
        let back = Node::create(Hook::ZoneBack.into(), &back)?;
        drawn.push(hint(back, &["back"]));
    }
    let area = create(&parts::column(Space::Md, Align::Stretch))?;
    let search = parts::field("", "Search a city or country");
    let search = Node::create(Hook::ZoneSearch.into(), &search)?;
    area.insert(&hint(search, &["focus", "submit"]), None);
    let list = scroll()?;
    let (rows, ids) = place_rows(person.id, "")?;
    list.insert(&rows, None);
    area.insert(&list, None);
    drawn.push(area);
    let mut ends = Vec::new();
    if zone_of(person.id).is_some() {
        let remove = parts::button("Remove", ButtonStyle::Danger);
        ends.push(Node::create(Hook::ZoneRemove.into(), &remove)?);
    }
    let window = WINDOW.take().filter(|_| from_list);
    let mut window = match window {
        Some(window) => window,
        None => open(&title, ONLY_YOU)?,
    };
    window.show(&title, ONLY_YOU, drawn, ends);
    window.picking = Some(Picking {
        user: person.id,
        name: person.name.clone(),
        typed: String::new(),
        from_list,
        list,
        rows,
        ids,
    });
    WINDOW.set(Some(window));
    Ok(())
}

fn draw_list(people: &[Person]) -> Result<(), UiError> {
    let drawn = if people.is_empty() {
        text(EMPTY, TextStyle::Body, &[])?
    } else {
        let at = seconds(now());
        let list = scroll()?;
        for (index, person) in (0..).zip(people) {
            list.insert(&person_line(index, person, at)?, None);
        }
        list
    };
    let mut window = match WINDOW.take() {
        Some(window) => window,
        None => open(TITLE, TOLD)?,
    };
    window.show(TITLE, TOLD, vec![drawn], Vec::new());
    window.picking = None;
    window.listed = people.iter().map(|person| person.id).collect();
    WINDOW.set(Some(window));
    Ok(())
}

fn opened(drawn: Result<(), UiError>) {
    if let Err(err) = drawn {
        warn("the window did not open", err);
        toast(NOT_OPENED);
    }
}

pub fn close() {
    ASKED.set(ASKED.get().wrapping_add(1));
    WINDOW.take();
}

pub async fn pick(user: u64) {
    close();
    learn_bots(user).await;
    if !fits(user) {
        toast("Bots have no time zone");
        return;
    }
    one(user, false).await;
}

async fn one(user: u64, from_list: bool) {
    let asked = ASKED.get();
    if !readable() {
        return;
    }
    if !learn_places().await {
        write(Level::Warn, "time zones: Windows did not name them in time");
        toast(NOT_OPENED);
        return;
    }
    let found = people(&[user]).await;
    if ASKED.get() == asked
        && let Some(person) = found.first()
    {
        opened(draw_one(person, from_list));
    }
}

pub async fn list() {
    if !readable() {
        return;
    }
    let asked = ASKED.get();
    let ids = zones(|zones| zones.keys().copied().collect::<Vec<_>>());
    let found = people(&ids).await;
    if ASKED.get() == asked {
        opened(draw_list(&found));
    }
}

fn search(typed: String) {
    WINDOW.with_borrow_mut(|window| {
        let Some(picking) = window.as_mut().and_then(|window| window.picking.as_mut()) else {
            return;
        };
        if picking.typed == typed {
            return;
        }
        match place_rows(picking.user, &typed) {
            Ok((rows, ids)) => {
                picking.list.insert(&rows, None);
                picking
                    .list
                    .remove(&std::mem::replace(&mut picking.rows, rows));
                picking.ids = ids;
                picking.typed = typed;
            }
            Err(err) => warn("the search drew nothing", err),
        }
    });
}

type Picked = (u64, String, bool, Option<(String, String)>);

fn picked(row: Option<usize>) -> Option<Picked> {
    WINDOW.with_borrow(|window| {
        let picking = window.as_ref()?.picking.as_ref()?;
        let place = match row {
            Some(row) => {
                let places = places();
                let place = places.get(*picking.ids.get(row)?)?;
                Some((place.id.clone(), place.city.clone()))
            }
            None => None,
        };
        Some((picking.user, picking.name.clone(), picking.from_list, place))
    })
}

async fn finish(row: Option<usize>) {
    let Some((user, name, from_list, place)) = picked(row) else {
        return;
    };
    if !keep(user, place.as_ref().map(|(id, _)| id.as_str())) {
        return;
    }
    if let Some((_, city)) = place {
        toast(&format!("{city} for {name}"));
    }
    if from_list {
        list().await;
    } else {
        close();
    }
}

pub async fn row(index: u32) {
    if let Some(person) = index.checked_sub(PEOPLE) {
        let user = WINDOW.with_borrow(|window| {
            let listed = &window.as_ref()?.listed;
            listed.get(usize::try_from(person).ok()?).copied()
        });
        if let Some(user) = user {
            one(user, true).await;
        }
    } else if let Some(place) = index.checked_sub(PLACES) {
        finish(usize::try_from(place).ok()).await;
    }
}

pub async fn event(tag: Hook, event: UiEvent) {
    match (tag, event) {
        (Hook::ZoneTab, UiEvent::Opened(user)) => pick(user).await,
        (Hook::ZoneSearch, UiEvent::Input(typed)) => search(typed),
        (Hook::ZoneSearch, UiEvent::Submit(typed)) => {
            search(typed);
            let only = WINDOW.with_borrow(|window| {
                let picking = window.as_ref()?.picking.as_ref()?;
                (!picking.typed.trim().is_empty() && picking.ids.len() == 1).then_some(0)
            });
            if only.is_some() {
                finish(only).await;
            }
        }
        (Hook::ZoneRemove, UiEvent::Press) => finish(None).await,
        (Hook::ZoneBack, UiEvent::Press) => list().await,
        (Hook::ZoneDialog, UiEvent::Dismissed) => close(),
        _ => {}
    }
}
