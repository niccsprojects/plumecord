mod actions;
mod files;
mod transfer;

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};

use actions::{Activity, Person, ROWS, Row, StatusButton};
use plumecord_sdk::{Pacer, Status, Switchboard, Unavailable, retry_after_ms};
use sunbird::plugin::discord::{Interceptor, Method, Request, Route, get, observe};
use sunbird::plugin::entities::{Body, Message};
use sunbird::plugin::gateway::{Filter, Payload, Subscription, subscribe};
use sunbird::plugin::host::{now, sleep};
use sunbird::plugin::json::Value as Json;
use sunbird::plugin::log::{Level, write};
use sunbird::plugin::settings::Value;
use sunbird::plugin::tweaks::{Held as Switch, take};
use sunbird::plugin::types::Icon;
use sunbird::plugin::ui::{
    Action, Choice, MenuTarget, MessageAction, add_menu_action, copy, current_place, toast,
};
use sunbird_sdk::{Api, Event};

include!(concat!(env!("OUT_DIR"), "/module.rs"));

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
    Copy,
    Presence,
    Friends,
    Replaced,
    Members,
    List,
    Profile,
    Export,
    Download,
    CopyFile,
}

#[expect(
    dead_code,
    reason = "a switch or subscription stays while its toggle holds it"
)]
enum Held {
    Switch(Switch),
    Mention,
    Status(Vec<Subscription>),
    Colors(Interceptor),
    Save(Action, Switch),
    CopyFile(Action, Option<Switch>),
}

const GAP_MS: u64 = 1_000;
const MOST_PEOPLE: usize = 2_000;
const MOST_LINKS: usize = 32;
const COPY_TOGGLES: [Toggle; 3] = [
    Toggle::CopyUserMention,
    Toggle::CopyStatusUrls,
    Toggle::CopyProfileColors,
];
const NO_MENU: &str = "the menu on a person was not found in this Discord build";
const GONE: &str = "That link is no longer there";
const FAILED: &str = "Couldn't get the link from Discord";

type Colors = (u32, u32);

struct Links {
    user: u64,
    path: String,
    urls: Vec<String>,
}

#[derive(Default)]
struct People {
    activities: HashMap<u64, Vec<Activity>>,
    colors: HashMap<u64, Colors>,
    server_colors: HashMap<(u64, u64), Colors>,
    links: Vec<Links>,
    open: Option<(u64, Vec<StatusButton>)>,
}

thread_local! {
    static SWITCHBOARD: RefCell<Switchboard<Toggle, Held>> = RefCell::new(Switchboard::new());
    static COPY_ROW: RefCell<Option<Action>> = const { RefCell::new(None) };
    static PEOPLE: RefCell<People> = RefCell::new(People::default());
    static PACER: RefCell<Pacer> = RefCell::new(Pacer::new(GAP_MS));
    static SAID: RefCell<HashSet<&'static str>> = RefCell::new(HashSet::new());
}

fn say_once(level: Level, text: &'static str) {
    if SAID.with_borrow_mut(|said| said.insert(text)) {
        write(level, text);
    }
}

fn is_on(toggle: Toggle) -> bool {
    SWITCHBOARD.with_borrow(|switchboard| switchboard.is_on(toggle))
}

fn put<K: Eq + Hash, V>(map: &mut HashMap<K, V>, key: K, value: V) {
    if map.len() >= MOST_PEOPLE && !map.contains_key(&key) {
        map.clear();
    }
    map.insert(key, value);
}

fn copy_row() -> MessageAction {
    let row = |index| Choice {
        label: String::new(),
        icon: matches!(Row::at(index), Some(Row::ProfileLink | Row::Status(_)))
            .then(|| Icon::Mana("Link".to_owned())),
        danger: false,
    };
    MessageAction {
        row: Choice {
            label: "Copy".to_owned(),
            icon: Some(Icon::Mana("Copy".to_owned())),
            danger: false,
        },
        priority: 0,
        conditional: true,
        children: (0..ROWS).map(row).collect(),
    }
}

fn add_copy_row() -> Result<(), Unavailable> {
    COPY_ROW.with_borrow_mut(|held| {
        if held.is_none() {
            let row = add_menu_action(Hook::Copy.into(), MenuTarget::User, &copy_row())
                .map_err(|_| Unavailable::from(NO_MENU))?;
            *held = Some(row);
        }
        Ok(())
    })
}

