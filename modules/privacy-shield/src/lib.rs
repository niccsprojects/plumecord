mod blocklog;
mod clear_urls;
mod file_names;
mod no_track;

use std::cell::{Cell, RefCell};

use blocklog::{BlockLog, FLUSH_MS};
use exports::sunbird::plugin::discord_write_handler::RequestVerdict;
use exports::sunbird::plugin::ui_handler::Event;
use exports::sunbird::plugin::{messages_handler, rewrite_handler};
use plumecord_sdk::{Status, Switchboard, Unavailable};
use sunbird::plugin::discord::{Interceptor, Request};
use sunbird::plugin::entities::{Body, Message};
use sunbird::plugin::gateway::{Payload, Subscription};
use sunbird::plugin::host::{defer, local_offset, now, sleep};
use sunbird::plugin::messages::SendHook;
use sunbird::plugin::settings::{self, Kind, Spec, SwitchSpec, Value};
use sunbird::plugin::storage;
use sunbird::plugin::tweaks;
use sunbird::plugin::types::Place;
use sunbird::plugin::ui::{
    Align, Button, ButtonStyle, Component, Mounted, Node, Space, Stack, Text, TextStyle, open_page,
    toast,
};

include!(concat!(env!("OUT_DIR"), "/module.rs"));

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
    Science,
    Metrics,
    Links,
    LinkEdit,
    Upload,
    Message,
    Edit,
    Flush,
    Page,
    Refresh,
    Clear,
    Anonymous,
    Normal,
}

const TOTALS: &str = "blocked:totals";
const SHOW_BLOCKED: &str = "showBlocked";
const NO_RPC: &str = "no-rpc-server";
const NO_RPC_UNAVAILABLE: &str = "Discord's RPC server could not be turned off in this Discord build, so it starts as usual and apps can still reach it";
const NOTHING_YET: &str = "Nothing blocked yet. Turn on a toggle and use Discord for a moment.";

#[expect(
    dead_code,
    reason = "a toggle's hooks stay registered while it holds them"
)]
enum Held {
    NoTrack(Vec<Interceptor>),
    ClearUrls([Subscription; 2], SendHook, Interceptor),
    FileNames(Vec<Interceptor>, file_names::Buttons),
    NoRpc(tweaks::Held),
}

struct Page {
    _mounted: Mounted,
    root: Node,
    body: Node,
}

thread_local! {
    static SWITCHBOARD: RefCell<Switchboard<Toggle, Held>> = RefCell::new(Switchboard::new());
    static LOG: RefCell<BlockLog> = const { RefCell::new(BlockLog::new()) };
    static FLUSHING: Cell<bool> = const { Cell::new(false) };
    static PAGE: RefCell<Option<Page>> = const { RefCell::new(None) };
}

fn save_if_due(log: &mut BlockLog, at: u64) -> bool {
    let due = log.flush_due(at);
    if due {
        let _ = storage::set(TOTALS, &log.totals_json());
    }
    due
}

fn blocked(kind: blocklog::Kind, what: &str) {
    let at = now();
    let saved = LOG.with_borrow_mut(|log| {
        log.record(at, kind, what);
        !FLUSHING.get() && save_if_due(log, at)
    });
    if !saved && !FLUSHING.replace(true) {
        defer(Hook::Flush.into(), 0);
    }
}

fn clock(at: u64) -> String {
    let offset = i64::from(local_offset(at).unwrap_or(0));
    let seconds = (i64::try_from(at / 1000).unwrap_or(0) + offset).rem_euclid(86_400);
    format!(
        "{:02}:{:02}:{:02}",
        seconds / 3600,
        seconds / 60 % 60,
        seconds % 60
    )
}

fn create(tag: Hook, component: &Component) -> Option<Node> {
    Node::create(tag.into(), component).ok()
}

const fn stack(gap: Space, align: Align) -> Stack {
    Stack {
        gap,
        align,
        wrap: true,
    }
}

fn line(body: &Node, value: &str, style: TextStyle) -> Option<()> {
    let text = create(
        Hook::Page,
        &Component::Text(Text {
            value: value.to_owned(),
            style,
            color: None,
        }),
    )?;
    body.insert(&text, None);
    Some(())
}

fn button(label: &str, tag: Hook, style: ButtonStyle) -> Option<Node> {
    create(
        tag,
        &Component::Button(Button {
            label: label.to_owned(),
            icon: None,
            style,
            active: false,
            disabled: false,
        }),
    )
}

fn page_body() -> Option<Node> {
    let body = create(
        Hook::Page,
        &Component::Column(stack(Space::Sm, Align::Stretch)),
    )?;
    LOG.with_borrow(|log| {
        line(&body, "Since install", TextStyle::Heading)?;
        for kind in blocklog::Kind::ALL {
            let total = format!("{}  {}", kind.label(), log.total(kind));
            line(&body, &total, TextStyle::Body)?;
        }
        line(&body, "This session", TextStyle::Heading)?;
        let mut entries = log.entries().peekable();
        if entries.peek().is_none() {
            let empty = if blocklog::Kind::ALL.iter().all(|kind| log.total(*kind) == 0) {
                NOTHING_YET
            } else {
                "Nothing blocked since Discord started."
            };
            line(&body, empty, TextStyle::Muted)?;
        }
        for entry in entries {
            let shown = format!(
                "{}  {}  {}",
                clock(entry.at),
                entry.kind.label(),
                entry.what
            );
            line(&body, &shown, TextStyle::Body)?;
        }
        Some(())
    })?;
    Some(body)
}

