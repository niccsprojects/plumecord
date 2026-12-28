use std::cell::RefCell;
use std::collections::HashMap;

use plumecord_sdk::{default_avatar, written_at};
use sunbird_sdk::Slot;

use crate::exports::sunbird::plugin::ui_handler::Event as UiEvent;
use crate::keywords::{self, BUTTON, Match};
use crate::nodes::{button, column, create, hint, root, row, text};
use crate::sunbird::plugin::host::{current_user, now};
use crate::sunbird::plugin::log::{Level, write};
use crate::sunbird::plugin::stores::{Cell as Field, sql};
use crate::sunbird::plugin::types::Icon;
use crate::sunbird::plugin::ui::{
    Align, Badge, ButtonStyle, Choice, Component, Image, Mounted, Node, Scroll, Space, TextStyle,
    choose, mount, open_page, open_url, toast,
};
use crate::{Hook, Toggle, fields, host, parts, times};

const TITLE: &str = "Keyword matches";
const HEIGHT: u32 = 480;
const AVATAR: u32 = 40;
const JUMP: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M3 10.7h12.6l-4.4-4.4L13 4.5l7.5 7.5-7.5 7.5-1.8-1.8 4.4-4.4H3z"/></svg>"#;
const PLACES: &str = "SELECT substr(c.k, 22), json_extract(CAST(c.v AS TEXT), '$.name'), \
    json_extract(CAST(g.v AS TEXT), '$.properties.name') \
    FROM channels c LEFT JOIN guilds g ON g.k = substr(c.k, 1, 20) \
    WHERE substr(c.k, 22) IN (SELECT printf('%020d', value) FROM json_each(?))";

struct Window {
    _page: Mounted,
    root: Node,
    body: Option<Node>,
    shown: Vec<Match>,
}

thread_local! {
    static WINDOW: RefCell<Option<Window>> = const { RefCell::new(None) };
    static SHORTCUT: RefCell<Option<Mounted>> = const { RefCell::new(None) };
}

pub fn show_button() {
    let node = (fields::is_on(BUTTON) && host::wanted(Toggle::KeywordNotify))
        .then(|| {
            button(
                TITLE,
                Some(Icon::Mana("ChatNotification".to_owned())),
                ButtonStyle::Icon,
                Hook::OpenMatches,
            )
        })
        .flatten();
    SHORTCUT.set(node.and_then(|node| {
        mount(Slot::HeaderActions.name(), &node)
            .inspect_err(|err| write(Level::Info, &format!("no header button ({err:?})")))
            .ok()
    }));
}

pub fn hide_button() {
    SHORTCUT.set(None);
    WINDOW.set(None);
}

pub async fn open() {
    WINDOW.set(None);
    let window = root(Hook::Matches).and_then(|root| {
        Some(Window {
            _page: open_page(TITLE, &root).ok()?,
            root,
            body: None,
            shown: Vec::new(),
        })
    });
    if window.is_none() {
        toast("Couldn't open the matches");
        return;
    }
    WINDOW.set(window);
    refresh().await;
}

pub async fn refresh() {
    if WINDOW.with_borrow(Option::is_none) {
        return;
    }
    let Some(account) = current_user() else {
        WINDOW.set(None);
        return;
    };
    let shown = keywords::kept(account);
    let places = places(&shown).await;
    if current_user() != Some(account) {
        return;
    }
    let Some(body) = draw(&shown, &places) else {
        return;
    };
    WINDOW.with_borrow_mut(|window| {
        let Some(window) = window else {
            return;
        };
        window.root.insert(&body, None);
        if let Some(old) = window.body.replace(body) {
            window.root.remove(&old);
        }
        window.shown = shown;
    });
}

async fn places(shown: &[Match]) -> HashMap<u64, String> {
    let mut channels = shown.iter().map(|found| found.channel).collect::<Vec<_>>();
    channels.sort_unstable();
    channels.dedup();
    let channels = channels.iter().map(u64::to_string).collect::<Vec<_>>();
    let asked = vec![format!("[{}]", channels.join(","))];
    let Ok(found) = sql(PLACES.to_owned(), asked).await else {
        return HashMap::new();
    };
    let text = |field: Option<&Field>| match field {
        Some(Field::Text(text)) if !text.is_empty() => Some(text.clone()),
        _ => None,
    };
    found
        .rows
        .iter()
        .filter_map(|row| {
            let channel = text(row.first())?.parse().ok()?;
            let place = match (text(row.get(1)), text(row.get(2))) {
                (Some(name), Some(server)) => format!("#{name} in {server}"),
                (Some(name), None) => name,
                (None, server) => server?,
            };
            Some((channel, place))
        })
        .collect()
}

fn avatar(found: &Match) -> String {
    let hash = found.avatar.as_deref().filter(|hash| {
        hash.bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
    });
    let id = found.author;
    hash.map_or_else(
        || default_avatar(id),
        |hash| format!("https://cdn.discordapp.com/avatars/{id}/{hash}.png?size=80"),
    )
}

fn word(found: &Match) -> Option<Node> {
    let badge = Badge {
        text: found.word.clone(),
        color: None,
    };
    Node::create_badge(Hook::Window.into(), &badge)
        .ok()
        .or_else(|| {
            text(
                &format!("\"{}\"", found.word),
                TextStyle::Label,
                None,
                &["bold"],
            )
        })
}

