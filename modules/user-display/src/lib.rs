mod platforms;
mod presence;
mod role_art;
mod role_members;
mod roles;
mod tag_rules;
mod tags;
mod typing;

use std::cell::RefCell;

use exports::sunbird::plugin::ui_handler::Event as UiEvent;
use plumecord_sdk::{Status, Switchboard, Unavailable};
use sunbird::plugin::gateway::Payload;
use sunbird::plugin::settings::{Kind, Spec, SwitchSpec, Value, get as setting};
use sunbird::plugin::tweaks::{Held as Switch, take};
use sunbird::plugin::types::Place;
use sunbird::plugin::ui::{MenuTarget, Rendered};

include!(concat!(env!("OUT_DIR"), "/module.rs"));

const AT_SYMBOL: &str = "showAtSymbol";

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Hook {
    Presence,
    Listed,
    Members,
    Supplemental,
    Ready,
    Sessions,
    Lists,
    Profiles,
    Authors,
    Bots,
    Role,
    Server,
    CopyColor,
    ViewIcon,
    ViewMembers,
    Page,
    RoleMembers,
    TagMessages,
    TagLists,
    TagProfiles,
    TagAsk,
    TagNote,
    TagPerson,
    TagRole,
    TagServer,
    TagRoom,
    RolePerson(u32),
}

impl Hook {
    const PLAIN: [Self; 26] = [
        Self::Presence,
        Self::Listed,
        Self::Members,
        Self::Supplemental,
        Self::Ready,
        Self::Sessions,
        Self::Lists,
        Self::Profiles,
        Self::Authors,
        Self::Bots,
        Self::Role,
        Self::Server,
        Self::CopyColor,
        Self::ViewIcon,
        Self::ViewMembers,
        Self::Page,
        Self::RoleMembers,
        Self::TagMessages,
        Self::TagLists,
        Self::TagProfiles,
        Self::TagAsk,
        Self::TagNote,
        Self::TagPerson,
        Self::TagRole,
        Self::TagServer,
        Self::TagRoom,
    ];
    const FIRST_PERSON: u32 = 1 << 16;
}

impl From<Hook> for u32 {
    fn from(hook: Hook) -> Self {
        match hook {
            Hook::RolePerson(index) => Hook::FIRST_PERSON.saturating_add(index),
            plain => Hook::PLAIN
                .into_iter()
                .zip(0..)
                .find_map(|(hook, tag)| (hook == plain).then_some(tag))
                .unwrap_or(Self::MAX),
        }
    }
}

impl TryFrom<u32> for Hook {
    type Error = u32;

    fn try_from(tag: u32) -> Result<Self, u32> {
        if let Some(index) = tag.checked_sub(Self::FIRST_PERSON) {
            return Ok(Self::RolePerson(index));
        }
        let at = usize::try_from(tag).map_err(|_| tag)?;
        Self::PLAIN.get(at).copied().ok_or(tag)
    }
}

#[expect(dead_code, reason = "hooks stay while their toggle holds them")]
enum Held {
    Platforms,
    Switch(Switch),
    Roles(roles::Menu),
}

thread_local! {
    static NO_AT: RefCell<Option<Switch>> = const { RefCell::new(None) };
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
        Toggle::MoreUserTags => tags::enable().map(Held::Switch).map_err(Unavailable),
        Toggle::BetterRoleContext => roles::enable().map(Held::Roles).map_err(Unavailable),
        Toggle::ForceOwnerCrown => switch(
            "force-owner-crown",
            "the crown in the member list was not found in this Discord version",
        ),
        Toggle::MentionAvatars => switch(
            "mention-avatars",
            "the mentions in messages were not found in this Discord version",
        ),
        Toggle::ColorSighted => switch(
            "round-status-dots",
            "the status dots were not found in this Discord version",
        ),
        Toggle::TypingTweaks => switch(
            "typing-names",
            "the line that says who is typing was not found in this Discord version",
        ),
    }
}

fn at_symbol() -> Spec {
    Spec {
        key: AT_SYMBOL.to_owned(),
        title: "Show the @".to_owned(),
        description: Some("In front of names with a picture".to_owned()),
        kind: Kind::Switch(SwitchSpec {
            default: true,
            holds: None,
        }),
    }
}

fn sync_at_symbol() {
    let hidden =
        is_on(Toggle::MentionAvatars) && matches!(setting(AT_SYMBOL), Value::Switch(false));
    NO_AT.with_borrow_mut(|held| {
        if hidden != held.is_some() {
            *held = hidden.then(|| take("mention-no-at").ok()).flatten();
        }
    });
}

async fn sync() -> Status {
    let had_roles = is_on(Toggle::BetterRoleContext);
    let status = SWITCHBOARD.with_borrow_mut(|switchboard| switchboard.sync(host::wanted, enable));
    platforms::sync();
    tags::sync();
    sync_at_symbol();
    typing::sync(is_on(Toggle::TypingTweaks));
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
            settings.push(at_symbol());
            settings.extend(tags::settings());
            settings.extend(roles::settings());
            settings.extend(typing::settings());
            host::define(settings);
            host::report(&sync().await);
            Ok(())
        }

        async fn setting_changed(_key: String, _value: Value) {
            host::report(&sync().await);
        }

        async fn account_switched(user: u64) {
            platforms::switched(user);
            tags::switched();
            role_members::close();
            roles::load().await;
            host::report(&sync().await);
        }

        async fn gateway_event(tag: Hook, payload: &Payload) {
            match tag {
                Hook::Role | Hook::Server => roles::event(tag, payload),
                Hook::TagNote
                | Hook::TagPerson
                | Hook::TagRole
                | Hook::TagServer
                | Hook::TagRoom => tags::event(tag, payload),
                _ => platforms::event(tag, payload),
            }
        }

        fn render(tag: Hook, id: u64) -> Option<Rendered> {
            match tag {
                Hook::TagMessages | Hook::TagLists | Hook::TagProfiles => tags::render(tag, id),
                _ => platforms::render(tag, id),
            }
        }

        async fn deferred(tag: Hook, _id: u64) {
            if tag == Hook::TagAsk {
                tags::ask().await;
            } else {
                platforms::ask().await;
            }
        }

        async fn ui_event(tag: Hook, event: UiEvent, _place: Place) {
            match (tag, event) {
                (Hook::Page, UiEvent::Dismissed) => roles::close(),
                (Hook::RoleMembers, UiEvent::Dismissed) => role_members::close(),
                (Hook::RolePerson(index), UiEvent::Press) => role_members::open_person(index),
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
