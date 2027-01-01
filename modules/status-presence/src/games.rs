use std::cell::RefCell;

use plumecord_sdk::{Unavailable, quoted};

use crate::exports::sunbird::plugin::ui_handler::Event as UiEvent;
use crate::parts::{self, hint};
use crate::presets::{create, muted, scroll, text};
use crate::sunbird::plugin::gateway::{Filter, Payload, Subscription, subscribe};
use crate::sunbird::plugin::json::{Kind, Value as Json};
use crate::sunbird::plugin::log::{Level, write};
use crate::sunbird::plugin::settings::Spec;
use crate::sunbird::plugin::storage;
use crate::sunbird::plugin::ui::{
    Align, Component, Dialog, DialogSize, Mounted, Node, Space, TextStyle, Toggle as Switch,
    UiError, open_dialog, toast,
};
use crate::{Hook, Toggle, fields, is_on};

pub const LIST: &str = "hiddenGameList";
const KEPT: &str = "hiddenGames";
const SEEN: &str = "sunbird:games";
const LEFT_OUT: &str = "sunbird:hidden-apps";
const SESSIONS: &str = "SESSIONS_REPLACE";
const TITLE: &str = "Hide games and apps";
const TOLD: &str = "Off means others don't see it on your profile";
const EMPTY: &str = "Discord hasn't seen a game on this PC yet. Start one, then open this again";
const MISSING: &str = "Something missing? Start it while this is on and open this again";
const SHOWN: &str = "Shows on your profile";
const HIDDEN: &str = "Hidden";
const NOT_SAVED: &str = "Couldn't save the hidden games";
const NOT_HIDDEN: &str = "Couldn't hide this one";
const NOT_OPENED: &str = "Couldn't open the list of games";
const MOST_RUNNING: usize = 50;

#[derive(Clone, Debug, PartialEq, Eq)]
struct Game {
    app: u64,
    name: String,
}

#[derive(Default)]
struct Hidden {
    games: Vec<Game>,
    _running: Option<Subscription>,
}

struct Line {
    game: Game,
    switch: Node,
    says: Node,
}

struct Window {
    _page: Mounted,
    _root: Node,
    _parts: Vec<Node>,
    lines: Vec<Line>,
}

thread_local! {
    static STATE: RefCell<Option<Hidden>> = const { RefCell::new(None) };
    static RUNNING: RefCell<Vec<Game>> = const { RefCell::new(Vec::new()) };
    static WINDOW: RefCell<Option<Window>> = const { RefCell::new(None) };
}

pub fn settings() -> Spec {
    fields::button(LIST, "Games and apps", "Pick what others don't see")
}

fn warn(what: &str) {
    write(Level::Warn, &format!("hidden games: {what}"));
}

pub fn enable() -> Result<(), Unavailable> {
    let left_out = left_out().ok_or_else(|| {
        Unavailable::from("your own activities were not found in this Discord version")
    })?;
    let games = load(&left_out)
        .ok_or_else(|| Unavailable::from("your list of hidden games can't be read"))?;
    if !leave_out(&games) {
        return Err(Unavailable::from(
            "your list of hidden games can't be saved",
        ));
    }
    let running = subscribe(Hook::Sessions.into(), SESSIONS, Filter::default())
        .inspect_err(|err| warn(&format!("running apps are not listed ({err:?})")))
        .ok();
    STATE.set(Some(Hidden {
        games,
        _running: running,
    }));
    Ok(())
}

pub fn sync() {
    if !is_on(Toggle::IgnoreActivities) {
        close();
        STATE.take();
        RUNNING.take();
        return;
    }
    let Some(games) = STATE.with_borrow(|state| state.as_ref().map(|state| state.games.clone()))
    else {
        return;
    };
    let kept = left_out().is_some_and(|apps| {
        apps.len() == games.len() && games.iter().all(|game| apps.contains(&game.app))
    });
    if !kept && !leave_out(&games) {
        warn("the list was not saved");
    }
}

