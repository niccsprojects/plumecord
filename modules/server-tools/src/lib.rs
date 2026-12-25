mod info;
mod paused;

use std::cell::RefCell;

use exports::sunbird::plugin::ui_handler::Event as UiEvent;
use plumecord_sdk::{Status, Switchboard, Unavailable};
use sunbird::plugin::gateway::Payload;
use sunbird::plugin::settings::Value;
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
        ..InfoPerson
    }
}

#[expect(dead_code, reason = "the menu row stays while its toggle holds it")]
enum Held {
    Info(Action),
    Paused(paused::Hooks),
}

thread_local! {
    static SWITCHBOARD: RefCell<Switchboard<Toggle, Held>> = RefCell::new(Switchboard::new());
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
        Toggle::ServerInfo => info::row().map(Held::Info),
        Toggle::ShowHiddenThings => paused::hooks().map(Held::Paused),
    }
    .map_err(Unavailable)
}

fn sync() -> Status {
    let status = SWITCHBOARD.with_borrow_mut(|switchboard| switchboard.sync(host::wanted, enable));
    if !is_on(Toggle::ServerInfo) {
        info::close();
    }
    if !is_on(Toggle::ShowHiddenThings) {
        paused::forget();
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
            host::define(vec![info::sorting()]);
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
            host::report(&sync());
            load().await;
        }

        async fn gateway_event(tag: Hook, payload: &Payload) {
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
                (Hook::InfoPerson(index), UiEvent::Press) => info::open_person(index),
                (Hook::InfoIcon | Hook::InfoBanner, UiEvent::Press) => {
                    info::enlarge(tag == Hook::InfoIcon);
                }
                (Hook::InfoLarge, UiEvent::Press) => info::picked("server"),
                _ => {}
            }
        }

        async fn menu_action(tag: Hook, _child: Option<u32>, target: MenuTarget, id: u64) {
            if tag == Hook::ServerInfo && target == MenuTarget::Guild {
                info::show(id).await;
            }
        }
    }
}
