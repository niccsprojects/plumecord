mod actions;
mod dms;
mod files;
mod hiding;
mod local;
mod quick;
mod quotes;
mod replies;
mod transfer;
mod unfurl;

use std::cell::RefCell;
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};

use actions::{Activity, ROWS, StatusButton};
use exports::sunbird::plugin::ui_handler::Event as UiEvent;
use host::say_once;
use json::items;
use plumecord_sdk::{Pacer, Status, Switchboard, Unavailable, retry_after_ms};
use sunbird::plugin::discord::{
    Interceptor, Method, Request, RequestError, Response, Route, get, observe,
};
use sunbird::plugin::discord_write::intercept_responses;
use sunbird::plugin::entities::{Body, Message};
use sunbird::plugin::gateway::{Filter, Payload, Subscription, subscribe};
use sunbird::plugin::host::{now, sleep};
use sunbird::plugin::json::Value as Json;
use sunbird::plugin::log::{Level, write};
use sunbird::plugin::settings::Value;
use sunbird::plugin::tweaks::{Held as Switch, take};
use sunbird::plugin::types::{Icon, Place};
use sunbird::plugin::ui::{
    Action, Choice, MenuTarget, MessageAction, Rendered, add_menu_action, add_message_action, copy,
    current_place, toast,
};
use sunbird_sdk::{Api, Event};

include!(concat!(env!("OUT_DIR"), "/module.rs"));

plumecord_sdk::fields!(crate::sunbird::plugin);
plumecord_sdk::json!(crate::sunbird::plugin);
plumecord_sdk::parts!(crate::sunbird::plugin);
plumecord_sdk::rows!(crate::sunbird::plugin);
plumecord_sdk::relationships!(crate::sunbird::plugin);

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
    CopyMention,
    CopyUrl,
    CopyColors,
    CopyServerColors,
    CopyLink,
    Presence,
    Friends,
    Replaced,
    Members,
    List,
    Profile,
    Export,
    CopyFile,
    HideMessage,
    HideButton,
    HiddenUpdate,
    HiddenDelete,
    HiddenBulk,
    HiddenPage,
    HideMedia,
    ShowMedia,
    MediaNote,
    MediaUpdate,
    MediaPage,
    JumpToReply,
    ReplyCreate,
    ReplyDelete,
    ReplyBulk,
    ReplyPage,
    ShowEmbed,
    Mention,
    Download,
    MediaDelete,
    MediaBulk,
    CopyTooLarge,
    RemoveEmbed,
    HideDm,
    UnhideDm,
    ShowDms,
    VeilDms,
    DmEye,
    Quote,
    QuoteDialog,
    QuotePart,
    QuoteGray,
    QuoteCopy,
    QuotePaste,
}

#[expect(
    dead_code,
    reason = "a switch or subscription stays while its toggle holds it"
)]
enum Held {
    Switch(Switch),
    Row(Action),
    Status(Action, Vec<Subscription>),
    Colors([Action; 2], Vec<Switch>, Interceptor),
    Save(Action, Switch),
    Download(Action, Switch, Option<Switch>),
    CopyFile(transfer::CopyButton),
    Hiding(hiding::Hooks),
    Replies(replies::Hooks),
    Embeds(unfurl::Rows),
    Button(Action, [Option<Switch>; 2]),
}

const GAP_MS: u64 = 1_000;
const MOST_PEOPLE: usize = 2_000;
const MOST_LINKS: usize = 32;
const NO_MENU: &str = "the menu on a person was not found in this Discord version";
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
    static PEOPLE: RefCell<People> = RefCell::new(People::default());
    static PACER: RefCell<Pacer> = RefCell::new(Pacer::new(GAP_MS));
}

fn is_on(toggle: Toggle) -> bool {
    SWITCHBOARD.with_borrow(|switchboard| switchboard.is_on(toggle))
}

fn with_hooks(toggle: Toggle, work: impl FnOnce(&hiding::Hooks)) {
    SWITCHBOARD.with_borrow(|switchboard| {
        if let Some(Held::Hiding(hooks)) = switchboard.held(toggle) {
            work(hooks);
        }
    });
}

fn message_row(hook: Hook, label: &str, icon: &str) -> Result<Action, String> {
    drawn_row(hook, label, Icon::Mana(icon.to_owned()))
}

fn drawn_row(hook: Hook, label: &str, icon: Icon) -> Result<Action, String> {
    let mut action = rows::row(label, None);
    action.row.icon = Some(icon);
    add_message_action(hook.into(), &action)
        .map_err(|_| "the message menu was not found in this Discord version".to_owned())
}

