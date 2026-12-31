use std::cell::{Cell, RefCell};
use std::collections::HashMap;

use plumecord_sdk::{Overwrite, Unavailable, avatar};

use crate::parts::{self, hint, mark};
use crate::rights::{self, GROUPS, Kind, Line, Person, Role, Rules, Sheet};
use crate::sunbird::plugin::log::{Level, write};
use crate::sunbird::plugin::stores::{Cell as Field, sql};
use crate::sunbird::plugin::types::Icon;
use crate::sunbird::plugin::ui::{
    Action, Align, Button, ButtonStyle, Component, Dialog, DialogSize, Image, MenuTarget, Mounted,
    Node, Space, TextStyle, UiError, copy, current_place, discord_texts, open_dialog, toast,
};
use crate::{Hook, rows};

const TITLE: &str = "Permissions";
const ROW: &str = "View Permissions";
const SHIELD: &str = "Shield";
const LIST_WIDTH: u32 = 212;
const HEIGHT: u32 = 520;
const PICTURE: u32 = 20;
const PLAIN: u32 = 0x99_AA_B5;
pub const ENTRIES: u32 = 1 << 12;
pub const COPIES: u32 = 1 << 13;
const NO_SERVER: &str = "Discord has nothing about this server on this PC yet";
const NO_CHANNEL: &str = "Discord has nothing about this channel on this PC yet";
const NO_PERSON: &str = "Discord hasn't loaded this person in this server yet, open their profile";
const NOT_READ: &str = "Couldn't read the permissions";
const NO_RULES: &str = "This channel has no permissions of its own, the roles decide";

const SERVER: &str = "SELECT json_extract(CAST(v AS TEXT), '$.properties.name'), \
    CAST(json_extract(CAST(v AS TEXT), '$.properties.owner_id') AS INTEGER) \
    FROM guilds WHERE k = ?";
const ROLES: &str = "SELECT CAST(json_extract(r.value, '$.id') AS INTEGER) AS id, \
    json_extract(r.value, '$.name'), \
    CAST(json_extract(r.value, '$.permissions') AS INTEGER), \
    coalesce(json_extract(r.value, '$.colors.primary_color'), json_extract(r.value, '$.color'), 0), \
    json_extract(r.value, '$.icon') \
    FROM guilds g, json_each(CAST(g.v AS TEXT), '$.roles') r WHERE g.k = ? \
    ORDER BY CAST(json_extract(r.value, '$.position') AS INTEGER) DESC, id";
const CHANNEL: &str = "SELECT CAST(substr(c.k, 1, 20) AS INTEGER), \
    json_extract(CAST(c.v AS TEXT), '$.name'), json_extract(CAST(c.v AS TEXT), '$.type'), \
    json_extract(CAST(c.v AS TEXT), '$.type') NOT BETWEEN 10 AND 12 OR EXISTS (SELECT 1 \
    FROM channels p WHERE p.k = substr(c.k, 1, 20) || ':' || printf('%020d', \
    CAST(json_extract(CAST(c.v AS TEXT), '$.parent_id') AS INTEGER))) \
    FROM channels c WHERE c.k LIKE '%:' || ? LIMIT 1";
const OVERWRITES: &str = "SELECT CAST(json_extract(o.value, '$.id') AS INTEGER), \
    CAST(json_extract(o.value, '$.type') AS INTEGER), \
    CAST(json_extract(o.value, '$.allow') AS INTEGER), \
    CAST(json_extract(o.value, '$.deny') AS INTEGER) \
    FROM channels c LEFT JOIN channels p \
    ON json_extract(CAST(c.v AS TEXT), '$.type') BETWEEN 10 AND 12 \
    AND p.k = substr(c.k, 1, 20) || ':' || printf('%020d', \
    CAST(json_extract(CAST(c.v AS TEXT), '$.parent_id') AS INTEGER)), \
    json_each(CAST(coalesce(p.v, c.v) AS TEXT), '$.permission_overwrites') o \
    WHERE c.k = ?1 || ':' || ?2";
