mod cache;
mod clearing;
mod diffs;
mod drawing;
mod entries;
mod events;
mod files;
mod filters;
mod ignoring;
mod keeping;
mod looks;
mod markup;
mod menus;
mod names;
mod options;
mod rules;
mod saving;
mod versions;
mod window;

use std::cell::RefCell;

use plumecord_sdk::{Status, Switchboard, ToggleSet as _, Unavailable};
use sunbird_sdk::{Api, Decoration, Event};

use drawing::{render_deleted, render_deleted_at, render_history};
use entries::{STATE, confirm_clear};
use events::{delete_confirmed, messages_page, on_bulk, on_delete, on_missed};
use exports::sunbird::plugin::rewrite_handler::Verdict;
use exports::sunbird::plugin::ui_handler::Event as UiEvent;
use filters::{excluded_entry, load_ignored, load_muted};
use ignoring::{add_ignore_rows, ignore_shown, list_key, toggle_listed};
use keeping::{bring_back, fill_deleted, load_held, look_again, look_anew, reconcile, restore};
use options::{
    ALWAYS_CURRENT, ALWAYS_DMS, ALWAYS_LOG, CLEAR_SAVED, EXPORT_LOG, IGNORE_BOTS, IGNORE_CHANNELS,
    IGNORE_GUILDS, IGNORE_MUTED, IGNORE_SELF, IGNORE_USERS, IGNORE_WEBHOOKS, INLINE_EDITS,
    KEEP_ACROSS_RESTARTS, KEEP_EDITS, NEVER_LOG, Options, READ_LOG, SAVE_LOG, SEPARATED_DIFFS,
    SHOW_BUTTON, SHOW_DIFFS, SORT_NEWEST, settings_page, switch,
};
use rules::Tab;
use saving::{
    attribute_entry, changed, ensure_account, erase, export_log, keep_vouches, load_history,
    read_account, save, save_later,
};
use sunbird::plugin::discord::{Endpoint, Interceptor, Method, Pattern, Request, Response, Route};
use sunbird::plugin::discord_write::intercept_responses;
use sunbird::plugin::entities::{Body, Message};
use sunbird::plugin::gateway::{Filter, Payload, Subscription, subscribe};
use sunbird::plugin::host::sleep;
use sunbird::plugin::log::{Level, write};
use sunbird::plugin::rewrite::intercept;
use sunbird::plugin::settings::Value;
use sunbird::plugin::types::Place;
use sunbird::plugin::ui::{Action, Choice, Decorator, MenuTarget, Rendered, decorate};

include!(concat!(env!("OUT_DIR"), "/module.rs"));

plumecord_sdk::times!(crate::sunbird::plugin);
plumecord_sdk::fields!(crate::sunbird::plugin);
plumecord_sdk::parts!(crate::sunbird::plugin);
plumecord_sdk::json!(crate::sunbird::plugin);
plumecord_sdk::rows!(crate::sunbird::plugin);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Hook {
    History,
    Deleted,
    Create,
    Update,
    Delete,
    Bulk,
    Ready,
    MessagesGet,
    DeleteConfirm,
    Restore,
    ClearHistory,
    RemoveDeleted,
    BarHistory,
    BarDeleted,
    ClearLogged,
    DirectChats,
    Edits,
    Versions,
    Bare,
    Gray,
    Look,
    Highlight,
    Fold,
    Fill,
    Attribute,
    Save,
    Mutes,
    Ignore,
    Unignore,
    OpenLog,
    LogMenu,
    Sort,
    ClearVisible,
    Window,
    Tabs,
    Search,
    More,
    ClearLog,
    Ghost,
    Pick(Tab),
    DeletedAt,
    Bind,
    BringBack,
    LookAgain,
    CopyText(u32),
    MoreOf(u32),
    Forget(u32),
    Jump(u32),
    Profile(u32),
    Version(u32),
    SaveFile,
    ReadFile,
    DiffsOff,
    DiffsOn,
    ShowDiff,
}

