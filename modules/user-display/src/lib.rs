mod chat_marks;
mod name_colors;
mod platforms;
mod presence;
mod role_art;
mod role_members;
mod roles;
mod tag_rules;
mod tags;
mod time_zones;
mod typing;

use std::cell::RefCell;

use exports::sunbird::plugin::ui_handler::Event as UiEvent;
use plumecord_sdk::{Status, Switchboard, Unavailable};
use sunbird::plugin::gateway::{Filter, Payload, Subscription, subscribe};
use sunbird::plugin::log::{Level, write};
use sunbird::plugin::settings::{Spec, Value, get as setting};
use sunbird::plugin::tweaks::{Held as Switch, take};
use sunbird::plugin::types::Place;
use sunbird::plugin::ui::{Action, MenuTarget, Rendered};

include!(concat!(env!("OUT_DIR"), "/module.rs"));

plumecord_sdk::fields!(crate::sunbird::plugin);
plumecord_sdk::parts!(crate::sunbird::plugin);
plumecord_sdk::json!(crate::sunbird::plugin);
plumecord_sdk::rows!(crate::sunbird::plugin);

const AT_SYMBOL: &str = "showAtSymbol";

plumecord_sdk::tags! {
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
        ChatRoles,
        ChatBadges,
        HideRole,
        ShowRole,
        NamePicked,
        NameSteady,
        NameRow,
        NameDialog,
        NamePart,
        NamePicker,
        NameSave,
        NameReset,
        NameBack,
        ZoneRow,
        ZoneCard,
        ZoneTab,
        ZoneTick,
        ZoneBeside,
        ZoneDialog,
        ZonePart,
        ZoneSearch,
        ZoneRemove,
        ZoneBack,
        ZoneBots,
        ..Row
    }
}

#[expect(dead_code, reason = "hooks stay while their toggle holds them")]
enum Held {
    Platforms,
    Switch(Switch),
    Roles(roles::Menu),
    NameColors(Option<Action>),
    TimeZones(Action),
    ChatRoles(Vec<(Switch, Action)>),
    ChatBadges,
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
        Toggle::IrcColors => name_colors::enable().map(Held::NameColors),
        Toggle::Timezones => time_zones::enable().map(Held::TimeZones),
        Toggle::PlatformIndicators => platforms::enable()
            .map(|()| Held::Platforms)
            .map_err(Unavailable),
        Toggle::MoreUserTags => tags::enable().map(Held::Switch).map_err(Unavailable),
        Toggle::ShowRolesInChat => tags::enable_roles()
            .map(|()| Held::ChatRoles(roles::hiding()))
            .map_err(Unavailable),
        Toggle::ShowBadgesInChat => tags::enable_badges()
            .map(|()| Held::ChatBadges)
            .map_err(Unavailable),
        Toggle::BetterRoleContext => roles::enable().map(Held::Roles).map_err(Unavailable),
        Toggle::ForceOwnerCrown => switch(
            "force-owner-crown",
            "the crown in the member list was not found in this Discord version",
        ),
        Toggle::MentionAvatars => switch(
            "mention-avatars",
            "the mentions in messages were not found in this Discord version",
        ),
        Toggle::AlwaysAnimate => switch(
            "always-animate",
            "the moving pictures were not found in this Discord version",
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

fn follow(events: &[(Hook, &str)], what: &str) -> Vec<Subscription> {
    events
        .iter()
        .filter_map(|&(hook, event)| {
            subscribe(hook.into(), event, Filter::default())
                .inspect_err(|err| {
                    write(
                        Level::Warn,
                        &format!("{what}: {event} is not tracked: {err:?}"),
                    );
                })
                .ok()
        })
        .collect()
}

fn at_symbol() -> Spec {
    fields::switch(
        AT_SYMBOL,
        "Show the @",
        "In front of names with a picture",
        true,
    )
}

fn sync_at_symbol() {
    let hidden =
        is_on(Toggle::MentionAvatars) && matches!(setting(AT_SYMBOL), Value::Switch(false));
    NO_AT.with_borrow_mut(|held| host::hold(held, hidden, "mention-no-at"));
}

async fn sync() -> Status {
    let had_roles = is_on(Toggle::BetterRoleContext);
    let status = SWITCHBOARD.with_borrow_mut(|switchboard| switchboard.sync(host::wanted, enable));
    platforms::sync();
    tags::sync();
    name_colors::sync();
    time_zones::sync();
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
            settings.extend(chat_marks::settings());
            settings.extend(roles::settings());
            settings.extend(typing::settings());
            settings.extend(name_colors::settings());
            settings.extend(time_zones::settings());
            host::define(settings);
            host::report(&sync().await);
            Ok(())
        }

        async fn setting_changed(_key: String, _value: Value) {
            host::report(&sync().await);
        }

        async fn setting_pressed(key: String) {
            if key == name_colors::LIST && is_on(Toggle::IrcColors) {
                name_colors::list().await;
            } else if key == time_zones::LIST && is_on(Toggle::Timezones) {
                time_zones::list().await;
            }
        }

        async fn account_switched(user: u64) {
            name_colors::close();
            time_zones::switched();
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
                Hook::TagMessages
                | Hook::TagLists
                | Hook::TagProfiles
                | Hook::ChatRoles
                | Hook::ChatBadges => tags::render(tag, id),
                Hook::NamePicked | Hook::NameSteady => name_colors::render(tag, id),
                Hook::ZoneCard | Hook::ZoneBeside => time_zones::render(tag, id),
                _ => platforms::render(tag, id),
            }
        }

