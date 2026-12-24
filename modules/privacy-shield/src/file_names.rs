use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::fmt::Write as _;

use sunbird_sdk::Api;

use crate::sunbird::plugin::discord::{Interceptor, Method, Route};
use crate::sunbird::plugin::discord_write::intercept_requests;
use crate::sunbird::plugin::entities::{Body, Message};
use crate::sunbird::plugin::host::{local_offset, now};
use crate::sunbird::plugin::log::{Level, write};
use crate::sunbird::plugin::settings::{
    Choice, Kind, Select, Spec, SwitchSpec, Value, get as setting,
};
use crate::sunbird::plugin::tweaks::{Held, take};
use crate::sunbird::plugin::types::Icon;
use crate::sunbird::plugin::ui::{Action, Choice as Row, MessageAction, add_message_action};
use crate::{Hook, blocked, blocklog, number, spec, text};

const ALPHABET: &[u8; 27] = b"0123456789bdfhjkmnpqrstvwxz";
const MAX_PART_LEN: usize = 64;
const METHOD: &str = "method";
const LENGTH: &str = "randomisedLength";
const CONSISTENT: &str = "consistent";
const PREFIX: &str = "prefix";
const DATE_FORMAT: &str = "dateFormat";
const BY_DEFAULT: &str = "anonymiseByDefault";
const MOST_KNOWN: usize = 200;
const SPOILER: &str = "spoilerMessages";
const SPOILER_PREFIX: &str = "SPOILER_";
const DEFAULT_LENGTH: f64 = 7.0;
const DEFAULT_NAME: &str = "image";
const DEFAULT_DATE_FORMAT: &str = "YYYY-MM-DD_HH-mm-ss-SSS";
const METHODS: [(&str, &str); 4] = [
    ("random", "Random characters"),
    ("consistent", "Always the same name"),
    ("timestamp", "Time as a number"),
    ("date", "Date and time"),
];

thread_local! {
    static SEED: Cell<u64> = const { Cell::new(0) };
    static LAST_TIMESTAMP: Cell<u64> = const { Cell::new(0) };
    static PICKED: RefCell<HashSet<String>> = RefCell::new(HashSet::new());
    static GIVEN: RefCell<HashSet<String>> = RefCell::new(HashSet::new());
}

enum MethodKind {
    Random,
    Consistent,
    Timestamp,
    Date,
}

struct Options {
    method: MethodKind,
    randomised_length: f64,
    consistent: String,
    prefix: String,
    date_format: String,
    is_spoiler: bool,
}

impl Options {
    fn load() -> Self {
        let method = match text(METHOD, METHODS[0].0).as_str() {
            "consistent" => MethodKind::Consistent,
            "timestamp" => MethodKind::Timestamp,
            "date" => MethodKind::Date,
            _ => MethodKind::Random,
        };
        Self {
            method,
            randomised_length: number(LENGTH, DEFAULT_LENGTH),
            consistent: text(CONSISTENT, DEFAULT_NAME),
            prefix: text(PREFIX, ""),
            date_format: text(DATE_FORMAT, DEFAULT_DATE_FORMAT),
            is_spoiler: matches!(setting(SPOILER), Value::Switch(true)),
        }
    }
}

pub fn settings() -> Vec<Spec> {
    vec![
        spec(
            BY_DEFAULT,
            "Rename by default",
            "The button on a waiting file changes it for that file",
            Kind::Switch(SwitchSpec {
                default: true,
                holds: None,
            }),
        ),
        spec(
            METHOD,
            "New name",
            "What files are called after you add them",
            Kind::Select(Select {
                options: METHODS
                    .iter()
                    .map(|(value, label)| Choice {
                        value: (*value).to_owned(),
                        label: (*label).to_owned(),
                    })
                    .collect(),
                default: METHODS[0].0.to_owned(),
            }),
        ),
        spec(
            LENGTH,
            "Length of random names",
            "From 1 to 32 characters",
            Kind::Number(DEFAULT_LENGTH),
        ),
        spec(
            CONSISTENT,
            "The same name",
            "Used with Always the same name",
            Kind::Text(DEFAULT_NAME.to_owned()),
        ),
        spec(
            PREFIX,
            "Prefix",
            "Goes before the new name",
            Kind::Text(String::new()),
        ),
        spec(
            DATE_FORMAT,
            "Date format",
            "Used with Date and time. YYYY, MM, DD, HH, mm, ss and SSS work",
            Kind::Text(DEFAULT_DATE_FORMAT.to_owned()),
        ),
        spec(
            SPOILER,
            "Hide every upload as a spoiler",
            "Others press it to see it",
            Kind::Switch(SwitchSpec {
                default: false,
                holds: None,
            }),
        ),
    ]
}

