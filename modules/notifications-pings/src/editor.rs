use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};

use crate::exports::sunbird::plugin::ui_handler::Event as UiEvent;
use crate::keywords::{self, Keyword, MOST_KEYWORDS};
use crate::nodes::{button, column, create, hint, root, row, text};
use crate::sunbird::plugin::host::sleep;
use crate::sunbird::plugin::stores::{Cell as Field, sql};
use crate::sunbird::plugin::types::Icon;
use crate::sunbird::plugin::ui::{
    Align, ButtonStyle, Component, Dialog, DialogSize, Mounted, Node, Scroll, Select, SelectEntry,
    Space, TextStyle, Toggle, current_place, mount, open_dialog, toast,
};
use crate::{Hook, Part, parts};

const HEIGHT: u32 = 480;
const TITLE: &str = "Keywords";
const TOLD: &str = "A message with one of these words pings you like a mention";
const NEW: &str = "New keyword";
const ONLY_WINS: &str = "only";
const NOT_WINS: &str = "not";
const MOST_SERVERS: usize = 200;
const PLACES: usize = 50;
const NAMED_AT_MOST: usize = 3;
const SHORTEST_ID: usize = 17;
const TYPING_MS: u32 = 1_000;
const NAMES: &str = "SELECT k, json_extract(CAST(v AS TEXT), '$.properties.name') FROM guilds \
    WHERE k IN (SELECT printf('%020d', value) FROM json_each(?1)) \
    UNION ALL SELECT substr(k, 22), '#' || json_extract(CAST(v AS TEXT), '$.name') FROM channels \
    WHERE substr(k, 22) IN (SELECT printf('%020d', value) FROM json_each(?1)) \
    UNION ALL SELECT k, coalesce(json_extract(CAST(v AS TEXT), '$.global_name'), \
    json_extract(CAST(v AS TEXT), '$.username')) FROM users \
    WHERE k IN (SELECT printf('%020d', value) FROM json_each(?1))";
const SERVERS: &str = "SELECT k, json_extract(CAST(v AS TEXT), '$.properties.name') FROM guilds \
    ORDER BY 2 COLLATE NOCASE";

#[derive(Clone, Copy, PartialEq, Eq)]
enum View {
    List,
    One(u32),
    Add(u32, Part),
}

struct Editor {
    _page: Mounted,
    root: Node,
    footer: Node,
    drawn: Vec<Node>,
    ends: Vec<Node>,
    view: View,
    keywords: Vec<Keyword>,
    problem: Option<Node>,
    rows: Option<(Node, Option<Node>)>,
    known: Vec<(u64, String)>,
    offered: Vec<u64>,
}

struct Drawing {
    title: String,
    back: Option<String>,
    area: Node,
    ends: Vec<Node>,
    problem: Option<Node>,
    rows: Option<(Node, Option<Node>)>,
}

thread_local! {
    static EDITOR: RefCell<Option<Editor>> = const { RefCell::new(None) };
    static NAMED: RefCell<HashMap<u64, String>> = RefCell::default();
    static TYPED: Cell<u32> = const { Cell::new(0) };
    static UNSAVED: Cell<bool> = const { Cell::new(false) };
}

pub async fn open() {
    close();
    let Some(editor) = build(keywords::stored()) else {
        toast("Couldn't open the keywords");
        return;
    };
    EDITOR.set(Some(editor));
    redraw().await;
}

pub fn close() {
    save_typed();
    EDITOR.set(None);
}

fn build(keywords: Vec<Keyword>) -> Option<Editor> {
    let root = root(Hook::Editor)?;
    let footer = row(Space::Sm, false)?;
    let dialog = Dialog {
        title: TITLE.to_owned(),
        subtitle: None,
        size: DialogSize::Small,
    };
    let page = open_dialog(&dialog, &root, Some(&footer)).ok()?;
    Some(Editor {
        _page: page,
        root,
        footer,
        drawn: Vec::new(),
        ends: Vec::new(),
        view: View::List,
        keywords,
        problem: None,
        rows: None,
        known: Vec::new(),
        offered: Vec::new(),
    })
}

