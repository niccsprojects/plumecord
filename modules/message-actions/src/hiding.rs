use std::cell::{Cell, RefCell};

use plumecord_sdk::AccountScope;

use crate::local::{Hidden, MAX_HIDDEN, Spot};
use crate::sunbird::plugin::discord::{Interceptor, Request, get as ask};
use crate::sunbird::plugin::entities::{Body, Message};
use crate::sunbird::plugin::gateway::{Payload, Subscription};
use crate::sunbird::plugin::host::{current_user, sleep};
use crate::sunbird::plugin::json::Value as Json;
use crate::sunbird::plugin::log::{Level, write};
use crate::sunbird::plugin::rewrite::enqueue;
use crate::sunbird::plugin::settings::{Kind, Spec, SwitchSpec, Value, get};
use crate::sunbird::plugin::storage;
use crate::sunbird::plugin::tweaks::{Held as Switch, take};
use crate::sunbird::plugin::types::Icon;
use crate::sunbird::plugin::ui::{
    Action, Decorator, Piece, Rendered, current_place, decorate, toast,
};
use crate::{
    Hook, ToJson, Toggle, dms, drawn_row, history, host, in_hover_bar, is_on, items, message_row,
    say_once, watch,
};
use sunbird_sdk::{Decoration, Event};

pub const SHOW_HIDDEN: &str = "showHidden";
pub const NO_BUTTON: &str = "hidePopoverButton";
pub const KEEP: &str = "keepHidden";
const MAX_MEDIA: usize = 500;
const MAX_COPIES: usize = 200;
const SETTLE_MS: [u32; 2] = [100, 500];
const DELETED_MS: [u32; 2] = [500, 2_000];
const SILENT: u64 = 1 << 12;
const SNAPSHOTS: &str = "message_snapshots";
const MEDIA: [&str; 4] = ["attachments", "embeds", "sticker_items", "components"];
const HIDE_MEDIA_ICON: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M2.3 3.7l1.4-1.4 18 18-1.4 1.4zM7.8 3H19a2 2 0 0 1 2 2v11.2zM3 7.8L10.4 15.2 9.3 14.1a1 1 0 0 0-1.5.1l-2.6 3.4a.9.9 0 0 0 .7 1.4h8.3l2 2H5a2 2 0 0 1-2-2z"/></svg>"#;
const LOOK_MS: u32 = 2_000;
const PAUSE_MS: u32 = 1_000;
const BUSY_MS: u32 = 30_000;
const NO_ACCOUNT: &str = "Couldn't tell which account is signed in";
const NO_EVENTS: &str = "this Discord version does not hand out messages, so nothing can be hidden";

pub struct Hooks {
    _events: Vec<Subscription>,
    _history: Interceptor,
    _rows: Vec<Action>,
    _place: Option<Switch>,
    _bar: Vec<Switch>,
    note: Option<Decorator>,
    _dms: Option<dms::Hooks>,
}

struct Lists {
    read: bool,
    messages: Hidden,
    media: Hidden,
}

impl Default for Lists {
    fn default() -> Self {
        Self {
            read: false,
            messages: Hidden::new(MAX_HIDDEN),
            media: Hidden::new(MAX_MEDIA),
        }
    }
}

struct Copy {
    spot: Spot,
    text: String,
}

thread_local! {
    static LISTS: RefCell<AccountScope<Lists>> = const { RefCell::new(AccountScope::new()) };
    static COPIES: RefCell<Vec<Copy>> = const { RefCell::new(Vec::new()) };
    static BUTTON: RefCell<Option<(Action, Switch)>> = const { RefCell::new(None) };
    static RETURNING: RefCell<Vec<Spot>> = const { RefCell::new(Vec::new()) };
    static LOOKING: Cell<bool> = const { Cell::new(false) };
    static STARTED: Cell<bool> = const { Cell::new(false) };
}

fn messages_key(user: u64) -> String {
    format!("hiddenMessages:{user}")
}

fn media_key(user: u64) -> String {
    format!("hiddenMedia:{user}")
}

fn kept_key(user: u64, id: u64) -> String {
    format!("keptMedia:{user}:{id}")
}

