use std::cell::RefCell;

use plumecord_sdk::Relationships;

use crate::sunbird::plugin::gateway::{Payload, Subscription};
use crate::sunbird::plugin::host::current_user;
use crate::{Hook, Toggle, is_on, previews, relationships, replies};

thread_local! {
    static KNOWN: RefCell<Relationships> = const { RefCell::new(Relationships::new()) };
    static HELD: RefCell<Vec<Subscription>> = const { RefCell::new(Vec::new()) };
}

pub async fn sync() {
    let wanted = is_on(Toggle::MessageLinkTooltip) || is_on(Toggle::MessageLinkEmbeds);
    if !wanted {
        HELD.take();
        KNOWN.set(Relationships::new());
        return;
    }
    if HELD.with_borrow(Vec::is_empty) {
        HELD.set(relationships::follow(Hook::People.into()).unwrap_or_default());
    }
    if !KNOWN.with_borrow(|known| known.knows(current_user()))
        && relationships::load(&KNOWN).await.is_ok()
    {
        show_again().await;
    }
}

pub async fn changed(payload: &Payload) {
    relationships::take(&KNOWN, payload);
    show_again().await;
    if relationships::settle(&KNOWN).await.is_ok() {
        show_again().await;
    }
}

async fn show_again() {
    replies::redraw(None);
    previews::refresh().await;
}

pub fn left_out(user: Option<u64>) -> bool {
    user.is_some_and(|user| {
        KNOWN.with_borrow(|known| {
            known
                .get(user)
                .is_some_and(|person| person.blocked() || person.ignored)
        })
    })
}