fn scroll() -> Option<Node> {
    create(
        Hook::Window,
        &Component::Scroll(Scroll {
            max_height: Some(HEIGHT),
            columns: 1,
        }),
    )
}

const fn tag(index: u32, part: Part) -> Hook {
    Hook::Keyword(index, part)
}

fn switch(label: &str, on: bool, tag: Hook) -> Option<Node> {
    create(
        tag,
        &Component::Toggle(Toggle {
            label: label.to_owned(),
            on,
        }),
    )
}

fn muted(value: &str) -> Option<Node> {
    text(value, TextStyle::Muted, None, &["text-sm"])
}

fn small_title(value: &str) -> Option<Node> {
    text(value, TextStyle::Body, None, &["text-sm", "bold"])
}

fn fresh() -> Keyword {
    Keyword {
        ignore_case: true,
        ..Keyword::default()
    }
}

fn blank(keyword: &Keyword) -> bool {
    *keyword == Keyword::default() || *keyword == fresh()
}

fn problem(keyword: &Keyword) -> String {
    if keyword.text.is_empty() {
        return String::new();
    }
    keywords::pattern(keyword)
        .err()
        .map_or_default(|err| format!("This one finds nothing, it doesn't read as a regex: {err}"))
}

fn place(id: u64) -> String {
    NAMED.with_borrow(|named| named.get(&id).cloned().unwrap_or_else(|| id.to_string()))
}

fn names(list: &[u64], joined: &str) -> String {
    let mut names = list
        .iter()
        .take(NAMED_AT_MOST)
        .map(|&id| place(id))
        .collect::<Vec<_>>();
    let more = list.len().saturating_sub(NAMED_AT_MOST);
    if more > 0 {
        names.push(format!("{more} more"));
    }
    let end = names.pop().unwrap_or_default();
    if names.is_empty() {
        end
    } else {
        format!("{} {joined} {end}", names.join(", "))
    }
}

fn summary(keyword: &Keyword) -> String {
    let mut told = match (keyword.only.is_empty(), keyword.not.is_empty()) {
        (true, true) => "Everywhere".to_owned(),
        (true, false) => format!("Everywhere except {}", names(&keyword.not, "and")),
        (false, true) => format!("Only {}", names(&keyword.only, "and")),
        (false, false) => format!(
            "Only {}, not {}",
            names(&keyword.only, "and"),
            names(&keyword.not, "or")
        ),
    };
    if keyword.ignore_bots {
        told.push_str(", no bots");
    }
    told
}

fn draw_list(keywords: &[Keyword]) -> Option<Drawing> {
    let area = column(Space::Md, Align::Stretch)?;
    if keywords.is_empty() {
        area.insert(&text("No keywords yet", TextStyle::Body, None, &[])?, None);
    }
    let list = hint(scroll()?, &["row"]);
    for (index, keyword) in (0..).zip(keywords) {
        let line = create(tag(index, Part::Open), &parts::row(Space::Sm, false))?;
        let words = column(Space::Xs, Align::Stretch)?;
        let title = if keyword.text.is_empty() {
            "No word yet"
        } else {
            &keyword.text
        };
        words.insert(&text(title, TextStyle::Body, None, &["row"])?, None);
        let broken = !problem(keyword).is_empty();
        words.insert(
            &if broken {
                text(
                    "Finds nothing, open it to see why",
                    TextStyle::Label,
                    None,
                    &["text-sm", "danger"],
                )
            } else {
                muted(&summary(keyword))
            }?,
            None,
        );
        line.insert(&words, None);
        let arrow = Component::Icon(Icon::Mana("ChevronSmallRight".to_owned()));
        line.insert(&create(Hook::Window, &arrow)?, None);
        list.insert(&hint(line, &["press", "row"]), None);
    }
    area.insert(&list, None);
    Some(Drawing {
        title: format!("{TITLE}\n{TOLD}"),
        back: None,
        area,
        ends: vec![button(
            "Add Keyword",
            None,
            ButtonStyle::Primary,
            Hook::AddKeyword,
        )?],
        problem: None,
        rows: None,
    })
}

