use std::fmt::Write as _;
use std::ops::Range;

pub const DISCORD_HOSTS: [&str; 4] = [
    "discord.com",
    "ptb.discord.com",
    "canary.discord.com",
    "discordapp.com",
];
pub const MOST_LINKS: usize = 5;
pub const DESCRIPTION_MAX: usize = 4_096;
const NAME_MAX: usize = 256;
const MOST_PICTURES: usize = 10;
const SCHEME: &str = "https://";
const ID_DIGITS: usize = 20;

const ADMINISTRATOR: u64 = 1 << 3;
const VIEW_CHANNEL: u64 = 1 << 10;
const READ_MESSAGE_HISTORY: u64 = 1 << 16;
const CONNECT: u64 = 1 << 20;

#[must_use]
pub fn is_discord_host(host: &str) -> bool {
    DISCORD_HOSTS
        .iter()
        .any(|known| known.eq_ignore_ascii_case(host))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct MessageLink {
    pub guild: Option<u64>,
    pub channel: u64,
    pub message: u64,
}

impl MessageLink {
    #[must_use]
    pub fn url(&self) -> String {
        let place = self
            .guild
            .map_or_else(|| "@me".to_owned(), |guild| guild.to_string());
        format!(
            "{SCHEME}discord.com/channels/{place}/{}/{}",
            self.channel, self.message
        )
    }

    fn parse(url: &str) -> Option<Self> {
        let address = url
            .strip_prefix(SCHEME)
            .or_else(|| url.strip_prefix("http://"))?;
        let (host, path) = address.split_once('/')?;
        let path = path.split(['?', '#']).next()?.strip_prefix("channels/")?;
        let mut parts = path.split('/');
        let guild = match parts.next()? {
            "@me" => None,
            guild => Some(id(guild)?),
        };
        let link = Self {
            guild,
            channel: id(parts.next()?)?,
            message: id(parts.next()?)?,
        };
        (is_discord_host(host) && parts.next().is_none()).then_some(link)
    }
}

fn id(text: &str) -> Option<u64> {
    ((1..=ID_DIGITS).contains(&text.len()) && text.bytes().all(|byte| byte.is_ascii_digit()))
        .then(|| text.parse().ok())?
        .filter(|&id| id != 0)
}

fn covered(text: &str) -> Vec<Range<usize>> {
    let bytes = text.as_bytes();
    let run = |from: usize| {
        bytes[from..]
            .iter()
            .take_while(|&&byte| byte == b'`')
            .count()
    };
    let mut spans = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        let end = match bytes[at] {
            b'\\' => {
                at += 2;
                continue;
            }
            b'`' => {
                let marks = run(at);
                let mut next = at + marks;
                loop {
                    match bytes[next..].iter().position(|&byte| byte == b'`') {
                        None => break Err(at + marks),
                        Some(skipped) => {
                            let start = next + skipped;
                            let found = run(start);
                            next = start + found;
                            if found == marks {
                                break Ok(next);
                            }
                        }
                    }
                }
            }
            b'|' if bytes.get(at + 1) == Some(&b'|') => bytes[at + 2..]
                .windows(2)
                .position(|pair| pair == b"||")
                .map_or(Err(at + 2), |found| Ok(at + 2 + found + 2)),
            _ => Err(at + 1),
        };
        at = match end {
            Ok(end) => {
                spans.push(at..end);
                end
            }
            Err(next) => next,
        };
    }
    spans
}

fn address(text: &str) -> &str {
    text.split(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '(' | ')' | '|' | '`' | '"'))
        .next()
        .unwrap_or_default()
        .trim_end_matches(['.', ',', '!', '?', ';', ':', ']', '\'', '*', '~', '_'])
}

fn code(text: &str) -> Vec<Range<usize>> {
    covered(text)
        .into_iter()
        .filter(|span| text[span.start..].starts_with('`'))
        .collect()
}

#[must_use]
pub fn normalize(text: &str) -> Option<String> {
    if !text.contains("/channels/") {
        return None;
    }
    let code = code(text);
    let mut out = String::with_capacity(text.len());
    let mut done = 0;
    for (start, _) in text.match_indices(SCHEME) {
        let host = start + SCHEME.len();
        let found = address(&text[start..]);
        if code.iter().any(|span| span.contains(&start)) || MessageLink::parse(found).is_none() {
            continue;
        }
        let end = host + found[SCHEME.len()..].find('/').unwrap_or_default();
        if text[host..end] != *DISCORD_HOSTS[0] {
            out.push_str(&text[done..host]);
            out.push_str(DISCORD_HOSTS[0]);
            done = end;
        }
    }
    (done > 0).then(|| out + &text[done..])
}

