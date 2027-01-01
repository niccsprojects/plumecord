mod counts;
mod dms;
mod folders;
mod hide;
mod icons;
mod names;
mod nodes;
mod tally;
mod words;

use std::cell::RefCell;

use exports::sunbird::plugin::ui_handler::Event as UiEvent;
use plumecord_sdk::{Status, Switchboard, ToggleSet, Unavailable};
use sunbird::plugin::discord::Request;
use sunbird::plugin::entities::Body;
use sunbird::plugin::gateway::Payload;
use sunbird::plugin::settings::{Spec, Value};
use sunbird::plugin::tweaks::{Held as Switch, take};
use sunbird::plugin::types::Place;
use sunbird::plugin::ui::{Action, MenuTarget, Rendered};

include!(concat!(env!("OUT_DIR"), "/module.rs"));

plumecord_sdk::fields!(crate::sunbird::plugin);
plumecord_sdk::json!(crate::sunbird::plugin);
plumecord_sdk::parts!(crate::sunbird::plugin);
plumecord_sdk::relationships!(crate::sunbird::plugin);
plumecord_sdk::rows!(crate::sunbird::plugin);

plumecord_sdk::tags! {
    enum Hook {
        Part,
        HideServer,
        HideFolder,
        Mention,
        Read,
        Ready,
        Left,
        HiddenButton,
        HiddenWindow,
        HiddenDone,
        ShowAll,
        FolderIcon,
        IconWindow,
        IconFile,
        IconTyped,
        IconGone,
        IconDone,
        Peek,
        Unanswered,
        LookUp,
        Minute,
        Said,
        Edited,
        Deleted,
        Opened,
        SignedIn,
        Blocked,
        Leave,
        Mark,
        Count,
        CountSaid,
        CountDeleted,
        CountRead,
        CountNewest,
        CountPeople,
        CountReady,
        KeepName,
        CleanName,
        ..Pick
    }
}

struct Part {
    key: &'static str,
    title: &'static str,
    about: &'static str,
    on: bool,
    switch: &'static str,
}

const FOLDERS: [Part; 7] = [
    Part {
        key: "sidebar",
        title: "Folder bar",
        about: "Open folders get a bar of their own beside the server list",
        on: true,
        switch: "folder-column",
    },
    Part {
        key: "keepIcons",
        title: "Keep the small icons",
        about: "With the bar on, an open folder still shows its servers small in the list",
        on: false,
        switch: "folder-keep-icons",
    },
    Part {
        key: "closeOthers",
        title: "One folder at a time",
        about: "Opening a folder closes the others",
        on: false,
        switch: "folder-close-others",
    },
    Part {
        key: "forceOpen",
        title: "Open with its server",
        about: "Going to a server opens the folder it is in",
        on: false,
        switch: "folder-force-open",
    },
    Part {
        key: "closeServerFolder",
        title: "Close after picking a server",
        about: "Picking a server in an open folder closes that folder",
        on: false,
        switch: "folder-close-selected",
    },
    Part {
        key: "closeAllFolders",
        title: "Close when you go elsewhere",
        about: "A server outside of folders, Home or a DM closes every folder",
        on: false,
        switch: "folder-close-outside",
    },
    Part {
        key: "closeAllHomeButton",
        title: "Close with the Home button",
        about: "A click on Home closes every folder",
        on: false,
        switch: "folder-close-home",
    },
];

const PLAIN_ICONS: &str = "plain-folder-icons";
const MEMBER_LIST: &str = "resize-member-list";
const NOT_HERE: &str = "Not in this Discord version yet";

