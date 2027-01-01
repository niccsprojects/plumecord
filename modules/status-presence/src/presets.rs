use std::cell::{Cell, RefCell};

use plumecord_sdk::{Unavailable, quoted};
use sunbird_sdk::USER_SETTINGS;

use crate::exports::sunbird::plugin::ui_handler::Event as UiEvent;
use crate::parts::{self, hint};
use crate::proto::{Field, fields as read, message};
use crate::sunbird::plugin::discord_write::{Write, WriteMethod, send};
use crate::sunbird::plugin::host::now;
use crate::sunbird::plugin::json::{Kind, Value as Json};
use crate::sunbird::plugin::log::{Level, write};
use crate::sunbird::plugin::settings::Spec;
use crate::sunbird::plugin::storage;
use crate::sunbird::plugin::stores::{Cell as Stored, sql};
use crate::sunbird::plugin::types::Icon;
use crate::sunbird::plugin::ui::{
    Action, Align, Button, ButtonStyle, Choice, Component, Dialog, DialogSize, Image,
    MessageAction, Mounted, Node, Scroll, Select, SelectEntry, Space, TextStyle, UiError,
    add_status_action, mount, open_dialog, toast,
};
use crate::until::Clear;
use crate::{Hook, Toggle, fields, is_on};

pub const LIST: &str = "statusPresetList";
const KEPT: &str = "statusPresets";
const SETS_STATUS: &str = "sunbird:sets-status";
const TITLE: &str = "Status presets";
const TOLD: &str = "Set one from the menu where you pick Online or Idle";
const NEW: &str = "New preset";
const EMPTY: &str = "No presets yet. Write one, or save the status you have now";
const NOT_READ: &str = "Your status presets can't be read, so nothing was changed";
const NOT_SAVED: &str = "Couldn't save the status presets";
const NOT_OPENED: &str = "Couldn't open the status presets";
const NOT_SET: &str = "Discord didn't take this status";
const WRITE_TIME: &str = "Write a time like 45 min, 2 hours or 18:00";
const SAVE_CURRENT: &str = "Save Current Status";
const LINE: &str = "-";
const OWN: &str = "own";
const HEIGHT: u32 = 480;
const EMOJI: u32 = 24;
const MOST: usize = 15;
const LONGEST_TEXT: usize = 128;
const LONGEST_ROW: usize = 40;
const LONGEST_EMOJI: usize = 16;
const TIMES: [(&str, Clear, &str); 8] = [
    ("never", Clear::Never, "Don't clear"),
    ("today", Clear::Today, "Today"),
    ("30", Clear::After(30), "30 minutes"),
    ("60", Clear::After(60), "1 hour"),
    ("120", Clear::After(120), "2 hours"),
    ("240", Clear::After(240), "4 hours"),
    ("480", Clear::After(480), "8 hours"),
    ("1440", Clear::After(1440), "24 hours"),
];