fn draw_match(index: u32, found: &Match, places: &HashMap<u64, String>) -> Option<Node> {
    let line = hint(
        create(
            Hook::Window,
            &Component::Row(parts::stack(Space::Lg, Align::Start)),
        )?,
        &["message"],
    );
    if let Some(picture) = create(
        Hook::Window,
        &Component::Image(Image {
            url: avatar(found),
            width: AVATAR,
            height: AVATAR,
        }),
    ) {
        line.insert(&hint(picture, &["round"]), None);
    }
    let words = column(Space::None, Align::Start)?;
    let head = row(Space::Sm, true)?;
    head.insert(
        &text(&found.name, TextStyle::Body, None, &["message-name"])?,
        None,
    );
    let place = places.get(&found.channel).cloned().unwrap_or_else(|| {
        if found.server.is_some() {
            "a server"
        } else {
            "direct message"
        }
        .to_owned()
    });
    let at = times::shown_ms(written_at(found.id), times::TimeStyle::Clock);
    head.insert(
        &text(
            &format!("{at}, {place}"),
            TextStyle::Label,
            None,
            &["message-time"],
        )?,
        None,
    );
    head.insert(&word(found)?, None);
    words.insert(&head, None);
    let said = if found.said.trim().is_empty() {
        "No text"
    } else {
        &found.said
    };
    words.insert(&text(said, TextStyle::Body, None, &["message-body"])?, None);
    line.insert(&words, None);
    let actions = row(Space::None, false)?;
    let jump = button(
        "Jump to message",
        Some(Icon::Svg(JUMP.to_owned())),
        ButtonStyle::Secondary,
        Hook::Jump(index),
    )?;
    actions.insert(&hint(jump, &["icon"]), None);
    let forget = button(
        "Remove from the list",
        Some(Icon::Mana("Trash".to_owned())),
        ButtonStyle::Danger,
        Hook::Forget(index),
    )?;
    actions.insert(&hint(forget, &["icon", "danger"]), None);
    line.insert(&hint(actions, &["hover"]), None);
    Some(line)
}

fn day(at: u64) -> String {
    const DAY_MS: u64 = 86_400_000;
    let date = |at| times::shown_ms(at, times::TimeStyle::Date);
    let (shown, now) = (date(at), now());
    if shown == date(now) {
        "Today".to_owned()
    } else if shown == date(now.saturating_sub(DAY_MS)) {
        "Yesterday".to_owned()
    } else {
        shown
    }
}

fn draw(shown: &[Match], places: &HashMap<u64, String>) -> Option<Node> {
    let body = column(Space::Md, Align::Stretch)?;
    if shown.is_empty() {
        body.insert(
            &text(
                "No matches yet",
                TextStyle::Muted,
                None,
                &["text-sm", "center"],
            )?,
            None,
        );
    } else {
        let list = create(
            Hook::Window,
            &Component::Scroll(Scroll {
                max_height: Some(HEIGHT),
                columns: 1,
            }),
        )?;
        let mut before = String::new();
        for (index, found) in (0..).zip(shown) {
            let day = day(written_at(found.id));
            if day != before {
                list.insert(
                    &text(&day, TextStyle::Muted, None, &["text-sm", "bold"])?,
                    None,
                );
                before = day;
            }
            list.insert(&draw_match(index, found, places)?, None);
        }
        body.insert(&hint(list, &["list"]), None);
    }
    let foot = row(Space::Md, false)?;
    foot.insert(
        &button("Keywords", None, ButtonStyle::Secondary, Hook::OpenEditor)?,
        None,
    );
    if !shown.is_empty() {
        foot.insert(
            &button("Clear all", None, ButtonStyle::Danger, Hook::ClearMatches)?,
            None,
        );
    }
    body.insert(&foot, None);
    Some(body)
}

fn at(index: u32) -> Option<Match> {
    let index = usize::try_from(index).ok()?;
    WINDOW.with_borrow(|window| window.as_ref()?.shown.get(index).cloned())
}

async fn clear() {
    let rows = [("Clear", true), ("Cancel", false)]
        .map(|(label, danger)| Choice {
            label: label.to_owned(),
            icon: None,
            danger,
        })
        .to_vec();
    let picked = choose(
        Some("Clear all matches".to_owned()),
        Some("The list starts over. The messages themselves stay.".to_owned()),
        rows,
    )
    .await;
    if picked == Some(0)
        && let Some(account) = current_user()
    {
        keywords::drop_matches(account, |_| true);
        refresh().await;
    }
}

pub async fn event(tag: Hook, event: UiEvent) {
    match (tag, event) {
        (Hook::OpenMatches, UiEvent::Press) => open().await,
        (Hook::Matches, UiEvent::Dismissed) => WINDOW.set(None),
        (Hook::ClearMatches, UiEvent::Press) => clear().await,
        (Hook::Jump(index), UiEvent::Press) => {
            if let Some(found) = at(index) {
                let server = found
                    .server
                    .map_or_else(|| "@me".to_owned(), |server| server.to_string());
                let link = format!(
                    "https://discord.com/channels/{server}/{}/{}",
                    found.channel, found.id
                );
                if open_url(&link).is_ok() {
                    WINDOW.set(None);
                } else {
                    toast("Discord didn't open it");
                }
            }
        }
        (Hook::Forget(index), UiEvent::Press) => {
            if let Some((found, account)) = at(index).zip(current_user()) {
                keywords::drop_matches(account, |known| known.id == found.id);
                refresh().await;
            }
        }
        _ => {}
    }
}
