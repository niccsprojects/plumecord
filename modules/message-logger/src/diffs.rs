use crate::markup::{styled, token_len};

const MOST_CELLS: usize = 60_000;
const REMOVED: u32 = 0x00F4_7068;
const ADDED: u32 = 0x0085_E89D;
const GAP: [Token<'static>; 1] = [Token {
    text: " ",
    shape: Shape::Space,
}];

pub type Painted = Vec<(String, Option<u32>)>;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Same,
    Removed,
    Added,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Shape {
    Word,
    Space,
    Mark,
    Whole,
}

#[derive(Clone, Copy)]
struct Token<'a> {
    text: &'a str,
    shape: Shape,
}

impl Token<'_> {
    fn weight(self) -> usize {
        match self.shape {
            Shape::Space | Shape::Mark => 1,
            Shape::Word | Shape::Whole => self.text.len().saturating_mul(4).max(16),
        }
    }

    fn write(self, out: &mut String) {
        for c in self.text.chars() {
            if self.shape != Shape::Whole && "*_~|".contains(c) {
                out.push('\\');
            }
            out.push(c);
        }
    }
}

struct Group<'a> {
    same: bool,
    gone: Vec<Token<'a>>,
    came: Vec<Token<'a>>,
}

fn run(text: &str, keep: impl Fn(char) -> bool) -> usize {
    text.find(|c: char| !keep(c)).unwrap_or(text.len())
}

const fn joins(c: char) -> bool {
    matches!(c, '_' | '\'' | '\u{2019}' | '\u{300}'..='\u{36F}')
}

fn address(text: &str) -> Option<usize> {
    let scheme = ["https://", "http://"]
        .into_iter()
        .find(|scheme| text.starts_with(scheme))?;
    let end = run(text, |c| !c.is_whitespace() && !matches!(c, '<' | '>'));
    let mut link = text[..end].trim_end_matches(|c: char| ".,!?;:'\"".contains(c));
    if !link.contains('(') {
        link = link.trim_end_matches(')');
    }
    (link.len() > scheme.len()).then_some(link.len())
}

fn first(text: &str) -> Option<(usize, Shape)> {
    let c = text.chars().next()?;
    if let Some(len) = token_len(text).or_else(|| address(text)) {
        return Some((len, Shape::Whole));
    }
    Some(if c.is_alphanumeric() || c == '_' {
        (run(text, |c| c.is_alphanumeric() || joins(c)), Shape::Word)
    } else if c == '\n' {
        (1, Shape::Space)
    } else if c.is_whitespace() {
        (run(text, |c| c.is_whitespace() && c != '\n'), Shape::Space)
    } else if c.is_ascii() {
        (1, Shape::Mark)
    } else {
        let picture = |c: char| !c.is_ascii() && !c.is_whitespace() && !c.is_alphanumeric();
        (run(text, picture), Shape::Whole)
    })
}

fn tokens(text: &str) -> Vec<Token<'_>> {
    let mut rest = text;
    std::iter::from_fn(|| {
        let (len, shape) = first(rest)?;
        let (text, after) = rest.split_at(len);
        rest = after;
        Some(Token { text, shape })
    })
    .collect()
}

fn alike((a, b): &(&Token<'_>, &Token<'_>)) -> bool {
    a.text == b.text
}

fn steps<'a>(old: &[Token<'a>], new: &[Token<'a>]) -> Vec<(Kind, Token<'a>)> {
    let head = old.iter().zip(new).take_while(alike).count();
    let (start, old) = old.split_at(head);
    let new = &new[head..];
    let tail = old
        .iter()
        .rev()
        .zip(new.iter().rev())
        .take_while(alike)
        .count();
    let (gone, end) = old.split_at(old.len() - tail);
    let came = &new[..new.len() - tail];
    let same = |token: &Token<'a>| (Kind::Same, *token);
    let mut steps = start.iter().map(same).collect::<Vec<_>>();
    between(gone, came, &mut steps);
    steps.extend(end.iter().map(same));
    steps
}

fn between<'a>(gone: &[Token<'a>], came: &[Token<'a>], steps: &mut Vec<(Kind, Token<'a>)>) {
    let (mut i, mut j) = (0, 0);
    if gone.len().saturating_mul(came.len()) <= MOST_CELLS {
        let wide = came.len() + 1;
        let mut best = vec![0_usize; (gone.len() + 1) * wide];
        for (row, old) in gone.iter().enumerate().rev() {
            for (column, new) in came.iter().enumerate().rev() {
                let below = (row + 1) * wide + column;
                best[row * wide + column] = if old.text == new.text {
                    best[below + 1] + old.weight()
                } else {
                    best[below].max(best[row * wide + column + 1])
                };
            }
        }
        while i < gone.len() && j < came.len() {
            if gone[i].text == came[j].text {
                steps.push((Kind::Same, gone[i]));
                i += 1;
                j += 1;
            } else if best[(i + 1) * wide + j] >= best[i * wide + j + 1] {
                steps.push((Kind::Removed, gone[i]));
                i += 1;
            } else {
                steps.push((Kind::Added, came[j]));
                j += 1;
            }
        }
    }
    steps.extend(gone[i..].iter().map(|token| (Kind::Removed, *token)));
    steps.extend(came[j..].iter().map(|token| (Kind::Added, *token)));
}