const FIXED: [Hook; 52] = [
    Hook::History,
    Hook::Deleted,
    Hook::Create,
    Hook::Update,
    Hook::Delete,
    Hook::Bulk,
    Hook::Ready,
    Hook::MessagesGet,
    Hook::DeleteConfirm,
    Hook::Restore,
    Hook::ClearHistory,
    Hook::RemoveDeleted,
    Hook::BarHistory,
    Hook::BarDeleted,
    Hook::ClearLogged,
    Hook::DirectChats,
    Hook::Edits,
    Hook::Versions,
    Hook::Bare,
    Hook::Gray,
    Hook::Look,
    Hook::Highlight,
    Hook::Fold,
    Hook::Fill,
    Hook::Attribute,
    Hook::Save,
    Hook::Mutes,
    Hook::Ignore,
    Hook::Unignore,
    Hook::OpenLog,
    Hook::LogMenu,
    Hook::Sort,
    Hook::ClearVisible,
    Hook::Window,
    Hook::Tabs,
    Hook::Search,
    Hook::More,
    Hook::ClearLog,
    Hook::Ghost,
    Hook::Pick(Tab::All),
    Hook::Pick(Tab::Deleted),
    Hook::Pick(Tab::Edited),
    Hook::Pick(Tab::GhostPings),
    Hook::DeletedAt,
    Hook::Bind,
    Hook::BringBack,
    Hook::LookAgain,
    Hook::SaveFile,
    Hook::ReadFile,
    Hook::DiffsOff,
    Hook::DiffsOn,
    Hook::ShowDiff,
];

const VERSION_TAGS: u32 = 1 << 15;
const ROW_TAGS: u32 = 1 << 16;
const ROW_BUTTONS: u32 = 5;

impl From<Hook> for u32 {
    fn from(hook: Hook) -> Self {
        let row = |row: Self, button: Self| {
            ROW_TAGS
                .saturating_add(row.saturating_mul(ROW_BUTTONS))
                .saturating_add(button)
        };
        match hook {
            Hook::CopyText(index) => row(index, 0),
            Hook::MoreOf(index) => row(index, 1),
            Hook::Forget(index) => row(index, 2),
            Hook::Jump(index) => row(index, 3),
            Hook::Profile(index) => row(index, 4),
            Hook::Version(index) => VERSION_TAGS.saturating_add(index).min(ROW_TAGS - 1),
            fixed => (0..)
                .zip(FIXED)
                .find_map(|(tag, known)| (known == fixed).then_some(tag))
                .unwrap_or(Self::MAX),
        }
    }
}

impl TryFrom<u32> for Hook {
    type Error = u32;

    fn try_from(tag: u32) -> Result<Self, u32> {
        if let Some(row) = tag.checked_sub(ROW_TAGS) {
            let index = row / ROW_BUTTONS;
            return Ok(match row % ROW_BUTTONS {
                0 => Self::CopyText(index),
                1 => Self::MoreOf(index),
                2 => Self::Forget(index),
                3 => Self::Jump(index),
                _ => Self::Profile(index),
            });
        }
        if let Some(index) = tag.checked_sub(VERSION_TAGS) {
            return Ok(Self::Version(index));
        }
        usize::try_from(tag)
            .ok()
            .and_then(|index| FIXED.get(index).copied())
            .ok_or(tag)
    }
}

const MARKUP: &str = "message-content-markup";
const AFTER_TIME: &str = "message-time";
const TOOLBAR: &str = "message-toolbar";
const MEDIA: &str = "message-media";
const MUTES_SETTLE_MS: u32 = 2_000;
const USER_GUILD_SETTINGS_UPDATE: &str = "USER_GUILD_SETTINGS_UPDATE";

