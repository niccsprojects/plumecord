use std::cell::{Cell, RefCell};

use crate::exports::sunbird::plugin::ui_handler::Event as UiEvent;
use crate::names::{GROUPS, label};
use crate::sounds::{self, Choice, FULL, Source};
use crate::sunbird::plugin::host::sleep;
use crate::sunbird::plugin::log::{Level, write};
use crate::sunbird::plugin::types::Icon;
use crate::sunbird::plugin::ui::{
    Align, ButtonStyle, Component, Dialog, DialogSize, Mounted, Node, Scroll, Select, SelectEntry,
    Slider, Space, TextStyle, mount, open_dialog, toast,
};
use crate::{Hook, parts};

const HEIGHT: u32 = 480;
const TITLE: &str = "Sounds";
const TOLD: &str = "Pick a sound to change it";
const FORMATS: &str = "MP3, Ogg, FLAC or WAV up to 4 MB and 5 minutes";
const STEP: f32 = 5.0;
const DRAG_MS: u32 = 300;

struct Editor {
    _page: Mounted,
    root: Node,
    footer: Node,
    drawn: Vec<Node>,
    ends: Vec<Node>,
    typed: String,
    open: Option<&'static str>,
    percent: Option<Node>,
    list: Option<(Node, Node)>,
}

struct Drawing {
    title: String,
    back: bool,
    parts: Vec<Node>,
    ends: Vec<Node>,
    percent: Option<Node>,
    list: Option<(Node, Node)>,
}

thread_local! {
    static EDITOR: RefCell<Option<Editor>> = const { RefCell::new(None) };
    static DRAGGED: Cell<Option<u8>> = const { Cell::new(None) };
    static DRAGS: Cell<u32> = const { Cell::new(0) };
}

fn create(tag: Hook, component: &Component) -> Option<Node> {
    Node::create(tag.into(), component)
        .inspect_err(|err| write(Level::Warn, &format!("drawing the sounds: {err:?}")))
        .ok()
}

fn text(value: &str, style: TextStyle, hints: &[&str]) -> Option<Node> {
    create(Hook::Window, &parts::text(value, style, None)).map(|node| parts::hint(node, hints))
}

fn muted(value: &str) -> Option<Node> {
    text(value, TextStyle::Muted, &["text-sm"])
}

fn small_title(value: &str) -> Option<Node> {
    text(value, TextStyle::Body, &["text-sm", "bold"])
}

fn column(gap: Space) -> Option<Node> {
    create(Hook::Window, &parts::column(gap, Align::Stretch))
}

fn row(gap: Space) -> Option<Node> {
    create(Hook::Window, &parts::row(gap, false))
}

fn button(label: &str, style: ButtonStyle, tag: Hook) -> Option<Node> {
    create(tag, &parts::button(label, style))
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

pub fn open() {
    close();
    let Some(editor) = build() else {
        toast("Couldn't open the sounds");
        return;
    };
    EDITOR.set(Some(editor));
    redraw();
}

pub fn close() {
    keep_dragged();
    EDITOR.set(None);
}

fn build() -> Option<Editor> {
    let root = create(Hook::Editor, &parts::column(Space::Md, Align::Stretch))?;
    let footer = row(Space::Sm)?;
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
        typed: String::new(),
        open: None,
        percent: None,
        list: None,
    })
}

fn state(sound: &str) -> Result<String, &'static str> {
    let Choice { source, volume } = sounds::choice(sound);
    let name = match source {
        Source::Off => return Ok("Off".to_owned()),
        Source::Discord => "Discord's sound".to_owned(),
        Source::Own => sounds::file(sound).ok_or("The file is gone, pick it again")?,
    };
    Ok(if volume < FULL {
        format!("{name} at {volume}%")
    } else {
        name
    })
}

