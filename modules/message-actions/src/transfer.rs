use std::cell::{Cell, RefCell};

use plumecord_sdk::Unavailable;

use crate::files::{
    Contact, NOT_TEXT, TEXT_CAP, TOO_LARGE, contact_list, is_discords, is_text, text_of,
};
use crate::sunbird::plugin::entities::Message;
use crate::sunbird::plugin::host::sleep;
use crate::sunbird::plugin::http::{FetchError, Method, Request, fetch};
use crate::sunbird::plugin::log::Level;
use crate::sunbird::plugin::settings::{Kind, Spec, SwitchSpec, Value, get as setting};
use crate::sunbird::plugin::tweaks::{Held as Switch, take};
use crate::sunbird::plugin::types::Icon;
use crate::sunbird::plugin::ui::{Action, Choice, MessageAction, add_message_action, copy, toast};
use crate::{Hook, Toggle, in_hover_bar, is_on, items, relationships, say_once};

const EVERY_TYPE: &str = "downloadAllFileTypes";
const SHOW_FOLDER: &str = "openFileAfterExport";
pub const COPY_FRIENDS: &str = "copyFriendsList";
const LIMIT_HEADER: &str = "plumecord-limit";
const NO_MENU: &str = "the message menu was not found in this Discord build";
const NO_DIALOG: &str = "Plumecord can't ask where to save a file on this system";
const NOT_DOWNLOADED: &str = "This file could not be downloaded";
const NO_FRIENDS: &str = "Discord has no friends list on this PC right now";

const DONE_MS: u32 = 2_000;

pub struct CopyButton {
    _copy: Action,
    _placed: Option<Switch>,
    _too_large: Option<(Action, Switch)>,
}

struct TextFile {
    id: Option<u64>,
    url: String,
    too_large: bool,
}

thread_local! {
    static EVERY: RefCell<Option<Switch>> = const { RefCell::new(None) };
    static SHOWN: RefCell<Option<Switch>> = const { RefCell::new(None) };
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
            key: SHOW_FOLDER.to_owned(),
            title: "Open the folder".to_owned(),
            description: Some("After an export, with the new file selected".to_owned()),
            kind: Kind::Switch(SwitchSpec {
                default: true,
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
    saving(Hook::Export, &row("Export Message", Some("Paper")), "message")
}

pub fn download_row() -> Result<(Action, Switch, Option<Switch>), Unavailable> {
    let row = row("Download all attachments", Some("CloudDownload"));
    let (action, switch) = saving(Hook::Download, &row, "media")?;
    Ok((action, switch, in_hover_bar(Hook::Download)))
}

pub fn copy_button() -> Result<CopyButton, Unavailable> {
    let row = self::row("Copy File Contents", Some("Copy"));
    let action = add_message_action(Hook::CopyFile.into(), &row).map_err(|_| {
        Unavailable::from(
            "neither the file attachments nor the message menu was found in this Discord build",
        )
    })?;
    let placed = in_preview(Hook::CopyFile);
    if placed.is_none() {
        say_once(
            Level::Warn,
            "copy file: no button in text previews, it is in the menu",
        );
    }
    let too_large = placed.as_ref().and_then(|_| {
        let sign = self::row("File too large to copy", Some("Deny"));
        let sign = add_message_action(Hook::CopyTooLarge.into(), &sign).ok()?;
        Some((sign, in_preview(Hook::CopyTooLarge)?))
    });
    Ok(CopyButton {
        _copy: action,
        _placed: placed,
        _too_large: too_large,
    })
}

fn in_preview(hook: Hook) -> Option<Switch> {
    take(&format!("attachment-action-{}", u32::from(hook))).ok()
}

pub fn sync() {
    let shown =
        is_on(Toggle::ExportMessages) && !matches!(setting(SHOW_FOLDER), Value::Switch(false));
    SHOWN.with_borrow_mut(|held| {
        if !shown {
            *held = None;
        } else if held.is_none() {
            *held = take(&format!("save-message-shown-{}", u32::from(Hook::Export))).ok();
        }
    });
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

fn text_file(message: &Message) -> Option<TextFile> {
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
            is_text(&file.filename()?, file.content_type().as_deref()).then(|| TextFile {
                id: file.id(),
                url,
                too_large: size > TEXT_CAP as u64,
            })
        })
}

pub fn has_text_file(message: &Message, too_large: bool) -> bool {
    text_file(message).is_some_and(|file| file.too_large == too_large)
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
    let Some(TextFile { id, url, .. }) = text_file(message) else {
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
            toast("Copied to clipboard!");
            say_once(Level::Info, "copy file: copied a file, told once");
            let done = id.and_then(|id| {
                take(&format!(
                    "attachment-done-{}-{id}",
                    u32::from(Hook::CopyFile)
                ))
                .ok()
            });
            if done.is_some() {
                sleep(DONE_MS).await;
            }
        }
        Err(why) => {
            say_once(Level::Info, "copy file: refused a file, told once");
            toast(why);
        }
    }
}

pub async fn copy_friends() {
    if !is_on(Toggle::ExportMessages) {
        toast("Turn on Export messages first");
        return;
    }
    let known = relationships::stored().await.unwrap_or_default();
    let listed = known.iter().filter(|one| (1..=4).contains(&one.kind));
    let contacts = listed
        .clone()
        .filter_map(|one| {
            Some(Contact {
                kind: one.kind,
                username: one.username.clone()?,
                discriminator: one.discriminator.clone(),
            })
        })
        .collect::<Vec<_>>();
    if contacts.is_empty() {
        toast(NO_FRIENDS);
        return;
    }
    copy(&contact_list(&contacts));
    match listed.count() - contacts.len() {
        0 => toast("Contacts copied to clipboard"),
        unknown => toast(&format!(
            "Contacts copied to clipboard, {unknown} without a known name left out"
        )),
    }
}
