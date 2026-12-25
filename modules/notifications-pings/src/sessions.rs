use std::cell::RefCell;

use crate::exports::sunbird::plugin::ui_handler::Event;
use crate::sunbird::plugin::host::current_user;
use crate::sunbird::plugin::log::{Level, write};
use crate::sunbird::plugin::storage;
use crate::sunbird::plugin::ui::{
    Align, Button, ButtonStyle, Component, Decorator, Dialog, DialogSize, Glyph, GlyphArt, Input,
    InputStyle, Mounted, Node, Piece, Rendered, Space, Stack, Text, TextStyle, UiError, decorate,
    mount, open_dialog,
};
use crate::times::{self, TimeStyle};
use crate::{FromJson as _, Hook, ToJson as _};

const SAVED: &str = "sessions:";
const SHOWN: &str = "sunbird:device:";
const PRESSED: &str = "0";
const CLOSED: &str = "0 1";

const DISCORD: &str = include_str!("apps/discord.svg");
const CHROME: &str = include_str!("apps/chrome.svg");
const EDGE: &str = include_str!("apps/edge.svg");
const FIREFOX: &str = include_str!("apps/firefox.svg");
const INTERNET_EXPLORER: &str = include_str!("apps/ie.svg");
const OPERA: &str = include_str!("apps/opera.svg");
const SAFARI: &str = include_str!("apps/safari.svg");
const MOBILE: &str = include_str!("apps/mobile.svg");
const UNKNOWN: &str = include_str!("apps/unknown.svg");

thread_local! {
    static LIST: RefCell<Option<List>> = const { RefCell::new(None) };
    static OPEN: RefCell<Option<Open>> = const { RefCell::new(None) };
}

#[derive(sunbird_sdk::FromJson)]
struct Device {
    os: String,
    platform: String,
    used: Option<u64>,
}

#[derive(Default, sunbird_sdk::FromJson, sunbird_sdk::ToJson)]
struct Saved {
    devices: Vec<Known>,
}

#[derive(sunbird_sdk::FromJson, sunbird_sdk::ToJson)]
struct Known {
    id: u64,
    name: String,
}

struct List {
    account: u64,
    known: Vec<Known>,
    drawn: Vec<u64>,
}

struct Open {
    _dialog: Mounted,
    input: Node,
    device: u64,
    draft: String,
}

pub struct Hooks(Decorator);

impl Hooks {
    pub fn redraw(&self) {
        self.0.invalidate(None);
    }
}

pub fn hooks() -> Result<Hooks, String> {
    decorate(Hook::Devices.into(), "device-row", 0)
        .map(Hooks)
        .map_err(|err| {
            format!(
                "this Discord version doesn't let Plumecord change its list of devices ({})",
                err.name()
            )
        })
}

pub fn forget() {
    LIST.take();
    OPEN.take();
}

impl List {
    fn load(account: u64) -> Self {
        let saved = storage::get(&format!("{SAVED}{account}"))
            .and_then(|json| Saved::parse(&json))
            .unwrap_or_default();
        Self {
            account,
            known: saved.devices,
            drawn: Vec::new(),
        }
    }

    fn save(&mut self) {
        let saved = Saved {
            devices: std::mem::take(&mut self.known),
        };
        if let Err(err) = storage::set(&format!("{SAVED}{}", self.account), &saved.to_json()) {
            write(Level::Warn, &format!("sessions: names not saved: {err:?}"));
        }
        self.known = saved.devices;
    }

    fn known(&self, id: u64) -> Option<&Known> {
        self.known.iter().find(|known| known.id == id)
    }

    fn rename(&mut self, id: u64, name: String) {
        match self.known.iter_mut().find(|known| known.id == id) {
            Some(known) => known.name = name,
            None => self.known.push(Known { id, name }),
        }
        self.save();
    }

    fn seen(&mut self) {
        let drawn = std::mem::take(&mut self.drawn);
        if drawn.iter().any(|&id| self.known(id).is_some()) {
            self.known.retain(|known| drawn.contains(&known.id));
        }
        for id in drawn {
            if self.known(id).is_none() {
                self.known.push(Known {
                    id,
                    name: String::new(),
                });
            }
        }
        self.save();
    }
}

fn with_list<T>(work: impl FnOnce(&mut List) -> T) -> Option<T> {
    let account = current_user()?;
    LIST.with_borrow_mut(|list| {
        if list.as_ref().is_none_or(|list| list.account != account) {
            *list = Some(List::load(account));
        }
        list.as_mut().map(work)
    })
}

fn shown(id: u64) -> Option<Device> {
    Device::parse(&storage::get(&format!("{SHOWN}{id}"))?)
}

impl Device {
    fn default_name(&self) -> String {
        let parts = [&self.os, &self.platform];
        parts
            .into_iter()
            .filter(|part| !part.is_empty())
            .map(String::as_str)
            .collect::<Vec<_>>()
            .join(" · ")
    }

    fn color(&self) -> Option<u32> {
        match self.os.as_str() {
            "Windows Mobile" | "Windows" => Some(0x55_A6EF),
            "Linux" => Some(0xCD_CD31),
            "Android" => Some(0x7B_C958),
            "Mac OS X" | "iOS" => None,
            "Horizon OS" => Some(0x00_81FB),
            _ => Some(0xF3_799A),
        }
    }

