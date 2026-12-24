use std::cell::RefCell;

use crate::exports::sunbird::plugin::ui_handler::Event;
use crate::sunbird::plugin::log::{Level, write};
use crate::sunbird::plugin::types::Icon;
use crate::sunbird::plugin::ui::{
    Align, Button, ButtonStyle, Component, Dialog, DialogSize, Input, InputStyle, Mounted, Node,
    Space, Stack, Text, TextStyle, UiError, mount, open_dialog, toast,
};
use crate::tags::{SavedTag, arguments, clean, notice};
use crate::{Hook, save_tag, tags};

pub const LIST: &str = "tagsList";
const EXAMPLE: &str = "Hello {{user}}! I am feeling {{mood = great}}.";
const GUIDE: [&str; 5] = [
    "Your response can include variables wrapped in double curly braces, which become arguments of the command. For example Hello {{user}}",
    "You can give an argument a default value with an equals sign. For example Hello {{user = pal}}",
    "Example response: Hello {{user}}! I am feeling {{mood = great}}.",
    "Example usage: /greet user:@Clyde",
    "Example output: Hello @Clyde! I am feeling great.",
];
const RED: u32 = 0x00F2_3F43;
const PENCIL: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M16.5 3 21 7.5 8.5 20H4v-4.5zM6 16.3V18h1.7L18.2 7.5 16.5 5.8z"/></svg>"#;
const TRASH: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M9.5 2.5h5A1.5 1.5 0 0 1 16 4v1h4.5v2h-17V5H8V4a1.5 1.5 0 0 1 1.5-1.5zM10 5h4v-.5h-4z"/><path d="M5 8.5h14l-1 11.7a2 2 0 0 1-2 1.8H8a2 2 0 0 1-2-1.8zM9 11l.5 8h1.6l-.5-8zM13.4 11l-.5 8h1.6l.5-8z"/></svg>"#;

struct Window {
    _dialog: Mounted,
    under: Node,
    guide: Node,
    save: Node,
    shown: Vec<Node>,
    guiding: Vec<Node>,
    editing: Option<String>,
    draft: SavedTag,
}

struct List {
    _mounted: Mounted,
    root: Node,
    rows: Vec<Node>,
}

thread_local! {
    static WINDOW: RefCell<Option<Window>> = const { RefCell::new(None) };
    static SHOWN: RefCell<Option<List>> = const { RefCell::new(None) };
}

fn column(gap: Space) -> Result<Node, UiError> {
    Node::create(
        Hook::Window.into(),
        &Component::Column(Stack {
            gap,
            align: Align::Stretch,
            wrap: false,
        }),
    )
}

fn row() -> Result<Node, UiError> {
    Node::create(
        Hook::Window.into(),
        &Component::Row(Stack {
            gap: Space::Sm,
            align: Align::Center,
            wrap: false,
        }),
    )
}

fn text(value: &str, style: TextStyle, color: Option<u32>) -> Result<Node, UiError> {
    Node::create(
        Hook::Window.into(),
        &Component::Text(Text {
            value: value.to_owned(),
            style,
            color,
        }),
    )
}

fn labeled(label: &str, style: ButtonStyle, disabled: bool) -> Component {
    Component::Button(Button {
        label: label.to_owned(),
        icon: None,
        style,
        active: false,
        disabled,
    })
}

fn icon(tag: Hook, label: &str, svg: &str, style: ButtonStyle) -> Result<Node, UiError> {
    let node = Node::create(
        tag.into(),
        &Component::Button(Button {
            label: label.to_owned(),
            icon: Some(Icon::Svg(svg.to_owned())),
            style,
            active: false,
            disabled: false,
        }),
    )?;
    let _ = mount("hint:icon", &node);
    Ok(node)
}

fn field(tag: Hook, initial: &str, placeholder: &str, multiline: bool) -> Result<Node, UiError> {
    Node::create(
        tag.into(),
        &Component::Input(Input {
            initial: initial.to_owned(),
            placeholder: placeholder.to_owned(),
            style: InputStyle::Plain,
            multiline,
        }),
    )
}

