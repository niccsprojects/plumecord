pub const APPS: [&str; 7] = [
    "spotify", "steam", "epic", "tidal", "itunes", "vrcx", "telegram",
];
pub const ENGINES: [&str; 12] = [
    "Google",
    "DuckDuckGo",
    "Brave",
    "Bing",
    "Yahoo",
    "Yandex",
    "GitHub",
    "Reddit",
    "Wikipedia",
    "Startpage",
    "Kagi",
    "Ecosia",
];
pub const CUSTOM: &str = "custom";
pub const TIP_MAX: usize = 300;
const MOST_COLORS: usize = 50;
const PATTERN_MAX: usize = 200;
const RGB_DIGITS: usize = 6;
const PLAIN: &str = "eb7396";
const HIDDEN: &str = "(spoiler)";

#[must_use]
pub fn color_switches(lines: &str) -> Vec<String> {
    let mut switches = Vec::new();
    for line in lines.lines() {
        let line = line.trim();
        let (pattern, last) = line.rsplit_once(char::is_whitespace).unwrap_or(("", line));
        let color = last.strip_prefix('#').filter(|rgb| {
            rgb.len() == RGB_DIGITS && rgb.bytes().all(|byte| byte.is_ascii_hexdigit())
        });
        let (pattern, rgb) = color.map_or((line, PLAIN), |rgb| (pattern.trim(), rgb));
        if pattern.is_empty() || pattern.len() > PATTERN_MAX {
            continue;
        }
        let switch = format!("link-color-{}-{pattern}", rgb.to_ascii_lowercase());
        if !switches.contains(&switch) {
            switches.push(switch);
        }
        if switches.len() == MOST_COLORS {
            break;
        }
    }
    switches
}

#[must_use]
pub fn engine_id(engine: &str, address: &str, name: &str) -> Option<String> {
    if engine == CUSTOM {
        let address = address.trim();
        return address
            .starts_with("https://")
            .then(|| format!("{address} {name}").trim().to_owned());
    }
    ENGINES
        .contains(&engine)
        .then(|| engine.to_ascii_lowercase())
}

fn token(text: &str) -> Option<(usize, &str)> {
    let end = text.find('>')?;
    let inside = text.get(1..end)?;
    (!inside.is_empty() && !inside.contains(['<', '\n', ' '])).then_some((end + 1, inside))
}

fn spoken(token: &str, names: &[(u64, String)]) -> Option<String> {
    let digits = |text: &str| text.parse::<u64>().ok();
    if let Some(role) = token.strip_prefix("@&") {
        return digits(role).map(|_| "@role".to_owned());
    }
    if let Some(user) = token.strip_prefix('@') {
        let id = digits(user.trim_start_matches('!'))?;
        let name = names.iter().find(|(known, _)| *known == id);
        return Some(name.map_or_else(|| "@someone".to_owned(), |(_, name)| format!("@{name}")));
    }
    if let Some(channel) = token.strip_prefix('#') {
        return digits(channel).map(|_| "#channel".to_owned());
    }
    if let Some(time) = token.strip_prefix("t:") {
        return digits(time.split(':').next()?).map(|_| "(time)".to_owned());
    }
    let emoji = token
        .strip_prefix("a:")
        .or_else(|| token.strip_prefix(':'))?;
    let (name, id) = emoji.split_once(':')?;
    digits(id).map(|_| format!(":{name}:"))
}

#[must_use]
pub fn readable(content: &str, names: &[(u64, String)]) -> String {
    let mut out = String::with_capacity(content.len());
    let mut rest = content;
    while let Some(next) = rest.chars().next() {
        if let Some(inside) = rest.strip_prefix("||")
            && let Some(first) = inside.chars().next().map(char::len_utf8)
            && let Some(end) = inside[first..].find("||").map(|end| end + first)
        {
            out.push_str(HIDDEN);
            rest = &inside[end + 2..];
            continue;
        }
        if next == '<'
            && let Some((len, inside)) = token(rest)
        {
            match spoken(inside, names) {
                Some(text) => out.push_str(&text),
                None => out.push_str(&rest[..len]),
            }
            rest = &rest[len..];
            continue;
        }
        out.push(next);
        rest = &rest[next.len_utf8()..];
    }
    out
}

#[must_use]
pub fn tip(author: &str, content: &str, files: usize, names: &[(u64, String)]) -> String {
    let content = readable(content, names);
    let content = content.trim();
    let text = match (content.is_empty(), files) {
        (true, 0) => "No text".to_owned(),
        (true, 1) => "1 file".to_owned(),
        (true, files) => format!("{files} files"),
        _ if content.chars().count() > TIP_MAX => {
            let mut short = content.chars().take(TIP_MAX - 1).collect::<String>();
            short.push('…');
            short
        }
        _ => content.to_owned(),
    };
    format!("{author}\n{text}")
}