    fn app(&self) -> &'static str {
        match self.platform.as_str() {
            "Discord Android" | "Discord iOS" | "Discord Client" | "Discord VR" => DISCORD,
            "Android Chrome" | "Chrome iOS" | "Chrome" => CHROME,
            "Edge" => EDGE,
            "Firefox" => FIREFOX,
            "Internet Explorer" => INTERNET_EXPLORER,
            "Opera Mini" | "Opera" => OPERA,
            "Mobile Safari" | "Safari" => SAFARI,
            "BlackBerry" | "Facebook Mobile" | "Android Mobile" => MOBILE,
            _ => UNKNOWN,
        }
    }

    fn exact_time(&self) -> Option<String> {
        let used = self.used?;
        let date = times::shown_ms(used, TimeStyle::Written(b'd'));
        let clock = times::shown_ms(used, TimeStyle::ClockWithSeconds);
        (!date.is_empty() && !clock.is_empty()).then(|| format!("{date}, {clock}"))
    }
}

pub fn render(id: u64) -> Option<Rendered> {
    let device = shown(id)?;
    let name = with_list(|list| {
        if !list.drawn.contains(&id) {
            list.drawn.push(id);
        }
        list.known(id).map(|known| known.name.clone())
    })?;
    let part = |text: String| Piece {
        text,
        color: None,
        icons: Vec::new(),
    };
    let mut pieces = vec![
        Piece {
            text: "icon".to_owned(),
            color: device.color(),
            icons: vec![Glyph {
                art: GlyphArt::Svg(device.app().to_owned()),
                color: None,
                uri: None,
            }],
        },
        part("button Rename".to_owned()),
    ];
    if let Some(time) = device.exact_time() {
        pieces.push(part(format!("time {time}")));
    }
    match name {
        None => pieces.push(part("badge NEW".to_owned())),
        Some(name) if !name.is_empty() => pieces.push(part(format!("name {name}*"))),
        Some(_) => {}
    }
    Some(Rendered { pieces, tint: None })
}

pub fn event(tag: Hook, event: Event) -> bool {
    match (tag, event) {
        (Hook::Devices, Event::Input(pressed)) if pressed == CLOSED => {
            with_list(List::seen).is_some()
        }
        (Hook::Devices, Event::Input(pressed)) => {
            if let Some((row, PRESSED)) = pressed.split_once(' ') {
                row.parse().ok().and_then(rename);
            }
            false
        }
        (Hook::DeviceName, Event::Input(text)) => {
            typed(text);
            false
        }
        (Hook::DeviceName, Event::Submit(text)) => {
            typed(text);
            save()
        }
        (Hook::DeviceReset, Event::Press) => {
            OPEN.with_borrow(|open| {
                if let Some(open) = open {
                    open.input.set_input("");
                }
            });
            typed(String::new());
            false
        }
        (Hook::DeviceSave, Event::Press) => save(),
        (Hook::DeviceCancel, Event::Press) | (Hook::DeviceDialog, Event::Dismissed) => {
            OPEN.take();
            false
        }
        _ => false,
    }
}

fn typed(text: String) {
    OPEN.with_borrow_mut(|open| {
        if let Some(open) = open {
            open.draft = text;
        }
    });
}

fn save() -> bool {
    OPEN.take().is_some_and(|open| {
        with_list(|list| list.rename(open.device, open.draft.trim().to_owned())).is_some()
    })
}

fn rename(id: u64) -> Option<()> {
    let default = shown(id)?.default_name();
    let name = with_list(|list| list.known(id).map(|known| known.name.clone()))?;
    match window(id, name.unwrap_or_default(), default) {
        Ok(open) => OPEN.set(Some(open)),
        Err(err) => write(
            Level::Warn,
            &format!("sessions: the window did not open: {}", err.name()),
        ),
    }
    Some(())
}

fn window(device: u64, name: String, default: String) -> Result<Open, UiError> {
    let stack = |space, align| Stack {
        gap: space,
        align,
        wrap: false,
    };
    let button = |tag: Hook, label: &str, style| {
        Node::create(
            tag.into(),
            &Component::Button(Button {
                label: label.to_owned(),
                icon: None,
                style,
                active: false,
                disabled: false,
            }),
        )
    };
    let root = Node::create(
        Hook::DeviceDialog.into(),
        &Component::Column(stack(Space::Sm, Align::Stretch)),
    )?;
    let heading = Text {
        value: "New device name".to_owned(),
        style: TextStyle::Label,
        color: None,
    };
    root.insert(
        &Node::create(Hook::DeviceDialog.into(), &Component::Text(heading))?,
        None,
    );
    let input = Node::create(
        Hook::DeviceName.into(),
        &Component::Input(Input {
            initial: name.clone(),
            placeholder: default,
            style: InputStyle::Plain,
            multiline: false,
        }),
    )?;
    let _ = mount("hint:submit", &input);
    root.insert(&input, None);
    let line = Node::create(
        Hook::DeviceDialog.into(),
        &Component::Row(stack(Space::Sm, Align::Start)),
    )?;
    line.insert(
        &button(Hook::DeviceReset, "Reset Name", ButtonStyle::Ghost)?,
        None,
    );
    root.insert(&line, None);
    let footer = Node::create(
        Hook::DeviceDialog.into(),
        &Component::Row(stack(Space::Sm, Align::Center)),
    )?;
    for (tag, label, style) in [
        (Hook::DeviceCancel, "Cancel", ButtonStyle::Secondary),
        (Hook::DeviceSave, "Save", ButtonStyle::Primary),
    ] {
        footer.insert(&button(tag, label, style)?, None);
    }
    let dialog = open_dialog(
        &Dialog {
            title: "Rename".to_owned(),
            subtitle: None,
            size: DialogSize::Small,
        },
        &root,
        Some(&footer),
    )?;
    Ok(Open {
        _dialog: dialog,
        input,
        device,
        draft: name,
    })
}
