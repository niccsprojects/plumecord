const HIDDEN: &str = "(spoiler)";

const PAIRS: [&str; 7] = ["```", "**", "__", "~~", "`", "*", "_"];
const LINE_STARTS: [&str; 6] = [">>> ", "> ", "### ", "## ", "# ", "-# "];

fn without(text: &str, mark: &str) -> String {
    let in_words = !mark.starts_with('_');
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(open) = rest.find(mark) {
        let (before, inside) = (&rest[..open], &rest[open + mark.len()..]);
        let opens = !inside.starts_with(char::is_whitespace)
            && (in_words || !before.ends_with(char::is_alphanumeric));
        let close = inside
            .match_indices(mark)
            .map(|(at, _)| at)
            .filter(|_| opens)
            .find(|&at| {
                at > 0
                    && !inside[..at].ends_with(char::is_whitespace)
                    && (in_words || !inside[at + mark.len()..].starts_with(char::is_alphanumeric))
            });
        out.push_str(before);
        if let Some(close) = close {
            out.push_str(&inside[..close]);
            rest = &inside[close + mark.len()..];
        } else {
            out.push_str(mark);
            rest = inside;
        }
    }
    out.push_str(rest);
    out
}

#[must_use]
pub fn unmarked(content: &str) -> String {
    let lines = content
        .lines()
        .map(|line| {
            LINE_STARTS
                .iter()
                .find_map(|start| line.strip_prefix(start))
                .unwrap_or(line)
        })
        .collect::<Vec<_>>()
        .join("\n");
    PAIRS.iter().fold(lines, |text, mark| without(&text, mark))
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
