use crate::XtaskError;
use crate::sunbird::{git, root};

const TYPES: [&str; 10] = [
    "feat", "fix", "docs", "chore", "ci", "perf", "refactor", "test", "build", "revert",
];

pub fn check_message(message: &str) -> Result<(), String> {
    let message = message.trim_end();
    if message.contains('\n') {
        return Err("has a body".to_owned());
    }
    if message.chars().count() > 80 {
        return Err("is longer than 80 characters".to_owned());
    }
    let (head, text) = message
        .split_once(": ")
        .ok_or("is not shaped type(scope): text")?;
    let kind = match head.split_once('(') {
        Some((kind, scope)) => {
            let scope = scope.strip_suffix(')').ok_or("has an unclosed scope")?;
            let valid = !scope.is_empty()
                && scope
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
            if !valid {
                return Err(format!("has an invalid scope {scope:?}"));
            }
            kind
        }
        None => head,
    };
    if !TYPES.contains(&kind) {
        return Err(format!("has an unknown type {kind:?}"));
    }
    if !text.starts_with(|c: char| c.is_lowercase()) {
        return Err("text does not start lowercase".to_owned());
    }
    if text.ends_with('.') {
        return Err("ends with a period".to_owned());
    }
    Ok(())
}

pub fn run(range: &str) -> Result<(), XtaskError> {
    let log = git(&root(), &["log", "--no-merges", "--format=%B%x00", range])?;
    let mut failures = 0;
    for message in log.split('\0').map(str::trim).filter(|m| !m.is_empty()) {
        if let Err(reason) = check_message(message) {
            failures += 1;
            println!("{}: {reason}", message.lines().next().unwrap_or_default());
        }
    }
    if failures == 0 {
        Ok(())
    } else {
        Err(XtaskError::Commits(failures))
    }
}