fn lists<R>(work: impl FnOnce(u64, &mut Lists) -> R) -> Option<R> {
    LISTS.with_borrow_mut(|scope| {
        scope
            .with_front(host::account(), |user, lists| {
                if !lists.read {
                    lists.read = true;
                    let saved = |key: String| {
                        storage::get(&key)
                            .and_then(|text| Json::parse(&text)?.text())
                            .unwrap_or_default()
                    };
                    if keeps() {
                        lists.messages = Hidden::load(MAX_HIDDEN, &saved(messages_key(user)));
                    } else {
                        storage::delete(&messages_key(user));
                    }
                    lists.media = Hidden::load(MAX_MEDIA, &saved(media_key(user)));
                }
                work(user, lists)
            })
            .ok()
    })
}

fn save(key: &str, hidden: &Hidden) {
    if storage::set(key, &hidden.save().to_json()).is_err() {
        write(
            Level::Warn,
            "hide: the list of hidden messages was not saved",
        );
    }
}

pub fn keeps() -> bool {
    matches!(get(KEEP), Value::Switch(true))
}

fn save_messages(user: u64, hidden: &Hidden) {
    if keeps() {
        save(&messages_key(user), hidden);
    } else {
        storage::delete(&messages_key(user));
    }
}

pub fn keep_changed() {
    lists(|user, lists| save_messages(user, &lists.messages));
    dms::save();
}

pub fn hides_message(id: u64) -> bool {
    is_on(Toggle::HideMessages) && lists(|_, lists| lists.messages.contains(id)) == Some(true)
}

pub fn hides_media(id: u64) -> bool {
    is_on(Toggle::HideMedia) && lists(|_, lists| lists.media.contains(id)) == Some(true)
}

pub fn spot(message: &Message) -> Option<Spot> {
    let (id, channel) = (message.id()?, message.channel()?);
    let place = current_place();
    Some(Spot {
        id,
        channel,
        guild: message
            .guild()
            .or_else(|| place.guild.filter(|_| place.channel == Some(channel))),
    })
}

pub fn settings() -> Vec<Spec> {
    vec![
        Spec {
            key: NO_BUTTON.to_owned(),
            title: "No button on messages".to_owned(),
            description: Some("Hide stays in the message menu".to_owned()),
            kind: Kind::Switch(SwitchSpec {
                default: false,
                holds: None,
            }),
        },
        Spec {
            key: KEEP.to_owned(),
            title: "Keep messages and DMs hidden after a restart".to_owned(),
            description: Some("Otherwise they show again once Discord restarts".to_owned()),
            kind: Kind::Switch(SwitchSpec {
                default: false,
                holds: None,
            }),
        },
        Spec {
            key: SHOW_HIDDEN.to_owned(),
            title: "Show hidden messages".to_owned(),
            description: Some("Brings back every message you hid with this account".to_owned()),
            kind: Kind::Button(None),
        },
        Spec {
            key: dms::SHOW_HIDDEN.to_owned(),
            title: "Show or hide hidden DMs".to_owned(),
            description: Some(
                "Until you press again. Unhide DM in the menu of a DM brings it back for good"
                    .to_owned(),
            ),
            kind: Kind::Button(None),
        },
    ]
}

fn add_button() {
    BUTTON.set(None);
    if matches!(get(NO_BUTTON), Value::Switch(true)) {
        return;
    }
    if let Some(switch) = in_hover_bar(Hook::HideButton)
        && let Ok(button) = message_row(Hook::HideButton, "Hide", "Eye")
    {
        BUTTON.set(Some((button, switch)));
    }
}

pub fn sync_button() {
    if is_on(Toggle::HideMessages) {
        add_button();
    }
}

pub fn message_hooks() -> Result<Hooks, String> {
    let hooks = Hooks {
        _events: watch(&[
            (Hook::HiddenUpdate, Event::MessageUpdate.name()),
            (Hook::HiddenDelete, Event::MessageDelete.name()),
            (Hook::HiddenBulk, Event::MessageDeleteBulk.name()),
        ])
        .ok_or(NO_EVENTS)?,
        _history: history(Hook::HiddenPage),
        _rows: vec![message_row(Hook::HideMessage, "Hide", "Eye")?],
        _place: take(&format!(
            "place-row-{}-after-copy-text",
            u32::from(Hook::HideMessage)
        ))
        .ok(),
        _bar: Vec::new(),
        note: None,
        _dms: dms::hooks(),
    };
    add_button();
    Ok(hooks)
}

