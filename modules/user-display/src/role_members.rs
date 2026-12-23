use std::cell::RefCell;

use crate::Hook;
use crate::sunbird::plugin::log::{Level, write};
use crate::sunbird::plugin::stores::{Cell, sql};
use crate::sunbird::plugin::ui::{
    Align, Component, Dialog, DialogSize, Image, Mounted, Node, Scroll, Space, Stack, Text,
    TextStyle, UiError, mount, open_dialog, open_url, toast,
};

const AVATAR: u32 = 32;
const LIST_HEIGHT: u32 = 420;
const MOST_SHOWN: usize = 200;

const ROLE: &str = "SELECT g.k, json_extract(r.value, '$.name') FROM guilds g, \
    json_each(CAST(g.v AS TEXT), '$.roles') r WHERE CAST(json_extract(r.value, '$.id') AS TEXT) = ? \
    LIMIT 1";
const PEOPLE: &str = "SELECT CAST(substr(m.k, 22) AS INTEGER), \
    coalesce(json_extract(CAST(m.v AS TEXT), '$.nick'), \
        json_extract(CAST(u.v AS TEXT), '$.global_name'), \
        json_extract(CAST(u.v AS TEXT), '$.username')), \
    json_extract(CAST(u.v AS TEXT), '$.username'), \
    json_extract(CAST(u.v AS TEXT), '$.avatar') \
    FROM members m JOIN users u ON u.k = substr(m.k, 22) \
    WHERE m.k >= ?1 || ':' AND m.k < ?1 || ';' \
    AND EXISTS (SELECT 1 FROM json_each(CAST(m.v AS TEXT), '$.roles') \
        WHERE CAST(value AS TEXT) = ?2) \
    ORDER BY 2 COLLATE NOCASE";

thread_local! {
    static OPEN: RefCell<Option<Open>> = const { RefCell::new(None) };
}

#[expect(dead_code, reason = "the dialog closes when these are dropped")]
struct Open {
    dialog: Mounted,
    root: Node,
    people: Vec<u64>,
}

struct Person {
    id: u64,
    name: String,
    username: Option<String>,
    avatar: Option<String>,
}

fn text_of(cell: Option<&Cell>) -> Option<String> {
    match cell? {
        Cell::Text(text) if !text.is_empty() => Some(text.clone()),
        _ => None,
    }
}

fn person(row: &[Cell]) -> Option<Person> {
    let id = match row.first()? {
        Cell::Integer(id) => u64::try_from(*id).ok()?,
        _ => return None,
    };
    Some(Person {
        id,
        name: text_of(row.get(1))?,
        username: text_of(row.get(2)),
        avatar: text_of(row.get(3)),
    })
}

fn make(component: &Component) -> Result<Node, UiError> {
    Node::create(Hook::RoleMembers.into(), component)
}

const fn stack(gap: Space, align: Align) -> Stack {
    Stack {
        gap,
        align,
        wrap: false,
    }
}

fn text(value: &str, style: TextStyle) -> Result<Node, UiError> {
    make(&Component::Text(Text {
        value: value.to_owned(),
        style,
        color: None,
    }))
}

fn line(index: u32, person: &Person) -> Result<Node, UiError> {
    let id = person.id;
    let url = person.avatar.as_ref().map_or_else(
        || {
            format!(
                "https://cdn.discordapp.com/embed/avatars/{}.png",
                (id >> 22) % 6
            )
        },
        |hash| format!("https://cdn.discordapp.com/avatars/{id}/{hash}.webp?size=64"),
    );
    let picture = make(&Component::Image(Image {
        url,
        width: AVATAR,
        height: AVATAR,
    }))?;
    let _ = mount("hint:round", &picture);
    let row = Node::create(
        Hook::RolePerson(index).into(),
        &Component::Row(stack(Space::Sm, Align::Center)),
    )?;
    let _ = mount("hint:press", &row);
    row.insert(&picture, None);
    row.insert(&text(&person.name, TextStyle::Body)?, None);
    if let Some(username) = person
        .username
        .as_ref()
        .filter(|name| **name != person.name)
    {
        row.insert(&text(username, TextStyle::Muted)?, None);
    }
    Ok(row)
}

fn draw(title: String, people: &[Person]) -> Result<(), UiError> {
    let root = make(&Component::Column(stack(Space::Md, Align::Stretch)))?;
    if people.is_empty() {
        root.insert(&text("Nobody", TextStyle::Body)?, None);
    } else {
        let list = make(&Component::Scroll(Scroll {
            max_height: Some(LIST_HEIGHT),
            columns: 1,
        }))?;
        for (index, person) in (0..).zip(people.iter().take(MOST_SHOWN)) {
            list.insert(&line(index, person)?, None);
        }
        root.insert(&list, None);
    }
    let count = people.len();
    let known = if count > MOST_SHOWN {
        format!("The first {MOST_SHOWN} of {count} people Discord has loaded on this PC")
    } else {
        "Only people Discord has loaded on this PC".to_owned()
    };
    let dialog = Dialog {
        title,
        subtitle: Some(known),
        size: DialogSize::Small,
    };
    OPEN.set(Some(Open {
        dialog: open_dialog(&dialog, &root, None)?,
        root,
        people: people.iter().map(|person| person.id).collect(),
    }));
    Ok(())
}

pub async fn show(role: u64) {
    close();
    let found = async {
        let role = role.to_string();
        let server = sql(ROLE.to_owned(), vec![role.clone()]).await?.rows;
        let Some(row) = server.into_iter().next() else {
            return Ok(None);
        };
        let Some(guild) = text_of(row.first()) else {
            return Ok(None);
        };
        let rows = sql(PEOPLE.to_owned(), vec![guild, role]).await?.rows;
        let people = rows
            .iter()
            .filter_map(|row| person(row))
            .collect::<Vec<_>>();
        Ok::<_, String>(Some((text_of(row.get(1)).unwrap_or_default(), people)))
    };
    match found.await {
        Ok(Some((name, people))) => {
            if let Err(err) = draw(name, &people) {
                write(
                    Level::Warn,
                    &format!("role menu: no list of members: {}", err.name()),
                );
                toast("Couldn't open the list");
            }
        }
        Ok(None) => toast("Discord has nothing about this role on this PC yet"),
        Err(err) => {
            write(Level::Warn, &format!("role menu: reading members: {err}"));
            toast("Couldn't read the members");
        }
    }
}

pub fn close() {
    OPEN.take();
}

pub fn open_person(index: u32) {
    let person = OPEN.with_borrow(|open| {
        let index = usize::try_from(index).ok()?;
        open.as_ref()?.people.get(index).copied()
    });
    let Some(person) = person else {
        return;
    };
    close();
    if open_url(&format!("https://discord.com/users/{person}")).is_err() {
        toast("Couldn't open the profile");
    }
}