fn places(
    label: &str,
    list: &[u64],
    index: u32,
    adding: Part,
    pill: fn(u32) -> Part,
) -> Option<Node> {
    let line = row(Space::None, false)?;
    line.insert(&text(label, TextStyle::Muted, None, &["label"])?, None);
    let area = column(Space::None, Align::Stretch)?;
    let pills = row(Space::Sm, true)?;
    for (at, &id) in (0..).zip(list) {
        let label = format!("{}  \u{d7}", place(id));
        pills.insert(
            &button(&label, None, ButtonStyle::Pill, tag(index, pill(at)))?,
            None,
        );
    }
    pills.insert(
        &button("Add", None, ButtonStyle::Pill, tag(index, adding))?,
        None,
    );
    area.insert(&pills, None);
    line.insert(&area, None);
    Some(line)
}

fn draw_one(index: u32, keyword: &Keyword) -> Option<Drawing> {
    let area = scroll()?;
    let groups = column(Space::Xl, Align::Stretch)?;
    let word = column(Space::Sm, Align::Stretch)?;
    let field = create(
        tag(index, Part::Text),
        &parts::field(&keyword.text, "Word or regex"),
    )?;
    word.insert(
        &if keyword.text.is_empty() {
            hint(field, &["focus"])
        } else {
            field
        },
        None,
    );
    let under = column(Space::None, Align::Stretch)?;
    under.insert(&muted("A word or a regex, like colou?r")?, None);
    let problem = text(
        &problem(keyword),
        TextStyle::Label,
        None,
        &["text-sm", "danger"],
    )?;
    under.insert(&problem, None);
    word.insert(&under, None);
    groups.insert(&word, None);
    let switches = column(Space::Lg, Align::Stretch)?;
    for (label, on, part) in [
        ("Whole words only", keyword.whole_words, Part::Whole),
        (
            "Upper and lower case matter",
            !keyword.ignore_case,
            Part::Case,
        ),
        ("Also from bots", !keyword.ignore_bots, Part::Bots),
    ] {
        switches.insert(&switch(label, on, tag(index, part))?, None);
    }
    groups.insert(&switches, None);
    let places_of = column(Space::Md, Align::Stretch)?;
    places_of.insert(&small_title("Where")?, None);
    places_of.insert(
        &places("Only in", &keyword.only, index, Part::AddOnly, Part::Only)?,
        None,
    );
    places_of.insert(
        &places("Not in", &keyword.not, index, Part::AddNot, Part::Not)?,
        None,
    );
    groups.insert(&places_of, None);
    if !keyword.only.is_empty() && !keyword.not.is_empty() {
        groups.insert(&draw_both(index, keyword.only_wins)?, None);
    }
    area.insert(&groups, None);
    Some(Drawing {
        title: titled(keyword),
        back: Some(TITLE.to_owned()),
        area,
        ends: vec![
            button(
                "Delete",
                None,
                ButtonStyle::Danger,
                tag(index, Part::Delete),
            )?,
            button("Done", None, ButtonStyle::Primary, Hook::Back)?,
        ],
        problem: Some(problem),
        rows: None,
    })
}

fn titled(keyword: &Keyword) -> String {
    if keyword.text.is_empty() {
        NEW.to_owned()
    } else {
        keyword.text.clone()
    }
}

fn draw_add(keyword: &Keyword, part: Part) -> Option<Drawing> {
    let area = column(Space::Md, Align::Stretch)?;
    let search = create(
        Hook::PlaceSearch,
        &parts::field("", "Search servers, or paste an ID"),
    )?;
    area.insert(&hint(search, &["focus", "submit"]), None);
    let list = hint(scroll()?, &["row"]);
    area.insert(&list, None);
    let title = if part == Part::AddOnly {
        "Only in"
    } else {
        "Not in"
    };
    Some(Drawing {
        title: title.to_owned(),
        back: Some(titled(keyword)),
        area,
        ends: Vec::new(),
        problem: None,
        rows: Some((list, None)),
    })
}

