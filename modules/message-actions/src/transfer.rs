use std::cell::{Cell, RefCell};

use plumecord_sdk::{Unavailable, is_discords};

use crate::files::{Contact, NOT_TEXT, TEXT_CAP, TOO_LARGE, contact_list, is_text, text_of};
use crate::host::{hold, say_once};
use crate::json::items;
use crate::sunbird::plugin::entities::Message;
use crate::sunbird::plugin::host::sleep;
use crate::sunbird::plugin::http::{FetchError, Method, Request, fetch};
use crate::sunbird::plugin::log::Level;
use crate::sunbird::plugin::settings::{Spec, Value, get as setting};
use crate::sunbird::plugin::tweaks::{Held as Switch, take};
use crate::sunbird::plugin::ui::{Action, copy, toast};
use crate::{Hook, Toggle, fields, in_hover_bar, is_on, message_row, relationships};

const EVERY_TYPE: &str = "downloadAllFileTypes";
const SHOW_FOLDER: &str = "openFileAfterExport";
pub const COPY_FRIENDS: &str = "copyFriendsList";
const LIMIT_HEADER: &str = "plumecord-limit";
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
        fields::switch(
            EVERY_TYPE,
            "Every file type",
            "Only turn this on if you trust the people you talk to",
            false,
        ),
        fields::switch(
            SHOW_FOLDER,
            "Open the folder",
            "After an export, with the new file selected",
            true,
        ),
        fields::button(
            COPY_FRIENDS,
            "Copy friends list",
            "Names of your friends, requests and blocked people",
        ),
    ]
}

fn saving(
    hook: Hook,
    label: &str,
    icon: &str,
    what: &str,
) -> Result<(Action, Switch), Unavailable> {
    let action = message_row(hook, label, icon)?;
    let switch = take(&format!("save-{what}-{}", u32::from(hook)))
        .map_err(|_| Unavailable::from(NO_DIALOG))?;
    Ok((action, switch))
}

pub fn export_row() -> Result<(Action, Switch), Unavailable> {
    saving(Hook::Export, "Export Message", "Paper", "message")
}

pub fn download_row() -> Result<(Action, Switch, Option<Switch>), Unavailable> {
    let (action, switch) = saving(
        Hook::Download,
        "Download all attachments",
        "CloudDownload",
        "media",
    )?;
    Ok((action, switch, in_hover_bar(Hook::Download)))
}

pub fn copy_button() -> Result<CopyButton, Unavailable> {
    let action = message_row(Hook::CopyFile, "Copy File Contents", "Copy").map_err(|_| {
        Unavailable::from(
            "neither the file attachments nor the message menu was found in this Discord version",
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
        let sign = message_row(Hook::CopyTooLarge, "File too large to copy", "Deny").ok()?;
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
    let tweak = format!("save-message-shown-{}", u32::from(Hook::Export));
    SHOWN.with_borrow_mut(|held| hold(held, shown, &tweak));
    let every = is_on(Toggle::DownloadAllAttachments) && fields::is_on(EVERY_TYPE);
    let tweak = format!("save-files-{}", u32::from(Hook::Download));
    EVERY.with_borrow_mut(|held| hold(held, every, &tweak));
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
        0 => toast("Friends list copied"),
        unknown => toast(&format!(
            "Friends list copied, {unknown} without a known name left out"
        )),
    }
}
