mod forums;
mod hidden;
mod info;
mod paused;
mod permissions;
mod rights;

use std::cell::RefCell;

use exports::sunbird::plugin::ui_handler::Event as UiEvent;
use plumecord_sdk::{Status, Switchboard, Unavailable};
use sunbird::plugin::gateway::Payload;
use sunbird::plugin::log::{Level, write};
use sunbird::plugin::settings::Value;
use sunbird::plugin::tweaks::Held as Switch;
use sunbird::plugin::types::Place;
use sunbird::plugin::ui::{Action, MenuTarget, Rendered};

include!(concat!(env!("OUT_DIR"), "/module.rs"));

plumecord_sdk::times!(crate::sunbird::plugin);
plumecord_sdk::rows!(crate::sunbird::plugin);
plumecord_sdk::fields!(crate::sunbird::plugin);
plumecord_sdk::parts!(crate::sunbird::plugin);

plumecord_sdk::tags! {
    enum Hook {
        ServerInfo,
        InfoDialog,
        InfoTabs,
        InfoPart,
        PausedTooltip,
        PausedUpdate,
        InfoOwner,
        InfoIcon,
        InfoBanner,
        InfoLarge,
        HiddenPress,
        HiddenAway,
        HiddenBack,
        HiddenVoice,
        HiddenPart,
        HiddenPage,
        Rights,
        RightsDialog,
        RightsPart,
        ..Row
    }
}

#[expect(dead_code, reason = "the menu row stays while its toggle holds it")]
enum Held {
    Info(Action),
    Paused(paused::Hooks),
    Hidden(hidden::Hooks),
    Permissions(Vec<Action>),
    Forums,
}

thread_local! {
    static SWITCHBOARD: RefCell<Switchboard<Toggle, Held>> = RefCell::new(Switchboard::new());
    static FORUMS: RefCell<Vec<Switch>> = const { RefCell::new(Vec::new()) };
}

fn is_on(toggle: Toggle) -> bool {
    SWITCHBOARD.with_borrow(|switchboard| switchboard.is_on(toggle))
}

fn redraw(guild: Option<u64>) {
    SWITCHBOARD.with_borrow(|switchboard| {
        if let Some(Held::Paused(hooks)) = switchboard.held(Toggle::ShowHiddenThings) {
            hooks.redraw(guild);
        }
    });
}

fn enable(toggle: Toggle) -> Result<Held, Unavailable> {
    match toggle {
        Toggle::PermissionsViewer => {
            return permissions::enable().map(Held::Permissions);
        }
        Toggle::OverrideForumDefaults => forums::found().map(|()| Held::Forums),
        Toggle::ServerInfo => info::row().map(Held::Info),
        Toggle::ShowHiddenThings => paused::hooks().map(Held::Paused),
        Toggle::ShowHiddenChannels => hidden::hooks().map(Held::Hidden),
    }
    .map_err(Unavailable)
}

fn sync() -> Status {
    let status = SWITCHBOARD.with_borrow_mut(|switchboard| switchboard.sync(host::wanted, enable));
    if !is_on(Toggle::ServerInfo) {
        info::close();
    }
    if !is_on(Toggle::PermissionsViewer) {
        permissions::close();
    }
    if !is_on(Toggle::ShowHiddenThings) {
        paused::forget();
    }
    let chosen = if is_on(Toggle::OverrideForumDefaults) {
        forums::chosen()
    } else {
        Vec::new()
    };
    drop(FORUMS.replace(chosen));
    let applied = SWITCHBOARD.with_borrow(|switchboard| {
        if let Some(Held::Hidden(hooks)) = switchboard.held(Toggle::ShowHiddenChannels) {
            return hooks.apply();
        }
        hidden::forget();
        Ok(())
    });
    if let Err(reason) = applied {
        write(Level::Warn, &format!("hidden channels: {reason}"));
    }
    status
}

async fn load() {
    if is_on(Toggle::ShowHiddenThings) && paused::load().await {
        redraw(None);
    }
}

struct ServerTools;

module! {
    tags: Hook,
    impl Plugin for ServerTools {
        async fn init() -> Result<(), String> {
            let mut settings = vec![info::sorting()];
            settings.extend(hidden::settings());
            settings.extend(forums::settings());
            host::define(settings);
            host::report(&sync());
            load().await;
            Ok(())
        }

        async fn setting_changed(_key: String, _value: Value) {
            let was = is_on(Toggle::ShowHiddenThings);
            host::report(&sync());
            if !was {
                load().await;
            }
        }

        async fn account_switched(_user: u64) {
            info::close();
            hidden::close();
            permissions::close();
            host::report(&sync());
            load().await;
        }

        async fn gateway_event(tag: Hook, payload: &Payload) {
            if tag == Hook::HiddenVoice {
                return hidden::voice_changed().await;
            }
            if tag == Hook::PausedUpdate && let Some(guild) = paused::updated(payload).await {
                redraw(Some(guild));
            }
        }

        fn render(tag: Hook, id: u64) -> Option<Rendered> {
            (tag == Hook::PausedTooltip).then(|| paused::render(id)).flatten()
        }

        async fn ui_event(tag: Hook, event: UiEvent, _place: Place) {
            match (tag, event) {
                (Hook::InfoTabs, UiEvent::Input(value)) => info::picked(&value),
                (Hook::InfoDialog, UiEvent::Dismissed) => info::close(),
                (Hook::InfoOwner, UiEvent::Press) => info::open_owner(),
                (Hook::Row(index), UiEvent::Press) if index >= permissions::ENTRIES => {
                    permissions::pressed(index);
                }
                (Hook::Row(index), UiEvent::Press) => info::open_person(index),
                (Hook::RightsDialog, UiEvent::Dismissed) => permissions::close(),
                (Hook::InfoIcon | Hook::InfoBanner, UiEvent::Press) => {
                    info::enlarge(tag == Hook::InfoIcon);
                }
                (Hook::InfoLarge, UiEvent::Press) => info::picked("server"),
                (Hook::HiddenAway, UiEvent::Press) => hidden::turn_open(),
                (Hook::HiddenPage, UiEvent::Dismissed) => hidden::close(),
                _ => {}
            }
        }

        async fn menu_action(tag: Hook, _child: Option<u32>, target: MenuTarget, id: u64) {
            match (tag, target) {
                (Hook::ServerInfo, MenuTarget::Guild) => info::show(id).await,
                (Hook::Rights, target) => permissions::show(target, id).await,
                (Hook::HiddenAway | Hook::HiddenBack, MenuTarget::Guild) => hidden::turn(id),
                (Hook::HiddenPress, MenuTarget::Channel) => hidden::show(id).await,
                _ => {}
            }
        }

        fn menu_action_visible(tag: Hook, target: MenuTarget, id: u64) -> bool {
            if tag == Hook::Rights {
                return permissions::row_shown(target);
            }
            hidden::row_shown(tag, id)
        }
    }
}