pub fn media_hooks() -> Result<Hooks, String> {
    let hooks = Hooks {
        _events: watch(&[
            (Hook::MediaUpdate, Event::MessageUpdate.name()),
            (Hook::MediaDelete, Event::MessageDelete.name()),
            (Hook::MediaBulk, Event::MessageDeleteBulk.name()),
        ])
        .ok_or(NO_EVENTS)?,
        _history: history(Hook::MediaPage),
        _rows: vec![
            drawn_row(
                Hook::HideMedia,
                "Hide Media",
                Icon::Svg(HIDE_MEDIA_ICON.to_owned()),
            )?,
            message_row(Hook::ShowMedia, "Show Media", "Image")?,
        ],
        _place: None,
        _bar: [Hook::HideMedia, Hook::ShowMedia]
            .into_iter()
            .filter_map(in_hover_bar)
            .collect(),
        note: decorate(
            Hook::MediaNote.into(),
            Decoration::MessageContentMarkup.name(),
            0,
        )
        .inspect_err(|err| {
            write(
                Level::Warn,
                &format!("hide media: no note under messages ({})", err.name()),
            );
        })
        .ok(),
        _dms: None,
    };
    if STARTED.get() {
        for (spot, kept) in kept_media() {
            let _ = strip(spot, &kept);
        }
    }
    Ok(hooks)
}

pub fn started() {
    STARTED.set(true);
}

fn update(spot: Spot, fields: &str) -> bool {
    let update = format!("{{{},{fields}}}", spot.head());
    enqueue(Event::MessageUpdate.name(), &update)
        .inspect_err(|err| {
            write(
                Level::Warn,
                &format!("hide: Discord did not take a change ({err:?})"),
            );
        })
        .is_ok()
}

fn take_off(spots: &[Spot]) -> bool {
    let sent = match spots {
        [] => return true,
        [spot] => enqueue(Event::MessageDelete.name(), &format!("{{{}}}", spot.head())),
        [first, ..] => {
            let ids = spots
                .iter()
                .map(|spot| spot.id.to_string())
                .collect::<Vec<_>>()
                .to_json();
            let guild = first
                .guild
                .map_or_else(String::new, |guild| format!(",\"guild_id\":\"{guild}\""));
            enqueue(
                Event::MessageDeleteBulk.name(),
                &format!(
                    "{{\"ids\":{ids},\"channel_id\":\"{}\"{guild}}}",
                    first.channel
                ),
            )
        }
    };
    if let Err(err) = &sent {
        write(
            Level::Warn,
            &format!("hide: a message was not taken off the screen ({err:?})"),
        );
    }
    sent.is_ok()
}

fn keep_copy(spot: Spot, text: String) {
    COPIES.with_borrow_mut(|copies| {
        copies.retain(|copy| copy.spot.id != spot.id);
        if copies.len() >= MAX_COPIES {
            copies.remove(0);
        }
        copies.push(Copy { spot, text });
    });
}

fn drop_copy(id: u64) {
    COPIES.with_borrow_mut(|copies| copies.retain(|copy| copy.spot.id != id));
    RETURNING.with_borrow_mut(|spots| spots.retain(|spot| spot.id != id));
}

pub fn hide_message(message: &Message) {
    let Some(spot) = spot(message) else {
        return;
    };
    if host::account() == plumecord_sdk::Account::Unknown {
        toast(NO_ACCOUNT);
        return;
    }
    if !take_off(&[spot]) {
        toast("Couldn't hide the message");
        return;
    }
    keep_copy(spot, message.json().to_text());
    lists(|user, lists| {
        lists.messages.hide(spot);
        save_messages(user, &lists.messages);
    });
    say_once(Level::Info, "hide: hid a message, told once");
}

fn put_back(copy: &Copy) -> bool {
    let Some(message) = Json::parse(&copy.text) else {
        return false;
    };
    let flags = message
        .get("flags")
        .and_then(|flags| flags.unsigned())
        .unwrap_or_default();
    message.set("nonce", "null");
    message.set("flags", &(flags | SILENT).to_string());
    if enqueue(Event::MessageCreate.name(), &message.to_text()).is_err() {
        return false;
    }
    flags & SILENT != 0 || update(copy.spot, &format!("\"flags\":{flags}"))
}

fn put_back_open() -> Vec<u64> {
    let open = current_place().channel;
    let mut copies = COPIES.with_borrow_mut(|copies| {
        copies
            .extract_if(.., |copy| {
                Some(copy.spot.channel) == open && !hides_message(copy.spot.id)
            })
            .collect::<Vec<_>>()
    });
    copies.sort_by_key(|copy| copy.spot.id);
    copies
        .iter()
        .filter(|copy| put_back(copy))
        .map(|copy| copy.spot.id)
        .collect()
}

