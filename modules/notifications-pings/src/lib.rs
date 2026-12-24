mod gone;
mod lost_roles;

use std::cell::RefCell;

use plumecord_sdk::{Status, Switchboard, ToggleSet as _, Unavailable};
use sunbird::plugin::discord::Request;
use sunbird::plugin::entities::Body;
use sunbird::plugin::gateway::Payload;
use sunbird::plugin::host::defer;
use sunbird::plugin::settings::Value;
use sunbird::plugin::tweaks::{Held as Switch, take};

include!(concat!(env!("OUT_DIR"), "/module.rs"));

plumecord_sdk::relationships!(crate::sunbird::plugin);
plumecord_sdk::group_chats!(crate::sunbird::plugin);

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
    Person,
    ServerGone,
    ServerHere,
    GroupGone,
    GroupHere,
    Own,
    Roles,
}

#[expect(
    dead_code,
    reason = "each hook is held for as long as its toggle is on"
)]
enum Held {
    Badge(Switch),
    Gone(gone::Hooks),
}

const OPEN_ACCOUNT_BADGE: &str = "open-account-badge";

thread_local! {
    static SWITCHBOARD: RefCell<Switchboard<Toggle, Held>> = RefCell::new(Switchboard::new());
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
    }
}

fn watching() -> bool {
    SWITCHBOARD.with_borrow(|switchboard| switchboard.is_on(Toggle::RelationshipNotifier))
}

fn sync() -> Status {
    if !host::wanted(Toggle::RelationshipNotifier) {
        gone::forget_all();
    }
    SWITCHBOARD.with_borrow_mut(|switchboard| switchboard.sync(host::wanted, enable))
}

fn watch() {
    if watching() {
        defer(Hook::Own.into(), 0);
    }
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
            host::define(gone::settings());
            host::report(&sync());
            watch();
            learn_roles().await;
            Ok(())
        }

        async fn deferred(_tag: Hook, _id: u64) {
            gone::watch(watching).await;
        }

        async fn setting_changed(key: String, _value: Value) {
            host::report(&sync());
            if key == Toggle::RelationshipNotifier.id() {
                watch();
                learn_roles().await;
            }
        }

        async fn account_switched(_user: u64) {
            gone::switched();
            watch();
            learn_roles().await;
        }

        async fn gateway_event(tag: Hook, payload: &Payload) {
            if tag == Hook::Roles {
                lost_roles::changed(payload, gone::switch(gone::STICKY)).await;
            } else if gone::told(tag, payload) {
                watch();
            }
        }

        async fn discord_response(_tag: Hook, request: Request, status: u16, _body: &Body) {
            gone::own_request(&request, status);
        }
    }
}
