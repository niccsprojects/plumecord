use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};

use crate::exports::sunbird::plugin::ui_handler::Event as UiEvent;
use crate::keywords::{self, Keyword, MOST_KEYWORDS};
use crate::nodes::{button, column, create, hint, root, row, text};
use crate::sunbird::plugin::host::sleep;
use crate::sunbird::plugin::stores::{Cell as Field, sql};
use crate::sunbird::plugin::types::Icon;
use crate::sunbird::plugin::ui::{
    Align, ButtonStyle, Checkbox, Choice, Component, Input, InputStyle, Mounted, Node, Scroll,
    Select, SelectEntry, Space, TextStyle, Toggle, choose, current_place, open_page, toast,
};
use crate::{Hook, Part};

const HEIGHT: u32 = 480;
const RED: u32 = 0x00F2_3F43;
const ONLY_WINS: &str = "only";
const NOT_WINS: &str = "not";
const MOST_SERVERS: usize = 200;
const PLACES: usize = 50;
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

struct Editor {
    _page: Mounted,
    list: Node,
    drawn: Option<Node>,
    keywords: Vec<Keyword>,
    problems: Vec<Node>,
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

fn build(mut keywords: Vec<Keyword>) -> Option<Editor> {
    if keywords.is_empty() {
        keywords.push(Keyword::default());
    }
    let root = root(Hook::Editor)?;
    root.insert(
        &text(
            "A message with one of these pings you like a mention. Each can be a word or a regex, like colou?r.",
            TextStyle::Muted,
            None,
            &["text-sm"],
        )?,
        None,
    );
    let list = create(
        Hook::Window,
        &Component::Scroll(Scroll {
            max_height: Some(HEIGHT),
            columns: 1,
        }),
    )?;
    root.insert(&list, None);
    root.insert(
        &button("Add keyword", None, ButtonStyle::Primary, Hook::AddKeyword)?,
        None,
    );
    let page = open_page("Keywords", &root).ok()?;
    Some(Editor {
        _page: page,
        list,
        drawn: None,
        keywords,
        problems: Vec::new(),
    })
}

const fn tag(index: u32, part: Part) -> Hook {
    Hook::Keyword(index, part)
}

fn check(label: &str, checked: bool, tag: Hook) -> Option<Node> {
    let checkbox = Checkbox {
        label: label.to_owned(),
        checked,
    };
    Node::create_checkbox(tag.into(), &checkbox)
        .ok()
        .or_else(|| {
            create(
                tag,
                &Component::Toggle(Toggle {
                    label: label.to_owned(),
                    on: checked,
                }),
            )
        })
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

fn places(
    label: &str,
    list: &[u64],
    index: u32,
    parts: [Part; 2],
    pill: fn(u32) -> Part,
) -> Option<Node> {
    let [typed, picked] = parts;
    let area = column(Space::Xs, Align::Stretch)?;
    area.insert(&text(label, TextStyle::Label, None, &[])?, None);
    if !list.is_empty() {
        let pills = row(Space::Xs, true)?;
        for (at, &id) in (0..).zip(list) {
            let label = format!("{}  \u{d7}", place(id));
            pills.insert(
                &button(&label, None, ButtonStyle::Pill, tag(index, pill(at)))?,
                None,
            );
        }
        area.insert(&pills, None);
    }
    let adding = row(Space::Sm, false)?;
    adding.insert(
        &create(
            tag(index, typed),
            &Component::Input(Input {
                initial: String::new(),
                placeholder: "ID of a server, channel or person, then Enter".to_owned(),
                style: InputStyle::Plain,
                multiline: false,
            }),
        )?,
        None,
    );
    adding.insert(
        &button("Pick", None, ButtonStyle::Secondary, tag(index, picked))?,
        None,
    );
    area.insert(&adding, None);
    Some(area)
}

fn draw(index: u32, keyword: &Keyword) -> Option<(Node, Node)> {
    let card = column(Space::Sm, Align::Stretch)?;
    let head = row(Space::Sm, false)?;
    head.insert(
        &create(
            tag(index, Part::Text),
            &Component::Input(Input {
                initial: keyword.text.clone(),
                placeholder: "Word or regex".to_owned(),
                style: InputStyle::Plain,
                multiline: false,
            }),
        )?,
        None,
    );
    let remove = button(
        "Delete keyword",
        Some(Icon::Mana("Trash".to_owned())),
        ButtonStyle::Danger,
        tag(index, Part::Delete),
    )?;
    head.insert(&hint(remove, &["icon", "danger"]), None);
    card.insert(&head, None);
    let problem = text(&problem(keyword), TextStyle::Label, Some(RED), &["text-sm"])?;
    card.insert(&problem, None);
    let switches = row(Space::Lg, true)?;
    for (label, on, part) in [
        (
            "Ignore upper and lower case",
            keyword.ignore_case,
            Part::Case,
        ),
        ("Whole words only", keyword.whole_words, Part::Whole),
        ("Ignore bots", keyword.ignore_bots, Part::Bots),
    ] {
        switches.insert(&check(label, on, tag(index, part))?, None);
    }
    card.insert(&switches, None);
    card.insert(
        &places(
            "Only here",
            &keyword.only,
            index,
            [Part::OnlyTyped, Part::OnlyPicked],
            Part::Only,
        )?,
        None,
    );
    card.insert(
        &places(
            "Everywhere but here",
            &keyword.not,
            index,
            [Part::NotTyped, Part::NotPicked],
            Part::Not,
        )?,
        None,
    );
    if !keyword.only.is_empty() && !keyword.not.is_empty() {
        card.insert(
            &text(
                "When a message fits both lists",
                TextStyle::Label,
                None,
                &[],
            )?,
            None,
        );
        let select = Select {
            entries: [(NOT_WINS, "Leave it out"), (ONLY_WINS, "Ping me")]
                .map(|(value, label)| SelectEntry {
                    value: value.to_owned(),
                    label: label.to_owned(),
                })
                .to_vec(),
            selected: Some(
                if keyword.only_wins {
                    ONLY_WINS
                } else {
                    NOT_WINS
                }
                .to_owned(),
            ),
        };
        card.insert(
            &Node::create_select(tag(index, Part::Both).into(), &select).ok()?,
            None,
        );
    }
    card.insert(&create(Hook::Window, &Component::Divider)?, None);
    Some((card, problem))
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
    EDITOR.with_borrow_mut(|editor| {
        let Some(editor) = editor else {
            return;
        };
        let Some(list) = column(Space::Lg, Align::Stretch) else {
            return;
        };
        let mut problems = Vec::new();
        for (index, keyword) in (0..).zip(&editor.keywords) {
            let Some((card, problem)) = draw(index, keyword) else {
                return;
            };
            list.insert(&card, None);
            problems.push(problem);
        }
        editor.list.insert(&list, None);
        if let Some(old) = editor.drawn.replace(list) {
            editor.list.remove(&old);
        }
        editor.problems = problems;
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
            .filter(|keyword| **keyword != Keyword::default())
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
            Some((editor.keywords.get(index)?, editor.problems.get(index)?))
        }) else {
            return;
        };
        let _ = node.update(&Component::Text(crate::sunbird::plugin::ui::Text {
            value: problem(keyword),
            style: TextStyle::Label,
            color: Some(RED),
        }));
    });
}

