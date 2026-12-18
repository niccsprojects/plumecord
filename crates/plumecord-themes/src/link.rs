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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    NotHttps,
    Local,
    Relative,
    Malformed,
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
pub fn host(url: &str) -> Option<String> {
    allowed(url).ok().map(|()| authority(url))
}

pub(crate) fn authority(url: &str) -> String {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let host = authority
        .rsplit_once(':')
        .map_or(authority, |(host, _)| host);
    host.to_ascii_lowercase()
}

pub(crate) fn github_page(url: &str) -> bool {
    let host = authority(url);
    let path = url
        .strip_prefix("https://")
        .and_then(|rest| rest.find(['/', '?', '#']).map(|at| &rest[at..]))
        .unwrap_or_default();
    matches!(host.trim_end_matches('.'), "github.com" | "www.github.com")
        && path
            .split(['?', '#'])
            .next()
            .unwrap_or_default()
            .split('/')
            .nth(3)
            == Some("blob")
}