#[derive(Clone, Debug, PartialEq, Eq)]
struct Emoji {
    name: String,
    id: Option<u64>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Preset {
    text: String,
    emoji: Option<Emoji>,
    clear: Clear,
}

struct Kept {
    presets: Vec<Preset>,
    whole: bool,
}

struct Draft {
    at: Option<usize>,
    fresh: bool,
    text: String,
    typed_emoji: String,
    server_emoji: Option<Emoji>,
    clear: Clear,
    own: Option<String>,
    means: Option<Node>,
}

struct Window {
    _page: Mounted,
    root: Node,
    footer: Node,
    drawn: Vec<Node>,
    ends: Vec<Node>,
    draft: Option<Draft>,
}

struct Drawing {
    title: &'static str,
    told: &'static str,
    drawn: Vec<Node>,
    ends: Vec<Node>,
}

thread_local! {
    static PRESETS: RefCell<Option<Kept>> = const { RefCell::new(None) };
    static ROW: RefCell<Option<Action>> = const { RefCell::new(None) };
    static WINDOW: RefCell<Option<Window>> = const { RefCell::new(None) };
    static SETTING: Cell<bool> = const { Cell::new(false) };
}

pub fn settings() -> Spec {
    fields::button(LIST, TITLE, "Add, change or delete them")
}

pub fn enable() -> Result<(), Unavailable> {
    if storage::get(SETS_STATUS).is_none() {
        return Err(Unavailable::from(
            "Discord's own way to set a status was not found in this version",
        ));
    }
    let row = row().map_err(|err| {
        Unavailable(format!(
            "the status menu was not found in this Discord version ({})",
            err.name()
        ))
    })?;
    ROW.set(Some(row));
    Ok(())
}

pub fn sync() {
    if !is_on(Toggle::StatusPresets) {
        close();
        ROW.take();
        PRESETS.take();
    }
}

pub fn close() {
    WINDOW.take();
}

fn warn(what: &str) {
    write(Level::Warn, &format!("status presets: {what}"));
}

fn row() -> Result<Action, UiError> {
    let choice = |label: String| Choice {
        label,
        icon: None,
        danger: false,
    };
    let mut children = presets(|presets| {
        presets
            .iter()
            .map(|preset| match preset.row() {
                label if label == LINE => choice(format!("{label} ")),
                label => choice(label),
            })
            .collect::<Vec<_>>()
    });
    if !children.is_empty() {
        children.push(choice(LINE.to_owned()));
    }
    children.push(choice(SAVE_CURRENT.to_owned()));
    children.push(choice("Edit Presets".to_owned()));
    let action = MessageAction {
        row: Choice {
            icon: Some(Icon::Mana("EmojiGrinningFaceWithBigEyes".to_owned())),
            ..choice("Status Presets".to_owned())
        },
        priority: 0,
        conditional: false,
        children,
    };
    add_status_action(Hook::Presets.into(), &action)
}

impl Emoji {
    fn typed(typed: &str) -> Option<Self> {
        let typed = typed.trim();
        let drawn = |letter: char| u32::from(letter) >= 0x2000 || matches!(letter, '©' | '®');
        let part = |letter: char| drawn(letter) || matches!(letter, '0'..='9' | '#' | '*');
        (typed.chars().count() <= LONGEST_EMOJI
            && typed.chars().any(drawn)
            && typed.chars().all(part))
        .then(|| Self {
            name: typed.to_owned(),
            id: None,
        })
    }

    fn told(&self) -> String {
        if self.id.is_some() {
            format!(":{}:", self.name)
        } else {
            self.name.clone()
        }
    }

    fn node(&self) -> Result<Node, UiError> {
        let Some(id) = self.id else {
            return text(&self.name, TextStyle::Heading, &[]);
        };
        create(&Component::Image(Image {
            url: format!("https://cdn.discordapp.com/emojis/{id}.webp?size=48"),
            width: EMOJI,
            height: EMOJI,
        }))
    }
}

impl Preset {
    fn row(&self) -> String {
        let emoji = self
            .emoji
            .as_ref()
            .filter(|emoji| emoji.id.is_none() || self.text.is_empty())
            .map(Emoji::told);
        let label = emoji
            .into_iter()
            .chain((!self.text.is_empty()).then(|| self.text.clone()))
            .collect::<Vec<_>>()
            .join(" ");
        if label.chars().count() <= LONGEST_ROW {
            return label;
        }
        let cut = label.chars().take(LONGEST_ROW).collect::<String>();
        format!("{}…", cut.trim_end())
    }

    fn kept(&self) -> String {
        let emoji = self.emoji.as_ref().map_or_default(|emoji| {
            let id = emoji
                .id
                .map_or_default(|id| format!(",\"emojiId\":\"{id}\""));
            format!(",\"emoji\":{}{id}", quoted(&emoji.name))
        });
        format!(
            "{{\"text\":{},\"clear\":{}{emoji}}}",
            quoted(&self.text),
            quoted(&self.clear.kept())
        )
    }

