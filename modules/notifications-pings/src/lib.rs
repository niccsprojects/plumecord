mod cards;
mod dms;
mod editor;
mod gone;
mod incoming;
mod keywords;
mod lost_roles;
mod matches;
mod nodes;
mod people;
mod rules;
mod sessions;
mod tags;
mod titles;

use std::cell::RefCell;
use std::rc::Rc;

use exports::sunbird::plugin::rewrite_handler::Verdict;
use exports::sunbird::plugin::ui_handler::Event as UiEvent;
use plumecord_sdk::{Status, Switchboard, ToggleSet as _, Unavailable};
use sunbird::plugin::discord::{Request, Response};
use sunbird::plugin::entities::Body;
use sunbird::plugin::gateway::Payload;
use sunbird::plugin::host::defer;
use sunbird::plugin::settings::{Spec, Value};
use sunbird::plugin::tweaks::{Held as Switch, take};
use sunbird::plugin::types::Place;
use sunbird::plugin::ui::{Action, Choice, MenuTarget, Rendered};
use tags::{Hook, Part};

include!(concat!(env!("OUT_DIR"), "/module.rs"));

plumecord_sdk::relationships!(crate::sunbird::plugin);
plumecord_sdk::group_chats!(crate::sunbird::plugin);
plumecord_sdk::times!(crate::sunbird::plugin);
plumecord_sdk::fields!(crate::sunbird::plugin);
plumecord_sdk::parts!(crate::sunbird::plugin);
plumecord_sdk::json!(crate::sunbird::plugin);
plumecord_sdk::rows!(crate::sunbird::plugin);

#[expect(
    dead_code,
    reason = "each hook is held for as long as its toggle is on"
)]
enum Held {
    Badge(Switch),
    Gone(gone::Hooks),
    Sessions(sessions::Hooks),
    People(Rc<incoming::Hooks>, Vec<Action>),
    Quiet(dms::Quiet),
    Titles(titles::Titles),
    Keywords(keywords::Hooks),
    Cards(Rc<incoming::Hooks>),
}

const OPEN_ACCOUNT_BADGE: &str = "open-account-badge";

thread_local! {
    static SWITCHBOARD: RefCell<Switchboard<Toggle, Held>> = RefCell::new(Switchboard::new());
    static CARDS: RefCell<Option<Switch>> = const { RefCell::new(None) };
}

fn enable(toggle: Toggle) -> Result<Held, Unavailable> {
    match toggle {
        Toggle::OpenAccountBadge => take(OPEN_ACCOUNT_BADGE).map(Held::Badge).map_err(|err| {
            Unavailable(format!(
                "this Discord version keeps counting every account on the taskbar badge ({})",
                err.name()
            ))
        }),
        Toggle::RelationshipNotifier => gone::hooks().map(Held::Gone).map_err(Unavailable),
        Toggle::BetterSessions => sessions::hooks().map(Held::Sessions).map_err(Unavailable),
        Toggle::SilenceUsers => incoming::hooks()
            .map(|hooks| Held::People(hooks, people::silence_rows()))
            .map_err(Unavailable),
        Toggle::ReplyPingControl => incoming::hooks()
            .map(|hooks| Held::People(hooks, people::reply_rows()))
            .map_err(Unavailable),
        Toggle::OnePingPerDM => incoming::hooks()
            .and_then(dms::hooks)
            .map(Held::Quiet)
            .map_err(Unavailable),
        Toggle::NotificationTitle => incoming::hooks()
            .and_then(titles::hooks)
            .map(Held::Titles)
            .map_err(Unavailable),
        Toggle::ToastNotifications => incoming::hooks()
            .and_then(cards::hooks)
            .map(Held::Cards)
            .map_err(Unavailable),
        Toggle::KeywordNotify => incoming::hooks()
            .map(keywords::hooks)
            .map(Held::Keywords)
            .map_err(Unavailable),
    }
}

fn on(toggle: Toggle) -> bool {
    SWITCHBOARD.with_borrow(|switchboard| switchboard.is_on(toggle))
}

fn watching() -> bool {
    on(Toggle::RelationshipNotifier)
}

fn sync() -> Status {
    if !host::wanted(Toggle::RelationshipNotifier) {
        gone::forget_all();
    }
    if !host::wanted(Toggle::BetterSessions) {
        sessions::forget();
    }
    let status = SWITCHBOARD.with_borrow_mut(|switchboard| switchboard.sync(host::wanted, enable));
    if !on(Toggle::OnePingPerDM) {
        dms::forget();
    }
    if !on(Toggle::NotificationTitle) {
        titles::forget();
    }
    let shown = on(Toggle::ToastNotifications)
        .then(cards::hold)
        .and_then(Result::ok);
    drop(CARDS.replace(shown));
    incoming::learn_rules();
    status
}