const PERSON: &str = "SELECT CAST(u.k AS INTEGER), \
    coalesce(json_extract(CAST(m.v AS TEXT), '$.nick'), \
        json_extract(CAST(u.v AS TEXT), '$.global_name'), \
        json_extract(CAST(u.v AS TEXT), '$.username')), \
    json_extract(CAST(u.v AS TEXT), '$.avatar'), m.k IS NOT NULL, \
    coalesce(CAST(strftime('%s', json_extract(CAST(m.v AS TEXT), \
        '$.communication_disabled_until')) AS INTEGER) > CAST(strftime('%s', 'now') AS INTEGER), 0) \
    FROM users u LEFT JOIN members m ON m.k = ?1 || ':' || u.k \
    WHERE u.k IN (SELECT printf('%020d', value) FROM json_each(?2))";
const HELD: &str = "SELECT CAST(r.value AS INTEGER) \
    FROM members m, json_each(CAST(m.v AS TEXT), '$.roles') r WHERE m.k = ?1 || ':' || ?2";

enum Picture {
    Role(Option<u32>, Option<String>),
    Face(String),
    Sign(&'static str),
}

struct Entry {
    name: String,
    picture: Picture,
    id: Option<u64>,
    sheet: Sheet,
}

struct Page {
    subtitle: String,
    entries: Vec<Entry>,
}

struct Row {
    button: Node,
    menu: Option<(Node, Node)>,
}

struct Open {
    _dialog: Mounted,
    panes: Node,
    rows: Vec<Row>,
    lines: Vec<Node>,
    page: Page,
    picked: usize,
    abouts: HashMap<u32, String>,
}

thread_local! {
    static OPEN: RefCell<Option<Open>> = const { RefCell::new(None) };
    static ASKED: Cell<u32> = const { Cell::new(0) };
}

pub fn enable() -> Result<Vec<Action>, Unavailable> {
    let mut found = Vec::new();
    let mut missing = None;
    for target in [MenuTarget::Guild, MenuTarget::Channel, MenuTarget::User] {
        match rows::menu(Hook::Rights, target, ROW, SHIELD) {
            Ok(row) => found.push(row),
            Err(reason) => {
                write(Level::Warn, &format!("permissions: {}", reason.0));
                missing = Some(reason);
            }
        }
    }
    match missing {
        Some(reason) if found.is_empty() => Err(reason),
        _ => Ok(found),
    }
}

pub fn row_shown(target: MenuTarget) -> bool {
    target == MenuTarget::Guild || current_place().guild.is_some()
}

pub fn close() {
    ASKED.set(ASKED.get().wrapping_add(1));
    OPEN.take();
}

fn text_of(field: Option<&Field>) -> Option<String> {
    match field? {
        Field::Text(text) if !text.is_empty() => Some(text.clone()),
        _ => None,
    }
}

fn number(field: Option<&Field>) -> Option<i64> {
    match field? {
        Field::Integer(number) => Some(*number),
        _ => None,
    }
}

fn id_of(field: Option<&Field>) -> Option<u64> {
    u64::try_from(number(field)?).ok()
}

fn seen(name: &str) -> String {
    let blank = |letter: char| {
        letter.is_whitespace()
            || matches!(
                letter,
                '\u{ad}'
                    | '\u{115f}'
                    | '\u{1160}'
                    | '\u{180e}'
                    | '\u{200b}'..='\u{200f}'
                    | '\u{2060}'..='\u{2064}'
                    | '\u{2800}'
                    | '\u{3164}'
                    | '\u{feff}'
                    | '\u{ffa0}'
            )
    };
    let shown = name.trim_matches(blank);
    if shown.is_empty() { name } else { shown }.to_owned()
}

fn padded(id: u64) -> String {
    format!("{id:020}")
}

async fn read(query: &str, given: Vec<String>) -> Result<Vec<Vec<Field>>, String> {
    sql(query.to_owned(), given)
        .await
        .map(|found| found.rows)
        .map_err(|reason| {
            write(Level::Warn, &format!("permissions: {reason}"));
            NOT_READ.to_owned()
        })
}

struct Server {
    id: u64,
    name: String,
    owner: Option<u64>,
    roles: Vec<Role>,
}

async fn server(id: u64) -> Result<Server, String> {
    let row = read(SERVER, vec![padded(id)]).await?.into_iter().next();
    let roles = read(ROLES, vec![padded(id)])
        .await?
        .iter()
        .filter_map(|row| {
            Some(Role {
                id: id_of(row.first())?,
                name: seen(&text_of(row.get(1)).unwrap_or_default()),
                permissions: id_of(row.get(2))?,
                color: number(row.get(3))
                    .and_then(|color| u32::try_from(color).ok())
                    .filter(|color| *color != 0),
                icon: text_of(row.get(4)),
            })
        })
        .collect::<Vec<_>>();
    let row = row
        .filter(|_| !roles.is_empty())
        .ok_or_else(|| NO_SERVER.to_owned())?;
    Ok(Server {
        id,
        name: text_of(row.first()).unwrap_or_else(|| "Server".to_owned()),
        owner: id_of(row.get(1)),
        roles,
    })
}

struct Channel {
    guild: u64,
    name: String,
    rules: Rules,
}

async fn channel(id: u64) -> Result<Channel, String> {
    let row = read(CHANNEL, vec![padded(id)])
        .await?
        .into_iter()
        .next()
        .filter(|row| number(row.get(3)) != Some(0))
        .ok_or_else(|| NO_CHANNEL.to_owned())?;
    let guild = id_of(row.first())
        .filter(|guild| *guild != 0)
        .ok_or_else(|| NO_CHANNEL.to_owned())?;
    let overwrites = read(OVERWRITES, vec![padded(guild), padded(id)])
        .await?
        .iter()
        .filter_map(|row| {
            Some(Overwrite {
                id: id_of(row.first())?,
                member: number(row.get(1))? == 1,
                allow: id_of(row.get(2)).unwrap_or(0),
                deny: id_of(row.get(3)).unwrap_or(0),
            })
        })
        .collect();
    let kind = number(row.get(2)).unwrap_or_default();
    let name = text_of(row.get(1)).unwrap_or_else(|| "this channel".to_owned());
    Ok(Channel {
        guild,
        name: match kind {
            0 | 5 | 15 | 16 => format!("#{name}"),
            _ => name,
        },
        rules: Rules {
            kind: Kind::of(kind),
            overwrites,
        },
    })
}

struct Known {
    name: String,
    face: String,
    member: bool,
    timed_out: bool,
}

async fn people(guild: u64, ids: &[u64]) -> Result<HashMap<u64, Known>, String> {
    if ids.is_empty() {
        return Ok(HashMap::new());
    }
    let asked = ids.iter().map(u64::to_string).collect::<Vec<_>>().join(",");
    let rows = read(PERSON, vec![padded(guild), format!("[{asked}]")]).await?;
    Ok(rows
        .iter()
        .filter_map(|row| {
            let id = id_of(row.first())?;
            let known = Known {
                name: text_of(row.get(1)).unwrap_or_else(|| format!("ID {id}")),
                face: avatar(id, text_of(row.get(2)).as_deref(), 64),
                member: number(row.get(3)) == Some(1),
                timed_out: number(row.get(4)) == Some(1),
            };
            Some((id, known))
        })
        .collect())
}

fn role_entry(role: &Role, sheet: Sheet) -> Entry {
    Entry {
        name: role.name.clone(),
        picture: Picture::Role(
            role.color,
            role.icon.clone().map(|icon| art(role.id, &icon)),
        ),
        id: Some(role.id),
        sheet,
    }
}

fn art(role: u64, icon: &str) -> String {
    format!("https://cdn.discordapp.com/role-icons/{role}/{icon}.webp?size=40")
}

async fn of_server(guild: u64) -> Result<Page, String> {
    let server = server(guild).await?;
    Ok(Page {
        subtitle: format!("What each role in {} gives by itself", server.name),
        entries: server
            .roles
            .iter()
            .map(|role| role_entry(role, rights::of_role(role)))
            .collect(),
    })
}

async fn of_channel(id: u64) -> Result<Page, String> {
    let channel = channel(id).await?;
    let server = server(channel.guild).await?;
    let rules = &channel.rules.overwrites;
    let thread = channel.rules.kind.is_some_and(Kind::thread);
    let kind = if thread {
        Some(Kind::Text)
    } else {
        channel.rules.kind
    };
    let mut entries = server
        .roles
        .iter()
        .filter_map(|role| {
            let rule = rules
                .iter()
                .find(|rule| !rule.member && rule.id == role.id)?;
            Some(role_entry(role, rights::of_overwrite(rule, kind)))
        })
        .collect::<Vec<_>>();
    let own = rules.iter().filter(|rule| rule.member).collect::<Vec<_>>();
    let ids = own.iter().map(|rule| rule.id).collect::<Vec<_>>();
    let known = people(channel.guild, &ids).await?;
    entries.extend(own.into_iter().map(|rule| {
        let known = known.get(&rule.id);
        Entry {
            name: known.map_or_else(|| format!("ID {}", rule.id), |known| known.name.clone()),
            picture: Picture::Face(
                known.map_or_else(|| avatar(rule.id, None, 64), |known| known.face.clone()),
            ),
            id: Some(rule.id),
            sheet: rights::of_overwrite(rule, kind),
        }
    }));
    if entries.is_empty() {
        return Err(NO_RULES.to_owned());
    }
    Ok(Page {
        subtitle: if thread {
            format!(
                "What the channel of {} changes for roles and people",
                channel.name
            )
        } else {
            format!("What {} changes for roles and people", channel.name)
        },
        entries,
    })
}

async fn of_person(guild: u64, open: Option<u64>, id: u64) -> Result<Page, String> {
    let server = server(guild).await?;
    let known = people(guild, &[id])
        .await?
        .remove(&id)
        .filter(|known| known.member)
        .ok_or_else(|| NO_PERSON.to_owned())?;
    let held = read(HELD, vec![padded(guild), padded(id)]).await?;
    let person = Person {
        id,
        roles: held.iter().filter_map(|row| id_of(row.first())).collect(),
        owner: server.owner == Some(id),
        timed_out: known.timed_out,
    };
    let here = match open {
        Some(open) => channel(open).await.ok(),
        None => None,
    };
    let sheet = |rules: Option<&Rules>| rights::of_person(&person, &server.roles, rules, guild);
    let mut entries = Vec::new();
    if let Some(here) = here.filter(|here| here.guild == guild) {
        entries.push(Entry {
            name: "In this channel".to_owned(),
            picture: Picture::Sign("Chat"),
            id: None,
            sheet: sheet(Some(&here.rules)),
        });
    }
    entries.push(Entry {
        name: "In the whole server".to_owned(),
        picture: Picture::Sign("Server"),
        id: None,
        sheet: sheet(None),
    });
    entries.extend(
        rights::held(&person, &server.roles, server.id)
            .into_iter()
            .map(|role| role_entry(role, rights::of_role(role))),
    );
    Ok(Page {
        subtitle: format!("What {} may do in {}", known.name, server.name),
        entries,
    })
}

pub async fn show(target: MenuTarget, id: u64) {
    close();
    let asked = ASKED.get();
    let here = current_place();
    let page = match (target, here.guild) {
        (MenuTarget::Guild, _) => of_server(id).await,
        (MenuTarget::Channel, _) => of_channel(id).await,
        (MenuTarget::User, Some(guild)) => of_person(guild, here.channel, id).await,
        (MenuTarget::User, None) => return,
    };
    if ASKED.get() != asked {
        return;
    }
    match page {
        Ok(page) => {
            if let Err(err) = draw(page) {
                let reason = format!("permissions: the window did not open: {}", err.name());
                write(Level::Warn, &reason);
                toast("Couldn't open the permissions");
            }
        }
        Err(reason) => toast(&reason),
    }
}

fn abouts() -> HashMap<u32, String> {
    let rights = || GROUPS.iter().flat_map(|group| group.rights);
    let asked = rights()
        .map(|right| (right.text.to_owned(), right.about.to_owned()))
        .collect::<Vec<_>>();
    rights()
        .zip(discord_texts(&asked))
        .map(|(right, text)| {
            let about = if text.is_empty() || text.contains(['{', '<']) {
                right.about.to_owned()
            } else {
                text.replace("**", "")
            };
            (right.bit, about)
        })
        .collect()
}

fn create(component: &Component) -> Result<Node, UiError> {
    Node::create(Hook::RightsPart.into(), component)
}

fn text(value: &str, style: TextStyle) -> Result<Node, UiError> {
    create(&parts::text(value, style, None))
}

fn dot(color: u32) -> Component {
    Component::Icon(Icon::Svg(format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"12\" height=\"12\" \
         viewBox=\"0 0 12 12\"><circle fill=\"#{color:06x}\" cx=\"6\" cy=\"6\" r=\"6\"/></svg>"
    )))
}

