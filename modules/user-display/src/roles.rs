use std::cell::RefCell;
use std::collections::HashMap;

use crate::role_art::{Role, hex, icon_url};
use crate::sunbird::plugin::gateway::{Filter, Payload, Subscription, subscribe};
use crate::sunbird::plugin::json::Value as Json;
use crate::sunbird::plugin::log::{Level, write};
use crate::sunbird::plugin::settings::{Choice as Pick, Kind, Select, Spec, Value, get as setting};
use crate::sunbird::plugin::stores::{Cell, sql};
use crate::sunbird::plugin::tweaks::{Held, take};
use crate::sunbird::plugin::types::Icon;
use crate::sunbird::plugin::ui::{
    Action, Choice, Component, Image, MenuTarget, MessageAction, Mounted, Node, add_menu_action,
    copy, open_page, toast,
};
use crate::{Hook, Toggle, is_on};

const FORMAT: &str = "roleIconFileFormat";
const FULL_SIZE: u32 = 512;
const ROLES: &str = "SELECT (SELECT group_concat(json_extract(role.value, '$.id') || ',' || \
    coalesce(json_extract(role.value, '$.colors.primary_color'), \
    json_extract(role.value, '$.color'), 0) || ',' || \
    ifnull(json_extract(role.value, '$.icon'), ''), ';') \
    FROM json_each(CAST(guilds.v AS TEXT), '$.roles') role) FROM guilds";

const EVENTS: [(Hook, &str); 4] = [
    (Hook::Role, "GUILD_ROLE_CREATE"),
    (Hook::Role, "GUILD_ROLE_UPDATE"),
    (Hook::Role, "GUILD_ROLE_DELETE"),
    (Hook::Server, "GUILD_CREATE"),
];

#[expect(dead_code, reason = "the rows and hooks go when this does")]
pub struct Menu {
    places: Vec<Held>,
    rows: Vec<Action>,
    events: Vec<Subscription>,
}

thread_local! {
    static ROLES_KNOWN: RefCell<HashMap<u64, Role>> = RefCell::default();
    static PAGE: RefCell<Option<Mounted>> = const { RefCell::new(None) };
}

pub fn settings() -> Vec<Spec> {
    let options = ["png", "webp", "jpg"]
        .map(|format| Pick {
            value: format.to_owned(),
            label: format.to_uppercase(),
        })
        .to_vec();
    vec![Spec {
        key: FORMAT.to_owned(),
        title: "Role icon format".to_owned(),
        description: Some("For View Role Icon".to_owned()),
        kind: Kind::Select(Select {
            options,
            default: "png".to_owned(),
        }),
    }]
}

pub fn enable() -> Result<Menu, String> {
    let mut places = Vec::new();
    let mut rows = Vec::new();
    for (hook, label, icon, priority) in [
        (Hook::CopyColor, "Copy Role Color", "PaintPalette", -1),
        (Hook::ViewIcon, "View Role Icon", "Image", 0),
        (Hook::ViewMembers, "View Role Members", "Group", 0),
    ] {
        let tag: u32 = hook.into();
        places.push(
            take(&format!("role-action-{tag}"))
                .map_err(|err| format!("the menus on a role were not found ({})", err.name()))?,
        );
        let row = MessageAction {
            row: Choice {
                label: label.to_owned(),
                icon: Some(Icon::Mana(icon.to_owned())),
                danger: false,
            },
            priority,
            conditional: true,
            children: Vec::new(),
        };
        rows.push(
            add_menu_action(tag, MenuTarget::User, &row)
                .map_err(|err| format!("{label} could not be added ({})", err.name()))?,
        );
    }
    let all = Filter {
        channel: None,
        guild: None,
        author: None,
    };
    let events = EVENTS
        .into_iter()
        .filter_map(|(hook, event)| {
            subscribe(hook.into(), event, all)
                .inspect_err(|err| {
                    write(
                        Level::Warn,
                        &format!("role menu: {event} is not tracked: {err:?}"),
                    );
                })
                .ok()
        })
        .collect();
    Ok(Menu {
        places,
        rows,
        events,
    })
}