    fn read(kept: &Json) -> Option<Self> {
        let text = |key: &str| kept.get(key)?.text();
        Some(Self {
            text: text("text")?,
            emoji: text("emoji").map(|name| Emoji {
                name,
                id: text("emojiId").and_then(|id| id.parse().ok()),
            }),
            clear: Clear::read(&text("clear")?)?,
        })
    }

    fn body(&self, now: u64) -> String {
        let mut parts = Vec::new();
        if !self.text.is_empty() {
            parts.push(format!("\"text\":{}", quoted(&self.text)));
        }
        if let Some(emoji) = &self.emoji {
            parts.push(format!("\"emoji_name\":{}", quoted(&emoji.name)));
            if let Some(id) = emoji.id {
                parts.push(format!("\"emoji_id\":{id}"));
            }
        }
        if let Some(end) = self.clear.ends(now) {
            parts.push(format!("\"expires_at_ms\":{end}"));
        }
        format!("{{\"custom_status\":{{{}}}}}", parts.join(","))
    }
}

fn load() -> Kept {
    let Some(kept) = storage::get(KEPT) else {
        return Kept {
            presets: Vec::new(),
            whole: true,
        };
    };
    let list = Json::parse(&kept).filter(|kept| kept.kind() == Kind::Array);
    let whole = list.is_some();
    let items = list.map_or_default(|list| list.items());
    let presets = items.iter().filter_map(Preset::read).collect::<Vec<_>>();
    Kept {
        whole: whole && presets.len() == items.len(),
        presets,
    }
}

fn kept<T>(read: impl FnOnce(&mut Kept) -> T) -> T {
    PRESETS.with_borrow_mut(|kept| read(kept.get_or_insert_with(load)))
}

fn presets<T>(read: impl FnOnce(&[Preset]) -> T) -> T {
    kept(|kept| read(&kept.presets))
}

fn keep(change: impl FnOnce(&mut Vec<Preset>)) -> bool {
    if !kept(|kept| kept.whole) {
        toast(NOT_READ);
        return false;
    }
    let mut next = presets(<[Preset]>::to_vec);
    change(&mut next);
    let list = next.iter().map(Preset::kept).collect::<Vec<_>>().join(",");
    if storage::set(KEPT, &format!("[{list}]")).is_err() {
        toast(NOT_SAVED);
        return false;
    }
    kept(|kept| kept.presets = next);
    ROW.take();
    match row() {
        Ok(row) => ROW.set(Some(row)),
        Err(err) => warn(&format!("the row in the menu is gone ({})", err.name())),
    }
    true
}

fn has_room() -> bool {
    let room = presets(|presets| presets.len() < MOST);
    if !room {
        toast(&format!("{MOST} presets is the most, delete one first"));
    }
    room
}

pub async fn pressed(child: Option<u32>) {
    let Some(child) = child.and_then(|child| usize::try_from(child).ok()) else {
        return;
    };
    let (preset, count) = presets(|presets| (presets.get(child).cloned(), presets.len()));
    if let Some(preset) = preset {
        set(&preset).await;
    } else if child == count + usize::from(count > 0) {
        save_current().await;
    } else {
        open();
    }
}

async fn set(preset: &Preset) {
    if SETTING.replace(true) {
        return;
    }
    let at = now();
    let sent = send(Write {
        method: WriteMethod::Patch,
        path: "/users/@me/settings".to_owned(),
        body: Some(preset.body(at)),
    })
    .await;
    SETTING.set(false);
    match sent {
        Ok(answer) if (200..300).contains(&answer.status) => {
            toast(&format!("Status set. {}", preset.clear.told(at)));
        }
        Ok(answer) => {
            warn(&format!("Discord answered {}", answer.status));
            toast(NOT_SET);
        }
        Err(err) => {
            warn(&format!("not sent ({})", err.name()));
            toast(NOT_SET);
        }
    }
}

fn status_in(settings: &[u8], now: u64) -> Option<Preset> {
    const STATUS: u64 = 11;
    const CUSTOM: u64 = 2;
    let status = message(message(settings, STATUS)?, CUSTOM)?;
    let (mut text, mut name) = (String::new(), String::new());
    let (mut id, mut ends, mut since) = (0, 0, 0);
    for (number, field) in read(status) {
        match (number, field) {
            (1, Field::Bytes(bytes)) => text = String::from_utf8_lossy(bytes).into_owned(),
            (2, Field::Number(number)) => id = number,
            (3, Field::Bytes(bytes)) => name = String::from_utf8_lossy(bytes).into_owned(),
            (4, Field::Number(number)) => ends = number,
            (5, Field::Number(number)) => since = number,
            _ => {}
        }
    }
    if (text.is_empty() && name.is_empty()) || (ends != 0 && ends <= now) {
        return None;
    }
    let clear = if ends == 0 {
        Clear::Never
    } else if since == 0 || since > ends {
        Clear::between(now, ends)
    } else {
        Clear::between(since, ends)
    };
    Some(Preset {
        text,
        emoji: (!name.is_empty()).then(|| Emoji {
            name,
            id: (id != 0).then_some(id),
        }),
        clear,
    })
}

async fn save_current() {
    let rows = match sql(USER_SETTINGS.to_owned(), Vec::new()).await {
        Ok(rows) => rows.rows,
        Err(err) => {
            warn(&format!("reading the status: {err}"));
            toast("Couldn't read your status");
            return;
        }
    };
    let status = match rows.first().and_then(|row| row.first()) {
        Some(Stored::Blob(settings)) => status_in(settings, now()),
        _ => None,
    };
    let Some(status) = status else {
        toast("You have no custom status right now");
        return;
    };
    if presets(|presets| presets.contains(&status)) {
        toast("This status is already saved");
        return;
    }
    if !has_room() {
        return;
    }
    if keep(|presets| presets.push(status)) {
        toast("Status saved");
        redraw();
    }
}

pub fn create(component: &Component) -> Result<Node, UiError> {
    Node::create(Hook::Part.into(), component)
}

pub fn text(value: &str, style: TextStyle, hints: &[&str]) -> Result<Node, UiError> {
    Ok(hint(create(&parts::text(value, style, None))?, hints))
}

pub fn muted(value: &str) -> Result<Node, UiError> {
    text(value, TextStyle::Muted, &["text-sm"])
}

fn button(label: &str, style: ButtonStyle, tag: Hook) -> Result<Node, UiError> {
    Node::create(tag.into(), &parts::button(label, style))
}

fn save_button(empty: bool) -> Component {
    Component::Button(Button {
        disabled: empty,
        ..parts::plain("Save", None, ButtonStyle::Primary)
    })
}

fn field(initial: &str, placeholder: &str, tag: Hook) -> Result<Node, UiError> {
    Node::create(tag.into(), &parts::field(initial, placeholder))
}

fn group(title: &str) -> Result<Node, UiError> {
    let group = create(&parts::column(Space::Sm, Align::Stretch))?;
    group.insert(&text(title, TextStyle::Body, &["text-sm", "bold"])?, None);
    Ok(group)
}

pub fn scroll() -> Result<Node, UiError> {
    create(&Component::Scroll(Scroll {
        max_height: Some(HEIGHT),
        columns: 1,
    }))
}

fn line(index: u32, preset: &Preset, at: u64) -> Result<Node, UiError> {
    let line = Node::create(Hook::Many(index).into(), &parts::row(Space::Md, false))?;
    if let Some(emoji) = &preset.emoji {
        line.insert(&emoji.node()?, None);
    }
    let words = create(&parts::column(Space::Xs, Align::Stretch))?;
    let title = match &preset.emoji {
        Some(emoji) if preset.text.is_empty() && emoji.id.is_some() => emoji.told(),
        Some(_) if preset.text.is_empty() => "Only the emoji".to_owned(),
        _ => preset.text.clone(),
    };
    words.insert(&text(&title, TextStyle::Body, &["row"])?, None);
    words.insert(&muted(&preset.clear.told(at))?, None);
    line.insert(&words, None);
    let arrow = Component::Icon(Icon::Mana("ChevronSmallRight".to_owned()));
    line.insert(&create(&arrow)?, None);
    Ok(hint(line, &["press", "row"]))
}

fn draw_list() -> Result<Drawing, UiError> {
    let presets = presets(<[Preset]>::to_vec);
    let area = if presets.is_empty() {
        text(EMPTY, TextStyle::Body, &[])?
    } else {
        let list = hint(scroll()?, &["row"]);
        let at = now();
        for (index, preset) in (0..).zip(&presets) {
            list.insert(&line(index, preset, at)?, None);
        }
        list
    };
    Ok(Drawing {
        title: TITLE,
        told: TOLD,
        drawn: vec![area],
        ends: vec![
            button(SAVE_CURRENT, ButtonStyle::Secondary, Hook::SaveCurrent)?,
            button("New Preset", ButtonStyle::Primary, Hook::New)?,
        ],
    })
}

fn draw_emoji(draft: &Draft) -> Result<Node, UiError> {
    let group = group("Emoji")?;
    if let Some(emoji) = &draft.server_emoji {
        let line = create(&parts::row(Space::Sm, false))?;
        line.insert(&emoji.node()?, None);
        line.insert(&text(&emoji.told(), TextStyle::Body, &["row"])?, None);
        line.insert(
            &button("Remove", ButtonStyle::Pill, Hook::RemoveEmoji)?,
            None,
        );
        group.insert(&line, None);
        return Ok(group);
    }
    group.insert(
        &field(&draft.typed_emoji, "Paste an emoji", Hook::TypedEmoji)?,
        None,
    );
    group.insert(
        &muted("Windows + . opens a list. For a server emoji, save a status that has it")?,
        None,
    );
    Ok(group)
}

fn draw_clear(draft: &mut Draft) -> Result<Node, UiError> {
    let group = group("Clear after")?;
    let selected = match draft.own {
        Some(_) => OWN,
        None => TIMES
            .iter()
            .find(|(_, clear, _)| *clear == draft.clear)
            .map_or(OWN, |&(value, ..)| value),
    };
    let entries = TIMES
        .iter()
        .map(|&(value, _, label)| (value, label))
        .chain([(OWN, "Own time")])
        .map(|(value, label)| SelectEntry {
            value: value.to_owned(),
            label: label.to_owned(),
        })
        .collect();
    let picks = Select {
        entries,
        selected: Some(selected.to_owned()),
    };
    group.insert(&Node::create_select(Hook::PickClear.into(), &picks)?, None);
    if let Some(own) = &draft.own {
        let typed = field(own, "2 hours or 18:00", Hook::OwnTime)?;
        group.insert(
            &if own.is_empty() {
                hint(typed, &["focus"])
            } else {
                typed
            },
            None,
        );
        let means = muted(&means(own))?;
        group.insert(&means, None);
        draft.means = Some(means);
    }
    Ok(group)
}

fn means(own: &str) -> String {
    Clear::parse(own).map_or_else(|| WRITE_TIME.to_owned(), |clear| clear.told(now()))
}

fn draw_one(draft: &mut Draft) -> Result<Drawing, UiError> {
    let groups = create(&parts::column(Space::Xl, Align::Stretch))?;
    let status = group("Status")?;
    let typed = field(&draft.text, "What are you up to?", Hook::Text)?;
    let fresh = std::mem::take(&mut draft.fresh);
    status.insert(
        &if fresh || draft.text.is_empty() && draft.own.is_none() {
            hint(typed, &["focus"])
        } else {
            typed
        },
        None,
    );
    groups.insert(&status, None);
    groups.insert(&draw_emoji(draft)?, None);
    groups.insert(&draw_clear(draft)?, None);
    let area = scroll()?;
    area.insert(&groups, None);
    let back = button(TITLE, ButtonStyle::Pill, Hook::Back)?;
    let mut ends = Vec::new();
    if draft.at.is_some() {
        ends.push(button("Delete", ButtonStyle::Danger, Hook::Delete)?);
    }
    ends.push(Node::create(
        Hook::Save.into(),
        &save_button(draft.is_empty()),
    )?);
    Ok(Drawing {
        title: if draft.at.is_some() {
            "Edit preset"
        } else {
            NEW
        },
        told: "",
        drawn: vec![hint(back, &["back"]), area],
        ends,
    })
}

fn window() -> Result<Window, UiError> {
    let root = Node::create(
        Hook::Window.into(),
        &parts::column(Space::Md, Align::Stretch),
    )?;
    let footer = create(&parts::row(Space::Sm, false))?;
    let dialog = Dialog {
        title: TITLE.to_owned(),
        subtitle: Some(TOLD.to_owned()),
        size: DialogSize::Small,
    };
    Ok(Window {
        _page: open_dialog(&dialog, &root, Some(&footer))?,
        root,
        footer,
        drawn: Vec::new(),
        ends: Vec::new(),
        draft: None,
    })
}

impl Window {
    fn draw(&mut self) -> Result<(), UiError> {
        let drawing = match &mut self.draft {
            Some(draft) => draw_one(draft)?,
            None => draw_list()?,
        };
        for old in self.drawn.drain(..) {
            self.root.remove(&old);
        }
        for old in self.ends.drain(..) {
            self.footer.remove(&old);
        }
        for new in &drawing.drawn {
            self.root.insert(new, None);
        }
        for new in &drawing.ends {
            self.footer.insert(new, None);
        }
        self.drawn = drawing.drawn;
        self.ends = drawing.ends;
        let title = if drawing.told.is_empty() {
            format!("title:{}", drawing.title)
        } else {
            format!("title:{}\n{}", drawing.title, drawing.told)
        };
        let _ = mount(&title, &self.root);
        Ok(())
    }
}

pub fn open() {
    close();
    let opened = window().and_then(|mut window| {
        window.draw()?;
        Ok(window)
    });
    match opened {
        Ok(window) => WINDOW.set(Some(window)),
        Err(err) => {
            warn(&format!("the window did not open ({})", err.name()));
            toast(NOT_OPENED);
        }
    }
}

fn redraw() {
    WINDOW.with_borrow_mut(|window| {
        if let Some(window) = window
            && let Err(err) = window.draw()
        {
            warn(&format!("the window was not drawn ({})", err.name()));
        }
    });
}

fn draft<T>(change: impl FnOnce(&mut Draft) -> T) -> Option<T> {
    WINDOW.with_borrow_mut(|window| Some(change(window.as_mut()?.draft.as_mut()?)))
}

fn show(draft: Option<Draft>) {
    WINDOW.with_borrow_mut(|window| {
        if let Some(window) = window {
            window.draft = draft;
        }
    });
    redraw();
}

fn draft_of(at: Option<usize>, preset: Preset) -> Draft {
    let listed = TIMES.iter().any(|(_, clear, _)| *clear == preset.clear);
    let (server_emoji, typed_emoji) = match preset.emoji {
        Some(emoji) if emoji.id.is_some() => (Some(emoji), String::new()),
        emoji => (None, emoji.map_or_default(|emoji| emoji.name)),
    };
    Draft {
        at,
        fresh: true,
        text: preset.text,
        typed_emoji,
        server_emoji,
        clear: preset.clear,
        own: (!listed).then(|| preset.clear.typed()),
        means: None,
    }
}

fn type_in(change: impl FnOnce(&mut Draft)) {
    WINDOW.with_borrow_mut(|window| {
        let Some(window) = window else {
            return;
        };
        let Some(draft) = &mut window.draft else {
            return;
        };
        let before = draft.is_empty();
        change(draft);
        let empty = draft.is_empty();
        if before != empty
            && let Some(save) = window.ends.last()
        {
            let _ = save.update(&save_button(empty));
        }
    });
}

impl Draft {
    fn is_empty(&self) -> bool {
        self.server_emoji.is_none()
            && self.text.trim().is_empty()
            && self.typed_emoji.trim().is_empty()
    }