pub fn close() {
    WINDOW.take();
}

fn left_out() -> Option<Vec<u64>> {
    let apps = Json::parse(&storage::get(LEFT_OUT)?)?;
    Some(apps.items().iter().filter_map(Json::unsigned).collect())
}

fn leave_out(games: &[Game]) -> bool {
    let apps = games
        .iter()
        .map(|game| game.app.to_string())
        .collect::<Vec<_>>()
        .join(",");
    storage::set(LEFT_OUT, &format!("[{apps}]")).is_ok()
}

fn app_of(json: &Json, id: &str) -> Option<u64> {
    json.get(id)?.unsigned().filter(|&app| app != 0)
}

fn name_of(json: &Json) -> Option<String> {
    json.get("name")?
        .text()
        .filter(|name| !name.trim().is_empty())
}

fn game(json: &Json, id: &str) -> Option<Game> {
    Some(Game {
        app: app_of(json, id)?,
        name: name_of(json)?,
    })
}

fn load(left_out: &[u64]) -> Option<Vec<Game>> {
    let kept = storage::get(KEPT);
    if kept.is_none() && left_out.is_empty() {
        return Some(Vec::new());
    }
    let list = kept
        .and_then(|kept| Json::parse(&kept))
        .filter(|list| list.kind() == Kind::Array);
    let whole = list.is_some();
    let items = list.map_or_default(|list| list.items());
    let mut apps = items
        .iter()
        .filter_map(|kept| Some((app_of(kept, "id")?, name_of(kept))))
        .collect::<Vec<_>>();
    if apps.len() < items.len() || !whole {
        warn("the list is damaged, what was left out last is kept");
        if !whole && left_out.is_empty() {
            return None;
        }
        apps.extend(left_out.iter().map(|&app| (app, None)));
    }
    let known = if apps.iter().any(|(_, name)| name.is_none()) {
        seen()
    } else {
        Vec::new()
    };
    let mut games = Vec::<Game>::new();
    for (app, name) in apps {
        if games.iter().any(|game| game.app == app) {
            continue;
        }
        let name = name
            .or_else(|| {
                let seen = known.iter().find(|seen| seen.app == app)?;
                Some(seen.name.clone())
            })
            .unwrap_or_else(|| format!("App {app}"));
        games.push(Game { app, name });
    }
    Some(games)
}

fn keep(games: &[Game]) -> bool {
    let list = games
        .iter()
        .map(|game| {
            format!(
                "{{\"id\":\"{}\",\"name\":{}}}",
                game.app,
                quoted(&game.name)
            )
        })
        .collect::<Vec<_>>()
        .join(",");
    storage::set(KEPT, &format!("[{list}]")).is_ok()
}

fn seen() -> Vec<Game> {
    storage::get(SEEN)
        .and_then(|seen| Json::parse(&seen))
        .map_or_default(|seen| {
            seen.items()
                .iter()
                .filter_map(|seen| game(seen, "application_id"))
                .collect()
        })
}

pub fn running(sessions: &Payload) {
    for session in sessions.json().items() {
        let Some(activities) = session.get("activities") else {
            continue;
        };
        for activity in activities.items() {
            if let Some(game) = game(&activity, "application_id") {
                RUNNING.with_borrow_mut(|running| {
                    running.retain(|known| known.app != game.app);
                    running.insert(0, game);
                    running.truncate(MOST_RUNNING);
                });
            }
        }
    }
}

fn listed() -> Vec<Game> {
    let hidden =
        STATE.with_borrow(|state| state.as_ref().map_or_default(|state| state.games.clone()));
    let mut listed = Vec::<Game>::new();
    for game in hidden
        .into_iter()
        .chain(RUNNING.with_borrow(Clone::clone))
        .chain(seen())
    {
        if !listed.iter().any(|known| known.app == game.app) {
            listed.push(game);
        }
    }
    listed
}