#[expect(dead_code, reason = "the button stays while the toggle holds it")]
pub struct Buttons(Vec<(Action, Held)>);

pub fn buttons() -> Buttons {
    let states = [
        (Hook::Anonymous, "Using anonymous file name", "ShieldUser"),
        (Hook::Normal, "Using normal file name", "User"),
    ];
    let button = |(hook, label, icon): (Hook, &str, &str)| {
        let tag = u32::from(hook);
        let held = take(&format!("upload-action-{tag}")).ok()?;
        let action = MessageAction {
            row: Row {
                label: label.to_owned(),
                icon: Some(Icon::Mana(icon.to_owned())),
                danger: false,
            },
            priority: 0,
            conditional: true,
            children: Vec::new(),
        };
        Some((add_message_action(tag, &action).ok()?, held))
    };
    let buttons = states.into_iter().filter_map(button).collect::<Vec<_>>();
    if buttons.is_empty() {
        write(
            Level::Info,
            "file names: no button on waiting files, every one follows the setting",
        );
    }
    Buttons(buttons)
}

fn is_anonymous(name: &str) -> bool {
    let by_default = !matches!(setting(BY_DEFAULT), Value::Switch(false));
    by_default != PICKED.with_borrow(|picked| picked.contains(name))
}

fn waiting(message: &Message) -> Option<String> {
    message.attachments().first()?.filename()
}

pub fn button_shown(hook: Hook, message: &Message) -> bool {
    waiting(message).is_some_and(|name| is_anonymous(&name) == (hook == Hook::Anonymous))
}

pub fn turn(message: &Message) {
    let Some(name) = waiting(message) else {
        return;
    };
    if !PICKED.with_borrow_mut(|picked| picked.remove(&name)) {
        remember(&PICKED, name);
    }
}

fn remember(names: &'static std::thread::LocalKey<RefCell<HashSet<String>>>, name: String) {
    names.with_borrow_mut(|names| {
        if names.len() >= MOST_KNOWN {
            names.clear();
        }
        names.insert(name);
    });
}

pub fn hooks() -> Vec<Interceptor> {
    [
        (Hook::Upload, Method::Post, Api::Attachments),
        (Hook::Message, Method::Post, Api::Messages),
        (Hook::Edit, Method::Patch, Api::Message),
    ]
    .into_iter()
    .map(|(hook, method, api)| {
        intercept_requests(
            hook.into(),
            &Route {
                method: Some(method),
                endpoint: api.into(),
            },
        )
    })
    .collect()
}

struct Rng {
    state: u64,
}

impl Rng {
    fn new() -> Self {
        let state = SEED.with(|seed| {
            let existing = seed.get();
            if existing != 0 {
                return existing;
            }
            let mut z = now().wrapping_add(0x9E37_79B9_7F4A_7C15);
            z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            let mixed = (z ^ (z >> 31)) | 1;
            seed.set(mixed);
            mixed
        });
        Self { state }
    }

    fn next(&mut self) -> u64 {
        let mut x = self.state;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.state = x;
        SEED.with(|seed| seed.set(x));
        x
    }
}

fn next_timestamp() -> u64 {
    LAST_TIMESTAMP.with(|last| {
        let next = now().max(last.get().saturating_add(1));
        last.set(next);
        next
    })
}

const fn random_length(raw: f64) -> usize {
    if !raw.is_finite() {
        return 7;
    }
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "clamped to 1..=32 first"
    )]
    let len = raw.round().clamp(1.0, 32.0) as usize;
    len
}

fn random_chars(len: usize, rng: &mut Rng) -> String {
    let mut out = String::with_capacity(len);
    for _ in 0..len {
        let idx = usize::try_from(rng.next() % ALPHABET.len() as u64).unwrap_or(0);
        out.push(ALPHABET[idx] as char);
    }
    out
}

fn sanitize_part(raw: &str) -> String {
    raw.chars()
        .filter(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_'))
        .take(MAX_PART_LEN)
        .collect()
}

fn civil(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(month <= 2), month, day)
}

