use std::cell::RefCell;
use std::collections::HashMap;

use crate::card::Card;
use crate::exports::sunbird::plugin::ui_handler::Event;
use crate::sunbird::plugin::host::current_user;
use crate::sunbird::plugin::log::{Level, write};
use crate::sunbird::plugin::tweaks::{Held as Switch, take};
use crate::sunbird::plugin::ui::{
    Action, Align, ButtonStyle, Choice, Component, Dialog, DialogSize, Image, MenuTarget,
    MessageAction, Mounted, Node, Scroll, Space, Stack, TextStyle, add_menu_action, open_dialog,
    open_url, toast,
};
use crate::{
    AVATAR, DEFAULT_AVATARS, LIST_HEIGHT, button, column, group_chats, hint, make, next_tag, row,
    text,
};

pub const MUTUAL_GROUPS: &str = "Mutual Groups";
const PAGE: usize = 50;
const NO_LISTS: &str = "Discord's lists could not be read right now";

struct Entry {
    picture: String,
    title: String,
    detail: String,
    opens: String,
}

struct Shown {
    _dialog: Mounted,
    root: Node,
    list: Node,
    more: Option<(u32, Node)>,
    entries: Vec<Entry>,
    drawn: usize,
    presses: HashMap<u32, String>,
    closed: u32,
}

thread_local! {
    static SHOWN: RefCell<Option<Shown>> = const { RefCell::new(None) };
}

pub fn jumps() -> Result<Switch, String> {
    take("jump-links").map_err(|_| "Plumecord can't open a chat in this Discord version".to_owned())
}

pub fn groups_row(tag: u32) -> Result<Action, String> {
    add_menu_action(
        tag,
        MenuTarget::User,
        &MessageAction {
            row: Choice {
                label: MUTUAL_GROUPS.to_owned(),
                icon: None,
                danger: false,
            },
            priority: 0,
            conditional: true,
            children: Vec::new(),
        },
    )
    .map_err(|_| "the menu of people was not found in this Discord version".to_owned())
}

pub fn groups_shown(user: u64) -> bool {
    current_user() != Some(user)
}

fn default_picture(id: u64) -> String {
    format!(
        "https://cdn.discordapp.com/embed/avatars/{}.png",
        (id >> 22) % DEFAULT_AVATARS
    )
}

fn count_of(groups: usize) -> String {
    match groups {
        0 => "No Mutual Groups".to_owned(),
        1 => "1 Mutual Group".to_owned(),
        count => format!("{count} Mutual Groups"),
    }
}

pub async fn groups_card(user: u64) -> Result<Card, String> {
    let groups = group_chats::with(Some(user)).await?;
    if groups.is_empty() {
        return Ok(Card::default());
    }
    Ok(Card {
        title: Some(count_of(groups.len())),
        count: groups.len(),
        faces: groups
            .iter()
            .map(|group| group.picture().unwrap_or_else(|| default_picture(group.id)))
            .collect(),
        ..Card::default()
    })
}

pub async fn show_groups(user: u64) {
    let groups = match group_chats::with(Some(user)).await {
        Ok(groups) => groups,
        Err(err) => {
            write(Level::Warn, &format!("mutual groups: not read ({err})"));
            toast(NO_LISTS);
            return;
        }
    };
    write(
        Level::Info,
        &format!("mutual groups: found {}", groups.len()),
    );
    let title = count_of(groups.len());
    let none = groups
        .is_empty()
        .then(|| "You don't have any group chats in common".to_owned());
    let entries = groups
        .into_iter()
        .map(|group| Entry {
            picture: group.picture().unwrap_or_else(|| default_picture(group.id)),
            detail: match group.members {
                1 => "1 Member".to_owned(),
                members => format!("{members} Members"),
            },
            title: group.name,
            opens: format!("https://discord.com/channels/@me/{}", group.id),
        })
        .collect();
    show(title, none, entries);
}

