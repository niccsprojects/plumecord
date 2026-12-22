mod links;
mod players;
mod previews;

use std::cell::RefCell;

use exports::sunbird::plugin::rewrite_handler::Verdict;
use plumecord_sdk::{Status, Switchboard, Unavailable};
use previews::Hooks;
use sunbird::plugin::discord::Request;
use sunbird::plugin::entities::Body;
use sunbird::plugin::gateway::Payload;
use sunbird::plugin::settings::Value;

include!(concat!(env!("OUT_DIR"), "/module.rs"));

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
    Create,
    Update,
    Delete,
    History,
    Load,
    Again,
}

#[expect(dead_code, reason = "hooks stay while their toggle holds them")]
enum Held {
    Previews(Hooks),
    Players,
}

thread_local! {
    static SWITCHBOARD: RefCell<Switchboard<Toggle, Held>> = RefCell::new(Switchboard::new());
}

fn is_on(toggle: Toggle) -> bool {
    SWITCHBOARD.with_borrow(|switchboard| switchboard.is_on(toggle))
}

fn enable(toggle: Toggle) -> Result<Held, Unavailable> {
    match toggle {
        Toggle::MessageLinkEmbeds => previews::hooks().map(Held::Previews).map_err(Unavailable),
        Toggle::BetterYouTubeEmbeds => players::youtube()
            .map(|()| Held::Players)
            .map_err(Unavailable::from),
        Toggle::FixSpotifyEmbeds => players::spotify()
            .map(|()| Held::Players)
            .map_err(Unavailable::from),
    }
}

fn sync() -> Status {
    let status = SWITCHBOARD.with_borrow_mut(|switchboard| switchboard.sync(host::wanted, enable));
    if !is_on(Toggle::MessageLinkEmbeds) {
        previews::take_back();
    }
    players::sync();
    status
}

struct Module;

module! {
    tags: Hook,
    impl Plugin for Module {
        async fn init() -> Result<(), String> {
            let mut settings = previews::settings();
            settings.extend(players::settings());
            host::define(settings);
            host::report(&sync());
            Ok(())
        }

        async fn setting_changed(_key: String, _value: Value) {
            host::report(&sync());
        }

        async fn account_switched(_user: u64) {
            previews::forget();
            host::report(&sync());
        }

        fn rewrite(tag: Hook, payload: &Payload) -> Verdict {
            previews::rewrite(tag, payload)
        }

        async fn discord_response(_tag: Hook, request: Request, status: u16, body: &Body) {
            previews::history(request.channel, status, body).await;
        }

        async fn deferred(tag: Hook, id: u64) {
            match tag {
                Hook::Load => previews::load().await,
                Hook::Again => previews::again(id).await,
                _ => {}
            }
        }
    }
}
