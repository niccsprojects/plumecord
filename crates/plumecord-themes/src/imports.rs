use std::collections::HashSet;

use crate::read::spans;

pub const MAX_FILE: usize = phoenix_themes::import::MAX_THEME_BYTES;
pub const MAX_FILES: usize = 16;
pub const MAX_DEPTH: usize = 3;
pub const MAX_TOTAL: usize = 4 << 20;
const MAX_WALKED: usize = 256;
const MAX_HOST: usize = 253;
const LOCAL_SUFFIXES: [&str; 8] = [
    "localhost",
    "local",
    "lan",
    "home",
    "internal",
    "intranet",
    "corp",
    "arpa",
];

pub const EMOJI_SETS: [&str; 13] = [
    "Apple",
    "BlobMoji",
    "Facebook",
    "Google",
    "Huawei",
    "JoyPixels",
    "Microsoft",
    "Microsoft-3D",
    "OpenMoji",
    "Samsung",
    "Samsung-Old",
    "Toss",
    "WhatsApp",
];
const EMOJI_BASE: &str =
    "https://mwittrien.github.io/BetterDiscordAddons/Themes/EmojiReplace/base/";
const FONT_HOSTS: [&str; 5] = [
    "fonts.googleapis.com",
    "fonts.bunny.net",
    "api.fontshare.com",
    "use.typekit.net",
    "fonts.cdnfonts.com",
];
const FONT_FILES: [&str; 4] = [".woff", ".woff2", ".ttf", ".otf"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    NotHttps,
    Local,
    Relative,
    Malformed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    Read,
    Failed(String),
    Font(String),
    Refused(Refused),
    OverLimit,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Walked {
    pub url: String,
    pub outcome: Outcome,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Flat {
    pub css: String,
    pub walked: Vec<Walked>,
}

pub fn allowed(url: &str) -> Result<(), Refused> {
    let rest = url.strip_prefix("https://").ok_or(Refused::NotHttps)?;
    if url.chars().any(|c| c.is_control() || c == ' ') {
        return Err(Refused::Malformed);
    }
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    if authority.contains(['@', '\\']) || authority.starts_with('[') {
        return Err(Refused::Local);
    }
    let host = match authority.rsplit_once(':') {
        Some((host, port)) if port.bytes().all(|byte| byte.is_ascii_digit()) => host,
        Some(_) => return Err(Refused::Local),
        None => authority,
    };
    let host = host.to_ascii_lowercase();
    let host = host.strip_suffix('.').unwrap_or(&host);
    let last = host.rsplit('.').next().unwrap_or_default();
    let numeric = last.bytes().all(|byte| byte.is_ascii_digit())
        || last
            .strip_prefix("0x")
            .is_some_and(|hex| hex.bytes().all(|byte| byte.is_ascii_hexdigit()));
    let local = !host.contains('.') || LOCAL_SUFFIXES.contains(&last);
    let malformed = host.len() > MAX_HOST
        || host.split('.').any(str::is_empty)
        || !host
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'));
    if numeric || local || malformed {
        return Err(Refused::Local);
    }
    Ok(())
}

#[must_use]
pub fn font_family(url: &str) -> Option<String> {
    let query = url.split_once('?')?.1.split('#').next()?;
    let value = query
        .split('&')
        .find_map(|pair| pair.strip_prefix("family="))?;
    let family = value.split(':').next()?.replace('+', " ");
    let family = family.trim();
    (!family.is_empty()).then(|| family.to_owned())
}

#[must_use]
pub fn emoji_set(css: &str) -> Option<&'static str> {
    spans(css)
        .iter()
        .filter(|span| span.statement.body.is_none())
        .filter_map(|span| import_url(span.statement.head))
        .find_map(|url| {
            let name = url.trim().strip_prefix(EMOJI_BASE)?.strip_suffix(".css")?;
            EMOJI_SETS.iter().copied().find(|set| *set == name)
        })
}

#[must_use]
pub fn flatten(
    main: &str,
    base: Option<&str>,
    fetch: &mut dyn FnMut(&str) -> Result<Vec<u8>, String>,
) -> Flat {
    let mut walk = Walk {
        fetch,
        walked: Vec::new(),
        seen: base
            .map(|url| without_fragment(url).to_owned())
            .into_iter()
            .collect(),
        files: 1,
        total: main.len(),
    };
    let css = walk.file(main, base, 0);
    Flat {
        css,
        walked: walk.walked,
    }
}

struct Walk<'f> {
    fetch: &'f mut dyn FnMut(&str) -> Result<Vec<u8>, String>,
    walked: Vec<Walked>,
    seen: HashSet<String>,
    files: usize,
    total: usize,
}