struct Logger {
    _hooks: Vec<Subscription>,
    _interceptors: [Interceptor; 2],
    history: Decorator,
    deleted: Decorator,
    marks: Vec<Decorator>,
    _menu: Vec<Action>,
    _clearing: clearing::Rows,
}

enum Held {
    Logger(Logger),
    Window { _points: window::EntryPoints },
}

thread_local! {
    static SWITCHBOARD: RefCell<Switchboard<Toggle, Held>> = RefCell::new(Switchboard::new());
}

fn with_held(work: impl FnOnce(&Logger)) {
    SWITCHBOARD.with_borrow(|switchboard| {
        if let Some(Held::Logger(held)) = switchboard.held(Toggle::MessageLogger) {
            work(held);
        }
    });
}

fn window_on() -> bool {
    SWITCHBOARD.with_borrow(|switchboard| switchboard.is_on(Toggle::MessageLoggerEnhanced))
}

fn redraw_history(id: Option<u64>) {
    with_held(|held| held.history.invalidate(id));
}

fn redraw_deleted(id: Option<u64>) {
    with_held(|held| {
        held.deleted.invalidate(id);
        for mark in &held.marks {
            mark.invalidate(id);
        }
        looks::redraw(id);
    });
}

fn redraw(id: Option<u64>) {
    redraw_history(id);
    redraw_deleted(id);
}

fn hooks() -> Result<Logger, String> {
    let all = Filter::default();
    let mut hooks = vec![subscribe(Hook::Ready.into(), Event::Ready.name(), all)?];
    for (tag, event) in [
        (Hook::Create, Event::MessageCreate),
        (Hook::Update, Event::MessageUpdate),
        (Hook::Delete, Event::MessageDelete),
        (Hook::Bulk, Event::MessageDeleteBulk),
    ] {
        hooks.push(subscribe(tag.into(), event.name(), all)?);
    }
    for (tag, event) in [
        (Hook::Delete, Event::MessageDelete),
        (Hook::Bulk, Event::MessageDeleteBulk),
    ] {
        hooks.push(intercept(tag.into(), event.name(), all)?);
    }
    hooks.extend(subscribe(Hook::Mutes.into(), USER_GUILD_SETTINGS_UPDATE, all).ok());
    let history = decorate(Hook::History.into(), MARKUP, 1)?;
    let deleted = decorate(Hook::Deleted.into(), MARKUP, 1)?;
    let marks = marks();
    let clearing = clearing::offer();
    let menu = add_ignore_rows();
    let messages_get = intercept_responses(
        Hook::MessagesGet.into(),
        &Route {
            method: Some(Method::Get),
            endpoint: Api::Messages.into(),
        },
    );
    let delete_confirm = intercept_responses(
        Hook::DeleteConfirm.into(),
        &Route {
            method: Some(Method::Delete),
            endpoint: Endpoint::Path(Pattern {
                prefix: "/channels/".to_owned(),
                suffix: None,
            }),
        },
    );
    Ok(Logger {
        _hooks: hooks,
        _interceptors: [messages_get, delete_confirm],
        history,
        deleted,
        marks,
        _menu: menu,
        _clearing: clearing,
    })
}

fn marks() -> Vec<Decorator> {
    let mut marks = Vec::new();
    let after_name = Decoration::MessageHeader.name();
    marks.extend(
        decorate(Hook::DeletedAt.into(), AFTER_TIME, 1)
            .or_else(|_| decorate(Hook::DeletedAt.into(), after_name, 1))
            .ok(),
    );
    for (tag, place) in [(Hook::Bare, TOOLBAR), (Hook::Gray, MEDIA)] {
        match decorate(tag.into(), place, 1) {
            Ok(mark) => marks.push(mark),
            Err(err) => write(Level::Info, &format!("{place} is unavailable ({err:?})")),
        }
    }
    marks
}

