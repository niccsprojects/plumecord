mod platforms;
mod presence;
mod role_art;
mod role_members;
mod roles;

use std::cell::RefCell;

use exports::sunbird::plugin::ui_handler::Event as UiEvent;
use plumecord_sdk::{Status, Switchboard, Unavailable};
use sunbird::plugin::gateway::Payload;
use sunbird::plugin::settings::Value;
use sunbird::plugin::tweaks::{Held as Switch, take};
use sunbird::plugin::types::Place;
use sunbird::plugin::ui::{MenuTarget, Rendered};

include!(concat!(env!("OUT_DIR"), "/module.rs"));

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
    Presence,
    Listed,
    Members,
    Supplemental,
    Ready,
    Sessions,
    Lists,
    Authors,
    Bots,
    Role,
    Server,
    CopyColor,
    ViewIcon,
    ViewMembers,
    Page,
    RoleMembers,
}

#[expect(dead_code, reason = "hooks stay while their toggle holds them")]
enum Held {
    Platforms,
    Switch(Switch),
    Roles(roles::Menu),
}

thread_local! {
    static SWITCHBOARD: RefCell<Switchboard<Toggle, Held>> = RefCell::new(Switchboard::new());
}

fn is_on(toggle: Toggle) -> bool {
    SWITCHBOARD.with_borrow(|switchboard| switchboard.is_on(toggle))
}

fn switch(name: &str, missing: &str) -> Result<Held, Unavailable> {
    take(name)
        .map(Held::Switch)
        .map_err(|err| Unavailable(format!("{missing} ({})", err.name())))
}

fn enable(toggle: Toggle) -> Result<Held, Unavailable> {
    match toggle {
        Toggle::PlatformIndicators => platforms::enable()
            .map(|()| Held::Platforms)
            .map_err(Unavailable),
        Toggle::BetterRoleContext => roles::enable().map(Held::Roles).map_err(Unavailable),
        Toggle::ForceOwnerCrown => switch(
            "force-owner-crown",
            "the crown in the member list was not found in this Discord build",
        ),
        Toggle::MentionAvatars => switch(
            "mention-avatars",
            "the mentions in messages were not found in this Discord build",
        ),
        Toggle::ColorSighted => switch(
            "round-status-dots",
            "the status dots were not found in this Discord build",
        ),
    }
}

async fn sync() -> Status {
    let had_roles = is_on(Toggle::BetterRoleContext);
    let status = SWITCHBOARD.with_borrow_mut(|switchboard| switchboard.sync(host::wanted, enable));
    platforms::sync();
    if had_roles != is_on(Toggle::BetterRoleContext) {
        role_members::close();
        roles::load().await;
    }
    status
}

struct Module;

module! {
    tags: Hook,
    impl Plugin for Module {
        async fn init() -> Result<(), String> {
            let mut settings = platforms::settings();
            settings.extend(roles::settings());
            host::define(settings);
            host::report(&sync().await);
            Ok(())
        }

        async fn setting_changed(_key: String, _value: Value) {
            host::report(&sync().await);
        }

        async fn account_switched(user: u64) {
            platforms::switched(user);
            role_members::close();
            roles::load().await;
            host::report(&sync().await);
        }

        async fn gateway_event(tag: Hook, payload: &Payload) {
            match tag {
                Hook::Role | Hook::Server => roles::event(tag, payload),
                _ => platforms::event(tag, payload),
            }
        }

        fn render(tag: Hook, id: u64) -> Option<Rendered> {
            platforms::render(tag, id)
        }

        async fn deferred(_tag: Hook, _id: u64) {
            platforms::ask().await;
        }

        async fn ui_event(tag: Hook, event: UiEvent, _place: Place) {
            match (tag, event) {
                (Hook::Page, UiEvent::Dismissed) => roles::close(),
                (Hook::RoleMembers, UiEvent::Dismissed) => role_members::close(),
                _ => {}
            }
        }

        fn menu_action_visible(tag: Hook, _target: MenuTarget, id: u64) -> bool {
            roles::shows(tag, id)
        }

        async fn menu_action(tag: Hook, _child: Option<u32>, _target: MenuTarget, id: u64) {
            if tag == Hook::ViewMembers {
                role_members::show(id).await;
            } else {
                roles::press(tag, id);
            }
        }
    }
}