fn sign(on: bool) -> Component {
    let (color, path) = if on {
        (
            "23a55a",
            "M3 12.6 5.1 10.5 9.5 14.9 18.9 5.5 21 7.6 9.5 19.1Z",
        )
    } else {
        (
            "f23f43",
            "M6.6 4.5 12 9.9 17.4 4.5 19.5 6.6 14.1 12 19.5 17.4 17.4 19.5 12 14.1 6.6 19.5 \
             4.5 17.4 9.9 12 4.5 6.6Z",
        )
    };
    Component::Icon(Icon::Svg(format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"20\" height=\"20\" \
         viewBox=\"0 0 24 24\"><path fill=\"#{color}\" d=\"{path}\"/></svg>"
    )))
}

fn picture(url: &str) -> Result<Node, UiError> {
    create(&Component::Image(Image {
        url: url.to_owned(),
        width: PICTURE,
        height: PICTURE,
    }))
}

fn button(entry: &Entry, active: bool) -> Component {
    Component::Button(Button {
        active,
        ..parts::plain(&entry.name, None, ButtonStyle::Ghost)
    })
}

fn entry_row(index: u32, entry: &Entry) -> Result<Row, UiError> {
    let button = Node::create(
        Hook::Row(ENTRIES + index).into(),
        &button(entry, index == 0),
    )?;
    let line = create(&parts::row(Space::Sm, false))?;
    match &entry.picture {
        Picture::Role(color, icon) => {
            line.insert(&create(&dot(color.unwrap_or(PLAIN)))?, None);
            if let Some(icon) = icon {
                line.insert(&picture(icon)?, None);
            }
        }
        Picture::Face(url) => {
            line.insert(&hint(picture(url)?, &["round"]), None);
        }
        Picture::Sign(name) => {
            let icon = Component::Icon(Icon::Mana((*name).to_owned()));
            line.insert(&create(&icon)?, None);
        }
    }
    line.insert(&text(&entry.name, TextStyle::Body)?, None);
    button.insert(&line, None);
    let Some(menu) = entry
        .id
        .and_then(|_| Node::create_context_menu(Hook::RightsPart.into()).ok())
    else {
        return Ok(Row { button, menu: None });
    };
    let label = match entry.picture {
        Picture::Face(_) => "Copy User ID",
        _ => "Copy Role ID",
    };
    let copies = Node::create(
        Hook::Row(COPIES + index).into(),
        &parts::glyph(label, Icon::Mana("Id".to_owned()), ButtonStyle::Ghost),
    )?;
    menu.insert(&button, None);
    menu.insert(&copies, None);
    Ok(Row {
        button,
        menu: Some((menu, copies)),
    })
}