fn presences() -> Result<Vec<Subscription>, Unavailable> {
    let all = Filter {
        channel: None,
        guild: None,
        author: None,
    };
    let presence = subscribe(Hook::Presence.into(), Event::PresenceUpdate.name(), all)
        .map_err(|_| Unavailable::from("this Discord build does not say what people are doing"))?;
    let mut held = vec![presence];
    for (hook, event) in [
        (Hook::Friends, Event::ReadySupplemental.name()),
        (Hook::Replaced, "PRESENCES_REPLACE"),
        (Hook::Members, "GUILD_MEMBERS_CHUNK"),
        (Hook::List, "GUILD_MEMBER_LIST_UPDATE"),
    ] {
        match subscribe(hook.into(), event, all) {
            Ok(subscription) => held.push(subscription),
            Err(err) => write(
                Level::Warn,
                &format!("copy menu: {event} is not read ({err:?})"),
            ),
        }
    }
    Ok(held)
}

fn enable(toggle: Toggle) -> Result<Held, Unavailable> {
    match toggle {
        Toggle::FullSearchContext => take("full-search-context").map(Held::Switch).map_err(|_| {
            Unavailable::from(
                "the menu of search results was not found in this Discord build, so it stays short",
            )
        }),
        Toggle::CopyUserMention => add_copy_row().map(|()| Held::Mention),
        Toggle::CopyStatusUrls => {
            add_copy_row()?;
            presences().map(Held::Status)
        }
        Toggle::CopyProfileColors => {
            add_copy_row()?;
            Ok(Held::Colors(observe(
                Hook::Profile.into(),
                &Route {
                    method: Some(Method::Get),
                    endpoint: Api::Profile.into(),
                },
            )))
        }
        Toggle::ExportMessages => {
            transfer::export_row().map(|(row, switch)| Held::Save(row, switch))
        }
        Toggle::DownloadAllAttachments => {
            transfer::download_row().map(|(row, switch)| Held::Save(row, switch))
        }
        Toggle::CopyFileContents => {
            transfer::copy_button().map(|(row, beside)| Held::CopyFile(row, beside))
        }
    }
}

fn sync() -> Status {
    let status = SWITCHBOARD.with_borrow_mut(|switchboard| switchboard.sync(host::wanted, enable));
    if !COPY_TOGGLES.into_iter().any(is_on) {
        COPY_ROW.take();
    }
    transfer::sync();
    PEOPLE.with_borrow_mut(|people| {
        if !is_on(Toggle::CopyStatusUrls) {
            people.activities.clear();
            people.links.clear();
            people.open = None;
        }
        if !is_on(Toggle::CopyProfileColors) {
            people.colors.clear();
            people.server_colors.clear();
        }
    });
    status
}

fn items(json: &Json, key: &str) -> Vec<Json> {
    json.get(key).map_or_default(|list| list.items())
}

fn user_of(json: &Json) -> Option<u64> {
    json.get("user_id")
        .or_else(|| json.get("user")?.get("id"))?
        .unsigned()
}

fn activity(json: &Json) -> Option<Activity> {
    let buttons = items(json, "buttons")
        .iter()
        .map(|label| label.text().unwrap_or_default())
        .collect::<Vec<_>>();
    if buttons.is_empty() {
        return None;
    }
    Some(Activity {
        session: json.get("session_id")?.text()?,
        application: json.get("application_id")?.unsigned()?,
        buttons,
    })
}

fn note_presence(user: Option<u64>, presence: &Json) {
    let (Some(user), Some(activities)) = (user, presence.get("activities")) else {
        return;
    };
    let activities = activities
        .items()
        .iter()
        .filter_map(activity)
        .collect::<Vec<_>>();
    PEOPLE.with_borrow_mut(|people| {
        people.links.retain(|links| links.user != user);
        if activities.is_empty() {
            people.activities.remove(&user);
        } else {
            put(&mut people.activities, user, activities);
        }
    });
}

fn note_presences(presences: &[Json]) {
    for presence in presences {
        note_presence(user_of(presence), presence);
    }
}

