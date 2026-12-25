mod faces;
mod reactors;

use std::cell::RefCell;

use plumecord_sdk::{Status, Switchboard, Unavailable};
use sunbird::plugin::discord::Request;
use sunbird::plugin::entities::Body;
use sunbird::plugin::gateway::Payload;
use sunbird::plugin::settings::Value;
use sunbird::plugin::tweaks::{Held as Switch, take};
use sunbird::plugin::ui::Rendered;

use reactors::Watch;

include!(concat!(env!("OUT_DIR"), "/module.rs"));

plumecord_sdk::fields!(crate::sunbird::plugin);
plumecord_sdk::json!(crate::sunbird::plugin);
plumecord_sdk::relationships!(crate::sunbird::plugin);

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
    Faces,
    Read,
    Look,
    Add,
    AddMany,
    Remove,
    Clear,
    ClearEmoji,
    Delete,
    Ready,
    Person,
}

enum Held {
    Reactors(Watch),
    #[expect(dead_code, reason = "a switch stays while its toggle holds it")]
    Switch(Switch),
}

thread_local! {
    static SWITCHBOARD: RefCell<Switchboard<Toggle, Held>> = RefCell::new(Switchboard::new());
}

fn enable(toggle: Toggle) -> Result<Held, Unavailable> {
    match toggle {
        Toggle::WhoReacted => reactors::watch().map(Held::Reactors),
        Toggle::StickerPaste => take("sticker-paste").map(Held::Switch).map_err(|_| {
            "the place where a sticker is picked was not found in this Discord version, so \
             Discord sends stickers as usual"
                .into()
        }),
        Toggle::FavoriteEmojiFirst => {
            take("favorite-emoji-first").map(Held::Switch).map_err(|_| {
                "the emoji list was not found in this Discord version, so it keeps its order".into()
            })
        }
        Toggle::BetterGifPicker => take("gif-favorites-first").map(Held::Switch).map_err(|_| {
            "the GIF picker was not found in this Discord version, so it opens as always".into()
        }),
    }
}

fn sync() -> Status {
    SWITCHBOARD.with_borrow_mut(|switchboard| switchboard.sync(host::wanted, enable))
}

fn redraw(id: Option<u64>) {
    SWITCHBOARD.with_borrow(|switchboard| {
        if let Some(Held::Reactors(watch)) = switchboard.held(Toggle::WhoReacted) {
            watch.redraw(id);
        }
    });
}

fn is_watching() -> bool {
    SWITCHBOARD.with_borrow(|switchboard| switchboard.held(Toggle::WhoReacted).is_some())
}

struct Module;

module! {
    tags: Hook,
    impl Plugin for Module {
        async fn init() -> Result<(), String> {
            host::define(reactors::settings());
            host::report(&sync());
            reactors::limit();
            reactors::know_people().await;
            Ok(())
        }

        async fn setting_changed(key: String, _value: Value) {
            host::report(&sync());
            if reactors::limit() || key == reactors::CLICKABLE {
                redraw(None);
            }
            reactors::know_people().await;
        }

        async fn account_switched(_user: u64) {
            reactors::forget();
            redraw(None);
            host::report(&sync());
            reactors::know_people().await;
        }

        fn render(_tag: Hook, id: u64) -> Option<Rendered> {
            reactors::render(id)
        }

        async fn gateway_event(tag: Hook, payload: &Payload) {
            if tag == Hook::Person {
                reactors::person(payload).await;
            } else {
                reactors::event(tag, &payload.json()).await;
            }
        }

        async fn discord_response(_tag: Hook, request: Request, status: u16, body: &Body) {
            if status == 200
                && let Some(id) = reactors::read(&request, body)
            {
                redraw(Some(id));
            }
        }

        async fn deferred(_tag: Hook, id: u64) {
            reactors::look(id).await;
        }
    }
}