fn line(index: u32, sound: &str, label: &str) -> Option<Node> {
    let line = create(Hook::Sound(index), &parts::row(Space::Sm, false))?;
    let words = column(Space::Xs)?;
    words.insert(&text(label, TextStyle::Body, &["row"])?, None);
    let state = match state(sound) {
        Ok(state) => muted(&state),
        Err(gone) => text(gone, TextStyle::Label, &["text-sm", "danger"]),
    }?;
    words.insert(&state, None);
    line.insert(&words, None);
    let arrow = Component::Icon(Icon::Mana("ChevronSmallRight".to_owned()));
    line.insert(&create(Hook::Window, &arrow)?, None);
    Some(parts::hint(line, &["press", "row"]))
}

fn plain_line(value: Option<Node>) -> Option<Node> {
    let line = parts::hint(row(Space::None)?, &["row"]);
    line.insert(&value?, None);
    Some(line)
}

fn fits(group: &str, sound: &str, label: &str, wanted: &str) -> bool {
    (label.to_lowercase().contains(wanted) || group.to_lowercase().contains(wanted))
        && sounds::has(sound)
}

fn only_hit(typed: &str) -> Option<&'static str> {
    let wanted = typed.trim().to_lowercase();
    let mut hits = GROUPS.iter().flat_map(|group| {
        group
            .sounds
            .iter()
            .filter(|(sound, label)| fits(group.title, sound, label, &wanted))
            .map(|(sound, _)| *sound)
    });
    let hit = hits.next()?;
    (!wanted.is_empty() && hits.next().is_none()).then_some(hit)
}

fn draw_rows(typed: &str) -> Option<Node> {
    let wanted = typed.trim().to_lowercase();
    let rows = column(Space::None)?;
    let mut index = 0;
    let mut any = false;
    for group in &GROUPS {
        let mut titled = false;
        for &(sound, label) in group.sounds {
            let at = index;
            index += 1;
            if !fits(group.title, sound, label, &wanted) {
                continue;
            }
            if !titled {
                rows.insert(&plain_line(small_title(group.title))?, None);
                titled = true;
            }
            rows.insert(&line(at, sound, label)?, None);
            any = true;
        }
    }
    if !any {
        rows.insert(&plain_line(muted("No sound with that name"))?, None);
    }
    Some(rows)
}

fn draw_list(typed: &str) -> Option<Drawing> {
    let search = parts::hint(
        create(Hook::Search, &parts::field(typed, "Search sounds"))?,
        &["focus", "submit"],
    );
    let area = column(Space::Md)?;
    area.insert(&search, None);
    let list = parts::hint(scroll()?, &["row"]);
    let rows = draw_rows(typed)?;
    list.insert(&rows, None);
    area.insert(&list, None);
    Some(Drawing {
        title: format!("{TITLE}\n{TOLD}"),
        back: false,
        parts: vec![area],
        ends: Vec::new(),
        percent: None,
        list: Some((list, rows)),
    })
}

fn draw_sources(source: Source) -> Option<Node> {
    let entries = Select {
        entries: [
            (Source::Discord, "Discord's"),
            (Source::Own, "Own file"),
            (Source::Off, "Off"),
        ]
        .map(|(source, label)| SelectEntry {
            value: source.word().to_owned(),
            label: label.to_owned(),
        })
        .to_vec(),
        selected: Some(source.word().to_owned()),
    };
    let tag = Hook::Source.into();
    Node::create_segmented(tag, &entries)
        .or_else(|_| Node::create_select(tag, &entries))
        .ok()
}

fn draw_file(file: Option<&str>) -> Option<Node> {
    let line = row(Space::Md)?;
    let words = column(Space::Xs)?;
    let name = file.map_or_else(
        || {
            text(
                "The file is gone, pick it again",
                TextStyle::Label,
                &["danger"],
            )
        },
        |file| text(file, TextStyle::Body, &[]),
    )?;
    words.insert(&name, None);
    words.insert(&muted(&format!("{FORMATS}. Short ones work best"))?, None);
    line.insert(&words, None);
    line.insert(
        &button("Choose Another", ButtonStyle::Secondary, Hook::File)?,
        None,
    );
    Some(line)
}