fn enable(toggle: Toggle) -> Result<Held, Unavailable> {
    match toggle {
        Toggle::MessageLogger => hooks().map(Held::Logger).map_err(Unavailable),
        Toggle::MessageLoggerEnhanced if !host::wanted(Toggle::MessageLogger) => Err(
            Unavailable::from("Turn on Keep deleted and edited messages first"),
        ),
        Toggle::MessageLoggerEnhanced => window::entry_points()
            .map(|points| Held::Window { _points: points })
            .map_err(Unavailable),
    }
}

fn sync() -> Status {
    let status = SWITCHBOARD.with_borrow_mut(|switchboard| {
        if !host::wanted(Toggle::MessageLogger) {
            let _ = switchboard.sync(|_| false, enable);
        }
        switchboard.sync(host::wanted, enable)
    });
    if !window_on() {
        window::close();
    }
    let on = SWITCHBOARD.with_borrow(|switchboard| switchboard.is_on(Toggle::MessageLogger));
    looks::restyle(on);
    looks::fold_soon();
    if reconcile() {
        changed();
    }
    status
}

struct MessageLogger;

module! {
    tags: Hook,
    impl Plugin for MessageLogger {
        async fn init() -> Result<(), String> {
            if switch(KEEP_ACROSS_RESTARTS) {
                keep_vouches();
            } else {
                erase();
            }
            host::define(settings_page());
            load_held();
            read_account();
            host::report(&sync());
            load_muted().await;
            load_ignored().await;
            Ok(())
        }

        async fn setting_changed(key: String, _value: Value) {
            host::report(&sync());
            if key == KEEP_ACROSS_RESTARTS {
                if !switch(KEEP_ACROSS_RESTARTS) {
                    erase();
                    return;
                }
                keep_vouches();
            }
            if key == looks::DELETE_STYLE {
                redraw(None);
                return;
            }
            if matches!(key.as_str(), INLINE_EDITS | SHOW_DIFFS | SEPARATED_DIFFS) {
                redraw_history(None);
                return;
            }
            if key == SORT_NEWEST {
                window::forget_sorting();
                return;
            }
            if key == SHOW_BUTTON {
                window::show_button();
                return;
            }
            if matches!(
                key.as_str(),
                IGNORE_SELF
                    | IGNORE_BOTS
                    | IGNORE_USERS
                    | IGNORE_CHANNELS
                    | IGNORE_GUILDS
                    | IGNORE_WEBHOOKS
                    | ALWAYS_LOG
                    | NEVER_LOG
                    | ALWAYS_DMS
                    | ALWAYS_CURRENT
                    | KEEP_EDITS
                    | IGNORE_MUTED
            ) {
                redraw(None);
            }
            save().await;
            let switched = key == Toggle::MessageLogger.id();
            if switched || key == IGNORE_MUTED {
                load_muted().await;
            }
            if switched || key == IGNORE_CHANNELS {
                load_ignored().await;
            }
        }

        async fn setting_pressed(key: String) {
            match key.as_str() {
                EXPORT_LOG => export_log().await,
                CLEAR_SAVED => confirm_clear().await,
                SAVE_LOG => files::save_log().await,
                READ_LOG => files::read_log().await,
                _ => {}
            }
        }

        async fn account_switched(_user: u64) {
            window::forget_names();
            host::report(&sync());
            read_account();
            look_anew();
            load_muted().await;
            load_ignored().await;
            redraw(None);
            window::refresh().await;
        }

        async fn ui_event(tag: Hook, event: UiEvent, _place: Place) {
            match tag {
                Hook::Versions | Hook::Version(_) | Hook::ShowDiff => {
                    versions::event(tag, &event);
                }
                _ => window::event(tag, event).await,
            }
        }

        fn rewrite(tag: Hook, payload: &Payload) -> Verdict {
            ensure_account();
            match tag {
                Hook::Delete => on_delete(payload),
                Hook::Bulk => on_bulk(payload),
                _ => Verdict::Keep,
            }
        }

        async fn gateway_event(tag: Hook, payload: &Payload) {
            match tag {
                Hook::Ready => {
                    read_account();
                    look_anew();
                    load_muted().await;
                    load_ignored().await;
                }
                Hook::Mutes => {
                    sleep(MUTES_SETTLE_MS).await;
                    load_muted().await;
                }
                Hook::Create | Hook::Update | Hook::Delete | Hook::Bulk => on_missed(tag, payload),
                _ => {}
            }
        }

        fn render(tag: Hook, id: u64) -> Option<Rendered> {
            ensure_account();
            let options = Options::load();
            let entry = STATE.with_borrow(|state| {
                state
                    .seen
                    .get(&id)
                    .filter(|entry| !excluded_entry(&options, entry, state.account))
                    .cloned()
            })?;
            match tag {
                Hook::History if options.keep_edits && !entry.changes.is_empty() => {
                    render_history(id, &entry)
                }
                Hook::Deleted => entry.deleted_at.and_then(|_| render_deleted(id, &entry)),
                Hook::Look => entry.deleted_at.and_then(|_| looks::render(id)),
                Hook::DeletedAt => entry.deleted_at.map(render_deleted_at),
                Hook::Bare | Hook::Gray => entry.deleted_at.map(|_| Rendered {
                    pieces: Vec::new(),
                    tint: None,
                }),
                _ => None,
            }
        }

        async fn discord_rewrite_response(
            tag: Hook,
            request: Request,
            status: u16,
            body: &Body,
        ) -> Option<Response> {
            ensure_account();
            match tag {
                Hook::MessagesGet => messages_page(&request, status, body).await,
                Hook::DeleteConfirm => {
                    delete_confirmed(&request, status).await;
                    None
                }
                _ => None,
            }
        }

        async fn deferred(tag: Hook, id: u64) {
            match tag {
                Hook::Fill => fill_deleted(id, false).await,
                Hook::LookAgain => look_again().await,
                Hook::Restore => restore(id).await,
                Hook::BringBack => bring_back(id).await,
                Hook::Attribute => attribute_entry(id).await,
                Hook::Save => save_later().await,
                Hook::Ghost => window::ghost_banner(id).await,
                Hook::Bind => load_history().await,
                Hook::DirectChats => clearing::learn_chats().await,
                Hook::Fold => looks::fold_shown(),
                _ => {}
            }
        }

        fn action_visible(tag: Hook, message: &Message) -> bool {
            let Some(id) = message.id() else {
                return false;
            };
            match tag {
                Hook::Edits => versions::any(id),
                _ => clearing::shown(tag, id),
            }
        }

        async fn message_action(tag: Hook, child: Option<u32>, message: &Message) {
            if tag == Hook::LogMenu {
                menus::press_message(child, message).await;
                return;
            }
            let Some(id) = message.id() else {
                return;
            };
            match tag {
                Hook::Edits => versions::open(id).await,
                Hook::Highlight => looks::toggle_highlight(id),
                Hook::DiffsOff | Hook::DiffsOn => {
                    versions::compare_or_not(id);
                    redraw_history(Some(id));
                }
                _ => clearing::press(tag, id),
            }
        }

        fn menu_action_visible(tag: Hook, target: MenuTarget, id: u64) -> bool {
            match tag {
                Hook::ClearLogged => clearing::offered(target, id),
                _ => ignore_shown(tag, target, id),
            }
        }

        fn menu_children(_tag: Hook, target: MenuTarget, id: u64) -> Vec<Choice> {
            menus::children(target, id)
        }

        async fn menu_action(tag: Hook, child: Option<u32>, target: MenuTarget, id: u64) {
            if tag == Hook::LogMenu {
                menus::press(child, target, id).await;
            } else if tag == Hook::ClearLogged {
                clearing::clear(target, id);
            } else if ignore_shown(tag, target, id) {
                toggle_listed(list_key(target), id).await;
            }
        }
    }
}
