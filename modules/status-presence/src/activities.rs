use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};

use plumecord_sdk::{Pacer, Unavailable, retry_after_ms};
use sunbird_sdk::Decoration;

use crate::sunbird::plugin::discord::{RequestError, Response, get};
use crate::sunbird::plugin::gateway::{Filter, Payload, Subscription, subscribe};
use crate::sunbird::plugin::host::{defer, now, sleep};
use crate::sunbird::plugin::json::{Kind, Value as Json};
use crate::sunbird::plugin::log::{Level, write};
use crate::sunbird::plugin::settings::Spec;
use crate::sunbird::plugin::ui::{
    Decorator, Glyph, GlyphArt, Piece, Rendered, add_profile_section, decorate,
};
use crate::{Hook, Toggle, fields, is_on};

const LISTS: &str = "memberList";
const PROFILES: &str = "userPopout";
const MOST_PEOPLE: usize = 50_000;
const MOST_APPS: usize = 2_000;
const MOST_KEPT: usize = 8;
const MOST_ICONS: usize = 3;
const MOST_ROWS: u32 = 4;
const MOST_ASKED: usize = 20;
const LONGEST: usize = 100;
const GAP_MS: u64 = 3_000;
const TOGETHER_MS: u32 = 500;
const FAILED_MS: u64 = 60_000;
const REFUSED_MS: u64 = 5_000;
const MOST_DOUBLED: u32 = 6;
const TOO_MANY: u16 = 429;
const MOST_TOLD: u8 = 5;
const RANK: i32 = 2;
const CUSTOM: u64 = 4;
const HANG: u64 = 6;
const CDN: &str = "https://cdn.discordapp.com/";
const PROXY: &str = "https://media.discordapp.net/external/";

const EVENTS: [(Hook, &str); 6] = [
    (Hook::Presence, "PRESENCE_UPDATE"),
    (Hook::Presence, "PRESENCES_REPLACE"),
    (Hook::Listed, "GUILD_CREATE"),
    (Hook::Listed, "GUILD_MEMBERS_CHUNK"),
    (Hook::Members, "GUILD_MEMBER_LIST_UPDATE"),
    (Hook::Supplemental, "READY_SUPPLEMENTAL"),
];

#[derive(Clone, Debug, PartialEq, Eq)]
struct Activity {
    kind: u64,
    name: String,
    details: Vec<String>,
    app: Option<u64>,
    asset: Option<String>,
}

#[derive(Default)]
struct State {
    events: Vec<Subscription>,
    lists: Option<Decorator>,
    rows: Vec<Decorator>,
    people: HashMap<u64, Vec<Activity>>,
    icons: HashMap<u64, Option<String>>,
    wanted: HashSet<u64>,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::default();
    static FAILED: Cell<u32> = const { Cell::new(0) };
    static TOGETHER: Cell<usize> = const { Cell::new(MOST_ASKED) };
    static TOLD: Cell<u8> = const { Cell::new(0) };
    static DRAWN: Cell<[bool; 2]> = const { Cell::new([false; 2]) };
    static ASKING: Cell<bool> = const { Cell::new(false) };
    static PACER: RefCell<Pacer> = RefCell::new(Pacer::new(GAP_MS));
}

pub fn settings() -> [Spec; 2] {
    [
        fields::switch(
            LISTS,
            "Lists",
            "After names in the member and DM list and on the Friends page",
            true,
        ),
        fields::switch(
            PROFILES,
            "Small profile",
            "Lists every activity of people who have more than one",
            true,
        ),
    ]
}

pub fn enable() -> Result<(), Unavailable> {
    let mut events = Vec::new();
    for (hook, event) in EVENTS {
        match subscribe(hook.into(), event, Filter::default()) {
            Ok(subscription) => events.push(subscription),
            Err(_) if hook == Hook::Presence && events.is_empty() => {
                return Err(Unavailable::from(
                    "this Discord version does not say what people are doing",
                ));
            }
            Err(err) => write(
                Level::Warn,
                &format!("activity icons: {event} is not read ({err:?})"),
            ),
        }
    }
    STATE.with_borrow_mut(|state| state.events = events);
    Ok(())
}

