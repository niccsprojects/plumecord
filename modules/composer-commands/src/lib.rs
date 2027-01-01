mod answers;
mod tags;
mod window;

use std::cell::{Cell, RefCell};

use answers::Answer;
use exports::sunbird::plugin::ui_handler::Event as UiEvent;
use plumecord_sdk::{DISCORD_EPOCH, Status, Switchboard, Unavailable, civil, written_at};
use sunbird::plugin::commands::{
    Branch, Command, CommandOption, CommandShape, Invocation, OptionKind, OptionValue, Outcome,
    Subcommand, declare_command,
};
use sunbird::plugin::gateway::GatewayError;
use sunbird::plugin::host::{current_user, defer, now, sleep};
use sunbird::plugin::json::{Kind as JsonKind, Value as Json};
use sunbird::plugin::log::{Level, write};
use sunbird::plugin::rewrite::enqueue;
use sunbird::plugin::settings::{Kind, Spec, Value, get as setting};
use sunbird::plugin::storage;
use sunbird::plugin::tweaks::{Held as Switch, take};
use sunbird::plugin::types::Place;
use sunbird::plugin::ui::{current_place, toast};
use sunbird_sdk::Event;
use tags::{EPHEMERAL, MANAGE, SavedTag};

include!(concat!(env!("OUT_DIR"), "/module.rs"));

plumecord_sdk::fields!(crate::sunbird::plugin);
plumecord_sdk::parts!(crate::sunbird::plugin);

const SAVED: &str = "customCommands";
const BROUGHT: &str = "customCommandsBrought";
const COLORS: &str = "colorEffects";
const NAME_OPTION: &str = "tag-name";
const ONLY_YOU: u32 = 1 << 6;
const TRIES: u32 = 8;
const TRY_AGAIN_MS: u32 = 250;
const UNREADABLE: &str = "Your saved tags could not be read, so nothing was changed";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Hook {
    Manage,
    Window,
    Name,
    Response,
    Guide,
    Cancel,
    Save,
    Create,
    Tell,
    Run(u32),
    Edit(u32),
    Delete(u32),
}

const FIXED: [Hook; 9] = [
    Hook::Manage,
    Hook::Window,
    Hook::Name,
    Hook::Response,
    Hook::Guide,
    Hook::Cancel,
    Hook::Save,
    Hook::Create,
    Hook::Tell,
];
const MANY: u32 = 16;
const KINDS: u32 = 3;

impl From<Hook> for u32 {
    fn from(hook: Hook) -> Self {
        match hook {
            Hook::Run(at) => MANY + at * KINDS,
            Hook::Edit(at) => MANY + at * KINDS + 1,
            Hook::Delete(at) => MANY + at * KINDS + 2,
            fixed => (0..)
                .zip(FIXED)
                .find_map(|(tag, known)| (known == fixed).then_some(tag))
                .unwrap_or(Self::MAX),
        }
    }
}

impl TryFrom<u32> for Hook {
    type Error = u32;

    fn try_from(tag: u32) -> Result<Self, u32> {
        if let Some(many) = tag.checked_sub(MANY) {
            let at = many / KINDS;
            return Ok(match many % KINDS {
                0 => Self::Run(at),
                1 => Self::Edit(at),
                _ => Self::Delete(at),
            });
        }
        usize::try_from(tag)
            .ok()
            .and_then(|at| FIXED.get(at).copied())
            .ok_or(tag)
    }
}

enum Held {
    Commands { _command: Command },
    Count { colors: bool, _switch: Switch },
    PlainLinks { _switch: Switch },
}

struct Running {
    id: u32,
    name: String,
    _command: Command,
}

#[derive(Default)]
struct State {
    tags: Vec<SavedTag>,
    unreadable: bool,
    running: Vec<Running>,
    waiting: Vec<Waiting>,
}

thread_local! {
    static SWITCHBOARD: RefCell<Switchboard<Toggle, Held>> = RefCell::new(Switchboard::new());
    static STATE: RefCell<State> = RefCell::new(State::default());
    static NEXT: Cell<u32> = const { Cell::new(0) };
}

fn tags<R>(read: impl FnOnce(&[SavedTag]) -> R) -> R {
    STATE.with_borrow(|state| read(&state.tags))
}