async fn pick(index: u32, part: Part) {
    let open = current_place();
    let servers = sql(SERVERS.to_owned(), Vec::new())
        .await
        .map_or_default(|found| found.rows)
        .into_iter()
        .filter_map(pair)
        .take(MOST_SERVERS);
    let options = [
        (open.channel, "The open channel or chat"),
        (open.guild, "The open server"),
    ]
    .into_iter()
    .filter_map(|(id, label)| Some((id?, label.to_owned())))
    .chain(servers)
    .collect::<Vec<_>>();
    let rows = options
        .iter()
        .map(|(_, label)| Choice {
            label: label.clone(),
            icon: None,
            danger: false,
        })
        .collect();
    let picked = choose(Some("Pick a place".to_owned()), None, rows).await;
    if let Some(&(id, _)) = picked
        .and_then(|at| usize::try_from(at).ok())
        .and_then(|at| options.get(at))
    {
        add(index, part, id).await;
    }
}

async fn add(index: u32, part: Part, id: u64) {
    change(index, |keyword| {
        let list = match part {
            Part::OnlyTyped | Part::OnlyPicked => &mut keyword.only,
            _ => &mut keyword.not,
        };
        if !list.contains(&id) && list.len() < PLACES {
            list.push(id);
        }
    });
    redraw().await;
}

pub async fn event(tag: Hook, event: UiEvent) {
    let Hook::Keyword(index, part) = tag else {
        if matches!(event, UiEvent::Dismissed) {
            close();
        } else if tag == Hook::AddKeyword && matches!(event, UiEvent::Press) {
            let full = EDITOR.with_borrow_mut(|editor| {
                editor.as_mut().is_some_and(|editor| {
                    let full = editor.keywords.len() >= MOST_KEYWORDS;
                    if !full {
                        editor.keywords.push(Keyword::default());
                    }
                    full
                })
            });
            if full {
                toast("That is as many keywords as fit");
            } else {
                redraw().await;
            }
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
            change(index, |keyword| keyword.ignore_case = on);
        }
        (Part::Whole, UiEvent::Toggled(on)) => {
            change(index, |keyword| keyword.whole_words = on);
        }
        (Part::Bots, UiEvent::Toggled(on)) => {
            change(index, |keyword| keyword.ignore_bots = on);
        }
        (Part::Both, UiEvent::Input(value)) => {
            change(index, |keyword| keyword.only_wins = value == ONLY_WINS);
        }
        (Part::Delete, UiEvent::Press) => {
            let left = EDITOR.with_borrow_mut(|editor| {
                let editor = editor.as_mut()?;
                let index = usize::try_from(index).ok()?;
                (index < editor.keywords.len()).then(|| editor.keywords.remove(index))?;
                Some(editor.keywords.clone())
            });
            if let Some(left) = left {
                save(&left);
                redraw().await;
            }
        }
        (Part::OnlyTyped | Part::NotTyped, UiEvent::Submit(typed)) => {
            if let Ok(id) = typed.trim().parse() {
                add(index, part, id).await;
            } else if !typed.trim().is_empty() {
                toast("An ID has only digits. Turn on Developer Mode to copy one");
            }
        }
        (Part::OnlyPicked | Part::NotPicked, UiEvent::Press) => pick(index, part).await,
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