fn open_blocked() -> Option<()> {
    let root = create(
        Hook::Page,
        &Component::Column(stack(Space::Md, Align::Stretch)),
    )?;
    let actions = create(Hook::Page, &Component::Row(stack(Space::Sm, Align::Center)))?;
    actions.insert(
        &button("Refresh", Hook::Refresh, ButtonStyle::Secondary)?,
        None,
    );
    actions.insert(&button("Clear", Hook::Clear, ButtonStyle::Danger)?, None);
    root.insert(&actions, None);
    let body = page_body()?;
    root.insert(&body, None);
    let mounted = open_page("Blocked by Privacy Shield", &root).ok()?;
    PAGE.set(Some(Page {
        _mounted: mounted,
        root,
        body,
    }));
    Some(())
}

fn redraw() {
    PAGE.with_borrow_mut(|page| {
        let Some(page) = page.as_mut() else {
            return;
        };
        let Some(body) = page_body() else {
            return;
        };
        page.root.remove(&page.body);
        page.root.insert(&body, None);
        page.body = body;
    });
}

fn spec(key: &str, title: &str, description: &str, kind: Kind) -> Spec {
    Spec {
        key: key.to_owned(),
        title: title.to_owned(),
        description: Some(description.to_owned()),
        kind,
    }
}

const fn switch_kind(default: bool) -> Kind {
    Kind::Switch(SwitchSpec {
        default,
        holds: None,
    })
}

fn switch(key: &str, default: bool) -> bool {
    match settings::get(key) {
        Value::Switch(on) => on,
        _ => default,
    }
}

fn text(key: &str, default: &str) -> String {
    match settings::get(key) {
        Value::Text(text) => text,
        _ => default.to_owned(),
    }
}

fn number(key: &str, default: f64) -> f64 {
    match settings::get(key) {
        Value::Number(number) => number,
        _ => default,
    }
}

fn enable(toggle: Toggle) -> Result<Held, Unavailable> {
    match toggle {
        Toggle::NoTrack => Ok(Held::NoTrack(no_track::hooks())),
        Toggle::ClearUrls => {
            let (rewrites, send, edits) = clear_urls::hooks().map_err(Unavailable)?;
            Ok(Held::ClearUrls(rewrites, send, edits))
        }
        Toggle::AnonymiseFileNames => Ok(Held::FileNames(
            file_names::hooks(),
            file_names::buttons(),
        )),
        Toggle::NoRPC => tweaks::take(NO_RPC)
            .map(Held::NoRpc)
            .map_err(|_| NO_RPC_UNAVAILABLE.into()),
    }
}

fn sync() -> Status {
    SWITCHBOARD.with_borrow_mut(|switchboard| switchboard.sync(host::wanted, enable))
}

struct PrivacyShield;

module! {
    tags: Hook,
    impl Plugin for PrivacyShield {
        async fn init() -> Result<(), String> {
            LOG.set(BlockLog::with_totals(
                &storage::get(TOTALS).unwrap_or_default(),
            ));
            host::define(
                [
                    no_track::settings(),
                    file_names::settings(),
                    vec![spec(
                        SHOW_BLOCKED,
                        "Show what was blocked",
                        "Since Discord started, plus totals. The list stays on this PC",
                        Kind::Button(None),
                    )],
                ]
                .concat(),
            );
            host::report(&sync());
            Ok(())
        }

        async fn setting_changed(_key: String, _value: Value) {
            host::report(&sync());
        }

        async fn account_switched(_user: u64) {
            host::report(&sync());
        }

        async fn setting_pressed(key: String) {
            if key == SHOW_BLOCKED && open_blocked().is_none() {
                toast("Could not open the list of what was blocked");
            }
        }

        async fn deferred(tag: Hook, _id: u64) {
            if !matches!(tag, Hook::Flush) {
                return;
            }
            sleep(u32::try_from(FLUSH_MS).unwrap_or(u32::MAX)).await;
            FLUSHING.set(false);
            LOG.with_borrow_mut(|log| save_if_due(log, now()));
        }

        async fn ui_event(tag: Hook, event: Event, _place: Place) {
            match (tag, event) {
                (Hook::Page, Event::Dismissed) => PAGE.set(None),
                (Hook::Refresh, Event::Press) => redraw(),
                (Hook::Clear, Event::Press) => {
                    LOG.with_borrow_mut(|log| {
                        log.clear();
                        let _ = storage::set(TOTALS, &log.totals_json());
                    });
                    redraw();
                }
                _ => {}
            }
        }

        fn action_visible(tag: Hook, message: &Message) -> bool {
            file_names::button_shown(tag, message)
        }

        async fn message_action(_tag: Hook, _child: Option<u32>, message: &Message) {
            file_names::turn(message);
        }

        fn discord_request(tag: Hook, request: Request, body: &Body) -> RequestVerdict {
            match tag {
                Hook::Science | Hook::Metrics => no_track::verdict(tag, &request, body),
                Hook::Upload => {
                    file_names::rename_uploads(body);
                    RequestVerdict::Keep
                }
                Hook::Message | Hook::Edit => {
                    file_names::rename_message_attachments(body);
                    RequestVerdict::Keep
                }
                Hook::LinkEdit => {
                    clear_urls::edited(body);
                    RequestVerdict::Keep
                }
                _ => RequestVerdict::Keep,
            }
        }

        fn rewrite(_tag: Hook, payload: &Payload) -> rewrite_handler::Verdict {
            clear_urls::rewrite(payload);
            rewrite_handler::Verdict::Keep
        }

        fn send(_tag: Hook, text: String, _place: Place) -> messages_handler::Verdict {
            clear_urls::outgoing(&text).map_or(
                messages_handler::Verdict::Keep,
                messages_handler::Verdict::Replace,
            )
        }
    }
}