fn text_of(json: &Json, key: &str) -> Option<String> {
    json.get(key)?.text()
}

fn tag_of(json: &Json) -> Option<SavedTag> {
    Some(SavedTag {
        name: text_of(json, "name")?,
        message: text_of(json, "message")?,
    })
}

fn saved_tags(saved: &str) -> Option<Vec<SavedTag>> {
    let list = Json::parse(saved).filter(|list| list.kind() == JsonKind::Array)?;
    list.items().iter().map(tag_of).collect()
}

fn save() -> Result<(), String> {
    let list = tags(|tags| {
        tags.iter()
            .map(|tag| {
                format!(
                    "{{\"name\":{},\"message\":{}}}",
                    tag.name.to_json(),
                    tag.message.to_json()
                )
            })
            .collect::<Vec<_>>()
            .join(",")
    });
    storage::set(SAVED, &format!("[{list}]")).map_err(|_| "Your tags could not be saved".to_owned())
}

fn load() {
    let saved = storage::get(SAVED);
    let read = saved.as_deref().map(saved_tags);
    STATE.with_borrow_mut(|state| {
        state.unreadable = matches!(read, Some(None));
        state.tags = read.flatten().unwrap_or_default();
    });
    if STATE.with_borrow(|state| state.unreadable) {
        write(
            Level::Warn,
            "custom commands: the saved tags are unreadable",
        );
    }
}

fn change(work: impl FnOnce(&mut Vec<SavedTag>)) -> Result<(), String> {
    let before = STATE.with_borrow_mut(|state| {
        if state.unreadable {
            return Err(UNREADABLE.to_owned());
        }
        let before = state.tags.clone();
        work(&mut state.tags);
        Ok(before)
    })?;
    save().inspect_err(|_| STATE.with_borrow_mut(|state| state.tags = before))
}

fn options(message: &str) -> Vec<CommandOption> {
    let mut arguments = tags::arguments(message);
    arguments.sort_by_key(|argument| argument.default.is_some());
    arguments
        .into_iter()
        .map(|argument| CommandOption {
            description: argument.default.as_deref().map_or_else(
                || "Goes into the text".to_owned(),
                |default| match tags::short(default) {
                    default if default.is_empty() => "Can stay empty".to_owned(),
                    default => format!("{default}, if you leave it out"),
                },
            ),
            required: argument.default.is_none(),
            name: argument.name,
            kind: OptionKind::Text,
            ..Default::default()
        })
        .chain([CommandOption {
            name: EPHEMERAL.to_owned(),
            description: "Only you see it, nothing is sent".to_owned(),
            kind: OptionKind::Boolean,
            ..Default::default()
        }])
        .collect()
}

fn start(tag: &SavedTag) -> Result<Running, String> {
    let id = NEXT.replace(NEXT.get() + 1);
    declare_command(
        Hook::Run(id).into(),
        &tag.name,
        Some(tags::about(&tag.message))
            .filter(|about| !about.is_empty())
            .as_ref()
            .unwrap_or(&tag.name),
        None,
        &CommandShape::Options(options(&tag.message)),
    )
    .map(|command| Running {
        id,
        name: tag.name.clone(),
        _command: command,
    })
    .map_err(|err| format!("{err:?}"))
}

fn stop_tag(name: &str) {
    let gone = STATE.with_borrow_mut(|state| {
        state
            .running
            .extract_if(.., |running| running.name == name)
            .collect::<Vec<_>>()
    });
    drop(gone);
}

fn start_tag(tag: &SavedTag) -> Result<(), String> {
    stop_tag(&tag.name);
    let running = start(tag).inspect_err(|err| {
        write(
            Level::Warn,
            &format!("custom commands: a tag is not registered ({err})"),
        );
    });
    let running = running.map_err(|_| format!("/{} is taken, pick another name", tag.name))?;
    STATE.with_borrow_mut(|state| state.running.push(running));
    Ok(())
}