pub fn sync() {
    if !is_on(Toggle::BetterActivities) {
        STATE.take();
        return;
    }
    STATE.with_borrow_mut(|state| {
        if !fields::is_on(LISTS) {
            state.lists = None;
        } else if state.lists.is_none() {
            state.lists = decorate(Hook::Lists.into(), Decoration::MemberName.name(), RANK)
                .inspect_err(|err| warn(&format!("none in the lists ({})", err.name())))
                .ok();
        }
        if !fields::is_on(PROFILES) {
            state.rows.clear();
        } else if state.rows.is_empty() {
            state.rows = (0..MOST_ROWS)
                .map_while(|row| {
                    add_profile_section(Hook::Many(row).into(), "Activity", RANK)
                        .inspect_err(|err| warn(&format!("none on profiles ({})", err.name())))
                        .ok()
                })
                .collect();
        }
    });
}

fn warn(what: &str) {
    write(Level::Warn, &format!("activity icons: {what}"));
}

fn text(json: &Json, key: &str) -> Option<String> {
    json.get(key)?
        .text()
        .map(|text| text.trim().chars().take(LONGEST).collect::<String>())
        .filter(|text| !text.is_empty())
}

fn unsigned(json: &Json, key: &str) -> Option<u64> {
    json.get(key)?.unsigned()
}

fn items(json: &Json, key: &str) -> Vec<Json> {
    json.get(key).map_or_default(|list| list.items())
}

impl Activity {
    fn read(json: &Json) -> Option<Self> {
        const STREAMING: u64 = 1;
        let kind = unsigned(json, "type")?;
        let app = unsigned(json, "application_id");
        let spotify = || text(json, "id").is_some_and(|id| id.starts_with("spotify"));
        if matches!(kind, CUSTOM | HANG)
            || !(app.is_some()
                || kind == STREAMING
                || text(json, "platform").is_some()
                || spotify())
        {
            return None;
        }
        Some(Self {
            kind,
            name: text(json, "name")?,
            details: ["details", "state"]
                .into_iter()
                .filter_map(|key| text(json, key))
                .collect(),
            app,
            asset: json
                .get("assets")
                .and_then(|assets| assets.get("large_image")?.text())
                .filter(|asset| asset.len() <= 1_000),
        })
    }

    const fn told(&self) -> &'static str {
        match self.kind {
            1 => "Streaming",
            2 => "Listening to",
            3 => "Watching",
            5 => "Competing in",
            _ => "Playing",
        }
    }

    const fn shape(&self) -> (&'static str, &'static str) {
        match self.kind {
            1 => ("ScreenStream", r#"<path d="M3 4h18v12H3zM8 18h8v2H8z"/>"#),
            2 => (
                "Music",
                r#"<path d="M9 4l11-2v13.5a3.5 3 0 1 1-2-2.7V7L11 8.3v9.2a3.5 3 0 1 1-2-2.7z"/>"#,
            ),
            3 => ("Tv", r#"<path d="M2 5h20v12H2zM7 19h10v2H7z"/>"#),
            5 => (
                "Trophy",
                r#"<path d="M6 3h12v7a6 6 0 0 1-5 5.9V19h4v2H7v-2h4v-3.1A6 6 0 0 1 6 10z"/>"#,
            ),
            _ => (
                "GameController",
                r#"<path d="M7 6h10a5 5 0 0 1 5 5l1 6a2.5 2.5 0 0 1-4.5 1.5L16 16H8l-2.5 2.5A2.5 2.5 0 0 1 1 17l1-6a5 5 0 0 1 5-5z"/>"#,
            ),
        }
    }

    fn art(&self) -> String {
        let (icon, shape) = self.shape();
        format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" data-icon="{icon}" width="16" viewBox="0 0 24 24">{shape}</svg>"#
        )
    }

    fn picture(&self, icons: &HashMap<u64, Option<String>>) -> Option<String> {
        if let Some(app) = self.app
            && let Some(Some(icon)) = icons.get(&app)
        {
            return Some(format!("{CDN}app-icons/{app}/{icon}.png?size=32"));
        }
        let asset = self.asset.as_deref()?;
        if let Some(outside) = asset.strip_prefix("mp:external/") {
            return Some(format!("{PROXY}{outside}"));
        }
        let asset = asset.parse::<u64>().ok()?;
        Some(format!("{CDN}app-assets/{}/{asset}.png?size=32", self.app?))
    }

    fn glyph(&self, icons: &HashMap<u64, Option<String>>) -> Glyph {
        Glyph {
            art: GlyphArt::Svg(self.art()),
            color: None,
            uri: self.picture(icons),
        }
    }

    fn tip(&self) -> String {
        std::iter::once(format!("{} {}", self.told(), self.name))
            .chain(self.details.iter().cloned())
            .collect::<Vec<_>>()
            .join("\n")
    }
}

