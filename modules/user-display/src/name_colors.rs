use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;

use plumecord_sdk::{Unavailable, avatar};

use crate::exports::sunbird::plugin::ui_handler::Event as UiEvent;
use crate::parts::{self, hint};
use crate::sunbird::plugin::json::{Kind, Value as Json};
use crate::sunbird::plugin::log::{Level, write};
use crate::sunbird::plugin::settings::Spec;
use crate::sunbird::plugin::storage;
use crate::sunbird::plugin::stores::{Cell as Field, sql};
use crate::sunbird::plugin::types::Icon;
use crate::sunbird::plugin::ui::{
    Action, Align, ButtonStyle, Component, Decorator, Dialog, DialogSize, Image, MenuTarget,
    Mounted, Node, Rendered, Scroll, Space, TextStyle, UiError, decorate, mount, open_dialog,
    toast,
};
use crate::{Hook, Toggle, fields, is_on, rows};

pub const LIST: &str = "nameColorList";
pub const STEADY: &str = "steadyNameColors";
pub const PEOPLE: u32 = 1 << 12;
const KEPT: &str = "nameColors";
const TITLE: &str = "Your colors";
const TOLD: &str = "Only you see these colors, on this PC";
const EMPTY: &str = "No colors yet. Right-click someone and pick Name Color";
const ONLY_YOU: &str = "Only you see it, on this PC. A color that is hard to read on your theme is \
    drawn a little lighter or darker";
const HEIGHT: u32 = 480;
const AVATAR: u32 = 32;
const SATURATION: f64 = 0.8;
const LIGHTNESS: f64 = 0.7;
const FOUND: &str = "SELECT CAST(k AS INTEGER), \
    coalesce(json_extract(CAST(v AS TEXT), '$.global_name'), \
        json_extract(CAST(v AS TEXT), '$.username')), \
    json_extract(CAST(v AS TEXT), '$.username'), \
    json_extract(CAST(v AS TEXT), '$.avatar') \
    FROM users WHERE k IN (SELECT printf('%020d', value) FROM json_each(?1))";

pub struct Person {
    pub id: u64,
    pub name: String,
    username: Option<String>,
    face: String,
}

struct Saved {
    colors: BTreeMap<u64, u32>,
    whole: bool,
}

struct Editing {
    user: u64,
    name: String,
    color: u32,
    sample: Node,
    from_list: bool,
}

struct Window {
    _page: Mounted,
    root: Node,
    footer: Node,
    drawn: Vec<Node>,
    ends: Vec<Node>,
    listed: Vec<u64>,
    editing: Option<Editing>,
}

thread_local! {
    static COLORS: RefCell<Option<Saved>> = const { RefCell::new(None) };
    static PICKED: RefCell<Option<Decorator>> = const { RefCell::new(None) };
    static PLAIN: RefCell<Option<Decorator>> = const { RefCell::new(None) };
    static WINDOW: RefCell<Option<Window>> = const { RefCell::new(None) };
    static ASKED: Cell<u32> = const { Cell::new(0) };
}

pub fn settings() -> Vec<Spec> {
    vec![
        fields::switch(
            STEADY,
            "A color for everyone",
            "People without a role color get one that never changes. When off, only those you pick",
            true,
        ),
        fields::button(LIST, TITLE, "The people you picked a color for"),
    ]
}

pub fn enable() -> Result<Option<Action>, Unavailable> {
    let picked = decorate(Hook::NamePicked.into(), "name-color", 0).map_err(|err| {
        Unavailable(format!(
            "the names in chat and the member list were not found in this Discord version ({})",
            err.name()
        ))
    })?;
    PICKED.set(Some(picked));
    Ok(rows::menu(
        Hook::NameRow,
        MenuTarget::User,
        "Name Color",
        "PaintPalette",
    )
    .inspect_err(|reason| write(Level::Warn, &format!("name colors: {}", reason.0)))
    .ok())
}

pub fn sync() {
    let on = is_on(Toggle::IrcColors);
    if !on {
        close();
        PICKED.take();
        COLORS.take();
    }
    let steady = on && fields::is_on(STEADY);
    PLAIN.with_borrow_mut(|held| {
        if !steady {
            *held = None;
        } else if held.is_none() {
            *held = decorate(Hook::NameSteady.into(), "plain-name-color", 0)
                .inspect_err(|err| {
                    write(Level::Warn, &format!("name colors: {}", err.name()));
                })
                .ok();
        }
    });
}