#[must_use]
pub fn message_links(text: &str) -> Vec<MessageLink> {
    let mut found = Vec::new();
    if !text.contains("/channels/") {
        return found;
    }
    let code = code(text);
    for (start, _) in text.match_indices("http") {
        let hidden = text[..start].ends_with(|c: char| c == '<' || c.is_alphanumeric())
            || code.iter().any(|span| span.contains(&start));
        if hidden {
            continue;
        }
        if let Some(link) = MessageLink::parse(address(&text[start..]))
            && !found.contains(&link)
        {
            found.push(link);
            if found.len() == MOST_LINKS {
                break;
            }
        }
    }
    found
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ListMode {
    Blacklist,
    Whitelist,
}

#[must_use]
pub fn parse_ids(text: &str) -> Vec<u64> {
    text.split(|c: char| c == ',' || c.is_whitespace())
        .filter_map(id)
        .collect()
}

#[must_use]
pub fn allowed(link: &MessageLink, author: u64, mode: ListMode, ids: &[u64]) -> bool {
    let listed = [link.guild, Some(link.channel), Some(author)]
        .into_iter()
        .flatten()
        .any(|id| ids.contains(&id));
    listed == (mode == ListMode::Whitelist)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Overwrite {
    pub id: u64,
    pub member: bool,
    pub allow: u64,
    pub deny: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Access {
    pub me: u64,
    pub owner: Option<u64>,
    pub guild: u64,
    pub roles: Vec<(u64, u64)>,
    pub mine: Option<Vec<u64>>,
    pub overwrites: Vec<Overwrite>,
    pub voice: bool,
}

#[must_use]
pub fn can_read(access: &Access) -> bool {
    if access.owner == Some(access.me) {
        return true;
    }
    let Some(mine) = &access.mine else {
        return false;
    };
    let role = |wanted: u64| access.roles.iter().find(|(id, _)| *id == wanted);
    let Some(&(_, everyone)) = role(access.guild) else {
        return false;
    };
    let base = mine
        .iter()
        .filter_map(|&id| role(id))
        .fold(everyone, |all, (_, permissions)| all | permissions);
    if base & ADMINISTRATOR != 0 {
        return true;
    }
    let apply = |permissions: u64, applies: &dyn Fn(&Overwrite) -> bool| {
        let (allow, deny) = access
            .overwrites
            .iter()
            .filter(|overwrite| applies(overwrite))
            .fold((0, 0), |(allow, deny), overwrite| {
                (allow | overwrite.allow, deny | overwrite.deny)
            });
        permissions & !deny | allow
    };
    let permissions = apply(base, &|found| !found.member && found.id == access.guild);
    let permissions = apply(permissions, &|found| {
        !found.member && found.id != access.guild && mine.contains(&found.id)
    });
    let permissions = apply(permissions, &|found| found.member && found.id == access.me);
    let needed = VIEW_CHANNEL | READ_MESSAGE_HISTORY | if access.voice { CONNECT } else { 0 };
    permissions & needed == needed
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Picture {
    pub url: String,
    pub proxy_url: String,
    pub width: Option<u64>,
    pub height: Option<u64>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Linked {
    pub author: String,
    pub content: String,
    pub files: usize,
    pub pictures: Vec<Picture>,
    pub embeds: Vec<String>,
    pub timestamp: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Place {
    pub title: String,
    pub icon: Option<String>,
    pub age_restricted: bool,
}

fn discord_address(rest: &str) -> bool {
    let Some((host, _)) = rest
        .strip_prefix("//")
        .and_then(|rest| rest.split_once('/'))
    else {
        return false;
    };
    host.bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-'))
        && is_on_discord(host)
}

fn is_on_discord(host: &str) -> bool {
    let host = host.to_ascii_lowercase();
    [
        "discord.com",
        "discordapp.com",
        "discord.gg",
        "discordapp.net",
    ]
    .iter()
    .any(|domain| {
        host.strip_suffix(domain)
            .is_some_and(|sub| sub.is_empty() || sub.ends_with('.'))
    })
}

#[must_use]
pub fn without_outside_links(text: &str) -> String {
    let mut out = text.to_owned();
    loop {
        let found = out.match_indices(':').find_map(|(colon, _)| {
            let scheme = ["https", "http"].into_iter().find(|scheme| {
                colon
                    .checked_sub(scheme.len())
                    .and_then(|start| out.get(start..colon))
                    .is_some_and(|word| word.eq_ignore_ascii_case(scheme))
            })?;
            let rest = &out[colon + 1..];
            if scheme == "https" && discord_address(rest) {
                return None;
            }
            let slashes = rest.len() - rest.trim_start_matches(['/', '\\', '\t']).len();
            Some(colon - scheme.len()..colon + 1 + slashes)
        });
        match found {
            Some(outside) => out.replace_range(outside, ""),
            None => return out,
        }
    }
}

#[must_use]
pub fn discord_media(url: Option<String>, proxy_url: Option<String>) -> Option<(String, String)> {
    let safe = |url: &String| url.strip_prefix("https:").is_some_and(discord_address);
    let proxy = proxy_url.filter(safe);
    let url = url.filter(safe).or_else(|| proxy.clone())?;
    let proxy = proxy.unwrap_or_else(|| url.clone());
    Some((url, proxy))
}

#[must_use]
pub fn plain(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if matches!(c, '\\' | '*' | '_' | '~' | '`' | '|' | '<' | '[') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

#[must_use]
pub fn quoted(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if u32::from(c) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", u32::from(c));
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn object(fields: &[(&str, Option<String>)]) -> String {
    let fields = fields
        .iter()
        .filter_map(|(key, value)| Some(format!("\"{key}\":{}", value.as_ref()?)))
        .collect::<Vec<_>>();
    format!("{{{}}}", fields.join(","))
}

fn description(linked: &Linked) -> String {
    let name = without_outside_links(&linked.author)
        .chars()
        .take(NAME_MAX)
        .collect::<String>();
    let mut parts = vec![format!("**{}**", plain(name.trim()))];
    parts.extend(
        std::iter::once(&linked.content)
            .chain(&linked.embeds)
            .map(|text| without_outside_links(text).trim().to_owned())
            .filter(|text| !text.is_empty()),
    );
    match linked.files {
        0 if parts.len() == 1 && linked.pictures.is_empty() => parts.push("No text".to_owned()),
        0 => {}
        1 => parts.push("1 file".to_owned()),
        files => parts.push(format!("{files} files")),
    }
    parts.join("\n").chars().take(DESCRIPTION_MAX).collect()
}

fn heading_json(url: &str, place: &Place) -> String {
    let icon = place.icon.as_deref().map(quoted);
    object(&[
        ("name", Some(quoted(&without_outside_links(&place.title)))),
        ("url", Some(quoted(url))),
        ("icon_url", icon.clone()),
        ("proxy_icon_url", icon),
    ])
}

#[must_use]
pub fn frame_json(link: &MessageLink, place: &Place) -> String {
    let url = link.url();
    object(&[
        ("type", Some(quoted("rich"))),
        ("url", Some(quoted(&url))),
        ("author", Some(heading_json(&url, place))),
    ])
}

#[must_use]
pub fn embeds_json(link: &MessageLink, linked: &Linked, place: &Place) -> Vec<String> {
    let text = |text: &str| Some(quoted(text));
    let optional = |text: &Option<String>| text.as_deref().map(quoted);
    let url = link.url();
    let author = heading_json(&url, place);
    let mut images = linked.pictures.iter().take(MOST_PICTURES).map(|picture| {
        object(&[
            ("url", text(&picture.url)),
            ("proxy_url", text(&picture.proxy_url)),
            ("width", picture.width.map(|width| width.to_string())),
            ("height", picture.height.map(|height| height.to_string())),
        ])
    });
    let first = object(&[
        ("type", text("rich")),
        ("url", text(&url)),
        ("author", Some(author)),
        ("description", text(&description(linked))),
        ("image", images.next()),
        ("timestamp", optional(&linked.timestamp)),
    ]);
    let more = images.map(|image| {
        object(&[
            ("type", text("rich")),
            ("url", text(&url)),
            ("image", Some(image)),
        ])
    });
    std::iter::once(first).chain(more).collect()
}

#[must_use]
pub fn volume_step(percent: f64) -> u8 {
    const LOUDEST: u8 = 100;
    const STEP: u8 = 5;
    (0..=LOUDEST / STEP)
        .map(|step| step * STEP)
        .find(|&step| percent < f64::from(step) + f64::from(STEP) / 2.0)
        .unwrap_or_else(|| if percent.is_nan() { 10 } else { LOUDEST })
}
