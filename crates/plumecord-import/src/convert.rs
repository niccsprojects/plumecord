use std::collections::BTreeMap;
use std::fmt;

use plumecord_manifest::Rule;
use serde::{Deserialize, Serialize};
use serde_json::Value;

const SHOWN_CHARS: usize = 40;
const WHOLE_MAX: usize = 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SettingKind {
    Switch,
    Number,
    Text,
    Select(Vec<String>),
    Multi(Vec<String>),
}

pub type Specs = BTreeMap<String, BTreeMap<String, SettingKind>>;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Chosen {
    Switch(bool),
    Number(f64),
    Text(String),
    List(Vec<String>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Skip {
    Declared(String),
    NoMatch(String),
    NoSetting,
    Secret,
}

impl fmt::Display for Skip {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoSetting => f.write_str("Plumecord has no such setting"),
            Self::Declared(reason) => f.write_str(reason),
            Self::NoMatch(value) => write!(f, "{value} has no match in Plumecord"),
            Self::Secret => f.write_str("Not copied, it looks like a password or key"),
        }
    }
}

pub fn loses_nothing(rule: Option<&Rule>, value: &Value) -> bool {
    match rule {
        Some(rule) if !rule.same.is_empty() => rule.same.contains(&plain(value)),
        _ => match value {
            Value::Null => true,
            Value::Bool(on) => !on,
            Value::String(text) => text.is_empty(),
            Value::Array(items) => items.is_empty(),
            Value::Object(entries) => entries.is_empty(),
            Value::Number(_) => false,
        },
    }
}

pub fn plain(value: &Value) -> String {
    value
        .as_str()
        .map_or_else(|| value.to_string(), str::to_owned)
}

pub fn convert(rule: &Rule, value: &Value, kind: Option<&SettingKind>) -> Result<Chosen, Skip> {
    if let Some(reason) = &rule.skip {
        return Err(Skip::Declared(reason.clone()));
    }
    if rule.to.is_none() || rule.same.contains(&plain(value)) {
        return Err(Skip::NoSetting);
    }
    let no_match = || Skip::NoMatch(shown(value));
    let converted = if rule.invert {
        Value::Bool(!value.as_bool().ok_or_else(no_match)?)
    } else if !rule.values.is_empty() {
        Value::String(rule.values.get(&plain(value)).ok_or_else(no_match)?.clone())
    } else if let Some(separator) = &rule.split {
        let text = value.as_str().ok_or_else(no_match)?;
        Value::Array(
            text.split(separator.as_str())
                .map(str::trim)
                .filter(|part| !part.is_empty())
                .map(|part| Value::String(part.to_owned()))
                .collect(),
        )
    } else if rule.lines {
        Value::String(match value {
            Value::Array(items) => colored(items).join("\n"),
            _ => patterns(value.as_str().ok_or_else(no_match)?).join("\n"),
        })
    } else if rule.bundle {
        Value::String(find_rules(value.as_array().ok_or_else(no_match)?).to_string())
    } else if rule.json {
        Value::String(kept_whole(value).ok_or_else(no_match)?)
    } else if rule.percent {
        (value.as_f64().ok_or_else(no_match)? * 100.0)
            .round()
            .into()
    } else {
        value.clone()
    };
    same(&converted, kind).ok_or_else(no_match)
}

fn kept_whole(value: &Value) -> Option<String> {
    match value {
        Value::Object(entries) if entries.is_empty() => Some(String::new()),
        Value::Array(items) if items.is_empty() => Some(String::new()),
        Value::Object(_) | Value::Array(_) => {
            Some(value.to_string()).filter(|text| text.len() <= WHOLE_MAX)
        }
        _ => None,
    }
}

fn find_rules(rules: &[Value]) -> Value {
    rules
        .iter()
        .filter(|rule| {
            rule.get("find")
                .and_then(Value::as_str)
                .is_some_and(|find| !find.is_empty())
        })
        .cloned()
        .map(|mut rule| {
            if let Some(fields) = rule.as_object_mut() {
                fields.remove("id");
            }
            rule
        })
        .collect()
}

#[must_use]
pub fn bundled(before: Option<&Chosen>, key: &str, rules: &str) -> Option<Chosen> {
    let rules: Value = serde_json::from_str(rules).ok()?;
    if rules.as_array()?.is_empty() {
        return None;
    }
    let mut bundle = match before {
        Some(Chosen::Text(text)) => serde_json::from_str(text).unwrap_or_default(),
        _ => serde_json::Map::new(),
    };
    bundle.insert(key.to_owned(), rules);
    Some(Chosen::Text(Value::Object(bundle).to_string()))
}

fn colored(items: &[Value]) -> Vec<String> {
    items
        .iter()
        .filter_map(|item| {
            let part = |name: &str| Some(item.get(name)?.as_str()?.trim());
            let pattern = part("pattern").filter(|pattern| !pattern.is_empty())?;
            Some(format!("{pattern} {}", part("color")?))
        })
        .collect()
}

fn patterns(text: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut start = 0;
    let mut at = 0;
    let last_set = text.rfind(']').unwrap_or_default();
    while let Some(c) = text[at..].chars().next() {
        let rest = &text[at..];
        let kept = match c {
            '[' if at < last_set => rest.find(']'),
            '{' => rest[1..]
                .find(|c: char| !c.is_ascii_digit() && c != ',')
                .map(|end| end + 1)
                .filter(|&end| rest[end..].starts_with('}') && quantifier(&rest[1..end])),
            _ => None,
        };
        if let Some(end) = kept {
            at += end + 1;
            continue;
        }
        if c == ',' {
            parts.push(&text[start..at]);
            start = at + 1;
        }
        at += c.len_utf8();
    }
    parts.push(&text[start..]);
    parts
        .into_iter()
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .collect()
}

fn quantifier(inner: &str) -> bool {
    let digits = |part: &str| part.bytes().all(|b| b.is_ascii_digit());
    match inner.split_once(',') {
        Some(("", max)) => !max.is_empty() && digits(max),
        Some((min, max)) => digits(min) && digits(max),
        None => !inner.is_empty() && digits(inner),
    }
}

pub fn same(value: &Value, kind: Option<&SettingKind>) -> Option<Chosen> {
    let list = || {
        value
            .as_array()?
            .iter()
            .map(|item| item.as_str().map(str::to_owned))
            .collect::<Option<Vec<_>>>()
    };
    match (kind, value) {
        (None | Some(SettingKind::Switch), Value::Bool(on)) => Some(Chosen::Switch(*on)),
        (None | Some(SettingKind::Number), Value::Number(number)) => {
            number.as_f64().map(Chosen::Number)
        }
        (None | Some(SettingKind::Text), Value::String(text)) => Some(Chosen::Text(text.clone())),
        (Some(SettingKind::Select(options)), Value::String(text)) => {
            options.contains(text).then(|| Chosen::Text(text.clone()))
        }
        (None, Value::Array(_)) => list().map(Chosen::List),
        (Some(SettingKind::Multi(options)), Value::Array(_)) => list()
            .filter(|items| items.iter().all(|item| options.contains(item)))
            .map(Chosen::List),
        _ => None,
    }
}

fn shown(value: &Value) -> String {
    if value.is_array() || value.is_object() {
        return "this value".to_owned();
    }
    let text = value.to_string();
    if text.chars().count() > SHOWN_CHARS {
        format!("{}...", text.chars().take(SHOWN_CHARS).collect::<String>())
    } else {
        text
    }
}