fn hex(color: u32) -> String {
    format!("{color:06x}")
}

fn parsed(text: &str) -> Option<u32> {
    let digits = text.trim().trim_start_matches('#');
    (digits.len() == 6 && digits.bytes().all(|digit| digit.is_ascii_hexdigit()))
        .then(|| u32::from_str_radix(digits, 16).ok())
        .flatten()
}

fn load() -> Saved {
    let Some(kept) = storage::get(KEPT) else {
        return Saved {
            colors: BTreeMap::new(),
            whole: true,
        };
    };
    let kept = Json::parse(&kept).filter(|kept| kept.kind() == Kind::Object);
    let whole = kept.is_some();
    let entries = kept.map_or_default(|kept| kept.entries());
    let colors = entries
        .into_iter()
        .filter_map(|(user, color)| Some((user.parse().ok()?, parsed(&color.text()?)?)))
        .collect();
    Saved { colors, whole }
}

fn saved<T>(read: impl FnOnce(&mut Saved) -> T) -> T {
    COLORS.with_borrow_mut(|saved| read(saved.get_or_insert_with(load)))
}

fn colors<T>(read: impl FnOnce(&mut BTreeMap<u64, u32>) -> T) -> T {
    saved(|saved| read(&mut saved.colors))
}

fn readable() -> bool {
    let whole = saved(|saved| saved.whole);
    if !whole {
        toast("Your saved colors can't be read, so nothing was changed");
    }
    whole
}

fn color_of(user: u64) -> Option<u32> {
    colors(|colors| colors.get(&user).copied())
}

fn keep(user: u64, color: Option<u32>) {
    if !readable() {
        return;
    }
    let mut next = colors(|colors| colors.clone());
    match color {
        Some(color) => next.insert(user, color),
        None => next.remove(&user),
    };
    let list = next
        .iter()
        .map(|(user, color)| format!("\"{user}\":\"{}\"", hex(*color)))
        .collect::<Vec<_>>()
        .join(",");
    if storage::set(KEPT, &format!("{{{list}}}")).is_err() {
        toast("Couldn't save the color");
        return;
    }
    colors(|colors| *colors = next);
    PICKED.with_borrow(|picked| {
        if let Some(picked) = picked {
            picked.invalidate(Some(user));
        }
    });
}

const fn mixed(user: u64) -> u64 {
    let mut mixed = user.wrapping_add(0x9E37_79B9_7F4A_7C15);
    mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    mixed ^ (mixed >> 31)
}

fn steady(user: u64) -> u32 {
    let hue = f64::from(u16::try_from(mixed(user) % 360).unwrap_or(0));
    let reach = SATURATION * LIGHTNESS.min(1.0 - LIGHTNESS);
    [0.0, 8.0, 4.0].into_iter().fold(0, |rgb, offset| {
        let at = (offset + hue / 30.0) % 12.0;
        let part = reach.mul_add(-(at - 3.0).min(9.0 - at).clamp(-1.0, 1.0), LIGHTNESS);
        rgb << 8 | byte(part)
    })
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "kept between 0 and 255"
)]
fn byte(part: f64) -> u32 {
    (part * 255.0).round().clamp(0.0, 255.0) as u32
}

pub fn render(tag: Hook, user: u64) -> Option<Rendered> {
    let color = if tag == Hook::NamePicked {
        color_of(user)?
    } else {
        steady(user)
    };
    Some(Rendered {
        pieces: Vec::new(),
        tint: Some(0xFF00_0000 | color),
    })
}

pub fn close() {
    ASKED.set(ASKED.get().wrapping_add(1));
    WINDOW.take();
}

fn text_of(field: Option<&Field>) -> Option<String> {
    match field? {
        Field::Text(text) if !text.is_empty() => Some(text.clone()),
        _ => None,
    }
}