pub(crate) fn save_tag(editing: Option<&str>, tag: SavedTag) -> Result<(), String> {
    let name = tag.name.clone();
    let before = tags(|tags| tags.iter().find(|held| held.name == name).cloned());
    let done = start_tag(&tag).and_then(|()| change(|tags| tags::put(tags, editing, tag)));
    if let Err(why) = done {
        stop_tag(&name);
        if let Some(before) = before {
            let _ = start_tag(&before);
        }
        return Err(why);
    }
    if let Some(old) = editing.filter(|old| *old != name) {
        stop_tag(old);
    }
    window::refresh_list();
    Ok(())
}

fn delete_tag(name: &str) -> Result<(), String> {
    change(|tags| tags.retain(|tag| tag.name != name))?;
    stop_tag(name);
    window::refresh_list();
    Ok(())
}

fn bring() {
    let Value::Text(brought) = setting(window::LIST) else {
        return;
    };
    let known = brought.to_json();
    if brought.is_empty() || storage::get(BROUGHT).as_deref() == Some(&known) {
        return;
    }
    let found = Json::parse(&brought)
        .filter(|list| list.kind() == JsonKind::Object)
        .map(|list| {
            list.entries()
                .iter()
                .map(|(name, tag)| {
                    tag_of(tag).unwrap_or_else(|| SavedTag {
                        name: name.clone(),
                        message: String::new(),
                    })
                })
                .collect::<Vec<_>>()
        });
    let Some(found) = found else {
        toast("Couldn't read the tags from Vencord");
        return;
    };
    let mut left = 0;
    if let Err(why) = change(|tags| left = tags::join(tags, found)) {
        toast(&why);
        return;
    }
    let _ = storage::set(BROUGHT, &known);
    match left {
        0 => {}
        1 => toast("1 tag from Vencord was left out, its name or text can't be a command"),
        left => toast(&format!(
            "{left} tags from Vencord were left out, their names or texts can't be commands"
        )),
    }
}

fn manage() -> CommandShape {
    let leaf = |name: &str, description: &str, options| {
        Branch::Subcommand(Subcommand {
            name: name.to_owned(),
            description: description.to_owned(),
            options,
        })
    };
    CommandShape::Subcommands(vec![
        leaf("create", "Create a new tag", Vec::new()),
        leaf("list", "List all your tags", Vec::new()),
        leaf(
            "delete",
            "Remove a tag by name",
            vec![CommandOption {
                name: NAME_OPTION.to_owned(),
                description: "The name of the tag".to_owned(),
                kind: OptionKind::Text,
                required: true,
                ..Default::default()
            }],
        ),
    ])
}

fn colors() -> bool {
    !matches!(setting(COLORS), Value::Switch(false))
}

fn count(colors: bool) -> Result<Held, Unavailable> {
    let name = if colors {
        "character-count"
    } else {
        "character-count-plain"
    };
    take(name)
        .map(|switch| Held::Count {
            colors,
            _switch: switch,
        })
        .map_err(|_| {
            "the character count was not found in this Discord version, so it stays as it is".into()
        })
}

fn enable(toggle: Toggle) -> Result<Held, Unavailable> {
    match toggle {
        Toggle::CharacterCounter => count(colors()),
        Toggle::NoMaskedUrlPaste => take("plain-link-paste")
            .map(|switch| Held::PlainLinks { _switch: switch })
            .map_err(|_| {
                "the place where links are pasted was not found in this Discord version, so it \
                 stays as it is"
                    .into()
            }),
        Toggle::CustomCommands => declare_command(
            Hook::Manage.into(),
            MANAGE,
            "Manage all custom commands",
            None,
            &manage(),
        )
        .map(|command| Held::Commands { _command: command })
        .map_err(|err| {
            write(
                Level::Warn,
                &format!("custom commands: /{MANAGE} is not registered ({err:?})"),
            );
            "Its slash commands can't be added in this Discord version".into()
        }),
    }
}

fn is_on() -> bool {
    SWITCHBOARD.with_borrow(|switchboard| switchboard.is_on(Toggle::CustomCommands))
}