fn note_member(item: &Json) {
    if let Some(member) = item.get("member")
        && let Some(presence) = member.get("presence")
    {
        note_presence(user_of(&member), &presence);
    }
}

fn theme_colors(profile: Option<&Json>) -> Option<Colors> {
    let colors = items(profile?, "theme_colors")
        .iter()
        .map_while(|color| u32::try_from(color.unsigned()?).ok())
        .collect::<Vec<_>>();
    match colors.as_slice() {
        [primary, accent, ..] => Some((*primary, *accent)),
        _ => None,
    }
}

fn note_profile(user: u64, profile: &Json) {
    let colors = theme_colors(profile.get("user_profile").as_ref());
    let server = profile.get("guild_member_profile");
    let guild = server
        .as_ref()
        .and_then(|server| server.get("guild_id")?.unsigned());
    PEOPLE.with_borrow_mut(|people| {
        match colors {
            Some(colors) => put(&mut people.colors, user, colors),
            None => {
                people.colors.remove(&user);
            }
        }
        let Some(guild) = guild else {
            return;
        };
        match theme_colors(server.as_ref()) {
            Some(colors) => put(&mut people.server_colors, (guild, user), colors),
            None => {
                people.server_colors.remove(&(guild, user));
            }
        }
    });
}

fn person(user: u64) -> Person {
    let guild = current_place().guild;
    PEOPLE.with_borrow(|people| Person {
        mention: is_on(Toggle::CopyUserMention),
        buttons: people
            .activities
            .get(&user)
            .map_or_default(|activities| actions::status_buttons(user, activities)),
        colors: people.colors.contains_key(&user),
        server_colors: guild.is_some_and(|guild| people.server_colors.contains_key(&(guild, user))),
    })
}

fn copied(text: &str) {
    copy(text);
    toast("Copied");
    say_once(Level::Info, "copy menu: copied a row, told once");
}

fn copy_colors(colors: Option<Colors>) {
    if let Some((primary, accent)) = colors {
        copied(&actions::profile_colors(primary, accent));
    }
}

fn known_urls(user: u64, button: &StatusButton) -> Option<Vec<String>> {
    PEOPLE.with_borrow(|people| {
        people
            .links
            .iter()
            .find(|links| links.user == user && links.path == button.path)
            .map(|links| links.urls.clone())
    })
}

async fn ask(user: u64, button: &StatusButton) -> Result<Vec<String>, &'static str> {
    let mut hasher = DefaultHasher::new();
    button.path.hash(&mut hasher);
    let id = hasher.finish();
    if PACER.with_borrow(|pacer| pacer.is_failed(id)) {
        return Err(GONE);
    }
    let at = now();
    let Some(start) = PACER.with_borrow_mut(|pacer| pacer.next(at)) else {
        return Err("Still getting the last link, try again in a moment");
    };
    if let Ok(wait) = u32::try_from(start.saturating_sub(at))
        && wait > 0
    {
        if wait > 10_000 {
            PACER.with_borrow_mut(|pacer| {
                pacer.done(at);
                pacer.pause_until(start);
            });
            return Err("Discord asked to wait, try again later");
        }
        sleep(wait).await;
    }
    let answer = get(button.path.clone()).await;
    PACER.with_borrow_mut(|pacer| {
        pacer.done(now());
        match &answer {
            Ok(response) if response.status == 429 => {
                let seconds =
                    Json::parse(&response.body).and_then(|body| body.get("retry_after")?.number());
                pacer.pause_until(now().saturating_add(retry_after_ms(seconds)));
            }
            Ok(response) if matches!(response.status, 403 | 404) => pacer.failed(id),
            Ok(_) | Err(_) => {}
        }
    });
    let response = match answer {
        Ok(response) if response.status == 200 => response,
        Ok(response) => {
            write(
                Level::Warn,
                &format!("copy menu: Discord answered {} for a link", response.status),
            );
            return Err(if matches!(response.status, 403 | 404) {
                GONE
            } else {
                FAILED
            });
        }
        Err(err) => {
            write(
                Level::Warn,
                &format!("copy menu: a link was not loaded ({err:?})"),
            );
            return Err(FAILED);
        }
    };
    let urls = Json::parse(&response.body)
        .map_or_default(|body| items(&body, "button_urls"))
        .iter()
        .map(|url| url.text().unwrap_or_default())
        .collect::<Vec<_>>();
    PEOPLE.with_borrow_mut(|people| {
        if people.links.len() >= MOST_LINKS {
            people.links.remove(0);
        }
        people.links.push(Links {
            user,
            path: button.path.clone(),
            urls: urls.clone(),
        });
    });
    Ok(urls)
}