pub async fn show_messages() {
    let shown = lists(|user, lists| {
        let shown = lists.messages.show_all();
        storage::delete(&messages_key(user));
        shown
    });
    let Some(shown) = shown else {
        toast(NO_ACCOUNT);
        return;
    };
    if shown.is_empty() {
        toast("No hidden messages");
        return;
    }
    let back = put_back_open();
    let count = shown.len();
    RETURNING.with_borrow_mut(|spots| {
        spots.extend(shown.into_iter().filter(|spot| !back.contains(&spot.id)));
    });
    write(
        Level::Info,
        &format!(
            "hide: showed {count} hidden messages, {} at once",
            back.len()
        ),
    );
    if back.len() < count {
        toast("Hidden messages show again as you open their channels");
    }
    return_the_rest().await;
}

async fn return_the_rest() {
    if LOOKING.replace(true) {
        return;
    }
    let user = current_user();
    while is_on(Toggle::HideMessages)
        && current_user() == user
        && !RETURNING.with_borrow(Vec::is_empty)
    {
        let open = current_place().channel;
        let next = RETURNING.with_borrow_mut(|spots| {
            let at = spots.iter().position(|spot| Some(spot.channel) == open)?;
            Some(spots.remove(at))
        });
        let wait = match next {
            Some(spot) => bring_back(spot).await,
            None => LOOK_MS,
        };
        sleep(wait).await;
    }
    LOOKING.set(false);
}

async fn bring_back(spot: Spot) -> u32 {
    let copy = COPIES.with_borrow_mut(|copies| {
        let at = copies.iter().position(|copy| copy.spot.id == spot.id)?;
        Some(copies.remove(at))
    });
    let copy = match copy {
        Some(copy) => Some(copy),
        None => match load(spot).await {
            Ok(text) => text.map(|text| Copy { spot, text }),
            Err(wait) => {
                RETURNING.with_borrow_mut(|spots| spots.push(spot));
                return wait;
            }
        },
    };
    let back = !hides_message(spot.id)
        && current_place().channel == Some(spot.channel)
        && copy.is_some_and(|copy| put_back(&copy));
    write(
        Level::Info,
        if back {
            "hide: put a message back"
        } else {
            "hide: a message could not be put back, it is gone or its channel closed"
        },
    );
    PAUSE_MS
}

async fn load(spot: Spot) -> Result<Option<String>, u32> {
    let Ok(answer) = ask(format!(
        "/channels/{}/messages?around={}&limit=1",
        spot.channel, spot.id
    ))
    .await
    else {
        return Ok(None);
    };
    if answer.status == 429 {
        return Err(BUSY_MS);
    }
    let message = Json::parse(&answer.body)
        .filter(|_| answer.status == 200)
        .map_or_else(Vec::new, |page| page.items())
        .into_iter()
        .find(|message| message.get("id").and_then(|id| id.unsigned()) == Some(spot.id));
    if let (Some(message), Some(guild)) = (&message, spot.guild) {
        message.set("guild_id", &format!("\"{guild}\""));
    }
    Ok(message.map(|message| message.to_text()))
}

pub fn messages_off() {
    BUTTON.set(None);
    if !COPIES.with_borrow(Vec::is_empty) {
        put_back_open();
    }
}

pub async fn message_changed(payload: &Payload) {
    let Some(id) = payload.id() else {
        return;
    };
    if let Some(spot) = lists(|_, lists| lists.messages.get(id)).flatten() {
        drop_copy(id);
        take_off(&[spot]);
        keep_off(&[spot], SETTLE_MS).await;
    }
}

fn deleted_ids(payload: &Payload) -> Vec<u64> {
    let bulk = items(&payload.json(), "ids");
    payload
        .id()
        .into_iter()
        .chain(bulk.iter().filter_map(Json::unsigned))
        .collect()
}

pub async fn message_deleted(payload: &Payload) {
    let ids = deleted_ids(payload);
    ids.iter().copied().for_each(drop_copy);
    let hidden = lists(|_, lists| {
        ids.iter()
            .filter_map(|id| lists.messages.get(*id))
            .collect::<Vec<_>>()
    })
    .unwrap_or_default();
    if !hidden.is_empty() {
        keep_off(&hidden, DELETED_MS).await;
    }
}

async fn keep_off(spots: &[Spot], waits: [u32; 2]) {
    settle(Toggle::HideMessages, waits, || {
        let still = spots
            .iter()
            .copied()
            .filter(|spot| hides_message(spot.id))
            .collect::<Vec<_>>();
        take_off(&still);
    })
    .await;
}

