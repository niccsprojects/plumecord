use std::process::Command;

use crate::XtaskError;
use crate::sunbird::{io_err, root};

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
    let output = Command::new("git")
        .arg("-C")
        .arg(root())
        .args(["log", "--no-merges", "--format=%B%x00", range])
        .output()
        .map_err(io_err("git"))?;
    if !output.status.success() {
        return Err(XtaskError::Git {
            args: format!("log {range}"),
            output: String::from_utf8_lossy(&output.stderr).into_owned(),
        });
    }
    let log = String::from_utf8_lossy(&output.stdout);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_scoped_subject() {
        assert_eq!(check_message("feat(sdk): add toggles\n"), Ok(()));
    }

    #[test]
    fn accepts_unscoped_subject() {
        assert_eq!(check_message("ci: run on blacksmith runners"), Ok(()));
    }

    #[test]
    fn rejects_missing_type() {
        assert!(check_message("add toggles").is_err());
        assert!(check_message("(sdk): add toggles").is_err());
    }

    #[test]
    fn rejects_unknown_type() {
        assert!(check_message("feature(sdk): add toggles").is_err());
        assert!(check_message("Feat(sdk): add toggles").is_err());
    }

    #[test]
    fn rejects_bad_scope() {
        assert!(check_message("feat(SDK): add toggles").is_err());
        assert!(check_message("feat(): add toggles").is_err());
        assert!(check_message("feat(sdk add toggles").is_err());
    }

    #[test]
    fn rejects_uppercase_start() {
        assert!(check_message("feat(sdk): Add toggles").is_err());
    }

    #[test]
    fn rejects_trailing_period() {
        assert!(check_message("feat(sdk): add toggles.").is_err());
    }

    #[test]
    fn rejects_body() {
        assert!(check_message("feat(sdk): add toggles\n\nmore detail\n").is_err());
    }

    #[test]
    fn rejects_over_80_characters() {
        let fits = format!("feat(sdk): {}", "a".repeat(69));
        assert_eq!(fits.len(), 80);
        assert_eq!(check_message(&fits), Ok(()));
        assert!(check_message(&format!("{fits}a")).is_err());
    }
}