        async fn deferred(tag: Hook, id: u64) {
            match tag {
                Hook::TagAsk => tags::ask().await,
                Hook::Supplemental => platforms::settled(id).await,
                Hook::ZoneTick => time_zones::tick(id).await,
                Hook::ZoneBots => time_zones::learn_bots(id).await,
                _ => platforms::ask().await,
            }
        }

        async fn ui_event(tag: Hook, event: UiEvent, _place: Place) {
            match (tag, event) {
                (Hook::Page, UiEvent::Dismissed) => roles::close(),
                (Hook::RoleMembers, UiEvent::Dismissed) => role_members::close(),
                (Hook::Row(index), UiEvent::Press) if index >= time_zones::PLACES => {
                    time_zones::row(index).await;
                }
                (Hook::Row(index), UiEvent::Press) if index >= name_colors::PEOPLE => {
                    name_colors::person(index).await;
                }
                (Hook::Row(index), UiEvent::Press) => role_members::open_person(index),
                (
                    tag @ (Hook::ZoneTab
                    | Hook::ZoneSearch
                    | Hook::ZoneRemove
                    | Hook::ZoneBack
                    | Hook::ZoneDialog),
                    event,
                ) => time_zones::event(tag, event).await,
                (tag, event) => name_colors::event(tag, event).await,
            }
        }

        fn menu_action_visible(tag: Hook, _target: MenuTarget, id: u64) -> bool {
            match tag {
                Hook::NameRow => true,
                Hook::ZoneRow => time_zones::fits(id),
                Hook::HideRole => tags::hides(id) == Some(false),
                Hook::ShowRole => tags::hides(id) == Some(true),
                _ => roles::shows(tag, id),
            }
        }

        async fn menu_action(tag: Hook, _child: Option<u32>, _target: MenuTarget, id: u64) {
            if tag == Hook::NameRow {
                name_colors::pick(id).await;
            } else if tag == Hook::ZoneRow {
                time_zones::pick(id).await;
            } else if tag == Hook::ViewMembers {
                role_members::show(id).await;
            } else if matches!(tag, Hook::HideRole | Hook::ShowRole) {
                if !chat_marks::hide(id, tag == Hook::HideRole) {
                    write(Level::Warn, "roles in chat: the hidden roles were not saved");
                }
                tags::sync();
            } else {
                roles::press(tag, id);
            }
        }
    }
}