fn section(title: &str, inner: &[Node]) -> Result<Node, UiError> {
    let section = column(Space::Sm)?;
    section.insert(&text(title, TextStyle::Heading, None)?, None);
    for node in inner {
        section.insert(node, None);
    }
    Ok(section)
}

impl Window {
    fn open(tag: Option<&SavedTag>) -> Result<Self, UiError> {
        let draft = tag.map_or_else(SavedTag::default, |tag| SavedTag {
            name: tag.name.clone(),
            message: tag.message.replace("\\n", "\n"),
        });
        let root = column(Space::Md)?;
        root.insert(
            &section("Name", &[field(Hook::Name, &draft.name, "greet", false)?])?,
            None,
        );
        root.insert(
            &section(
                "Response",
                &[field(Hook::Response, &draft.message, EXAMPLE, true)?],
            )?,
            None,
        );
        let under = column(Space::Md)?;
        root.insert(&under, None);
        let guide = column(Space::Sm)?;
        let toggle = row()?;
        toggle.insert(
            &Node::create(
                Hook::Guide.into(),
                &labeled("View Arguments guide", ButtonStyle::Secondary, false),
            )?,
            None,
        );
        guide.insert(&toggle, None);
        root.insert(&guide, None);
        let footer = row()?;
        footer.insert(
            &Node::create(
                Hook::Cancel.into(),
                &labeled("Cancel", ButtonStyle::Secondary, false),
            )?,
            None,
        );
        let save = Node::create(Hook::Save.into(), &save_button(tag.is_some(), true))?;
        footer.insert(&save, None);
        let (title, subtitle) = if tag.is_some() {
            ("Edit Tag", "Edit your custom command")
        } else {
            (
                "Create New Tag",
                "Create a new tag which will be registered as a slash command",
            )
        };
        let dialog = open_dialog(
            &Dialog {
                title: title.to_owned(),
                subtitle: Some(subtitle.to_owned()),
                size: DialogSize::Medium,
            },
            &root,
            Some(&footer),
        )?;
        let mut window = Self {
            _dialog: dialog,
            under,
            guide,
            save,
            shown: Vec::new(),
            guiding: Vec::new(),
            editing: tag.map(|tag| tag.name.clone()),
            draft,
        };
        window.refresh()?;
        Ok(window)
    }

    fn ready(&self) -> bool {
        !clean(&self.draft.name).is_empty()
            && !self.draft.message.is_empty()
            && !self.notice().is_some_and(|notice| notice.stops)
    }

    fn notice(&self) -> Option<crate::tags::Notice> {
        tags(|tags| {
            notice(
                tags,
                self.editing.as_deref(),
                &self.draft.name,
                &self.draft.message,
            )
        })
    }

    fn refresh(&mut self) -> Result<(), UiError> {
        for node in self.shown.drain(..) {
            self.under.remove(&node);
        }
        let found = arguments(&self.draft.message);
        if !found.is_empty() {
            let lines = found
                .iter()
                .map(|argument| {
                    let line = match argument.default.as_deref() {
                        Some(default) if !default.is_empty() => {
                            format!("{} (default: {default})", argument.name)
                        }
                        _ => argument.name.clone(),
                    };
                    text(&line, TextStyle::Body, None)
                })
                .collect::<Result<Vec<_>, _>>()?;
            self.shown.push(section("Detected Arguments", &lines)?);
        }
        let name = clean(&self.draft.name);
        if !name.is_empty() && name != self.draft.name {
            self.shown.push(text(
                &format!("The command will be /{name}"),
                TextStyle::Muted,
                None,
            )?);
        }
        if let Some(notice) = self.notice() {
            self.shown
                .push(text(&notice.text, TextStyle::Body, Some(RED))?);
        }
        for node in &self.shown {
            self.under.insert(node, None);
        }
        self.save
            .update(&save_button(self.editing.is_some(), !self.ready()))
    }