fn settings() -> Vec<Spec> {
    [
        gone::settings(),
        people::settings(),
        dms::settings(),
        keywords::settings(),
        cards::settings(),
    ]
    .concat()
}

fn watch() {
    if watching() {
        defer(Hook::Own.into(), 0);
    }
}

fn redraw_sessions() {
    SWITCHBOARD.with_borrow(|switchboard| {
        if let Some(Held::Sessions(hooks)) = switchboard.held(Toggle::BetterSessions) {
            hooks.redraw();
        }
    });
}

async fn learn_roles() {
    if watching() {
        lost_roles::learn().await;
    } else {
        lost_roles::forget();
    }
}

struct Module;

module! {
    tags: Hook,
    impl Plugin for Module {
        async fn init() -> Result<(), String> {
            host::define(settings());
            host::report(&sync());
            watch();
            learn_roles().await;
            Ok(())
        }

        async fn deferred(tag: Hook, id: u64) {
            match tag {
                Hook::Read => dms::learn(id).await,
                Hook::Names => titles::learn().await,
                Hook::Mine => keywords::learn_me().await,
                Hook::Found => keywords::keep_fresh().await,
                _ => gone::watch(watching).await,
            }
        }

        async fn setting_changed(key: String, _value: Value) {
            people::changed(&key);
            host::report(&sync());
            if key == keywords::BUTTON && on(Toggle::KeywordNotify) {
                matches::show_button();
            }
            if key == Toggle::RelationshipNotifier.id() {
                watch();
                learn_roles().await;
            }
        }

        async fn setting_pressed(key: String) {
            match key.as_str() {
                people::SHOW_SILENCED => people::show_silenced().await,
                keywords::EDIT => editor::open().await,
                keywords::SHOW => matches::open().await,
                _ => {}
            }
        }

        async fn account_switched(_user: u64) {
            sessions::forget();
            redraw_sessions();
            gone::switched();
            if on(Toggle::OnePingPerDM) {
                dms::forget();
                defer(Hook::Read.into(), 0);
            }
            if on(Toggle::NotificationTitle) {
                titles::forget();
                defer(Hook::Names.into(), 0);
            }
            if on(Toggle::KeywordNotify) {
                keywords::forget_me();
                defer(Hook::Mine.into(), 0);
                matches::refresh().await;
            }
            watch();
            learn_roles().await;
        }

        fn rewrite(_tag: Hook, payload: &Payload) -> Verdict {
            incoming::rewrite(payload);
            Verdict::Keep
        }

        async fn gateway_event(tag: Hook, payload: &Payload) {
            if tag == Hook::Read {
                dms::told(payload);
            } else if tag == Hook::Names {
                titles::told(payload);
            } else if tag == Hook::Roles {
                lost_roles::changed(payload, fields::is_on(gone::STICKY)).await;
            } else if gone::told(tag, payload) {
                watch();
            }
        }

        async fn discord_response(tag: Hook, request: Request, status: u16, _body: &Body) {
            if tag == Hook::Read {
                dms::own_request(&request, status);
            } else if tag == Hook::OwnRoles {
                lost_roles::own_request(&request, status);
            } else {
                gone::own_request(&request, status);
            }
        }

        async fn discord_rewrite_response(
            _tag: Hook,
            request: Request,
            status: u16,
            body: &Body,
        ) -> Option<Response> {
            keywords::page(&request, status, body).await;
            None
        }

        async fn ui_event(tag: Hook, event: UiEvent, _place: Place) {
            match tag {
                Hook::OpenEditor => editor::open().await,
                Hook::Editor
                | Hook::AddKeyword
                | Hook::Back
                | Hook::PlaceSearch
                | Hook::Place(..)
                | Hook::Keyword(..) => {
                    editor::event(tag, event).await;
                }
                Hook::Devices
                | Hook::DeviceDialog
                | Hook::DeviceName
                | Hook::DeviceReset
                | Hook::DeviceSave
                | Hook::DeviceCancel => {
                    if sessions::event(tag, event) {
                        redraw_sessions();
                    }
                }
                _ => matches::event(tag, event).await,
            }
        }

        fn menu_action_visible(tag: Hook, _target: MenuTarget, id: u64) -> bool {
            people::row_shown(tag, id)
        }

        fn menu_children(tag: Hook, _target: MenuTarget, id: u64) -> Vec<Choice> {
            if tag == Hook::ReplyPings {
                people::row_children(id)
            } else {
                Vec::new()
            }
        }

        async fn menu_action(tag: Hook, child: Option<u32>, _target: MenuTarget, id: u64) {
            people::row_pressed(tag, child, id);
        }

        fn render(_tag: Hook, id: u64) -> Option<Rendered> {
            sessions::render(id)
        }
    }
}