fn percent(volume: u8) -> String {
    format!("{volume}%")
}

fn draw_volume(volume: u8) -> Option<(Node, Node)> {
    let group = column(Space::Sm)?;
    let line = row(Space::Sm)?;
    line.insert(&small_title("Volume")?, None);
    let shown = muted(&percent(volume))?;
    line.insert(&shown, None);
    group.insert(&line, None);
    let slider = Slider {
        min: 0.0,
        max: f32::from(FULL),
        step: STEP,
        value: f32::from(volume),
        marks: Vec::new(),
    };
    let slider = Node::create_slider(Hook::Volume.into(), &slider)
        .inspect_err(|err| write(Level::Warn, &format!("drawing the volume: {err:?}")))
        .ok()?;
    group.insert(&slider, None);
    Some((group, shown))
}

fn draw_one(sound: &'static str) -> Option<Drawing> {
    let Choice { source, volume } = sounds::choice(sound);
    let file = sounds::file(sound);
    let groups = column(Space::Xl)?;
    let first = column(Space::Sm)?;
    first.insert(&draw_sources(source)?, None);
    if source != Source::Discord && sounds::has_versions(sound) {
        first.insert(
            &muted("Also instead of its seasonal and sound pack versions")?,
            None,
        );
    }
    groups.insert(&first, None);
    if source == Source::Own {
        groups.insert(&draw_file(file.as_deref())?, None);
    }
    let percent = if source == Source::Off {
        None
    } else {
        let (group, shown) = draw_volume(volume)?;
        groups.insert(&group, None);
        Some(shown)
    };
    let mut ends = Vec::new();
    if file.is_some() {
        ends.push(button("Remove File", ButtonStyle::Danger, Hook::Remove)?);
    }
    if source == Source::Discord || (source == Source::Own && file.is_some()) {
        ends.push(button("Listen", ButtonStyle::Secondary, Hook::Listen)?);
    }
    ends.push(button("Done", ButtonStyle::Primary, Hook::Back)?);
    Some(Drawing {
        title: label(sound).unwrap_or(sound).to_owned(),
        back: true,
        parts: vec![groups],
        ends,
        percent,
        list: None,
    })
}

fn redraw() {
    EDITOR.with_borrow_mut(|editor| draw(editor.as_mut()?));
}

fn draw(editor: &mut Editor) -> Option<()> {
    let mut drawing = match editor.open {
        Some(sound) => draw_one(sound)?,
        None => draw_list(&editor.typed)?,
    };
    if drawing.back {
        let back = button(TITLE, ButtonStyle::Pill, Hook::Back)?;
        drawing.parts.insert(0, parts::hint(back, &["back"]));
    }
    for old in editor.drawn.drain(..) {
        editor.root.remove(&old);
    }
    for old in editor.ends.drain(..) {
        editor.footer.remove(&old);
    }
    for new in &drawing.parts {
        editor.root.insert(new, None);
    }
    for new in &drawing.ends {
        editor.footer.insert(new, None);
    }
    let _ = mount(&format!("title:{}", drawing.title), &editor.root);
    editor.drawn = drawing.parts;
    editor.ends = drawing.ends;
    editor.percent = drawing.percent;
    editor.list = drawing.list;
    Some(())
}

fn search(typed: &str) {
    EDITOR.with_borrow_mut(|editor| {
        let editor = editor.as_mut()?;
        typed.clone_into(&mut editor.typed);
        let (list, old) = editor.list.as_mut()?;
        let rows = draw_rows(typed)?;
        list.insert(&rows, None);
        list.remove(&std::mem::replace(old, rows));
        Some(())
    });
}