async fn settle(toggle: Toggle, waits: [u32; 2], again: impl Fn()) {
    let user = current_user();
    for wait in waits {
        sleep(wait).await;
        if !is_on(toggle) || current_user() != user {
            return;
        }
        again();
    }
}

pub async fn messages_page(request: &Request, body: &Body) {
    let further = request
        .query
        .iter()
        .any(|(key, _)| key == "before" || key == "after");
    if !further && let Some(channel) = request.channel {
        COPIES.with_borrow_mut(|copies| copies.retain(|copy| copy.spot.channel != channel));
    }
    let mut found = Vec::new();
    for message in body.messages() {
        RETURNING.with_borrow_mut(|spots| spots.retain(|spot| Some(spot.id) != message.id()));
        let held = message
            .id()
            .and_then(|id| lists(|_, lists| lists.messages.get(id)).flatten());
        if let Some(spot) = held {
            keep_copy(spot, message.json().to_text());
            found.push(spot);
        }
    }
    if found.is_empty() {
        return;
    }
    keep_off(&found, SETTLE_MS).await;
    say_once(
        Level::Info,
        "hide: kept messages hidden in a channel that was opened, told once",
    );
}

fn forwarded(message: &Json) -> Vec<Json> {
    items(message, SNAPSHOTS)
        .iter()
        .filter_map(|snapshot| snapshot.get("message"))
        .collect()
}

fn has_own_media(message: &Json) -> bool {
    MEDIA.iter().any(|key| !items(message, key).is_empty())
}

fn media(message: &Json) -> Vec<(&'static str, String)> {
    let mut kept = MEDIA
        .into_iter()
        .filter_map(|key| {
            let value = message.get(key)?;
            (!value.items().is_empty()).then(|| (key, value.to_text()))
        })
        .collect::<Vec<_>>();
    if forwarded(message).iter().any(has_own_media)
        && let Some(snapshots) = message.get(SNAPSHOTS)
    {
        kept.push((SNAPSHOTS, snapshots.to_text()));
    }
    kept
}

pub fn has_media(message: &Json) -> bool {
    has_own_media(message) || forwarded(message).iter().any(has_own_media)
}

fn fields<'a>(kept: impl IntoIterator<Item = (&'a str, &'a str)>) -> String {
    kept.into_iter()
        .map(|(key, value)| format!("\"{key}\":{value}"))
        .collect::<Vec<_>>()
        .join(",")
}

fn object(kept: &[(&str, String)]) -> String {
    let pairs = kept.iter().map(|(key, value)| (*key, value.as_str()));
    format!("{{{}}}", fields(pairs))
}

fn strip(spot: Spot, kept: &Json) -> bool {
    let mut emptied = MEDIA.map(|key| format!("\"{key}\":[]")).to_vec();
    if let Some(snapshots) = kept.get(SNAPSHOTS)
        && let Some(copy) = Json::parse(&format!("{{\"{SNAPSHOTS}\":{}}}", snapshots.to_text()))
    {
        for message in forwarded(&copy) {
            for key in MEDIA {
                if message.get(key).is_some() {
                    message.set(key, "[]");
                }
            }
        }
        if let Some(snapshots) = copy.get(SNAPSHOTS) {
            emptied.push(format!("\"{SNAPSHOTS}\":{}", snapshots.to_text()));
        }
    }
    update(spot, &emptied.join(","))
}

fn kept_of(spots: impl IntoIterator<Item = Spot>) -> Vec<(Spot, Json)> {
    lists(|user, lists| {
        spots
            .into_iter()
            .filter(|spot| lists.media.contains(spot.id))
            .filter_map(|spot| {
                let kept = storage::get(&kept_key(user, spot.id))?;
                Some((spot, Json::parse(&kept)?))
            })
            .collect()
    })
    .unwrap_or_default()
}

fn kept_media() -> Vec<(Spot, Json)> {
    kept_of(lists(|_, lists| lists.media.spots().collect::<Vec<_>>()).unwrap_or_default())
}

fn give_back(spot: Spot, kept: &Json) -> bool {
    let media = media(kept);
    media.is_empty()
        || update(
            spot,
            &fields(media.iter().map(|(key, value)| (*key, value.as_str()))),
        )
}

fn redraw(id: u64) {
    crate::with_hooks(Toggle::HideMedia, |hooks| {
        if let Some(note) = &hooks.note {
            note.invalidate(Some(id));
        }
    });
}