fn blank(tokens: &[Token<'_>]) -> bool {
    tokens.iter().all(|token| token.shape == Shape::Space)
}

fn grouped(steps: Vec<(Kind, Token<'_>)>) -> Vec<Group<'_>> {
    let mut groups: Vec<Group<'_>> = Vec::new();
    for (kind, token) in steps {
        let same = kind == Kind::Same;
        if groups.last().is_none_or(|group| group.same != same) {
            groups.push(Group {
                same,
                gone: Vec::new(),
                came: Vec::new(),
            });
        }
        if let Some(group) = groups.last_mut() {
            if kind != Kind::Added {
                group.gone.push(token);
            }
            if kind != Kind::Removed {
                group.came.push(token);
            }
        }
    }
    let mut joined: Vec<Group<'_>> = Vec::new();
    let mut groups = groups.into_iter().peekable();
    while let Some(group) = groups.next() {
        let bridge = group.same
            && groups.peek().is_some()
            && blank(&group.gone)
            && group.gone.iter().all(|token| token.text != "\n");
        match joined.last_mut() {
            Some(last) if !last.same && (bridge || !group.same) => {
                last.gone.extend(group.gone);
                last.came.extend(group.came);
            }
            _ => joined.push(group),
        }
    }
    joined
}

fn compared<'a>(old: &'a str, new: &'a str) -> Option<Vec<Group<'a>>> {
    let shows = !old.trim().is_empty() && !new.trim().is_empty() && old != new;
    (shows && !styled(old) && !styled(new)).then(|| grouped(steps(&tokens(old), &tokens(new))))
}

fn laid<'a>(groups: &'a [Group<'a>], gone: bool, came: bool) -> Vec<(Kind, &'a [Token<'a>])> {
    let space = |token: Option<&Token<'_>>| token.is_some_and(|it| it.shape == Shape::Space);
    let mut laid: Vec<(Kind, &[Token<'_>])> = Vec::new();
    for group in groups {
        if group.same {
            laid.push((Kind::Same, &group.gone));
            continue;
        }
        let removed = gone && !(came && blank(&group.gone));
        let added = came && !group.came.is_empty();
        if removed {
            laid.push((Kind::Removed, &group.gone));
        }
        if removed && added && !space(group.gone.last()) && !space(group.came.first()) {
            laid.push((Kind::Same, &GAP));
        }
        if added {
            laid.push((Kind::Added, &group.came));
        }
    }
    laid
}

fn marked(parts: &[(Kind, &[Token<'_>])]) -> String {
    let mut out = String::new();
    for (kind, tokens) in parts {
        let mut text = String::new();
        for token in *tokens {
            token.write(&mut text);
        }
        let mark = match kind {
            Kind::Same => "",
            Kind::Removed => "~~",
            Kind::Added => "__",
        };
        for (index, line) in text.split('\n').enumerate() {
            if index > 0 {
                out.push('\n');
            }
            let inner = line.trim();
            let mark = if inner.is_empty() { "" } else { mark };
            let start = line.len() - line.trim_start().len();
            let (before, rest) = line.split_at(start);
            let after = &rest[inner.len()..];
            for part in [before, mark, inner, mark, after] {
                out.push_str(part);
            }
        }
    }
    out
}

pub fn merged(old: &str, new: &str) -> Option<String> {
    Some(marked(&laid(&compared(old, new)?, true, true)))
}

pub fn apart(old: &str, new: &str) -> Option<(String, String)> {
    let groups = compared(old, new)?;
    Some((
        marked(&laid(&groups, true, false)),
        marked(&laid(&groups, false, true)),
    ))
}

pub fn painted(old: &str, new: &str, apart: bool) -> Option<Painted> {
    let groups = compared(old, new)?;
    let sides: &[(bool, bool)] = if apart {
        &[(true, false), (false, true)]
    } else {
        &[(true, true)]
    };
    let mut painted = Painted::new();
    for &(gone, came) in sides {
        if !painted.is_empty() {
            painted.push(("\n".to_owned(), None));
        }
        painted.extend(laid(&groups, gone, came).into_iter().map(|(kind, tokens)| {
            let color = match kind {
                Kind::Same => None,
                Kind::Removed => Some(REMOVED),
                Kind::Added => Some(ADDED),
            };
            (tokens.iter().map(|token| token.text).collect(), color)
        }));
    }
    Some(painted)
}