impl State {
    fn redraw(&self, user: Option<u64>) {
        for decorator in self.lists.iter().chain(&self.rows) {
            decorator.invalidate(user);
        }
    }

    fn presence(&mut self, user: Option<u64>, presence: &Json) {
        let user = user
            .or_else(|| presence.get("user").and_then(|user| unsigned(&user, "id")))
            .or_else(|| unsigned(presence, "user_id"));
        let (Some(user), Some(activities)) = (user, presence.get("activities")) else {
            return;
        };
        let mut now = Vec::<Activity>::new();
        for activity in activities.items().iter().filter_map(Activity::read) {
            if now.len() < MOST_KEPT && !now.iter().any(|known| known.name == activity.name) {
                now.push(activity);
            }
        }
        let before = if now.is_empty() {
            self.people.remove(&user)
        } else {
            if self.people.len() >= MOST_PEOPLE && !self.people.contains_key(&user) {
                self.people.clear();
            }
            self.people.insert(user, now.clone())
        };
        if before.unwrap_or_default() != now {
            self.redraw(Some(user));
        }
    }

    fn presences(&mut self, list: &[Json]) {
        for presence in list {
            self.presence(None, presence);
        }
    }

    fn members(&mut self, update: &Json) {
        for change in items(update, "ops") {
            let listed = items(&change, "items")
                .into_iter()
                .chain(change.get("item"));
            for member in listed.filter_map(|item| item.get("member")) {
                let user = member.get("user").and_then(|user| unsigned(&user, "id"));
                if let Some(presence) = member.get("presence") {
                    self.presence(user, &presence);
                }
            }
        }
    }

    fn tell(&self, activity: &Activity) {
        let icon = activity.app.map(|app| self.icons.get(&app));
        if icon == Some(None) {
            return;
        }
        let has = usize::from(activity.picture(&self.icons).is_some());
        let mut drawn = DRAWN.get();
        if std::mem::replace(&mut drawn[has], true) {
            return;
        }
        DRAWN.set(drawn);
        let app = match icon {
            None => "no app",
            Some(Some(Some(_))) => "an app with an icon",
            _ => "an app without an icon",
        };
        let own = match activity.asset.as_deref() {
            None => "no picture of its own",
            Some(asset) if asset.starts_with("mp:external/") => "a picture from outside",
            Some(asset) if asset.parse::<u64>().is_ok() => "a picture of its own",
            Some(_) => "a picture of an unknown kind",
        };
        let what = ["the first without an address", "the first with an address"][has];
        write(
            Level::Info,
            &format!("activity icons: {what} has {app} and {own}"),
        );
    }

    fn want(&mut self, activities: &[Activity]) {
        for app in activities.iter().filter_map(|activity| activity.app) {
            if !self.icons.contains_key(&app) {
                self.wanted.insert(app);
            }
        }
        if !self.wanted.is_empty() && !ASKING.replace(true) {
            defer(Hook::Apps.into(), 0);
        }
    }
}

pub fn event(tag: Hook, payload: &Payload) {
    let json = payload.json();
    STATE.with_borrow_mut(|state| match tag {
        Hook::Presence => {
            if json.get("activities").is_some() {
                state.presence(None, &json);
            } else {
                let list = json.get("presences").unwrap_or(json);
                state.presences(&list.items());
            }
        }
        Hook::Listed => state.presences(&items(&json, "presences")),
        Hook::Members => state.members(&json),
        Hook::Supplemental => {
            state.people.clear();
            if let Some(merged) = json.get("merged_presences") {
                state.presences(&items(&merged, "friends"));
                for server in items(&merged, "guilds") {
                    state.presences(&server.items());
                }
            }
            state.redraw(None);
        }
        _ => {}
    });
}

pub fn render(tag: Hook, user: u64) -> Option<Rendered> {
    STATE.with_borrow_mut(|state| {
        let activities = state.people.get(&user)?.clone();
        if let Hook::Many(row) = tag {
            if activities.len() < 2 {
                return None;
            }
            state.want(&activities);
            let activity = activities.get(usize::try_from(row).ok()?)?;
            return Some(row_of(activity, &state.icons));
        }
        state.want(&activities);
        for activity in activities.iter().take(MOST_ICONS) {
            state.tell(activity);
        }
        let pieces = activities
            .iter()
            .take(MOST_ICONS)
            .map(|activity| Piece {
                text: activity.tip(),
                color: None,
                icons: vec![activity.glyph(&state.icons)],
            })
            .collect();
        Some(Rendered { pieces, tint: None })
    })
}