    fn turn_guide(&mut self) -> Result<(), UiError> {
        if !self.guiding.is_empty() {
            for node in self.guiding.drain(..) {
                self.guide.remove(&node);
            }
            return Ok(());
        }
        for line in GUIDE {
            let node = text(line, TextStyle::Body, None)?;
            self.guide.insert(&node, None);
            self.guiding.push(node);
        }
        Ok(())
    }
}

fn save_button(editing: bool, disabled: bool) -> Component {
    let label = if editing { "Save" } else { "Create" };
    labeled(label, ButtonStyle::Primary, disabled)
}

fn told<T>(done: Result<T, UiError>) -> Option<T> {
    done.inspect_err(|err| {
        write(
            Level::Warn,
            &format!("custom commands: a window is not drawn ({err:?})"),
        );
    })
    .ok()
}

pub fn open(name: Option<&str>) {
    WINDOW.set(None);
    let tag = name.and_then(|name| tags(|tags| tags.iter().find(|tag| tag.name == name).cloned()));
    match told(Window::open(tag.as_ref())) {
        Some(window) => WINDOW.set(Some(window)),
        None => toast("The window could not be opened"),
    }
}

fn draw_rows(list: &mut List) -> Result<(), UiError> {
    for node in list.rows.drain(..) {
        list.root.remove(&node);
    }
    let names = tags(|tags| tags.iter().map(|tag| tag.name.clone()).collect::<Vec<_>>());
    for (index, name) in (0..).zip(&names) {
        let line = row()?;
        line.insert(&text(name, TextStyle::Body, None)?, None);
        line.insert(
            &icon(Hook::Edit(index), "Edit Tag", PENCIL, ButtonStyle::Icon)?,
            None,
        );
        line.insert(
            &icon(
                Hook::Delete(index),
                "Delete Tag",
                TRASH,
                ButtonStyle::Danger,
            )?,
            None,
        );
        list.root.insert(&line, None);
        list.rows.push(line);
    }
    let line = row()?;
    line.insert(
        &Node::create(
            Hook::Create.into(),
            &labeled("Create Tag", ButtonStyle::Primary, false),
        )?,
        None,
    );
    list.root.insert(&line, None);
    list.rows.push(line);
    Ok(())
}

pub fn show_list() -> Result<(), UiError> {
    let root = column(Space::Sm)?;
    let mounted = mount(&format!("setting-{LIST}"), &root)?;
    let mut list = List {
        _mounted: mounted,
        root,
        rows: Vec::new(),
    };
    draw_rows(&mut list)?;
    SHOWN.set(Some(list));
    Ok(())
}

pub fn refresh_list() {
    SHOWN.with_borrow_mut(|list| {
        if let Some(list) = list {
            told(draw_rows(list));
        }
    });
}

pub fn close() {
    WINDOW.set(None);
    SHOWN.set(None);
}

pub fn event(tag: Hook, event: Event) {
    match (tag, event) {
        (Hook::Window, Event::Dismissed) | (Hook::Cancel, Event::Press) => WINDOW.set(None),
        (Hook::Name, Event::Input(name)) => changed(|draft| draft.name = name),
        (Hook::Response, Event::Input(message)) => changed(|draft| draft.message = message),
        (Hook::Guide, Event::Press) => WINDOW.with_borrow_mut(|window| {
            if let Some(window) = window {
                told(window.turn_guide());
            }
        }),
        (Hook::Save, Event::Press) => {
            let Some(window) = WINDOW.take() else {
                return;
            };
            if !window.ready() {
                WINDOW.set(Some(window));
                return;
            }
            let tag = SavedTag {
                name: clean(&window.draft.name),
                message: window.draft.message.clone(),
            };
            if let Err(why) = save_tag(window.editing.as_deref(), tag) {
                toast(&why);
                WINDOW.set(Some(window));
            }
        }
        _ => {}
    }
}

fn changed(change: impl FnOnce(&mut SavedTag)) {
    WINDOW.with_borrow_mut(|window| {
        if let Some(window) = window {
            change(&mut window.draft);
            told(window.refresh());
        }
    });
}