fn right_line(line: &Line, abouts: &HashMap<u32, String>) -> Result<Node, UiError> {
    let (name, about) = line.in_channel().map_or_else(
        || {
            let about = abouts.get(&line.right.bit).map(String::as_str);
            (line.right.name, about)
        },
        |(name, about)| (name, Some(about)),
    );
    let row = create(&parts::row(Space::Sm, false))?;
    row.insert(&create(&sign(line.on))?, None);
    let words = create(&parts::column(Space::None, Align::Start))?;
    words.insert(&text(name, TextStyle::Body)?, None);
    if let Some(why) = &line.why {
        let why = text(why, TextStyle::Muted)?;
        mark(&why, "text-sm");
        words.insert(&why, None);
    }
    row.insert(&words, None);
    if let Some(about) = about {
        let icon = Icon::Mana("CircleInformation".to_owned());
        row.insert(
            &create(&parts::glyph(about, icon, ButtonStyle::Icon))?,
            None,
        );
    }
    Ok(row)
}

fn sheet_lines(sheet: &Sheet, abouts: &HashMap<u32, String>) -> Result<Vec<Node>, UiError> {
    let mut lines = Vec::new();
    if let Some(note) = &sheet.note {
        lines.push(text(note, TextStyle::Muted)?);
    }
    for section in &sheet.sections {
        lines.push(text(section.name, TextStyle::Heading)?);
        for line in &section.lines {
            lines.push(right_line(line, abouts)?);
        }
    }
    Ok(lines)
}