pub fn media_row_shown(hide: bool, message: &Message) -> bool {
    let Some(id) = message.id() else {
        return false;
    };
    if hides_media(id) {
        return !hide;
    }
    let me = current_user();
    hide && me.is_some()
        && message.author().and_then(|author| author.id()) != me
        && has_media(&message.json())
}

pub fn hide_media(message: &Message) {
    let Some(spot) = spot(message) else {
        return;
    };
    let kept = object(&media(&message.json()));
    let saved = lists(|user, _| storage::set(&kept_key(user, spot.id), &kept).is_ok());
    if saved != Some(true) {
        toast("Couldn't hide the media");
        return;
    }
    if !Json::parse(&kept).is_some_and(|kept| strip(spot, &kept)) {
        lists(|user, _| storage::delete(&kept_key(user, spot.id)));
        toast("Couldn't hide the media");
        return;
    }
    let pushed_out = lists(|user, lists| {
        let pushed_out = lists.media.hide(spot);
        save(&media_key(user), &lists.media);
        pushed_out
    });
    if let Some(oldest) = pushed_out.flatten() {
        return_media(oldest);
    }
    redraw(spot.id);
    say_once(
        Level::Info,
        "hide media: hid the media of a message, told once",
    );
}

fn return_media(spot: Spot) -> bool {
    let kept = lists(|user, _| {
        let key = kept_key(user, spot.id);
        let kept = storage::get(&key);
        storage::delete(&key);
        kept
    });
    let back = kept
        .flatten()
        .and_then(|kept| Json::parse(&kept))
        .is_some_and(|kept| give_back(spot, &kept));
    redraw(spot.id);
    back
}

pub fn show_media(message: &Message) {
    let Some(id) = message.id() else {
        return;
    };
    let shown = lists(|user, lists| {
        let shown = lists.media.show(id);
        save(&media_key(user), &lists.media);
        shown
    });
    let Some(spot) = shown.flatten() else {
        return;
    };
    if return_media(spot) {
        say_once(
            Level::Info,
            "hide media: showed the media of a message again, told once",
        );
    } else {
        toast("The media shows again after you reopen the channel");
    }
}

pub fn media_off() {
    for (spot, kept) in kept_media() {
        give_back(spot, &kept);
    }
}

fn media_spot(id: Option<u64>) -> Option<Spot> {
    lists(|_, lists| lists.media.get(id?)).flatten()
}

fn refresh(spot: Spot, message: &Json) {
    lists(|user, _| {
        let key = kept_key(user, spot.id);
        let old = storage::get(&key).and_then(|kept| Json::parse(&kept));
        let mut kept = media(message);
        for (name, value) in old.as_ref().map_or_else(Vec::new, media) {
            if message.get(name).is_none() {
                kept.push((name, value));
            }
        }
        if storage::set(&key, &object(&kept)).is_err() {
            write(Level::Warn, "hide media: a copy was not saved");
        }
    });
}

pub async fn media_changed(payload: &Payload) {
    if let Some(spot) = media_spot(payload.id()) {
        refresh(spot, &payload.json());
        strip_kept(&[spot]);
        keep_stripped(&[spot], SETTLE_MS).await;
    }
}

pub async fn media_deleted(payload: &Payload) {
    let hidden = deleted_ids(payload)
        .into_iter()
        .filter_map(|id| media_spot(Some(id)))
        .collect::<Vec<_>>();
    if !hidden.is_empty() {
        keep_stripped(&hidden, DELETED_MS).await;
    }
}

fn strip_kept(spots: &[Spot]) {
    for (spot, kept) in kept_of(spots.iter().copied()) {
        strip(spot, &kept);
    }
}

async fn keep_stripped(spots: &[Spot], waits: [u32; 2]) {
    settle(Toggle::HideMedia, waits, || strip_kept(spots)).await;
}

pub async fn media_page(body: &Body) {
    let mut found = Vec::new();
    for message in body.messages() {
        if let Some(spot) = media_spot(message.id()) {
            refresh(spot, &message.json());
            found.push(spot);
        }
    }
    if found.is_empty() {
        return;
    }
    keep_stripped(&found, SETTLE_MS).await;
    say_once(
        Level::Info,
        "hide media: kept media hidden in a channel that was opened, told once",
    );
}

pub fn note(id: u64) -> Option<Rendered> {
    hides_media(id).then(|| Rendered {
        pieces: vec![Piece {
            text: "*Media Hidden*".to_owned(),
            color: None,
            icons: Vec::new(),
        }],
        tint: None,
    })
}

pub fn forget_copies() {
    COPIES.take();
    RETURNING.take();
}