fn draw_both(index: u32, only_wins: bool) -> Option<Node> {
    let card = column(Space::Sm, Align::Stretch)?;
    card.insert(&muted("When a message fits both")?, None);
    let entries = Select {
        entries: [(NOT_WINS, "Leave it out"), (ONLY_WINS, "Ping me")]
            .map(|(value, label)| SelectEntry {
                value: value.to_owned(),
                label: label.to_owned(),
            })
            .to_vec(),
        selected: Some(if only_wins { ONLY_WINS } else { NOT_WINS }.to_owned()),
    };
    let tag = tag(index, Part::Both).into();
    let picks = Node::create_segmented(tag, &entries)
        .or_else(|_| Node::create_select(tag, &entries))
        .ok()?;
    card.insert(&picks, None);
    Some(card)
}

async fn learn_names() {
    let unknown = EDITOR.with_borrow(|editor| {
        let ids = editor
            .iter()
            .flat_map(|editor| &editor.keywords)
            .flat_map(|keyword| keyword.only.iter().chain(&keyword.not))
            .copied()
            .collect::<HashSet<_>>();
        NAMED.with_borrow(|named| {
            ids.into_iter()
                .filter(|id| !named.contains_key(id))
                .map(|id| id.to_string())
                .collect::<Vec<_>>()
        })
    });
    if unknown.is_empty() {
        return;
    }
    let Ok(found) = sql(NAMES.to_owned(), vec![format!("[{}]", unknown.join(","))]).await else {
        return;
    };
    NAMED.with_borrow_mut(|named| named.extend(found.rows.into_iter().filter_map(pair)));
}

fn pair(row: Vec<Field>) -> Option<(u64, String)> {
    match <[Field; 2]>::try_from(row).ok()? {
        [Field::Text(id), Field::Text(name)] => Some((id.parse().ok()?, name)),
        _ => None,
    }
}

async fn redraw() {
    learn_names().await;
    let drawn = EDITOR.with_borrow_mut(|editor| draw(editor.as_mut()?));
    if drawn.is_some() {
        offer("");
    }
}

fn draw(editor: &mut Editor) -> Option<()> {
    let keyword = |index: u32| editor.keywords.get(usize::try_from(index).ok()?);
    let drawing = match editor.view {
        View::List => draw_list(&editor.keywords)?,
        View::One(index) => draw_one(index, keyword(index)?)?,
        View::Add(index, part) => draw_add(keyword(index)?, part)?,
    };
    let back = match &drawing.back {
        Some(label) => {
            let line = button(label, None, ButtonStyle::Pill, Hook::Back)?;
            Some(hint(line, &["back"]))
        }
        None => None,
    };
    for old in editor.drawn.drain(..) {
        editor.root.remove(&old);
    }
    for old in editor.ends.drain(..) {
        editor.footer.remove(&old);
    }
    editor.drawn.extend(back);
    editor.drawn.push(drawing.area);
    editor.ends = drawing.ends;
    for new in &editor.drawn {
        editor.root.insert(new, None);
    }
    for new in &editor.ends {
        editor.footer.insert(new, None);
    }
    let _ = mount(&format!("title:{}", drawing.title), &editor.root);
    editor.problem = drawing.problem;
    editor.rows = drawing.rows;
    Some(())
}

async fn show(view: View) {
    let shown = EDITOR.with_borrow_mut(|editor| {
        editor
            .as_mut()
            .map(|editor| {
                editor.view = view;
                if view == View::List {
                    editor.keywords.retain(|keyword| !blank(keyword));
                }
            })
            .is_some()
    });
    if shown {
        redraw().await;
    }
}

async fn back() {
    save_typed();
    let view = EDITOR.with_borrow(|editor| editor.as_ref().map(|editor| editor.view));
    show(match view {
        Some(View::Add(index, _)) => View::One(index),
        _ => View::List,
    })
    .await;
}

fn pasted_id(typed: &str) -> Option<u64> {
    let typed = typed.trim();
    (typed.len() >= SHORTEST_ID)
        .then(|| typed.parse().ok())
        .flatten()
}