fn draw(page: Page) -> Result<(), UiError> {
    let abouts = abouts();
    let panes = Node::create_panes(Hook::RightsDialog.into(), LIST_WIDTH, HEIGHT)?;
    let side = create(&parts::column(Space::None, Align::Stretch))?;
    let mut rows = Vec::new();
    for (index, entry) in (0..).zip(&page.entries) {
        let row = entry_row(index, entry)?;
        side.insert(
            row.menu.as_ref().map_or(&row.button, |(menu, _)| menu),
            None,
        );
        rows.push(row);
    }
    panes.insert(&side, None);
    let lines = match page.entries.first() {
        Some(entry) => sheet_lines(&entry.sheet, &abouts)?,
        None => Vec::new(),
    };
    for line in &lines {
        panes.insert(line, None);
    }
    let dialog = Dialog {
        title: TITLE.to_owned(),
        subtitle: Some(page.subtitle.clone()),
        size: DialogSize::Medium,
    };
    let dialog = open_dialog(&dialog, &panes, None)?;
    OPEN.set(Some(Open {
        _dialog: dialog,
        panes,
        rows,
        lines,
        page,
        picked: 0,
        abouts,
    }));
    Ok(())
}

impl Open {
    fn pick(&mut self, index: usize) -> Result<(), UiError> {
        let Some(entry) = self.page.entries.get(index) else {
            return Ok(());
        };
        if index == self.picked {
            return Ok(());
        }
        let lines = sheet_lines(&entry.sheet, &self.abouts)?;
        for at in [self.picked, index] {
            self.rows[at]
                .button
                .update(&button(&self.page.entries[at], at == index))?;
        }
        for old in std::mem::replace(&mut self.lines, lines) {
            self.panes.remove(&old);
        }
        for line in &self.lines {
            self.panes.insert(line, None);
        }
        self.picked = index;
        Ok(())
    }
}

pub fn pressed(row: u32) {
    let at = |base: u32| {
        row.checked_sub(base)
            .and_then(|index| usize::try_from(index).ok())
    };
    OPEN.with_borrow_mut(|open| {
        let Some(open) = open else {
            return;
        };
        if let Some(index) = at(COPIES) {
            if let Some(id) = open.page.entries.get(index).and_then(|entry| entry.id) {
                copy(&id.to_string());
            }
        } else if let Some(index) = at(ENTRIES)
            && let Err(err) = open.pick(index)
        {
            let reason = format!("permissions: the list did not change: {}", err.name());
            write(Level::Warn, &reason);
        }
    });
}