fn sync() -> Status {
    let was_on = is_on();
    let status = SWITCHBOARD.with_borrow_mut(|switchboard| {
        let count = Toggle::CharacterCounter;
        if matches!(switchboard.held(count), Some(Held::Count { colors: held, .. }) if *held != colors())
        {
            switchboard.sync(|toggle| toggle != count && host::wanted(toggle), enable);
        }
        switchboard.sync(host::wanted, enable)
    });
    if is_on() {
        if !was_on {
            answers::clear_old();
            load();
        }
        bring();
        for tag in tags(<[SavedTag]>::to_vec) {
            let runs = STATE
                .with_borrow(|state| state.running.iter().any(|running| running.name == tag.name));
            if !runs {
                let _ = start_tag(&tag);
            }
        }
        if was_on {
            window::refresh_list();
        } else if let Err(err) = window::show_list() {
            write(
                Level::Warn,
                &format!("custom commands: the list is not in the settings ({err:?})"),
            );
        }
    } else if was_on {
        window::close();
        answers::clear_all();
        let running = STATE.with_borrow_mut(|state| std::mem::take(&mut state.running));
        drop(running);
    }
    status
}

fn only_you(answer: Answer, text: &str) -> String {
    let Answer { id, channel, guild } = answer;
    let at = written_at(id);
    let seconds = at / 1000;
    let days = i64::try_from(seconds / 86_400).unwrap_or_default();
    let (year, month, day) = civil(days);
    let clock = seconds % 86_400;
    let guild = guild.map_or_default(|guild| format!("\"guild_id\":\"{guild}\","));
    format!(
        "{{\"id\":\"{id}\",\"type\":0,\"channel_id\":\"{channel}\",{guild}\"flags\":{ONLY_YOU},\
        \"author\":{{\"id\":\"1\",\"username\":\"Plumecord\",\"discriminator\":\"0000\",\"avatar\":null,\"bot\":true}},\
        \"content\":{},\"timestamp\":\"{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{:03}000+00:00\",\
        \"edited_timestamp\":null,\"tts\":false,\"mention_everyone\":false,\"mentions\":[],\"mention_roles\":[],\
        \"attachments\":[],\"embeds\":[],\"components\":[],\"pinned\":false}}",
        text.to_json(),
        clock / 3600,
        clock / 60 % 60,
        clock % 60,
        at % 1000,
    )
}

struct Said {
    chat: String,
    toast: String,
}

impl Said {
    fn marked(mark: &str, say: impl Fn(&str) -> String) -> Self {
        Self {
            chat: say(mark),
            toast: say(""),
        }
    }
}

impl From<String> for Said {
    fn from(text: String) -> Self {
        Self {
            chat: text.clone(),
            toast: text,
        }
    }
}

struct Waiting {
    answer: Answer,
    said: Said,
    account: u64,
}

fn show(answer: Answer, said: &Said) -> Result<(), GatewayError> {
    enqueue(Event::MessageCreate.name(), &only_you(answer, &said.chat))
}

fn not_shown(why: &str) {
    write(
        Level::Warn,
        &format!("custom commands: an answer is not in the chat ({why})"),
    );
}

fn tell(place: Place, said: impl Into<Said>) -> Outcome {
    let said = said.into();
    let here = current_place();
    let Some(channel) = place.channel.or(here.channel) else {
        return Outcome::Reply(said.toast);
    };
    let guild = place
        .guild
        .or_else(|| here.guild.filter(|_| here.channel == Some(channel)));
    let id =
        now().saturating_sub(DISCORD_EPOCH) << 22 | u64::from(NEXT.replace(NEXT.get() + 1) % 4096);
    let answer = Answer { id, channel, guild };
    if !answers::note(answer) {
        return Outcome::Reply(said.toast);
    }
    match (show(answer, &said), current_user()) {
        (Ok(()), _) => Outcome::None,
        (Err(GatewayError::Refused), Some(account)) => {
            let waiting = Waiting {
                answer,
                said,
                account,
            };
            STATE.with_borrow_mut(|state| state.waiting.push(waiting));
            defer(Hook::Tell.into(), id);
            Outcome::None
        }
        (Err(err), _) => {
            not_shown(&format!("{err:?}"));
            Outcome::Reply(said.toast)
        }
    }
}