pub async fn load() {
    if !is_on(Toggle::BetterRoleContext) {
        ROLES_KNOWN.take();
        return;
    }
    match sql(ROLES.to_owned(), Vec::new()).await {
        Ok(rows) => {
            let known = rows
                .rows
                .iter()
                .filter_map(|row| match row.first()? {
                    Cell::Text(roles) => Some(roles.as_str()),
                    _ => None,
                })
                .flat_map(|roles| roles.split(';'))
                .filter_map(stored)
                .collect::<HashMap<_, _>>();
            ROLES_KNOWN.with_borrow_mut(|roles| roles.extend(known));
        }
        Err(err) => write(Level::Warn, &format!("role menu: reading roles: {err}")),
    }
}

fn stored(text: &str) -> Option<(u64, Role)> {
    let mut parts = text.splitn(3, ',');
    let id = parts.next()?.parse().ok()?;
    let color = parts
        .next()?
        .parse::<u32>()
        .ok()
        .filter(|&color| color != 0);
    let icon = parts.next().filter(|icon| !icon.is_empty());
    let role = Role {
        color,
        icon: icon.map(str::to_owned),
    };
    (!role.is_plain()).then_some((id, role))
}

fn keep(json: &Json) {
    let Some(id) = json.get("id").and_then(|id| id.unsigned()) else {
        return;
    };
    let color = json
        .get("colors")
        .and_then(|colors| colors.get("primary_color"))
        .or_else(|| json.get("color"))
        .and_then(|color| color.unsigned())
        .and_then(|color| u32::try_from(color).ok())
        .filter(|&color| color != 0);
    let icon = json
        .get("icon")
        .and_then(|icon| icon.text())
        .filter(|icon| !icon.is_empty());
    let role = Role { color, icon };
    ROLES_KNOWN.with_borrow_mut(|roles| {
        if role.is_plain() {
            roles.remove(&id);
        } else {
            roles.insert(id, role);
        }
    });
}

pub fn event(tag: Hook, payload: &Payload) {
    let json = payload.json();
    if tag == Hook::Server {
        for role in json.get("roles").map_or_default(|roles| roles.items()) {
            keep(&role);
        }
    } else if let Some(role) = json.get("role") {
        keep(&role);
    } else if let Some(id) = json.get("role_id").and_then(|id| id.unsigned()) {
        ROLES_KNOWN.with_borrow_mut(|roles| roles.remove(&id));
    }
}

fn known<T>(role: u64, read: impl Fn(&Role) -> Option<T>) -> Option<T> {
    ROLES_KNOWN.with_borrow(|roles| roles.get(&role).and_then(read))
}

pub fn shows(tag: Hook, role: u64) -> bool {
    match tag {
        Hook::CopyColor => known(role, |role| role.color).is_some(),
        Hook::ViewIcon => known(role, |role| role.icon.clone()).is_some(),
        Hook::ViewMembers => true,
        _ => false,
    }
}

pub fn press(tag: Hook, role: u64) {
    match tag {
        Hook::CopyColor => {
            if let Some(color) = known(role, |role| role.color) {
                copy(&hex(color));
                toast("Role color copied");
            }
        }
        Hook::ViewIcon => {
            if let Some(icon) = known(role, |role| role.icon.clone()) {
                view(role, &icon);
            }
        }
        _ => {}
    }
}

fn view(role: u64, icon: &str) {
    let format = match setting(FORMAT) {
        Value::Text(format) => format,
        _ => String::new(),
    };
    let image = Component::Image(Image {
        url: icon_url(role, icon, &format),
        width: FULL_SIZE,
        height: FULL_SIZE,
    });
    let page =
        Node::create(Hook::Page.into(), &image).and_then(|root| open_page("Role Icon", &root));
    match page {
        Ok(page) => PAGE.set(Some(page)),
        Err(err) => write(
            Level::Warn,
            &format!("role menu: the icon did not open: {}", err.name()),
        ),
    }
}

pub fn close() {
    PAGE.take();
}