async fn copy_status_link(user: u64, index: usize) {
    let button = PEOPLE.with_borrow(|people| {
        let (open, buttons) = people.open.as_ref()?;
        (*open == user).then(|| buttons.get(index).cloned())?
    });
    let Some(button) = button else {
        toast(GONE);
        return;
    };
    let urls = match known_urls(user, &button) {
        Some(urls) => Ok(urls),
        None => ask(user, &button).await,
    };
    match urls.map(|urls| urls.into_iter().nth(button.index)) {
        Ok(Some(url)) if actions::is_web_link(&url) => copied(&url),
        Ok(_) => toast(GONE),
        Err(why) => toast(why),
    }
}

struct Module;

module! {
    tags: Hook,
    impl Plugin for Module {
        async fn init() -> Result<(), String> {
            host::define(transfer::settings());
            host::report(&sync());
            Ok(())
        }

        async fn setting_changed(_key: String, _value: Value) {
            host::report(&sync());
        }

        async fn setting_pressed(key: String) {
            if key == transfer::COPY_FRIENDS {
                transfer::copy_friends().await;
            }
        }

        fn action_visible(tag: Hook, message: &Message) -> bool {
            tag == Hook::CopyFile && transfer::has_text_file(message)
        }

        async fn message_action(tag: Hook, _child: Option<u32>, message: &Message) {
            if tag == Hook::CopyFile {
                transfer::copy_text_file(message).await;
            }
        }

        async fn account_switched(_user: u64) {
            host::report(&sync());
        }

        async fn gateway_event(tag: Hook, payload: &Payload) {
            let json = payload.json();
            match tag {
                Hook::Presence => note_presence(user_of(&json), &json),
                Hook::Friends => {
                    if let Some(merged) = json.get("merged_presences") {
                        note_presences(&items(&merged, "friends"));
                        for server in items(&merged, "guilds") {
                            note_presences(&server.items());
                        }
                    }
                }
                Hook::Replaced => note_presences(&json.items()),
                Hook::Members => note_presences(&items(&json, "presences")),
                Hook::List => {
                    for op in items(&json, "ops") {
                        items(&op, "items").iter().for_each(note_member);
                        if let Some(item) = op.get("item") {
                            note_member(&item);
                        }
                    }
                }
                _ => {}
            }
        }

        async fn discord_response(_tag: Hook, request: Request, status: u16, body: &Body) {
            if status == 200
                && let Some(user) = request.user
                && let Some(profile) = body.json()
            {
                note_profile(user, &profile);
            }
        }

        fn menu_action_visible(_tag: Hook, _target: MenuTarget, user: u64) -> bool {
            person(user).has_rows()
        }

        fn menu_children(_tag: Hook, _target: MenuTarget, user: u64) -> Vec<Choice> {
            let person = person(user);
            let rows = copy_row().children;
            let labels = person.labels();
            PEOPLE.with_borrow_mut(|people| people.open = Some((user, person.buttons)));
            rows.into_iter()
                .zip(labels)
                .map(|(row, label)| Choice { label, ..row })
                .collect()
        }

        async fn menu_action(_tag: Hook, child: Option<u32>, _target: MenuTarget, user: u64) {
            let row = child
                .and_then(|child| usize::try_from(child).ok())
                .and_then(Row::at);
            match row {
                Some(Row::Mention) => copied(&actions::mention(user)),
                Some(Row::ProfileLink) => copied(&actions::profile_link(user)),
                Some(Row::Status(index)) => copy_status_link(user, index).await,
                Some(Row::Colors) => {
                    copy_colors(PEOPLE.with_borrow(|people| people.colors.get(&user).copied()));
                }
                Some(Row::ServerColors) => {
                    let guild = current_place().guild;
                    copy_colors(PEOPLE.with_borrow(|people| {
                        people.server_colors.get(&(guild?, user)).copied()
                    }));
                }
                None => {}
            }
        }
    }
}
