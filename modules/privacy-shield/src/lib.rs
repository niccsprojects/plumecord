mod blocklog;
mod clear_urls;
mod file_names;
mod link_rules;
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
use sunbird::plugin::host::{defer, now, sleep};
use sunbird::plugin::messages::SendHook;
use sunbird::plugin::settings::{Value, cancel_restart, request_restart};
use sunbird::plugin::storage;
use sunbird::plugin::tweaks;
use sunbird::plugin::types::Place;
use sunbird::plugin::ui::{
    Align, ButtonStyle, Component, Dialog, DialogSize, Mounted, Node, Space, Stack, TextStyle,
    open_dialog, toast,
};

include!(concat!(env!("OUT_DIR"), "/module.rs"));

plumecord_sdk::times!(crate::sunbird::plugin);
plumecord_sdk::fields!(crate::sunbird::plugin);
plumecord_sdk::parts!(crate::sunbird::plugin);
plumecord_sdk::json!(crate::sunbird::plugin);
plumecord_sdk::rows!(crate::sunbird::plugin);

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
    Science,
    Metrics,
    Links,
    LinkEdit,
    LinkPost,
    Upload,
    Message,
    Edit,
    Elsewhere,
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
const STREAMER_MODE: &str = "streamer-mode-while-streaming";
const STREAMER_MODE_UNAVAILABLE: &str = "Discord's streamer mode was not found in this Discord version, so turn it on yourself before you stream";
const NO_RPC_UNAVAILABLE: &str = "Discord's RPC server could not be turned off in this Discord version, so it starts as usual and apps can still reach it";
const NOTHING_YET: &str = "Nothing blocked yet. Use Discord for a moment and look again";

#[expect(
    dead_code,
    reason = "a toggle's hooks stay registered while it holds them"
)]
enum Held {
    NoTrack(Vec<Interceptor>),
    ClearUrls([Subscription; 2], SendHook, [Interceptor; 2]),
    FileNames(Vec<Interceptor>, file_names::Buttons),
    Tweak(tweaks::Held),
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
    static NO_RPC_AT_START: Cell<bool> = const { Cell::new(false) };
}

fn is_on(toggle: Toggle) -> bool {
    SWITCHBOARD.with_borrow(|switchboard| switchboard.is_on(toggle))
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
    times::shown_ms(at, times::TimeStyle::ClockWithSeconds)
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
    body.insert(&create(Hook::Page, &parts::text(value, style, None))?, None);
    Some(())
}

fn button(label: &str, tag: Hook, style: ButtonStyle) -> Option<Node> {
    create(tag, &parts::button(label, style))
}

fn fact(body: &Node, title: &str, value: &str) -> Option<()> {
    let row = create(Hook::Page, &parts::row(Space::Sm, false))?;
    for (text, style, align) in [
        (title, TextStyle::Muted, Align::Start),
        (value, TextStyle::Body, Align::End),
    ] {
        let half = create(Hook::Page, &parts::column(Space::None, align))?;
        line(&half, text, style)?;
        row.insert(&half, None);
    }
    body.insert(&row, None);
    Some(())
}

fn page_body() -> Option<Node> {
    let body = create(
        Hook::Page,
        &Component::Column(stack(Space::Sm, Align::Stretch)),
    )?;
    LOG.with_borrow(|log| {
        line(&body, "Since install", TextStyle::Heading)?;
        for kind in blocklog::Kind::ALL {
            fact(&body, kind.label(), &log.total(kind).to_string())?;
        }
        body.insert(&create(Hook::Page, &Component::Divider)?, None);
        line(&body, "Since Discord started", TextStyle::Heading)?;
        let mut entries = log.entries().peekable();
        if entries.peek().is_none() {
            let empty = if blocklog::Kind::ALL.iter().all(|kind| log.total(*kind) == 0) {
                NOTHING_YET
            } else {
                "Nothing blocked since Discord started"
            };
            line(&body, empty, TextStyle::Muted)?;
        }
        for entry in entries {
            let row = create(Hook::Page, &parts::column(Space::None, Align::Start))?;
            line(&row, &entry.what, TextStyle::Body)?;
            let when = format!("{}, {}", entry.kind.label(), clock(entry.at));
            line(&row, &when, TextStyle::Muted)?;
            body.insert(&row, None);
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
    let dialog = Dialog {
        title: "Blocked by Privacy Shield".to_owned(),
        subtitle: None,
        size: DialogSize::Small,
    };
    let mounted = open_dialog(&dialog, &root, None).ok()?;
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

fn enable(toggle: Toggle) -> Result<Held, Unavailable> {
    match toggle {
        Toggle::NoTrack => Ok(Held::NoTrack(no_track::hooks())),
        Toggle::ClearUrls => {
            let (rewrites, send, requests) = clear_urls::hooks().map_err(Unavailable)?;
            Ok(Held::ClearUrls(rewrites, send, requests))
        }
        Toggle::AnonymiseFileNames => {
            Ok(Held::FileNames(file_names::hooks(), file_names::buttons()))
        }
        Toggle::NoRPC => tweaks::take(NO_RPC)
            .map(Held::Tweak)
            .map_err(|_| NO_RPC_UNAVAILABLE.into()),
        Toggle::StreamerModeOnStream => tweaks::take(STREAMER_MODE)
            .map(Held::Tweak)
            .map_err(|_| STREAMER_MODE_UNAVAILABLE.into()),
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
                    vec![fields::button(
                        SHOW_BLOCKED,
                        "Show what was blocked",
                        "Since Discord started, plus totals. The list stays on this PC",
                    )],
                ]
                .concat(),
            );
            host::report(&sync());
            NO_RPC_AT_START.set(is_on(Toggle::NoRPC));
            Ok(())
        }

        async fn setting_changed(_key: String, _value: Value) {
            let before = is_on(Toggle::NoRPC);
            host::report(&sync());
            let now = is_on(Toggle::NoRPC);
            if now == before {
                return;
            }
            if now == NO_RPC_AT_START.get() {
                cancel_restart();
            } else {
                request_restart();
            }
        }

        async fn account_switched(_user: u64) {
            host::report(&sync());
        }

        async fn setting_pressed(key: String) {
            if key == SHOW_BLOCKED && open_blocked().is_none() {
                toast("Couldn't open the list of what was blocked");
            }
        }

        async fn deferred(_tag: Hook, _id: u64) {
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
                Hook::Elsewhere => {
                    file_names::rename_nested_attachments(body);
                    RequestVerdict::Keep
                }
                Hook::LinkEdit => {
                    clear_urls::edited(body);
                    RequestVerdict::Keep
                }
                Hook::LinkPost => {
                    clear_urls::posted(body);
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