    fn finished(&self) -> Result<Preset, String> {
        let text = self.text.trim();
        if text.chars().count() > LONGEST_TEXT {
            return Err(format!(
                "A status has {LONGEST_TEXT} letters at most, this one has {}",
                text.chars().count()
            ));
        }
        let emoji = match &self.server_emoji {
            Some(emoji) => Some(emoji.clone()),
            None if self.typed_emoji.trim().is_empty() => None,
            None => Some(
                Emoji::typed(&self.typed_emoji).ok_or("Only one emoji fits in the emoji field")?,
            ),
        };
        if text.is_empty() && emoji.is_none() {
            return Err("Write something or add an emoji first".to_owned());
        }
        let clear = match &self.own {
            Some(own) => Clear::parse(own).ok_or(WRITE_TIME)?,
            None => self.clear,
        };
        Ok(Preset {
            text: text.to_owned(),
            emoji,
            clear,
        })
    }
}

fn save() {
    let Some((at, finished)) = draft(|draft| (draft.at, draft.finished())) else {
        return;
    };
    let preset = match finished {
        Ok(preset) => preset,
        Err(reason) => {
            toast(&reason);
            return;
        }
    };
    if at.is_none() && !has_room() {
        return;
    }
    let saved = keep(|presets| match at.and_then(|at| presets.get_mut(at)) {
        Some(old) => *old = preset,
        None => presets.push(preset),
    });
    if saved {
        show(None);
    }
}

fn delete() {
    let Some(Some(at)) = draft(|draft| draft.at) else {
        return;
    };
    let deleted = keep(|presets| {
        if at < presets.len() {
            presets.remove(at);
        }
    });
    if deleted {
        show(None);
    }
}

fn pick_clear(value: &str) {
    draft(|draft| {
        if value == OWN {
            draft.own = Some(draft.clear.typed());
        } else if let Some(&(_, clear, _)) = TIMES.iter().find(|(known, ..)| *known == value) {
            draft.clear = clear;
            draft.own = None;
        }
    });
    redraw();
}

fn type_own(typed: String) {
    draft(|draft| {
        if let Some(node) = &draft.means {
            let _ = node.update(&parts::text(&means(&typed), TextStyle::Muted, None));
        }
        draft.own = Some(typed);
    });
}

pub async fn event(tag: Hook, event: UiEvent) {
    match (tag, event) {
        (Hook::Window, UiEvent::Dismissed) => close(),
        (Hook::SaveCurrent, UiEvent::Press) => save_current().await,
        (Hook::New, UiEvent::Press) if has_room() => {
            show(Some(draft_of(None, Preset::default())));
        }
        (Hook::Many(index), UiEvent::Press) => {
            let at = usize::try_from(index).unwrap_or(usize::MAX);
            if let Some(preset) = presets(|presets| presets.get(at).cloned()) {
                show(Some(draft_of(Some(at), preset)));
            }
        }
        (Hook::Back, UiEvent::Press) => show(None),
        (Hook::Save, UiEvent::Press) | (Hook::Text | Hook::OwnTime, UiEvent::Submit(_)) => save(),
        (Hook::Delete, UiEvent::Press) => delete(),
        (Hook::RemoveEmoji, UiEvent::Press) => {
            draft(|draft| draft.server_emoji = None);
            redraw();
        }
        (Hook::Text, UiEvent::Input(typed)) => {
            type_in(|draft| draft.text = typed);
        }
        (Hook::TypedEmoji, UiEvent::Input(typed)) => {
            type_in(|draft| draft.typed_emoji = typed);
        }
        (Hook::PickClear, UiEvent::Input(value)) => pick_clear(&value),
        (Hook::OwnTime, UiEvent::Input(typed)) => type_own(typed),
        _ => {}
    }
}