impl Walk<'_> {
    fn file(&mut self, css: &str, base: Option<&str>, depth: usize) -> String {
        let mut out = String::with_capacity(css.len());
        let mut last = 0;
        for span in spans(css) {
            let statement = span.statement;
            if statement.body.is_none()
                && let Some(raw) = import_url(statement.head)
            {
                out.push_str(&css[last..statement.at]);
                if let Some(text) = self.import(raw, base, depth + 1) {
                    out.push_str(&text);
                    out.push('\n');
                }
                last = span.end;
            } else if span.closed {
                out.push_str(&css[last..span.end]);
                last = span.end;
            }
        }
        out
    }

    fn import(&mut self, raw: &str, base: Option<&str>, depth: usize) -> Option<String> {
        if self.walked.len() >= MAX_WALKED {
            return None;
        }
        let url = match resolve(raw, base) {
            Ok(url) => url,
            Err(refused) => return self.record(raw.trim(), Outcome::Refused(refused)),
        };
        if self.seen.contains(&url) {
            return None;
        }
        if is_font(&url) {
            let family = font_family(&url).unwrap_or_default();
            return self.record(&url, Outcome::Font(family));
        }
        if let Err(refused) = allowed(&url) {
            return self.record(&url, Outcome::Refused(refused));
        }
        if depth > MAX_DEPTH || self.files >= MAX_FILES || self.total >= MAX_TOTAL {
            self.walked.push(Walked {
                url,
                outcome: Outcome::OverLimit,
            });
            return None;
        }
        self.files += 1;
        let text = match (self.fetch)(&url) {
            Ok(bytes) => {
                self.total = self.total.saturating_add(bytes.len());
                css_text(bytes)
            }
            Err(error) => Err(error),
        };
        let text = match text {
            Ok(_) if self.total > MAX_TOTAL => return self.record(&url, Outcome::OverLimit),
            Ok(text) => text,
            Err(error) => return self.record(&url, Outcome::Failed(error)),
        };
        self.record(&url, Outcome::Read);
        let css = text.strip_prefix('\u{feff}').unwrap_or(&text);
        Some(self.file(css, Some(&url), depth))
    }

    fn record(&mut self, url: &str, outcome: Outcome) -> Option<String> {
        self.seen.insert(url.to_owned());
        self.walked.push(Walked {
            url: url.to_owned(),
            outcome,
        });
        None
    }
}

pub(crate) fn css_text(bytes: Vec<u8>) -> Result<String, String> {
    if bytes.len() > MAX_FILE {
        return Err("larger than 1 MB".to_owned());
    }
    let text = String::from_utf8(bytes).map_err(|_| "not text".to_owned())?;
    let start = text.trim_start_matches(|c: char| c.is_whitespace() || c == '\u{feff}');
    let starts = |prefix: &str| {
        start
            .get(..prefix.len())
            .is_some_and(|head| head.eq_ignore_ascii_case(prefix))
    };
    if starts("<!doctype") || starts("<html") {
        return Err("a web page, not CSS".to_owned());
    }
    Ok(text)
}

fn import_url(head: &str) -> Option<&str> {
    let keyword = head.get(..7)?;
    let rest = &head[7..];
    if !keyword.eq_ignore_ascii_case("@import")
        || rest
            .bytes()
            .next()
            .is_some_and(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
    {
        return None;
    }
    let rest = rest.trim_start();
    if rest
        .get(..4)
        .is_some_and(|word| word.eq_ignore_ascii_case("url("))
    {
        let inner = rest[4..].trim_start();
        return quoted(inner).or_else(|| Some(inner[..inner.find(')')?].trim()));
    }
    quoted(rest)
}

fn quoted(text: &str) -> Option<&str> {
    let quote = text.chars().next().filter(|c| matches!(c, '"' | '\''))?;
    let inner = &text[1..];
    Some(&inner[..inner.find(quote)?])
}

fn without_fragment(url: &str) -> &str {
    url.split('#').next().unwrap_or_default()
}

fn resolve(raw: &str, base: Option<&str>) -> Result<String, Refused> {
    let raw = without_fragment(raw.trim());
    if has_scheme(raw) {
        return Ok(raw.to_owned());
    }
    let base = base.ok_or(Refused::Relative)?;
    let base = base.split(['?', '#']).next().unwrap_or_default();
    let scheme = base.find("://").ok_or(Refused::Relative)?;
    if raw.is_empty() {
        return Ok(base.to_owned());
    }
    if raw.starts_with("//") {
        return Ok(format!("{}{raw}", &base[..=scheme]));
    }
    let authority = scheme + 3;
    let origin = base[authority..]
        .find(['/', '\\'])
        .map_or(base.len(), |path| authority + path);
    let (origin, path) = base.split_at(origin);
    let joined = if raw.starts_with('/') {
        raw.to_owned()
    } else {
        let directory = path.rfind('/').map_or("/", |slash| &path[..=slash]);
        format!("{directory}{raw}")
    };
    Ok(format!("{origin}{}", without_dots(&joined)))
}

fn without_dots(path: &str) -> String {
    let (path, query) = path
        .split_once('?')
        .map_or((path, None), |(path, query)| (path, Some(query)));
    let segments: Vec<&str> = path.split('/').skip(1).collect();
    let mut kept: Vec<&str> = Vec::with_capacity(segments.len());
    for (index, segment) in segments.iter().enumerate() {
        let last = index + 1 == segments.len();
        match *segment {
            "." => {}
            ".." => {
                kept.pop();
            }
            other => kept.push(other),
        }
        if last && matches!(*segment, "." | "..") {
            kept.push("");
        }
    }
    let mut out = format!("/{}", kept.join("/"));
    if let Some(query) = query {
        out.push('?');
        out.push_str(query);
    }
    out
}

fn has_scheme(raw: &str) -> bool {
    raw.split_once(':').is_some_and(|(scheme, _)| {
        scheme.starts_with(|c: char| c.is_ascii_alphabetic())
            && scheme
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'-' | b'.'))
    })
}

fn is_font(url: &str) -> bool {
    let Some((_, rest)) = url.split_once("://") else {
        return false;
    };
    let end = rest.find(['/', '?', '#', '\\']).unwrap_or(rest.len());
    let authority = rest[..end].rsplit('@').next().unwrap_or_default();
    let host = authority
        .split(':')
        .next()
        .unwrap_or_default()
        .trim_end_matches('.')
        .to_ascii_lowercase();
    let path = rest[end..]
        .split(['?', '#'])
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    FONT_HOSTS.contains(&host.as_str()) || FONT_FILES.iter().any(|ext| path.ends_with(ext))
}
