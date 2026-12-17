pub const MAX_NESTING: usize = 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Statement<'a> {
    pub head: &'a str,
    pub body: Option<&'a str>,
    pub at: usize,
}

pub(crate) struct Span<'a> {
    pub statement: Statement<'a>,
    pub end: usize,
    pub closed: bool,
}

#[must_use]
pub fn statements(css: &str) -> Vec<Statement<'_>> {
    spans(css).into_iter().map(|span| span.statement).collect()
}

#[must_use]
pub fn declarations(body: &str) -> Vec<(&str, &str)> {
    spans(body)
        .into_iter()
        .filter(|span| span.statement.body.is_none())
        .filter_map(|span| {
            let (name, value) = span.statement.head.split_once(':')?;
            let name = name.trim();
            (!name.is_empty()).then(|| (name, without_important(value.trim())))
        })
        .collect()
}

fn without_important(value: &str) -> &str {
    match value.rfind('!') {
        Some(bang) if value[bang + 1..].trim().eq_ignore_ascii_case("important") => {
            value[..bang].trim_end()
        }
        _ => value,
    }
}

pub(crate) fn spans(css: &str) -> Vec<Span<'_>> {
    let bytes = css.as_bytes();
    let mut found = Vec::new();
    let mut pos = 0;
    loop {
        pos = skip_gap(bytes, pos);
        if pos >= bytes.len() {
            return found;
        }
        let at = pos;
        while pos < bytes.len() && bytes[pos] != b';' && bytes[pos] != b'{' {
            pos = skip_one(bytes, pos);
        }
        let head = css[at..pos.min(bytes.len())].trim_end();
        if pos >= bytes.len() {
            found.push(Span {
                statement: Statement {
                    head,
                    body: None,
                    at,
                },
                end: bytes.len(),
                closed: false,
            });
            return found;
        }
        if bytes[pos] == b';' {
            pos += 1;
            found.push(Span {
                statement: Statement {
                    head,
                    body: None,
                    at,
                },
                end: pos,
                closed: true,
            });
            continue;
        }
        let open = pos;
        let Some((close, deepest)) = block_end(bytes, open) else {
            return found;
        };
        pos = close + 1;
        if deepest <= MAX_NESTING {
            found.push(Span {
                statement: Statement {
                    head,
                    body: Some(&css[open + 1..close]),
                    at,
                },
                end: pos,
                closed: true,
            });
        }
    }
}

fn block_end(bytes: &[u8], open: usize) -> Option<(usize, usize)> {
    let mut depth = 0;
    let mut deepest = 0;
    let mut pos = open;
    while pos < bytes.len() {
        match bytes[pos] {
            b'{' => {
                depth += 1;
                deepest = deepest.max(depth);
                pos += 1;
            }
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    return Some((pos, deepest));
                }
                pos += 1;
            }
            _ => pos = skip_one(bytes, pos),
        }
    }
    None
}

fn skip_gap(bytes: &[u8], mut pos: usize) -> usize {
    while pos < bytes.len() {
        if bytes[pos].is_ascii_whitespace() || bytes[pos] == b';' {
            pos += 1;
        } else if bytes[pos..].starts_with(b"/*") {
            pos = skip_one(bytes, pos);
        } else {
            break;
        }
    }
    pos
}

fn skip_one(bytes: &[u8], pos: usize) -> usize {
    let len = bytes.len();
    match bytes[pos] {
        b'/' if bytes.get(pos + 1) == Some(&b'*') => bytes[pos + 2..]
            .windows(2)
            .position(|pair| pair == b"*/")
            .map_or(len, |found| pos + 2 + found + 2),
        quote @ (b'"' | b'\'') => {
            let mut at = pos + 1;
            while at < len {
                match bytes[at] {
                    b'\\' => at += 2,
                    b'\n' => return at,
                    byte if byte == quote => return at + 1,
                    _ => at += 1,
                }
            }
            len
        }
        b'\\' => (pos + 2).min(len),
        b'u' | b'U' if is_url(bytes, pos) => {
            let mut at = pos + 4;
            while at < len && bytes[at].is_ascii_whitespace() {
                at += 1;
            }
            if matches!(bytes.get(at), Some(b'"' | b'\'')) {
                return at;
            }
            while at < len {
                match bytes[at] {
                    b'\\' => at += 2,
                    b')' => return at + 1,
                    _ => at += 1,
                }
            }
            len
        }
        _ => pos + 1,
    }
}

fn is_url(bytes: &[u8], pos: usize) -> bool {
    let named = bytes
        .get(pos..pos + 4)
        .is_some_and(|word| word.eq_ignore_ascii_case(b"url("));
    let joined = pos
        .checked_sub(1)
        .is_some_and(|before| is_ident(bytes[before]));
    named && !joined
}

const fn is_ident(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_' || byte >= 0x80
}