#[derive(Default)]
enum Slot {
    #[default]
    Off,
    On(#[allow(dead_code)] Switch),
    Missing,
}

#[expect(dead_code, reason = "each stays while its toggle holds it")]
enum Held {
    Parts,
    Plain(Switch),
    MemberList(Switch),
    Hiding(hide::Hooks),
    Icons(Action),
    Counts(counts::Counts),
}

thread_local! {
    static SWITCHBOARD: RefCell<Switchboard<Toggle, Held>> = RefCell::new(Switchboard::new());
    static PARTS: RefCell<[Slot; FOLDERS.len()]> = RefCell::default();
}

fn settings(missing: [bool; FOLDERS.len()]) -> Vec<Spec> {
    FOLDERS
        .iter()
        .zip(missing)
        .map(|(part, missing)| {
            let about = if missing { NOT_HERE } else { part.about };
            fields::switch(part.key, part.title, about, part.on)
        })
        .chain(dms::settings())
        .chain(counts::settings())
        .chain(names::settings())
        .collect()
}

fn missing() -> [bool; FOLDERS.len()] {
    PARTS.with_borrow(|slots| slots.each_ref().map(|slot| matches!(slot, Slot::Missing)))
}

fn is_on(toggle: Toggle) -> bool {
    SWITCHBOARD.with_borrow(|switchboard| switchboard.is_on(toggle))
}

fn counts(use_them: impl FnOnce(&counts::Counts)) {
    SWITCHBOARD.with_borrow(|switchboard| {
        if let Some(Held::Counts(counts)) = switchboard.held(Toggle::UnreadCountBadge) {
            use_them(counts);
        }
    });
}

fn enable(toggle: Toggle) -> Result<Held, Unavailable> {
    match toggle {
        Toggle::PlainFolderIcon => take(PLAIN_ICONS).map(Held::Plain).map_err(|_| {
            "The folder icons were not found in this Discord version, so they stay as they are"
                .into()
        }),
        Toggle::ResizeMemberList => take(MEMBER_LIST).map(Held::MemberList).map_err(|_| {
            "The member list's edge was not found in this Discord version, so its width stays"
                .into()
        }),
        Toggle::BetterFolders => Ok(Held::Parts),
        Toggle::HideServers => hide::hooks().map(Held::Hiding).map_err(Unavailable),
        Toggle::CustomFolderIcons => icons::menu_row().map(Held::Icons).map_err(Unavailable),
        Toggle::UnreadCountBadge => counts::hooks().map(Held::Counts).map_err(Unavailable),
        Toggle::CleanChannelName => names::found().map(|()| Held::Parts).map_err(Unavailable),
        Toggle::MessagePeek | Toggle::Ghosted => {
            dms::row().map(|()| Held::Parts).map_err(Unavailable)
        }
    }
}

fn sync() -> Status {
    let on = host::wanted(Toggle::BetterFolders);
    let before = missing();
    let (wanted, held) = PARTS.with_borrow_mut(|slots| {
        let (mut wanted, mut held) = (0, 0);
        for (slot, part) in slots.iter_mut().zip(&FOLDERS) {
            if !on || !fields::is_on(part.key) {
                if !matches!(slot, Slot::Missing) {
                    *slot = Slot::Off;
                }
                continue;
            }
            if matches!(slot, Slot::Off) {
                *slot = take(part.switch).map_or(Slot::Missing, Slot::On);
            }
            wanted += 1;
            held += usize::from(matches!(slot, Slot::On(_)));
        }
        (wanted, held)
    });
    let after = missing();
    if after != before {
        host::define(settings(after));
    }
    let mut status =
        SWITCHBOARD.with_borrow_mut(|switchboard| switchboard.sync(host::wanted, enable));
    if wanted > 0 && held == 0 {
        let reason = "What you chose here is not in this Discord version yet";
        status
            .unavailable
            .push((Toggle::BetterFolders.id(), reason.to_owned()));
    }
    if is_on(Toggle::HideServers) {
        hide::start();
    } else {
        hide::stop();
    }
    if is_on(Toggle::CustomFolderIcons) {
        icons::start();
    } else {
        icons::stop();
    }
    if !is_on(Toggle::UnreadCountBadge) {
        counts::forget();
    }
    names::sync(is_on(Toggle::CleanChannelName));
    dms::sync();
    status
}

struct Module;

module! {
    tags: Hook,
    impl Plugin for Module {
        async fn init() -> Result<(), String> {
            host::define(settings(missing()));
            host::report(&sync());
            hide::refresh().await;
            Ok(())
        }

        async fn setting_changed(_key: String, _value: Value) {
            let was = is_on(Toggle::HideServers);
            host::report(&sync());
            counts(counts::Counts::redraw);
            if !was {
                hide::refresh().await;
            }
        }

        async fn account_switched(_user: u64) {
            hide::close();
            icons::close();
            dms::switched();
            counts::switched();
            host::report(&sync());
            hide::refresh().await;
        }

        async fn gateway_event(tag: Hook, payload: &Payload) {
            match tag {
                Hook::Said
                | Hook::Edited
                | Hook::Deleted
                | Hook::Opened
                | Hook::SignedIn
                | Hook::Blocked => dms::heard(tag, payload).await,
                Hook::CountSaid
                | Hook::CountDeleted
                | Hook::CountRead
                | Hook::CountNewest
                | Hook::CountPeople
                | Hook::CountReady => counts::heard(tag, payload),
                _ => hide::heard(tag, payload).await,
            }
        }

        fn render(tag: Hook, id: u64) -> Option<Rendered> {
            if tag == Hook::Count {
                return counts::render(id);
            }
            dms::render(tag, id)
        }

        async fn discord_response(tag: Hook, request: Request, status: u16, _body: &Body) {
            if tag == Hook::CountRead {
                counts::own_request(&request, status);
            }
        }

        async fn deferred(tag: Hook, id: u64) {
            match tag {
                Hook::LookUp => dms::load().await,
                Hook::Minute => dms::minute(id).await,
                Hook::Count => {
                    counts::gather().await;
                    counts(counts::Counts::redraw_changed);
                }
                Hook::CountReady if is_on(Toggle::UnreadCountBadge) => {
                    if counts::learn(id).await {
                        counts(counts::Counts::redraw);
                    }
                }
                _ => {}
            }
        }

        fn menu_action_visible(tag: Hook, _target: MenuTarget, id: u64) -> bool {
            match tag {
                Hook::KeepName | Hook::CleanName => names::row_shown(tag, id),
                _ => dms::row_shown(tag, id),
            }
        }

        async fn menu_action(tag: Hook, _child: Option<u32>, _target: MenuTarget, id: u64) {
            match tag {
                Hook::HideServer => hide::hide(hide::Place::Server(id)).await,
                Hook::HideFolder => hide::hide(hide::Place::Folder(id)).await,
                Hook::Leave => dms::skip(id, true),
                Hook::Mark => dms::skip(id, false),
                Hook::KeepName | Hook::CleanName => names::keep(id, tag == Hook::KeepName),
                Hook::FolderIcon => {
                    hide::close();
                    icons::open(id).await;
                }
                _ => {}
            }
        }

        async fn ui_event(tag: Hook, event: UiEvent, _place: Place) {
            match (tag, &event) {
                (Hook::HiddenButton, UiEvent::Press) => {
                    icons::close();
                    hide::open().await;
                }
                (Hook::HiddenDone | Hook::ShowAll, UiEvent::Press)
                | (Hook::HiddenWindow, UiEvent::Dismissed) => hide::pressed(tag).await,
                (Hook::Pick(_), UiEvent::Press) if !icons::is_open() => hide::pressed(tag).await,
                _ => icons::event(tag, event).await,
            }
        }
    }
}
