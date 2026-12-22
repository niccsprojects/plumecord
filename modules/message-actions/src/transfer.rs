use std::cell::{Cell, RefCell};

use plumecord_sdk::Unavailable;

use crate::files::{
    Contact, NOT_TEXT, TEXT_CAP, TOO_LARGE, contact_list, is_discords, is_text, text_of,
};
use crate::sunbird::plugin::entities::Message;
use crate::sunbird::plugin::http::{FetchError, Method, Request, fetch};
use crate::sunbird::plugin::log::Level;
use crate::sunbird::plugin::settings::{Kind, Spec, SwitchSpec, Value, get as setting};
use crate::sunbird::plugin::stores::{Cell as Field, sql};
use crate::sunbird::plugin::tweaks::{Held as Switch, take};
use crate::sunbird::plugin::types::Icon;
use crate::sunbird::plugin::ui::{Action, Choice, MessageAction, add_message_action, copy, toast};
use crate::{Hook, Toggle, is_on, items, say_once};

const EVERY_TYPE: &str = "downloadAllFileTypes";
pub const COPY_FRIENDS: &str = "copyFriendsList";
const LIMIT_HEADER: &str = "plumecord-limit";
const NO_MENU: &str = "the message menu was not found in this Discord build";
const NO_DIALOG: &str = "Plumecord can't ask where to save a file on this system";
const NOT_DOWNLOADED: &str = "This file could not be downloaded";
const NO_FRIENDS: &str = "Discord has no friends list on this PC right now";
const FRIENDS: &str = "SELECT \
    json_extract(CAST(r.v AS TEXT), '$.type'), \
    json_extract(CAST(u.v AS TEXT), '$.username'), \
    json_extract(CAST(u.v AS TEXT), '$.discriminator') \
    FROM relationships r LEFT JOIN users u ON u.k = r.k \
    WHERE json_extract(CAST(r.v AS TEXT), '$.type') BETWEEN 1 AND 4 ORDER BY r.k";

thread_local! {
    static EVERY: RefCell<Option<Switch>> = const { RefCell::new(None) };
    static LOADING: Cell<bool> = const { Cell::new(false) };
}

pub fn settings() -> Vec<Spec> {
    vec![
        Spec {
            key: EVERY_TYPE.to_owned(),
            title: "Every file type".to_owned(),
            description: Some(
                "Other files too, only if you trust the people you talk to".to_owned(),
            ),
            kind: Kind::Switch(SwitchSpec {
                default: false,
                holds: None,
            }),
        },
        Spec {
            key: COPY_FRIENDS.to_owned(),
            title: "Copy friends list".to_owned(),
            description: Some("Names of your friends, requests and blocked people".to_owned()),
            kind: Kind::Button(None),
        },
    ]
}

fn row(label: &str, icon: Option<&str>) -> MessageAction {
    MessageAction {
        row: Choice {
            label: label.to_owned(),
            icon: icon.map(|name| Icon::Mana(name.to_owned())),
            danger: false,
        },
        priority: 0,
        conditional: true,
        children: Vec::new(),
    }
}

fn saving(hook: Hook, row: &MessageAction, what: &str) -> Result<(Action, Switch), Unavailable> {
    let action = add_message_action(hook.into(), row).map_err(|_| Unavailable::from(NO_MENU))?;
    let switch = take(&format!("save-{what}-{}", u32::from(hook)))
        .map_err(|_| Unavailable::from(NO_DIALOG))?;
    Ok((action, switch))
}

pub fn export_row() -> Result<(Action, Switch), Unavailable> {
    saving(Hook::Export, &row("Export message", None), "message")
}

pub fn download_row() -> Result<(Action, Switch), Unavailable> {
    let row = row("Download all attachments", Some("Download"));
    saving(Hook::Download, &row, "media")
}

pub fn copy_button() -> Result<(Action, Option<Switch>), Unavailable> {
    let row = row("Copy contents", Some("Copy"));
    let action = add_message_action(Hook::CopyFile.into(), &row).map_err(|_| {
        Unavailable::from(
            "neither the file attachments nor the message menu was found in this Discord build",
        )
    })?;
    let beside = take(&format!("attachment-action-{}", u32::from(Hook::CopyFile))).ok();
    if beside.is_none() {
        say_once(
            Level::Warn,
            "copy file: no button beside files, it is in the menu",
        );
    }
    Ok((action, beside))
}

pub fn sync() {
    let every =
        is_on(Toggle::DownloadAllAttachments) && matches!(setting(EVERY_TYPE), Value::Switch(true));
    EVERY.with_borrow_mut(|held| {
        if !every {
            *held = None;
        } else if held.is_none() {
            *held = take(&format!("save-files-{}", u32::from(Hook::Download))).ok();
        }
    });
}

fn text_file(message: &Message) -> Option<String> {
    let sizes = items(&message.json(), "attachments");
    message
        .attachments()
        .iter()
        .enumerate()
        .find_map(|(at, file)| {
            let url = file.url().filter(|url| is_discords(url))?;
            let size = sizes
                .get(at)
                .and_then(|file| file.get("size")?.unsigned())
                .unwrap_or(0);
            (size <= TEXT_CAP as u64 && is_text(&file.filename()?, file.content_type().as_deref()))
                .then_some(url)
        })
}

pub fn has_text_file(message: &Message) -> bool {
    text_file(message).is_some()
}

async fn download(url: String) -> Result<String, &'static str> {
    let response = fetch(Request {
        method: Method::Get,
        url,
        headers: vec![(LIMIT_HEADER.to_owned(), (TEXT_CAP + 1).to_string())],
        body: None,
    })
    .await
    .map_err(|err| match err {
        FetchError::TooLarge => TOO_LARGE,
        _ => NOT_DOWNLOADED,
    })?;
    if response.status != 200 {
        return Err(NOT_DOWNLOADED);
    }
    text_of(response.body)
}

pub async fn copy_text_file(message: &Message) {
    let Some(url) = text_file(message) else {
        toast(NOT_TEXT);
        return;
    };
    if LOADING.replace(true) {
        toast("Another file is still loading");
        return;
    }
    let text = download(url).await;
    LOADING.set(false);
    match text {
        Ok(text) => {
            copy(&text);
            toast("Copied");
            say_once(Level::Info, "copy file: copied a file, told once");
        }
        Err(why) => {
            say_once(Level::Info, "copy file: refused a file, told once");
            toast(why);
        }
    }
}

fn contact(row: &[Field]) -> Option<Contact> {
    let text = |at: usize| match row.get(at) {
        Some(Field::Text(text)) => Some(text.clone()),
        _ => None,
    };
    let Some(Field::Integer(kind)) = row.first() else {
        return None;
    };
    Some(Contact {
        kind: u64::try_from(*kind).ok()?,
        username: text(1)?,
        discriminator: text(2),
    })
}

pub async fn copy_friends() {
    if !is_on(Toggle::ExportMessages) {
        toast("Turn on Export messages first");
        return;
    }
    let rows = sql(FRIENDS.to_owned(), Vec::new())
        .await
        .map_or_default(|found| found.rows);
    let contacts = rows
        .iter()
        .filter_map(|row| contact(row))
        .collect::<Vec<_>>();
    if contacts.is_empty() {
        toast(NO_FRIENDS);
        return;
    }
    copy(&contact_list(&contacts));
    match rows.len() - contacts.len() {
        0 => toast("Copied"),
        unknown => toast(&format!("Copied, {unknown} without a known name left out")),
    }
}
