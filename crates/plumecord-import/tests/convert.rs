use std::time::{Duration, Instant};

use plumecord_import::{SettingKind, convert};
use plumecord_manifest::Rule;
use serde_json::json;

fn to(key: &str) -> Rule {
    Rule {
        to: Some(key.to_owned()),
        ..Rule::default()
    }
}

#[test]
fn a_huge_list_of_open_brackets_is_read_in_one_go() {
    let rule = Rule {
        lines: true,
        ..to("blockedWords")
    };
    for open in ["[", "{", "[{1,", "{]"] {
        let words = open.repeat(1_000_000);
        let started = Instant::now();
        assert!(convert(&rule, &json!(words), Some(&SettingKind::Text)).is_ok());
        assert!(started.elapsed() < Duration::from_secs(5), "{open}");
    }
}