fn clicked(json: &Json) -> Option<(String, bool)> {
    let clicked = json.get("plumecord_clicked")?;
    Some((
        clicked.get("url")?.text()?,
        clicked.get("image")?.boolean()?,
    ))
}

fn in_hover_bar(hook: Hook) -> Option<Switch> {
    let held = take(&format!("hover-action-{}", u32::from(hook))).ok();
    if held.is_none() {
        say_once(
            Level::Info,
            "hover bar: not available, its buttons stay in the message menu, told once",
        );
    }
    held
}

fn watch(events: &[(Hook, &str)]) -> Option<Vec<Subscription>> {
    events
        .iter()
        .map(|&(hook, event)| subscribe(hook.into(), event, Filter::default()).ok())
        .collect()
}

fn history(hook: Hook) -> Interceptor {
    observe(
        hook.into(),
        &Route {
            method: Some(Method::Get),
            endpoint: Api::Messages.into(),
        },
    )
}

fn put<K: Eq + Hash, V>(map: &mut HashMap<K, V>, key: K, value: V) {
    if map.len() >= MOST_PEOPLE && !map.contains_key(&key) {
        map.clear();
    }
    map.insert(key, value);
}

fn person_row(
    hook: Hook,
    label: &str,
    icon: &str,
    conditional: bool,
    children: usize,
) -> Result<Action, Unavailable> {
    let action = MessageAction {
        conditional,
        children: vec![rows::row("", Some(icon)).row; children],
        ..rows::row(label, Some(icon))
    };
    add_menu_action(hook.into(), MenuTarget::User, &action).map_err(|_| Unavailable::from(NO_MENU))
}

