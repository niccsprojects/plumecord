mod links;
mod opening;
mod players;
mod previews;
mod replies;
mod rules;

use std::cell::RefCell;

use exports::sunbird::plugin::messages_handler::Verdict as SendVerdict;
use exports::sunbird::plugin::rewrite_handler::Verdict;
use plumecord_sdk::{Status, Switchboard, Unavailable};
use sunbird::plugin::discord::Request;
use sunbird::plugin::entities::{Body, Message};
use sunbird::plugin::gateway::Payload;
use sunbird::plugin::messages::{SendHook, hook_send};
use sunbird::plugin::settings::Value;
use sunbird::plugin::types::Place;
use sunbird::plugin::ui::Rendered;

include!(concat!(env!("OUT_DIR"), "/module.rs"));

plumecord_sdk::fields!(crate::sunbird::plugin);
plumecord_sdk::json!(crate::sunbird::plugin);

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
    Create,
    Update,
    Delete,
    History,
    Load,
    Again,
    Send,
    Tip,
    LinkTip,
    ReplyTip,
    Row,
    Search,
}

#[expect(dead_code, reason = "hooks stay while their toggle holds them")]
enum Held {
    Switches,
    Sending(SendHook),
}

thread_local! {
    static SWITCHBOARD: RefCell<Switchboard<Toggle, Held>> = RefCell::new(Switchboard::new());
}

fn is_on(toggle: Toggle) -> bool {
    SWITCHBOARD.with_borrow(|switchboard| switchboard.is_on(toggle))
}

fn enable(toggle: Toggle) -> Result<Held, Unavailable> {
    let ready = match toggle {
        Toggle::NormalizeMessageLinks => return Ok(Held::Sending(hook_send(Hook::Send.into()))),
        Toggle::MessageLinkEmbeds | Toggle::ValidReply => previews::watch(),
        Toggle::MessageLinkTooltip => replies::enable_tooltips(),
        Toggle::BetterYouTubeEmbeds => players::youtube().map_err(str::to_owned),
        Toggle::FixSpotifyEmbeds => players::spotify().map_err(str::to_owned),
        toggle => opening::enable(toggle).map_err(str::to_owned),
    };
    ready.map(|()| Held::Switches).map_err(Unavailable)
}

fn sync() -> Status {
    let status = SWITCHBOARD.with_borrow_mut(|switchboard| switchboard.sync(host::wanted, enable));
    previews::sync();
    replies::sync();
    players::sync();
    opening::sync_menu();
    status
}

struct Module;

module! {
    tags: Hook,
    impl Plugin for Module {
        async fn init() -> Result<(), String> {
            let mut settings = previews::settings();
            settings.extend(players::settings());
            settings.extend(replies::settings());
            settings.extend(opening::settings());
            host::define(settings);
            host::report(&sync());
            Ok(())
        }

        async fn setting_changed(_key: String, _value: Value) {
            host::report(&sync());
        }

        async fn account_switched(_user: u64) {
            previews::forget();
            replies::forget();
            host::report(&sync());
        }

        fn send(_tag: Hook, text: String, _place: Place) -> SendVerdict {
            links::normalize(&text).map_or(SendVerdict::Keep, SendVerdict::Replace)
        }

        fn render(tag: Hook, id: u64) -> Option<Rendered> {
            match tag {
                Hook::Row => previews::render_row(id),
                _ => replies::render(id),
            }
        }

        async fn message_action(tag: Hook, child: Option<u32>, message: &Message) {
            if tag == Hook::Search {
                opening::search(child, message);
            }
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
                Hook::Tip => replies::find(id).await,
                _ => {}
            }
        }
    }
}