async fn tell_again(id: u64) {
    let waiting = STATE.with_borrow_mut(|state| {
        let at = state
            .waiting
            .iter()
            .position(|waiting| waiting.answer.id == id)?;
        Some(state.waiting.swap_remove(at))
    });
    let Some(Waiting {
        answer,
        said,
        account,
    }) = waiting
    else {
        return;
    };
    for _ in 0..TRIES {
        sleep(TRY_AGAIN_MS).await;
        if !is_on() {
            return;
        }
        if current_user() != Some(account) {
            break;
        }
        if show(answer, &said).is_ok() {
            return;
        }
    }
    not_shown("the open account is not known, or another one came to the front");
    toast(&said.toast);
}

fn given(invocation: &Invocation, option: &str) -> Option<String> {
    invocation
        .arguments
        .iter()
        .find_map(|argument| match &argument.value {
            OptionValue::Text(text) if argument.name == option => Some(text.clone()),
            _ => None,
        })
}

fn managed(invocation: &Invocation, place: Place) -> Outcome {
    match invocation.path.first().map(String::as_str) {
        Some("create") => {
            window::open(None);
            Outcome::None
        }
        Some("list") => tell(
            place,
            Said::marked("`", |mark| tags(|tags| tags::listed(tags, mark))),
        ),
        Some("delete") => {
            let name = tags::clean(&given(invocation, NAME_OPTION).unwrap_or_default());
            if !tags(|tags| tags.iter().any(|tag| tag.name == name)) {
                return tell(
                    place,
                    Said::marked("**", |mark| {
                        format!("A tag with the name {mark}{name}{mark} does not exist")
                    }),
                );
            }
            match delete_tag(&name) {
                Ok(()) => tell(
                    place,
                    Said::marked("**", |mark| format!("Deleted the tag {mark}{name}{mark}")),
                ),
                Err(why) => tell(place, why),
            }
        }
        _ => Outcome::None,
    }
}

fn answer(id: u32, invocation: &Invocation, place: Place) -> Outcome {
    let message = STATE.with_borrow(|state| {
        let running = state.running.iter().find(|running| running.id == id)?;
        let tag = state.tags.iter().find(|tag| tag.name == running.name)?;
        Some(tag.message.clone())
    });
    let Some(message) = message else {
        return Outcome::None;
    };
    let mut values = Vec::new();
    let mut hidden = false;
    for argument in &invocation.arguments {
        match &argument.value {
            OptionValue::Text(text) => values.push((argument.name.clone(), text.clone())),
            OptionValue::Boolean(on) if argument.name == EPHEMERAL => hidden = *on,
            _ => {}
        }
    }
    let text = tags::fill(&message, &values);
    if hidden {
        tell(place, text)
    } else {
        Outcome::Send(text)
    }
}

fn pressed(index: u32) -> Option<String> {
    let index = usize::try_from(index).ok()?;
    tags(|tags| tags.get(index).map(|tag| tag.name.clone()))
}

struct Module;

module! {
    tags: Hook,
    impl Plugin for Module {
        async fn init() -> Result<(), String> {
            host::define(vec![
                Spec {
                    key: window::LIST.to_owned(),
                    title: "Registered Tags".to_owned(),
                    description: None,
                    kind: Kind::Multiline(String::new()),
                },
                fields::switch(
                    COLORS,
                    "Colors near the limit",
                    "Yellow from half on, then orange, then red",
                    true,
                ),
            ]);
            host::report(&sync());
            Ok(())
        }

        async fn setting_changed(_key: String, _value: Value) {
            host::report(&sync());
        }

        async fn invoked(tag: Hook, invocation: Invocation, place: Place) -> Outcome {
            match tag {
                Hook::Manage => managed(&invocation, place),
                Hook::Run(id) => answer(id, &invocation, place),
                _ => Outcome::None,
            }
        }

        async fn ui_event(tag: Hook, event: UiEvent, _place: Place) {
            match (tag, &event) {
                (Hook::Create, UiEvent::Press) => window::open(None),
                (Hook::Edit(index), UiEvent::Press) => {
                    if let Some(name) = pressed(index) {
                        window::open(Some(&name));
                    }
                }
                (Hook::Delete(index), UiEvent::Press) => {
                    if let Some(Err(why)) = pressed(index).map(|name| delete_tag(&name)) {
                        toast(&why);
                    }
                }
                _ => window::event(tag, event),
            }
        }

        async fn deferred(tag: Hook, id: u64) {
            if tag == Hook::Tell {
                tell_again(id).await;
            }
        }
    }
}