fn offer(typed: &str) {
    let typed = typed.trim();
    EDITOR.with_borrow_mut(|editor| {
        let editor = editor.as_mut()?;
        let (rows, old) = editor.rows.as_mut()?;
        let wanted = typed.to_lowercase();
        let offers = pasted_id(typed)
            .map(|id| (id, format!("ID {id}")))
            .into_iter()
            .chain(
                editor
                    .known
                    .iter()
                    .filter(|(_, name)| name.to_lowercase().contains(&wanted))
                    .cloned(),
            )
            .collect::<Vec<_>>();
        let list = column(Space::None, Align::Stretch)?;
        if offers.is_empty() {
            let line = hint(row(Space::None, false)?, &["row"]);
            line.insert(
                &muted("No server with that name. Copy the ID of a channel or person with Developer Mode on")?,
                None,
            );
            list.insert(&line, None);
        }
        for (at, (_, name)) in (0..).zip(&offers) {
            let line = create(Hook::Place(at), &parts::row(Space::Sm, false))?;
            line.insert(&text(name, TextStyle::Body, None, &["row"])?, None);
            list.insert(&hint(line, &["press", "row"]), None);
        }
        rows.insert(&list, None);
        if let Some(old) = old.replace(list) {
            rows.remove(&old);
        }
        editor.offered = offers.into_iter().map(|(id, _)| id).collect();
        Some(())
    });
}

fn edit(index: u32, work: impl FnOnce(&mut Keyword)) -> Option<Vec<Keyword>> {
    EDITOR.with_borrow_mut(|editor| {
        let editor = editor.as_mut()?;
        work(editor.keywords.get_mut(usize::try_from(index).ok()?)?);
        Some(editor.keywords.clone())
    })
}

fn change(index: u32, work: impl FnOnce(&mut Keyword)) -> bool {
    edit(index, work).is_some_and(|keywords| save(&keywords))
}

async fn typed(index: u32, text: String) {
    if edit(index, |keyword| keyword.text = text).is_none() {
        return;
    }
    explain(index);
    UNSAVED.set(true);
    let turn = TYPED.get().wrapping_add(1);
    TYPED.set(turn);
    sleep(TYPING_MS).await;
    if TYPED.get() == turn {
        save_typed();
    }
}

fn save_typed() {
    if !UNSAVED.get() {
        return;
    }
    let keywords =
        EDITOR.with_borrow(|editor| editor.as_ref().map(|editor| editor.keywords.clone()));
    if let Some(keywords) = keywords {
        save(&keywords);
    }
}

fn save(keywords: &[Keyword]) -> bool {
    UNSAVED.set(false);
    let kept = keywords::store(
        keywords
            .iter()
            .filter(|keyword| !blank(keyword))
            .cloned()
            .collect(),
    );
    if !kept {
        toast("Couldn't save the keywords");
    }
    kept
}

fn explain(index: u32) {
    EDITOR.with_borrow(|editor| {
        let Some((keyword, node)) = editor.as_ref().and_then(|editor| {
            let index = usize::try_from(index).ok()?;
            Some((editor.keywords.get(index)?, editor.problem.as_ref()?))
        }) else {
            return;
        };
        let _ = node.update(&parts::text(&problem(keyword), TextStyle::Label, None));
    });
}

async fn pick(index: u32, part: Part) {
    save_typed();
    let open = current_place();
    let servers = sql(SERVERS.to_owned(), Vec::new())
        .await
        .map_or_default(|found| found.rows)
        .into_iter()
        .filter_map(pair)
        .take(MOST_SERVERS);
    let known = [
        (open.channel, "The open channel or chat"),
        (open.guild, "The open server"),
    ]
    .into_iter()
    .filter_map(|(id, label)| Some((id?, label.to_owned())))
    .chain(servers)
    .collect();
    EDITOR.with_borrow_mut(|editor| {
        if let Some(editor) = editor {
            editor.known = known;
        }
    });
    show(View::Add(index, part)).await;
}