fn formatted(pattern: &str, at: u64) -> String {
    let offset = local_offset(at).map_or(0, i64::from);
    let secs = i64::try_from(at / 1000).unwrap_or(0) + offset;
    let (year, month, day) = civil(secs.div_euclid(86_400));
    let time = secs.rem_euclid(86_400);
    if !pattern.contains('%') {
        return [
            ("YYYY", format!("{year:04}")),
            ("MM", format!("{month:02}")),
            ("DD", format!("{day:02}")),
            ("HH", format!("{:02}", time / 3600)),
            ("mm", format!("{:02}", time % 3600 / 60)),
            ("SSS", format!("{:03}", at % 1000)),
            ("ss", format!("{:02}", time % 60)),
        ]
        .iter()
        .fold(pattern.to_owned(), |name, (part, value)| {
            name.replace(part, value)
        });
    }
    let mut out = String::with_capacity(pattern.len() + 8);
    let mut chars = pattern.chars();
    while let Some(ch) = chars.next() {
        if ch != '%' {
            out.push(ch);
            continue;
        }
        let _ = match chars.next() {
            Some('Y') => write!(out, "{year:04}"),
            Some('m') => write!(out, "{month:02}"),
            Some('d') => write!(out, "{day:02}"),
            Some('H') => write!(out, "{:02}", time / 3600),
            Some('M') => write!(out, "{:02}", time % 3600 / 60),
            Some('S') => write!(out, "{:02}", time % 60),
            Some('%') | None => write!(out, "%"),
            Some(other) => write!(out, "%{other}"),
        };
    }
    out
}

fn dated(pattern: &str) -> String {
    let at = next_timestamp();
    let name = sanitize_part(&formatted(pattern, at));
    if name.is_empty() {
        at.to_string()
    } else {
        name
    }
}

fn extension(filename: &str) -> Option<&str> {
    let dot = filename.rfind('.')?;
    let tail = &filename[dot + 1..];
    if tail.is_empty() || tail.len() > 16 || !tail.bytes().all(|byte| byte.is_ascii_alphanumeric())
    {
        return None;
    }
    let start = if dot >= 4 && filename.as_bytes()[dot - 4..dot].eq_ignore_ascii_case(b".tar") {
        dot - 4
    } else {
        dot
    };
    Some(&filename[start..])
}

fn anonymise(filename: &str, options: &Options, rng: &mut Rng) -> String {
    let name = renamed(filename, options, rng);
    if options.is_spoiler {
        format!("{SPOILER_PREFIX}{name}")
    } else {
        name
    }
}

fn renamed(filename: &str, options: &Options, rng: &mut Rng) -> String {
    let suffix = extension(filename)
        .filter(|suffix| !filename.starts_with(suffix))
        .unwrap_or("");
    let prefix = sanitize_part(&options.prefix);
    match options.method {
        MethodKind::Random => {
            let len = random_length(options.randomised_length);
            let random = random_chars(len, rng);
            format!("{prefix}{random}{suffix}")
        }
        MethodKind::Consistent => {
            let consistent = sanitize_part(&options.consistent);
            let base = if consistent.is_empty() {
                DEFAULT_NAME
            } else {
                consistent.as_str()
            };
            format!("{prefix}{base}{suffix}")
        }
        MethodKind::Timestamp => format!("{prefix}{}{suffix}", next_timestamp()),
        MethodKind::Date => format!("{prefix}{}{suffix}", dated(&options.date_format)),
    }
}

pub fn rename_uploads(body: &Body) {
    let options = Options::load();
    let mut rng = Rng::new();
    let mut count = 0;
    for attachment in body.uploads() {
        let Some(filename) = attachment.filename() else {
            continue;
        };
        if filename.is_empty() || !is_anonymous(&filename) {
            continue;
        }
        let new = anonymise(&filename, &options, &mut rng);
        if new != filename && attachment.set_filename(&new).is_ok() {
            remember(&GIVEN, new);
            count += 1;
        }
    }
    match count {
        0 => {}
        1 => blocked(blocklog::Kind::FileName, "1 upload renamed"),
        count => blocked(
            blocklog::Kind::FileName,
            &format!("{count} uploads renamed"),
        ),
    }
}

pub fn rename_message_attachments(body: &Body) {
    let mut sent = Vec::new();
    for message in body.messages() {
        for attachment in message.attachments() {
            let Some(uploaded) = attachment.uploaded_filename() else {
                continue;
            };
            let Some(filename) = attachment.filename() else {
                continue;
            };
            sent.push(filename.clone());
            if !is_anonymous(&filename) {
                continue;
            }
            let Some(name) = uploaded.rsplit('/').next().filter(|name| !name.is_empty()) else {
                continue;
            };
            let name = if GIVEN.with_borrow_mut(|given| given.remove(name)) {
                name.to_owned()
            } else {
                anonymise(&filename, &Options::load(), &mut Rng::new())
            };
            if filename == name && attachment.title().is_none() {
                continue;
            }
            if attachment.set_filename(&name).is_ok() {
                let _ = attachment.clear_title();
            }
        }
    }
    PICKED.with_borrow_mut(|picked| {
        for name in &sent {
            picked.remove(name);
        }
    });
}