fn opened() -> Option<&'static str> {
    EDITOR.with_borrow(|editor| editor.as_ref()?.open)
}

fn show(sound: Option<&'static str>) {
    EDITOR.with_borrow_mut(|editor| {
        if let Some(editor) = editor {
            editor.open = sound;
        }
    });
    redraw();
}

fn sound_at(index: u32) -> Option<&'static str> {
    GROUPS
        .iter()
        .flat_map(|group| group.sounds)
        .nth(usize::try_from(index).ok()?)
        .map(|&(sound, _)| sound)
}

fn change(sound: &str, choice: Choice) {
    if !sounds::choose(sound, choice) {
        toast("Couldn't save that");
    }
}

fn volume_of(typed: &str) -> Option<u8> {
    let volume = typed.parse::<f64>().ok()?;
    (0..=FULL).step_by(5).min_by(|&a, &b| {
        let away = |step: u8| (f64::from(step) - volume).abs();
        away(a).total_cmp(&away(b))
    })
}

async fn dragged(typed: &str) {
    let Some(volume) = volume_of(typed) else {
        return;
    };
    EDITOR.with_borrow(|editor| {
        let node = editor.as_ref()?.percent.as_ref()?;
        node.update(&parts::text(&percent(volume), TextStyle::Muted, None))
            .ok()
    });
    DRAGGED.set(Some(volume));
    let turn = DRAGS.get().wrapping_add(1);
    DRAGS.set(turn);
    sleep(DRAG_MS).await;
    if DRAGS.get() == turn {
        keep_dragged();
    }
}

fn keep_dragged() {
    let volume = DRAGGED.take();
    if let Some((sound, volume)) = opened().zip(volume) {
        let source = sounds::choice(sound).source;
        change(sound, Choice { source, volume });
    }
}

async fn pick_file(sound: &'static str) -> bool {
    if let Ok(picked) = sounds::pick_file(sound).await {
        return picked;
    }
    toast(&format!("That doesn't work, choose an {FORMATS}"));
    false
}

async fn pick_source(sound: &'static str, source: Source) {
    keep_dragged();
    let volume = sounds::choice(sound).volume;
    if source != Source::Own || sounds::file(sound).is_some() || pick_file(sound).await {
        change(sound, Choice { source, volume });
    }
    if opened() == Some(sound) {
        redraw();
    }
}

pub async fn event(tag: Hook, event: UiEvent) {
    match (tag, event) {
        (Hook::Editor, UiEvent::Dismissed) => close(),
        (Hook::Search, UiEvent::Input(typed)) => search(&typed),
        (Hook::Search, UiEvent::Submit(typed)) => {
            if let Some(sound) = only_hit(&typed) {
                show(Some(sound));
            }
        }
        (Hook::Sound(index), UiEvent::Press) => {
            if let Some(sound) = sound_at(index) {
                show(Some(sound));
            }
        }
        (Hook::Back, UiEvent::Press) => {
            keep_dragged();
            show(None);
        }
        (tag, event) => {
            if let Some(sound) = opened() {
                sound_event(sound, tag, event).await;
            }
        }
    }
}

async fn sound_event(sound: &'static str, tag: Hook, event: UiEvent) {
    match (tag, event) {
        (Hook::Source, UiEvent::Input(word)) => {
            if let Some(source) = Source::parse(&word) {
                pick_source(sound, source).await;
            }
        }
        (Hook::Volume, UiEvent::Input(typed)) => dragged(&typed).await,
        (Hook::File, UiEvent::Press) => {
            if pick_file(sound).await && opened() == Some(sound) {
                redraw();
            }
        }
        (Hook::Remove, UiEvent::Press) => {
            keep_dragged();
            sounds::remove_file(sound);
            redraw();
        }
        (Hook::Listen, UiEvent::Press) => {
            keep_dragged();
            if !sounds::listen(sound) {
                toast("Couldn't play it");
            }
        }
        _ => {}
    }
}