fn row_of(activity: &Activity, icons: &HashMap<u64, Option<String>>) -> Rendered {
    let mut pieces = vec![Piece {
        text: activity.name.clone(),
        color: None,
        icons: Vec::new(),
    }];
    if activity.picture(icons).is_some() {
        pieces.push(Piece {
            text: String::new(),
            color: None,
            icons: vec![activity.glyph(icons)],
        });
    }
    Rendered { pieces, tint: None }
}

pub async fn ask() {
    sleep(TOGETHER_MS).await;
    loop {
        let asked = STATE.with_borrow_mut(|state| {
            let asked = state
                .wanted
                .iter()
                .copied()
                .take(TOGETHER.get())
                .collect::<Vec<_>>();
            for app in &asked {
                state.wanted.remove(app);
            }
            asked
        });
        if asked.is_empty() {
            break;
        }
        let Some(at) = PACER.with_borrow_mut(|pacer| pacer.next(now())) else {
            break;
        };
        sleep(u32::try_from(at.saturating_sub(now())).unwrap_or(u32::MAX)).await;
        if is_on(Toggle::BetterActivities) {
            look_up(&asked).await;
        }
        PACER.with_borrow_mut(|pacer| pacer.done(now()));
    }
    ASKING.set(false);
}

fn fail(why: &str, asked: &[u64], answer: &Result<Response, RequestError>) {
    let status = answer.as_ref().map_or(0, |answer| answer.status);
    let pause = match answer {
        Ok(answer) if status == TOO_MANY => {
            let after =
                Json::parse(&answer.body).and_then(|body| body.get("retry_after")?.number());
            retry_after_ms(after)
        }
        Ok(_) if (400..500).contains(&status) && TOGETHER.get() > 1 => {
            TOGETHER.set(TOGETHER.get() / 2);
            REFUSED_MS
        }
        _ => FAILED_MS << FAILED.replace((FAILED.get() + 1).min(MOST_DOUBLED)),
    };
    warn(&format!(
        "the pictures of {} apps were not read ({why}), trying again in {} s",
        asked.len(),
        pause / 1_000
    ));
    PACER.with_borrow_mut(|pacer| pacer.pause_until(now() + pause));
    if is_on(Toggle::BetterActivities) {
        STATE.with_borrow_mut(|state| state.wanted.extend(asked));
    }
}

async fn look_up(asked: &[u64]) {
    const OK: u16 = 200;
    let query = asked
        .iter()
        .map(|app| format!("application_ids={app}"))
        .collect::<Vec<_>>()
        .join("&");
    let answer = get(format!("/applications/public?{query}")).await;
    let apps = match &answer {
        Ok(answer) if answer.status == OK => Json::parse(&answer.body)
            .filter(|apps| apps.kind() == Kind::Array)
            .ok_or_else(|| "the answer is no list".to_owned()),
        Ok(answer) => Err(format!("status {}", answer.status)),
        Err(err) => Err(format!("{err:?}")),
    };
    let apps = match apps {
        Ok(apps) => apps.items(),
        Err(why) => {
            fail(&why, asked, &answer);
            return;
        }
    };
    FAILED.set(0);
    if TOLD.get() < MOST_TOLD {
        TOLD.set(TOLD.get() + 1);
        let with_icon = apps
            .iter()
            .filter(|app| text(app, "icon").is_some())
            .count();
        write(
            Level::Info,
            &format!(
                "activity icons: asked for {} apps, {} answered, {with_icon} have an icon",
                asked.len(),
                apps.len()
            ),
        );
    }
    STATE.with_borrow_mut(|state| {
        if state.icons.len() >= MOST_APPS {
            state.icons.clear();
        }
        state.icons.extend(asked.iter().map(|&app| (app, None)));
        for app in &apps {
            let icon = text(app, "icon").filter(|icon| {
                icon.bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
            });
            if let Some(id) = unsigned(app, "id") {
                state.icons.insert(id, icon);
            }
        }
        if !apps.is_empty() {
            state.redraw(None);
        }
    });
}
