use std::cell::Cell;
use std::fmt::Write as _;

use sunbird_sdk::Api;

use crate::sunbird::plugin::discord::{Interceptor, Method, Route};
use crate::sunbird::plugin::discord_write::intercept_requests;
use crate::sunbird::plugin::entities::Body;
use crate::sunbird::plugin::host::{local_offset, now};
use crate::sunbird::plugin::settings::{Choice, Kind, Select, Spec};
use crate::{Hook, blocked, blocklog, number, spec, text};

const ALPHABET: &[u8; 36] = b"0123456789abcdefghijklmnopqrstuvwxyz";
const MAX_PART_LEN: usize = 64;
const METHOD: &str = "method";
const LENGTH: &str = "randomisedLength";
const CONSISTENT: &str = "consistent";
const PREFIX: &str = "prefix";
const DATE_FORMAT: &str = "dateFormat";
const DEFAULT_LENGTH: f64 = 10.0;
const DEFAULT_NAME: &str = "image";
const DEFAULT_DATE_FORMAT: &str = "%Y-%m-%d_%H-%M-%S";
const METHODS: [(&str, &str); 3] = [
    ("random", "Random characters"),
    ("consistent", "Consistent name"),
    ("timestamp", "Timestamp"),
];

thread_local! {
    static SEED: Cell<u64> = const { Cell::new(0) };
    static LAST_TIMESTAMP: Cell<u64> = const { Cell::new(0) };
}

enum MethodKind {
    Random,
    Consistent,
    Timestamp,
}

struct Options {
    method: MethodKind,
    randomised_length: f64,
    consistent: String,
    prefix: String,
    date_format: String,
}

impl Options {
    fn load() -> Self {
        let method = match text(METHOD, METHODS[0].0).as_str() {
            "consistent" => MethodKind::Consistent,
            "timestamp" => MethodKind::Timestamp,
            _ => MethodKind::Random,
        };
        Self {
            method,
            randomised_length: number(LENGTH, DEFAULT_LENGTH),
            consistent: text(CONSISTENT, DEFAULT_NAME),
            prefix: text(PREFIX, ""),
            date_format: text(DATE_FORMAT, DEFAULT_DATE_FORMAT),
        }
    }
}

pub fn settings() -> Vec<Spec> {
    vec![
        spec(
            METHOD,
            "Anonymising method",
            "How uploaded file names are generated",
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
            "Random characters length",
            "Length of the random name when using random characters (1 to 32)",
            Kind::Number(DEFAULT_LENGTH),
        ),
        spec(
            CONSISTENT,
            "Consistent name",
            "File name used when the consistent method is selected",
            Kind::Text(DEFAULT_NAME.to_owned()),
        ),
        spec(
            PREFIX,
            "Prefix",
            "Optional prefix added before the generated name",
            Kind::Text(String::new()),
        ),
        spec(
            DATE_FORMAT,
            "Date format",
            "Name used when the timestamp method is selected, in local time. %Y year, %m month, \
             %d day, %H hour, %M minute, %S second",
            Kind::Text(DEFAULT_DATE_FORMAT.to_owned()),
        ),
    ]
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
        return 10;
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
        let idx = usize::try_from(rng.next() % 36).unwrap_or(0);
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
        MethodKind::Timestamp => format!("{prefix}{}{suffix}", dated(&options.date_format)),
    }
}

pub fn rename_uploads(body: &Body) {
    let options = Options::load();
    let mut rng = Rng::new();
    let mut renamed = 0;
    for attachment in body.uploads() {
        let Some(filename) = attachment.filename() else {
            continue;
        };
        if filename.is_empty() {
            continue;
        }
        let new = anonymise(&filename, &options, &mut rng);
        if new != filename && attachment.set_filename(&new).is_ok() {
            renamed += 1;
        }
    }
    match renamed {
        0 => {}
        1 => blocked(blocklog::Kind::FileName, "1 upload renamed"),
        count => blocked(
            blocklog::Kind::FileName,
            &format!("{count} uploads renamed"),
        ),
    }
}

pub fn rename_message_attachments(body: &Body) {
    for message in body.messages() {
        for attachment in message.attachments() {
            let Some(uploaded) = attachment.uploaded_filename() else {
                continue;
            };
            let Some(filename) = attachment.filename() else {
                continue;
            };
            let Some(name) = uploaded.rsplit('/').next().filter(|name| !name.is_empty()) else {
                continue;
            };
            if filename == name && attachment.title().is_none() {
                continue;
            }
            if attachment.set_filename(name).is_ok() {
                let _ = attachment.clear_title();
            }
        }
    }
}