pub async fn people(ids: &[u64]) -> Vec<Person> {
    let asked = ids.iter().map(u64::to_string).collect::<Vec<_>>().join(",");
    let rows = sql(FOUND.to_owned(), vec![format!("[{asked}]")])
        .await
        .inspect_err(|err| write(Level::Warn, &format!("names of people: {err}")))
        .map_or_default(|found| found.rows);
    let mut known = rows
        .iter()
        .filter_map(|row| {
            let id = match row.first()? {
                Field::Integer(id) => u64::try_from(*id).ok()?,
                _ => return None,
            };
            let person = Person {
                id,
                name: text_of(row.get(1))?,
                username: text_of(row.get(2)),
                face: avatar(id, text_of(row.get(3)).as_deref(), 64),
            };
            Some((id, person))
        })
        .collect::<BTreeMap<_, _>>();
    let mut people = ids
        .iter()
        .map(|&id| {
            known.remove(&id).unwrap_or_else(|| Person {
                id,
                name: format!("ID {id}"),
                username: None,
                face: avatar(id, None, 64),
            })
        })
        .collect::<Vec<_>>();
    people.sort_by_cached_key(|person| person.name.to_lowercase());
    people
}

fn create(component: &Component) -> Result<Node, UiError> {
    Node::create(Hook::NamePart.into(), component)
}

fn text(value: &str, style: TextStyle, hints: &[&str]) -> Result<Node, UiError> {
    Ok(hint(create(&parts::text(value, style, None))?, hints))
}

fn sample(name: &str, color: u32) -> Component {
    parts::text(name, TextStyle::Body, Some(color))
}

pub fn face(person: &Person) -> Result<Node, UiError> {
    let image = create(&Component::Image(Image {
        url: person.face.clone(),
        width: AVATAR,
        height: AVATAR,
    }))?;
    Ok(hint(image, &["round"]))
}

fn named(person: &Person, color: u32) -> Result<(Node, Node), UiError> {
    let words = create(&parts::column(Space::Xs, Align::Start))?;
    let name = hint(create(&sample(&person.name, color))?, &["row"]);
    words.insert(&name, None);
    if let Some(username) = &person.username {
        let username = text(username, TextStyle::Muted, &["text-sm"])?;
        words.insert(&username, None);
    }
    Ok((words, name))
}

fn line(index: u32, person: &Person, color: u32) -> Result<Node, UiError> {
    let row = Node::create(
        Hook::Row(PEOPLE + index).into(),
        &parts::row(Space::Md, false),
    )?;
    let row = hint(row, &["press", "row"]);
    row.insert(&face(person)?, None);
    row.insert(&named(person, color)?.0, None);
    let arrow = Component::Icon(Icon::Mana("ChevronSmallRight".to_owned()));
    row.insert(&create(&arrow)?, None);
    Ok(row)
}

fn open(title: &str, told: Option<&str>) -> Result<Window, UiError> {
    let root = Node::create(
        Hook::NameDialog.into(),
        &parts::column(Space::Md, Align::Stretch),
    )?;
    let footer = create(&parts::row(Space::Sm, false))?;
    let dialog = Dialog {
        title: title.to_owned(),
        subtitle: told.map(str::to_owned),
        size: DialogSize::Small,
    };
    Ok(Window {
        _page: open_dialog(&dialog, &root, Some(&footer))?,
        root,
        footer,
        drawn: Vec::new(),
        ends: Vec::new(),
        listed: Vec::new(),
        editing: None,
    })
}

impl Window {
    fn show(&mut self, title: &str, drawn: Vec<Node>, ends: Vec<Node>) {
        for old in self.drawn.drain(..) {
            self.root.remove(&old);
        }
        for old in self.ends.drain(..) {
            self.footer.remove(&old);
        }
        for new in &drawn {
            self.root.insert(new, None);
        }
        for new in &ends {
            self.footer.insert(new, None);
        }
        self.drawn = drawn;
        self.ends = ends;
        let _ = mount(&format!("title:{title}"), &self.root);
    }
}

fn told(shown: Result<(), UiError>) {
    if let Err(err) = shown {
        let reason = format!("name colors: the window did not open: {}", err.name());
        write(Level::Warn, &reason);
        toast("Couldn't open your colors");
    }
}