fn presences() -> Result<Vec<Subscription>, Unavailable> {
    let mut held = watch(&[(Hook::Presence, Event::PresenceUpdate.name())])
        .ok_or("this Discord version does not say what people are doing")?;
    for (hook, event) in [
        (Hook::Friends, Event::ReadySupplemental.name()),
        (Hook::Replaced, "PRESENCES_REPLACE"),
        (Hook::Members, "GUILD_MEMBERS_CHUNK"),
        (Hook::List, "GUILD_MEMBER_LIST_UPDATE"),
    ] {
        match subscribe(hook.into(), event, Filter::default()) {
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
        Toggle::ShowAllMessageButtons => quick::all_buttons().map(Held::Switch),
        Toggle::BypassPinPrompt => quick::pin_at_once().map(Held::Switch),
        Toggle::QuickReply => quick::reply_keys().map(Held::Switch),
        Toggle::QuickMention => quick::mention_button()
            .map(|(row, held)| Held::Button(row, held))
            .map_err(Unavailable),
        Toggle::FullSearchContext => take("full-search-context").map(Held::Switch).map_err(|_| {
            Unavailable::from(
                "the menu of search results was not found in this Discord version, so it stays short",
            )
        }),
        Toggle::CopyUserMention => {
            person_row(Hook::CopyMention, "Copy User Mention", "At", false, 0).map(Held::Row)
        }
        Toggle::CopyUserURLs => {
            person_row(Hook::CopyUrl, "Copy User URL", "Link", false, 0).map(Held::Row)
        }
        Toggle::CopyStatusUrls => {
            let row = person_row(Hook::CopyLink, "Copy Status Link", "Link", true, ROWS)?;
            presences().map(|heard| Held::Status(row, heard))
        }
        Toggle::CopyProfileColors => {
            let rows = [
                person_row(
                    Hook::CopyColors,
                    "Copy Profile Colors",
                    "ClipboardList",
                    false,
                    0,
                )?,
                person_row(
                    Hook::CopyServerColors,
                    "Copy Server Profile Colors",
                    "ClipboardList",
                    true,
                    0,
                )?,
            ];
            let on_profiles = [Hook::CopyColors, Hook::CopyServerColors]
                .into_iter()
                .filter_map(|hook| take(&format!("profile-action-{}", u32::from(hook))).ok())
                .collect();
            Ok(Held::Colors(
                rows,
                on_profiles,
                intercept_responses(
                    Hook::Profile.into(),
                    &Route {
                        method: Some(Method::Get),
                        endpoint: Api::Profile.into(),
                    },
                ),
            ))
        }
        Toggle::ExportMessages => {
            transfer::export_row().map(|(row, switch)| Held::Save(row, switch))
        }
        Toggle::DownloadAllAttachments => {
            transfer::download_row().map(|(row, switch, bar)| Held::Download(row, switch, bar))
        }
        Toggle::CopyFileContents => transfer::copy_button().map(Held::CopyFile),
        Toggle::HideMessages => hiding::message_hooks()
            .map(Held::Hiding)
            .map_err(Unavailable),
        Toggle::HideMedia => hiding::media_hooks().map(Held::Hiding).map_err(Unavailable),
        Toggle::Quoter => message_row(Hook::Quote, "Quote Picture", "Image")
            .map(Held::Row)
            .map_err(Unavailable),
        Toggle::FindReply => replies::hooks().map(Held::Replies).map_err(Unavailable),
        Toggle::ShowMessageEmbeds => unfurl::rows().map(Held::Embeds).map_err(Unavailable),
    }
}

fn sync() -> Status {
    let hid_media = is_on(Toggle::HideMedia);
    let status = SWITCHBOARD.with_borrow_mut(|switchboard| switchboard.sync(host::wanted, enable));
    transfer::sync();
    quick::sync();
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
    if !is_on(Toggle::HideMessages) {
        hiding::messages_off();
    }
    if hid_media && !is_on(Toggle::HideMedia) {
        hiding::media_off();
    }
    if !is_on(Toggle::FindReply) {
        replies::forget();
    }
    if !is_on(Toggle::Quoter) {
        quotes::close();
    }
    status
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

fn status_buttons(user: u64) -> Vec<StatusButton> {
    PEOPLE.with_borrow(|people| {
        people
            .activities
            .get(&user)
            .map_or_default(|activities| actions::status_buttons(user, activities))
    })
}

fn server_colors(user: u64) -> Option<Colors> {
    let guild = current_place().guild?;
    PEOPLE.with_borrow(|people| people.server_colors.get(&(guild, user)).copied())
}

fn copied(text: &str) {
    copy(text);
    toast("Copied");
    say_once(Level::Info, "copy menu: copied a row, told once");
}

fn copy_colors(colors: Option<Colors>) {
    match colors {
        Some((primary, accent)) => copied(&actions::profile_colors(primary, accent)),
        None => toast("No profile colors found"),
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

fn is_refused(id: u64) -> bool {
    PACER.with_borrow(|pacer| pacer.is_failed(id))
}

async fn turn() -> Result<(), &'static str> {
    let at = now();
    let Some(start) = PACER.with_borrow_mut(|pacer| pacer.next(at)) else {
        return Err("Still waiting for Discord, try again in a moment");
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
    Ok(())
}

fn answered(id: u64, answer: &Result<Response, RequestError>) {
    PACER.with_borrow_mut(|pacer| {
        pacer.done(now());
        match answer {
            Ok(response) if response.status == 429 => {
                let seconds =
                    Json::parse(&response.body).and_then(|body| body.get("retry_after")?.number());
                pacer.pause_until(now().saturating_add(retry_after_ms(seconds)));
            }
            Ok(response) if matches!(response.status, 403 | 404) => pacer.failed(id),
            Ok(_) | Err(_) => {}
        }
    });
}

async fn ask(user: u64, button: &StatusButton) -> Result<Vec<String>, &'static str> {
    let mut hasher = DefaultHasher::new();
    button.path.hash(&mut hasher);
    let id = hasher.finish();
    if is_refused(id) {
        return Err(GONE);
    }
    turn().await?;
    let answer = get(button.path.clone()).await;
    answered(id, &answer);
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
            let mut settings = hiding::settings();
            settings.extend(replies::settings());
            settings.extend(transfer::settings());
            settings.extend(quick::settings());
            settings.extend(quotes::settings());
            host::define(settings);
            host::report(&sync());
            hiding::started();
            dms::sync();
            Ok(())
        }

        async fn setting_changed(key: String, _value: Value) {
            let found_replies = is_on(Toggle::FindReply);
            host::report(&sync());
            if !found_replies && is_on(Toggle::FindReply) {
                replies::catch_up().await;
            }
            dms::sync();
            match key.as_str() {
                hiding::NO_BUTTON => hiding::sync_button(),
                hiding::KEEP => hiding::keep_changed(),
                _ => {}
            }
        }

        async fn setting_pressed(key: String) {
            match key.as_str() {
                hiding::SHOW_HIDDEN => hiding::show_messages().await,
                dms::SHOW_HIDDEN => dms::turn(),
                transfer::COPY_FRIENDS => transfer::copy_friends().await,
                _ => {}
            }
        }

        async fn account_switched(_user: u64) {
            hiding::forget_copies();
            replies::forget();
            quotes::close();
            host::report(&sync());
            dms::sync();
            if is_on(Toggle::FindReply) {
                replies::catch_up().await;
            }
        }

        async fn gateway_event(tag: Hook, payload: &Payload) {
            match tag {
                Hook::HiddenUpdate => return hiding::message_changed(payload).await,
                Hook::HiddenDelete | Hook::HiddenBulk => return hiding::message_deleted(payload).await,
                Hook::MediaUpdate => return hiding::media_changed(payload).await,
                Hook::MediaDelete | Hook::MediaBulk => return hiding::media_deleted(payload).await,
                Hook::ReplyCreate => return replies::created(payload),
                Hook::ReplyDelete | Hook::ReplyBulk => return replies::deleted(payload),
                _ => {}
            }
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

        async fn discord_response(tag: Hook, request: Request, status: u16, body: &Body) {
            if status != 200 {
                return;
            }
            match tag {
                Hook::HiddenPage => hiding::messages_page(&request, body).await,
                Hook::MediaPage => hiding::media_page(body).await,
                Hook::ReplyPage => replies::page(body),
                _ => {}
            }
        }

        async fn discord_rewrite_response(
            _tag: Hook,
            request: Request,
            status: u16,
            body: &Body,
        ) -> Option<Response> {
            if status == 200
                && let Some(user) = request.user
            {
                note_profile(user, &body.json()?);
            }
            None
        }

        fn action_visible(tag: Hook, message: &Message) -> bool {
            match tag {
                Hook::HideMedia => hiding::media_row_shown(true, message),
                Hook::ShowMedia => hiding::media_row_shown(false, message),
                Hook::JumpToReply => replies::row_shown(message),
                Hook::ShowEmbed => unfurl::show_shown(message),
                Hook::RemoveEmbed => unfurl::remove_shown(message),
                Hook::CopyFile => transfer::has_text_file(message, false),
                Hook::CopyTooLarge => transfer::has_text_file(message, true),
                Hook::HideMessage | Hook::HideButton => true,
                Hook::Mention => quick::can_mention(message),
                Hook::Quote => quotes::shown(message),
                _ => false,
            }
        }

        async fn message_action(tag: Hook, _child: Option<u32>, message: &Message) {
            match tag {
                Hook::HideMessage | Hook::HideButton => hiding::hide_message(message),
                Hook::HideMedia => hiding::hide_media(message),
                Hook::ShowMedia => hiding::show_media(message),
                Hook::JumpToReply => replies::jump(message),
                Hook::ShowEmbed => unfurl::show(message).await,
                Hook::RemoveEmbed => unfurl::remove(message),
                Hook::CopyFile => transfer::copy_text_file(message).await,
                Hook::Mention => quick::mention(message),
                Hook::Quote => quotes::open(message).await,
                _ => {}
            }
        }

        async fn ui_event(tag: Hook, event: UiEvent, _place: Place) {
            if tag == Hook::DmEye && matches!(event, UiEvent::Press) {
                dms::look();
            } else {
                quotes::event(tag, event).await;
            }
        }

        fn render(_tag: Hook, id: u64) -> Option<Rendered> {
            hiding::note(id)
        }

        fn menu_action_visible(tag: Hook, _target: MenuTarget, user: u64) -> bool {
            match tag {
                Hook::CopyLink => !status_buttons(user).is_empty(),
                Hook::CopyServerColors => server_colors(user).is_some(),
                Hook::HideDm | Hook::UnhideDm | Hook::ShowDms | Hook::VeilDms => {
                    dms::row_shown(tag, user)
                }
                _ => true,
            }
        }

        fn menu_children(_tag: Hook, _target: MenuTarget, user: u64) -> Vec<Choice> {
            let buttons = status_buttons(user);
            let labels = actions::labels(&buttons);
            PEOPLE.with_borrow_mut(|people| people.open = Some((user, buttons)));
            labels
                .into_iter()
                .map(|label| Choice {
                    label,
                    icon: Some(Icon::Mana("Link".to_owned())),
                    danger: false,
                })
                .collect()
        }

        async fn menu_action(tag: Hook, child: Option<u32>, _target: MenuTarget, user: u64) {
            match tag {
                Hook::CopyMention => copy(&actions::mention(user)),
                Hook::CopyUrl => copy(&actions::profile_url(user)),
                Hook::HideDm => dms::hide(user).await,
                Hook::UnhideDm => dms::unhide(user),
                Hook::ShowDms | Hook::VeilDms => dms::show(tag == Hook::ShowDms),
                Hook::CopyColors => {
                    copy_colors(PEOPLE.with_borrow(|people| people.colors.get(&user).copied()));
                }
                Hook::CopyServerColors => copy_colors(server_colors(user)),
                Hook::CopyLink => {
                    if let Some(index) = child.and_then(|child| usize::try_from(child).ok()) {
                        copy_status_link(user, index).await;
                    }
                }
                _ => {}
            }
        }
    }
}