fn show(title: String, subtitle: Option<String>, entries: Vec<Entry>) {
    SHOWN.set(None);
    let shown = open(title, subtitle, entries).and_then(|mut shown| {
        shown.draw_more()?;
        Ok(shown)
    });
    match shown {
        Ok(shown) => SHOWN.set(Some(shown)),
        Err(err) => {
            write(
                Level::Warn,
                &format!("people: the list is not shown ({err})"),
            );
            toast("The list could not be opened");
        }
    }
}

fn open(title: String, subtitle: Option<String>, entries: Vec<Entry>) -> Result<Shown, String> {
    let closed = next_tag();
    let root = make(
        closed,
        &Component::Column(Stack {
            gap: Space::Md,
            align: Align::Stretch,
            wrap: false,
        }),
    )?;
    let scroll = make(
        next_tag(),
        &Component::Scroll(Scroll {
            max_height: Some(LIST_HEIGHT),
            columns: 1,
        }),
    )?;
    let list = column(Space::Sm, Align::Stretch)?;
    scroll.insert(&list, None);
    root.insert(&scroll, None);
    let dialog = open_dialog(
        &Dialog {
            title,
            subtitle,
            size: DialogSize::Medium,
        },
        &root,
        None,
    )
    .map_err(|err| err.name().to_owned())?;
    Ok(Shown {
        _dialog: dialog,
        root,
        list,
        more: None,
        entries,
        drawn: 0,
        presses: HashMap::new(),
        closed,
    })
}

impl Shown {
    fn draw_more(&mut self) -> Result<(), String> {
        let end = self.entries.len().min(self.drawn + PAGE);
        for entry in &self.entries[self.drawn..end] {
            let press = next_tag();
            self.list.insert(&line(entry, press)?, None);
            self.presses.insert(press, entry.opens.clone());
        }
        self.drawn = end;
        if end == self.entries.len() {
            if let Some((_, more)) = self.more.take() {
                self.root.remove(&more);
            }
        } else if self.more.is_none() {
            let tag = next_tag();
            let more = button(
                &format!("Show {PAGE} more"),
                ButtonStyle::Secondary,
                false,
                tag,
            )?;
            let holder = row(Space::None, false, &[more])?;
            self.root.insert(&holder, None);
            self.more = Some((tag, holder));
        }
        Ok(())
    }
}

fn line(entry: &Entry, press: u32) -> Result<Node, String> {
    let picture = make(
        next_tag(),
        &Component::Image(Image {
            url: entry.picture.clone(),
            width: AVATAR,
            height: AVATAR,
        }),
    )?;
    let words = column(Space::None, Align::Start)?;
    words.insert(
        &hint(text(&entry.title, TextStyle::Body, None)?, &["bold"]),
        None,
    );
    words.insert(
        &hint(text(&entry.detail, TextStyle::Muted, None)?, &["text-sm"]),
        None,
    );
    let line = make(
        press,
        &Component::Row(Stack {
            gap: Space::Md,
            align: Align::Center,
            wrap: false,
        }),
    )?;
    line.insert(&hint(picture, &["round"]), None);
    line.insert(&words, None);
    Ok(hint(line, &["press"]))
}

pub fn close() {
    SHOWN.set(None);
}

pub fn event(tag: u32, event: &Event) -> bool {
    let opens = SHOWN.with_borrow_mut(|shown| {
        let shown = shown.as_mut()?;
        match event {
            Event::Dismissed if tag == shown.closed => Some(None),
            Event::Press if shown.more.as_ref().is_some_and(|(more, _)| *more == tag) => {
                if let Err(err) = shown.draw_more() {
                    write(Level::Warn, &format!("people: no more rows ({err})"));
                }
                None
            }
            Event::Press => shown.presses.get(&tag).cloned().map(Some),
            _ => None,
        }
    });
    let Some(opens) = opens else {
        return false;
    };
    close();
    if let Some(opens) = opens
        && let Err(err) = open_url(&opens)
    {
        write(
            Level::Warn,
            &format!("people: Discord did not open it ({})", err.name()),
        );
        toast("Discord could not open it");
    }
    true
}