fn draw_one(person: &Person, from_list: bool) -> Result<(), UiError> {
    let kept = color_of(person.id);
    let color = kept.unwrap_or_else(|| steady(person.id));
    let title = format!("Your color for {}", person.name);
    let mut drawn = Vec::new();
    if from_list {
        let back = Node::create(
            Hook::NameBack.into(),
            &parts::button(TITLE, ButtonStyle::Pill),
        )?;
        drawn.push(hint(back, &["back"]));
    }
    let top = create(&parts::row(Space::Md, false))?;
    top.insert(&face(person)?, None);
    let (words, sample) = named(person, color)?;
    top.insert(&words, None);
    drawn.push(top);
    drawn.push(
        Node::create_color_picker(Hook::NamePicker.into(), color).or_else(|_| {
            let field = parts::field(&format!("#{}", hex(color)), "#rrggbb");
            Node::create(Hook::NamePicker.into(), &field).map(|field| hint(field, &["focus"]))
        })?,
    );
    drawn.push(text(ONLY_YOU, TextStyle::Muted, &["text-sm"])?);
    let mut ends = Vec::new();
    if kept.is_some() {
        let reset = parts::button("Reset Color", ButtonStyle::Danger);
        ends.push(Node::create(Hook::NameReset.into(), &reset)?);
    }
    let save = parts::button("Save", ButtonStyle::Primary);
    ends.push(Node::create(Hook::NameSave.into(), &save)?);
    let window = WINDOW.take().filter(|_| from_list);
    let mut window = match window {
        Some(window) => window,
        None => open(&title, None)?,
    };
    window.show(&title, drawn, ends);
    window.editing = Some(Editing {
        user: person.id,
        name: person.name.clone(),
        color,
        sample,
        from_list,
    });
    WINDOW.set(Some(window));
    Ok(())
}

fn draw_list(people: &[Person]) -> Result<(), UiError> {
    let drawn = if people.is_empty() {
        text(EMPTY, TextStyle::Body, &[])?
    } else {
        let list = create(&Component::Scroll(Scroll {
            max_height: Some(HEIGHT),
            columns: 1,
        }))?;
        let list = hint(list, &["row"]);
        for (index, person) in (0..).zip(people) {
            let color = color_of(person.id).unwrap_or_else(|| steady(person.id));
            list.insert(&line(index, person, color)?, None);
        }
        list
    };
    let mut window = match WINDOW.take() {
        Some(window) => window,
        None => open(TITLE, Some(TOLD))?,
    };
    window.show(&format!("{TITLE}\n{TOLD}"), vec![drawn], Vec::new());
    window.editing = None;
    window.listed = people.iter().map(|person| person.id).collect();
    WINDOW.set(Some(window));
    Ok(())
}

pub async fn pick(user: u64) {
    close();
    one(user, false).await;
}

async fn one(user: u64, from_list: bool) {
    if !readable() {
        return;
    }
    let asked = ASKED.get();
    let found = people(&[user]).await;
    if ASKED.get() != asked {
        return;
    }
    if let Some(person) = found.first() {
        told(draw_one(person, from_list));
    }
}

pub async fn list() {
    if !readable() {
        return;
    }
    let asked = ASKED.get();
    let ids = colors(|colors| colors.keys().copied().collect::<Vec<_>>());
    let found = people(&ids).await;
    if ASKED.get() == asked {
        told(draw_list(&found));
    }
}

fn typed(text: &str) {
    let Some(color) = parsed(text) else {
        return;
    };
    WINDOW.with_borrow_mut(|window| {
        let Some(editing) = window.as_mut().and_then(|window| window.editing.as_mut()) else {
            return;
        };
        editing.color = color;
        let _ = editing.sample.update(&sample(&editing.name, color));
    });
}

async fn finish(kept: bool) {
    let done = WINDOW.with_borrow_mut(|window| window.as_mut()?.editing.take());
    let Some(editing) = done else {
        return;
    };
    keep(editing.user, kept.then_some(editing.color));
    if editing.from_list {
        list().await;
    } else {
        close();
    }
}

pub async fn person(row: u32) {
    let user = WINDOW.with_borrow(|window| {
        let index = usize::try_from(row.checked_sub(PEOPLE)?).ok()?;
        window.as_ref()?.listed.get(index).copied()
    });
    if let Some(user) = user {
        one(user, true).await;
    }
}

pub async fn event(tag: Hook, event: UiEvent) {
    match (tag, event) {
        (Hook::NamePicker, UiEvent::Input(text)) => typed(&text),
        (Hook::NamePicker, UiEvent::Submit(text)) => {
            typed(&text);
            finish(true).await;
        }
        (Hook::NameSave, UiEvent::Press) => finish(true).await,
        (Hook::NameReset, UiEvent::Press) => finish(false).await,
        (Hook::NameBack, UiEvent::Press) => list().await,
        (Hook::NameDialog, UiEvent::Dismissed) => close(),
        _ => {}
    }
}