fn is_hidden(app: u64) -> bool {
    STATE.with_borrow(|state| {
        state
            .as_ref()
            .is_some_and(|state| state.games.iter().any(|game| game.app == app))
    })
}

const fn switch(on: bool) -> Component {
    Component::Toggle(Switch {
        label: String::new(),
        on,
    })
}

const fn says(shown: bool) -> &'static str {
    if shown { SHOWN } else { HIDDEN }
}

fn line(index: u32, game: Game) -> Result<(Node, Line), UiError> {
    let shown = !is_hidden(game.app);
    let line = create(&parts::row(Space::Md, false))?;
    let words = create(&parts::column(Space::Xs, Align::Stretch))?;
    words.insert(&text(&game.name, TextStyle::Body, &["row"])?, None);
    let says = muted(says(shown))?;
    words.insert(&says, None);
    line.insert(&words, None);
    let switch = Node::create(Hook::Many(index).into(), &switch(shown))?;
    line.insert(&switch, None);
    Ok((hint(line, &["row"]), Line { game, switch, says }))
}

fn window() -> Result<Window, UiError> {
    let root = Node::create(
        Hook::GameWindow.into(),
        &parts::column(Space::Md, Align::Stretch),
    )?;
    let games = listed();
    let mut nodes = Vec::new();
    let mut lines = Vec::new();
    if games.is_empty() {
        nodes.push(text(EMPTY, TextStyle::Body, &[])?);
    } else {
        let list = hint(scroll()?, &["row"]);
        for (index, game) in (0..).zip(games) {
            let (node, line) = line(index, game)?;
            list.insert(&node, None);
            nodes.push(node);
            lines.push(line);
        }
        root.insert(&list, None);
        nodes.push(list);
        nodes.push(muted(MISSING)?);
    }
    if let Some(last) = nodes.last() {
        root.insert(last, None);
    }
    let dialog = Dialog {
        title: TITLE.to_owned(),
        subtitle: Some(TOLD.to_owned()),
        size: DialogSize::Small,
    };
    Ok(Window {
        _page: open_dialog(&dialog, &root, None)?,
        _root: root,
        _parts: nodes,
        lines,
    })
}

pub fn open() {
    close();
    match window() {
        Ok(window) => WINDOW.set(Some(window)),
        Err(err) => {
            warn(&format!("the window did not open ({})", err.name()));
            toast(NOT_OPENED);
        }
    }
}

fn change(game: &Game, shown: bool) -> Result<(), &'static str> {
    STATE.with_borrow_mut(|state| {
        let state = state.as_mut().ok_or(NOT_HIDDEN)?;
        let mut games = state.games.clone();
        games.retain(|known| known.app != game.app);
        if !shown {
            games.insert(0, game.clone());
        }
        if !keep(&games) {
            return Err(NOT_SAVED);
        }
        if !leave_out(&games) {
            keep(&state.games);
            leave_out(&state.games);
            return Err(NOT_SAVED);
        }
        state.games = games;
        Ok(())
    })
}

pub fn switched(index: u32, shown: bool) {
    WINDOW.with_borrow(|window| {
        let line = usize::try_from(index)
            .ok()
            .and_then(|index| window.as_ref()?.lines.get(index));
        let Some(line) = line else {
            return;
        };
        if let Err(why) = change(&line.game, shown) {
            toast(why);
        }
        let shown = !is_hidden(line.game.app);
        let _ = line.switch.update(&switch(shown));
        let _ = line
            .says
            .update(&parts::text(says(shown), TextStyle::Muted, None));
    });
}

pub fn event(tag: Hook, event: UiEvent) {
    match (tag, event) {
        (Hook::GameWindow, UiEvent::Dismissed) => close(),
        (Hook::Many(index), UiEvent::Toggled(shown)) => switched(index, shown),
        _ => {}
    }
}