async fn add(id: u64) {
    let view = EDITOR.with_borrow(|editor| editor.as_ref().map(|editor| editor.view));
    let Some(View::Add(index, part)) = view else {
        return;
    };
    let mut full = false;
    change(index, |keyword| {
        let list = if part == Part::AddOnly {
            &mut keyword.only
        } else {
            &mut keyword.not
        };
        if list.contains(&id) {
            return;
        }
        full = list.len() >= PLACES;
        if !full {
            list.push(id);
        }
    });
    if full {
        toast("That is as many places as fit");
    }
    show(View::One(index)).await;
}

fn offered(at: u32) -> Option<u64> {
    EDITOR.with_borrow(|editor| {
        editor
            .as_ref()?
            .offered
            .get(usize::try_from(at).ok()?)
            .copied()
    })
}

fn only_offer(typed: &str) -> Option<u64> {
    EDITOR.with_borrow(|editor| match editor.as_ref()?.offered.as_slice() {
        [only] if !typed.trim().is_empty() => Some(*only),
        _ => None,
    })
}

async fn add_keyword() {
    let added = EDITOR.with_borrow_mut(|editor| {
        let editor = editor.as_mut()?;
        if editor.keywords.len() >= MOST_KEYWORDS {
            return None;
        }
        editor.keywords.push(fresh());
        u32::try_from(editor.keywords.len() - 1).ok()
    });
    match added {
        Some(index) => show(View::One(index)).await,
        None => toast("That is as many keywords as fit"),
    }
}

async fn delete_keyword(index: u32) {
    let left = EDITOR.with_borrow_mut(|editor| {
        let editor = editor.as_mut()?;
        let index = usize::try_from(index).ok()?;
        (index < editor.keywords.len()).then(|| editor.keywords.remove(index))?;
        Some(editor.keywords.clone())
    });
    if let Some(left) = left {
        save(&left);
        show(View::List).await;
    }
}

pub async fn event(tag: Hook, event: UiEvent) {
    let Hook::Keyword(index, part) = tag else {
        match (tag, event) {
            (Hook::Editor, UiEvent::Dismissed) => close(),
            (Hook::AddKeyword, UiEvent::Press) => add_keyword().await,
            (Hook::Back, UiEvent::Press) => back().await,
            (Hook::PlaceSearch, UiEvent::Input(typed)) => offer(&typed),
            (Hook::PlaceSearch, UiEvent::Submit(typed)) => {
                offer(&typed);
                if let Some(id) = only_offer(&typed) {
                    add(id).await;
                }
            }
            (Hook::Place(at), UiEvent::Press) => {
                if let Some(id) = offered(at) {
                    add(id).await;
                }
            }
            _ => {}
        }
        return;
    };
    match (part, event) {
        (Part::Text, UiEvent::Input(text)) => typed(index, text).await,
        (Part::Text, UiEvent::Submit(typed)) => {
            change(index, |keyword| keyword.text = typed);
            explain(index);
        }
        (Part::Case, UiEvent::Toggled(on)) => {
            change(index, |keyword| keyword.ignore_case = !on);
        }
        (Part::Whole, UiEvent::Toggled(on)) => {
            change(index, |keyword| keyword.whole_words = on);
        }
        (Part::Bots, UiEvent::Toggled(on)) => {
            change(index, |keyword| keyword.ignore_bots = !on);
        }
        (Part::Both, UiEvent::Input(value)) => {
            change(index, |keyword| keyword.only_wins = value == ONLY_WINS);
        }
        (Part::Delete, UiEvent::Press) => delete_keyword(index).await,
        (Part::Open, UiEvent::Press) => show(View::One(index)).await,
        (Part::AddOnly | Part::AddNot, UiEvent::Press) => pick(index, part).await,
        (Part::Only(at) | Part::Not(at), UiEvent::Press) => {
            change(index, |keyword| {
                let list = if matches!(part, Part::Only(_)) {
                    &mut keyword.only
                } else {
                    &mut keyword.not
                };
                if let Some(at) = usize::try_from(at).ok().filter(|&at| at < list.len()) {
                    list.remove(at);
                }
            });
            redraw().await;
        }
        _ => {}
    }
}
