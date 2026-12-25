use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use plumecord_import::{Chosen, SettingKind, Skip, convert};
use plumecord_manifest::Rule;
use serde_json::json;

fn to(key: &str) -> Rule {
    Rule {
        to: Some(key.to_owned()),
        ..Rule::default()
    }
}

fn options(items: &[&str]) -> Vec<String> {
    items.iter().map(|item| (*item).to_owned()).collect()
}

fn table() -> Rule {
    Rule {
        values: BTreeMap::from([
            ("0".to_owned(), "random".to_owned()),
            ("1".to_owned(), "consistent".to_owned()),
        ]),
        ..to("method")
    }
}

#[test]
fn same_carries_matching_shapes() {
    let rule = to("key");
    assert_eq!(convert(&rule, &json!(true), None), Ok(Chosen::Switch(true)));
    assert_eq!(convert(&rule, &json!(2.5), None), Ok(Chosen::Number(2.5)));
    assert_eq!(
        convert(&rule, &json!("hi"), Some(&SettingKind::Text)),
        Ok(Chosen::Text("hi".to_owned()))
    );
    assert_eq!(
        convert(&rule, &json!(["a", "b"]), None),
        Ok(Chosen::List(options(&["a", "b"])))
    );
    assert_eq!(
        convert(
            &rule,
            &json!(["a"]),
            Some(&SettingKind::Multi(options(&["a", "b"])))
        ),
        Ok(Chosen::List(options(&["a"])))
    );
    assert_eq!(
        convert(
            &rule,
            &json!(["c"]),
            Some(&SettingKind::Multi(options(&["a"])))
        ),
        Err(Skip::NoMatch("this value".to_owned()))
    );
}

#[test]
fn number_fills_a_number_setting_from_an_integer() {
    assert_eq!(
        convert(&to("size"), &json!(16), Some(&SettingKind::Number)),
        Ok(Chosen::Number(16.0))
    );
}

#[test]
fn values_table_maps_an_enum() {
    let kind = SettingKind::Select(options(&["random", "consistent"]));
    assert_eq!(
        convert(&table(), &json!(1), Some(&kind)),
        Ok(Chosen::Text("consistent".to_owned()))
    );
    let named = Rule {
        values: BTreeMap::from([("dark".to_owned(), "night".to_owned())]),
        ..to("theme")
    };
    assert_eq!(
        convert(&named, &json!("dark"), None),
        Ok(Chosen::Text("night".to_owned()))
    );
}

#[test]
fn value_outside_the_table_is_reported_with_its_text() {
    let skip = convert(&table(), &json!(2), None).unwrap_err();
    assert_eq!(skip, Skip::NoMatch("2".to_owned()));
    assert_eq!(skip.to_string(), "2 has no match in Plumecord");
}

#[test]
fn select_value_must_be_an_option() {
    let kind = SettingKind::Select(options(&["light", "dark"]));
    assert_eq!(
        convert(&to("theme"), &json!("Dark"), Some(&kind))
            .unwrap_err()
            .to_string(),
        "\"Dark\" has no match in Plumecord"
    );
}

#[test]
fn invert_flips_a_switch() {
    let rule = Rule {
        invert: true,
        ..to("show")
    };
    assert_eq!(
        convert(&rule, &json!(true), Some(&SettingKind::Switch)),
        Ok(Chosen::Switch(false))
    );
    assert_eq!(
        convert(&rule, &json!(1), None),
        Err(Skip::NoMatch("1".to_owned()))
    );
}

#[test]
fn split_makes_a_list() {
    let rule = Rule {
        split: Some(",".to_owned()),
        ..to("ids")
    };
    assert_eq!(
        convert(&rule, &json!(" 1, 2 ,,3 "), None),
        Ok(Chosen::List(options(&["1", "2", "3"])))
    );
}

#[test]
fn lines_put_each_comma_entry_on_its_own_line() {
    let rule = Rule {
        lines: true,
        ..to("blockedWords")
    };
    assert_eq!(
        convert(
            &rule,
            &json!(" spam, scam ,,eggs "),
            Some(&SettingKind::Text)
        ),
        Ok(Chosen::Text("spam\nscam\neggs".to_owned()))
    );
    assert_eq!(
        convert(
            &rule,
            &json!(r"fre+e\s*nitro,[a,b]{2,4}x,\d{,3},{{1,2}y,ba{d,z"),
            Some(&SettingKind::Text)
        ),
        Ok(Chosen::Text(
            "fre+e\\s*nitro\n[a,b]{2,4}x\n\\d{,3}\n{{1,2}y\nba{d\nz".to_owned()
        ))
    );
    assert_eq!(
        convert(&rule, &json!(true), None),
        Err(Skip::NoMatch("true".to_owned()))
    );
}

#[test]
fn json_hands_a_whole_list_over_as_text() {
    let rule = Rule {
        json: true,
        ..to("tagsList")
    };
    let kind = Some(&SettingKind::Text);
    let tags = json!({ "greet": { "name": "greet", "message": "Hi {{user}}" } });
    assert_eq!(
        convert(&rule, &tags, kind),
        Ok(Chosen::Text(tags.to_string()))
    );
    assert_eq!(
        convert(&rule, &json!({}), kind),
        Ok(Chosen::Text(String::new()))
    );
    assert_eq!(
        convert(&rule, &json!("greet"), kind),
        Err(Skip::NoMatch("\"greet\"".to_owned()))
    );
    let huge = json!(["x".repeat(2 * 1024 * 1024)]);
    assert_eq!(
        convert(&rule, &huge, kind),
        Err(Skip::NoMatch("this value".to_owned()))
    );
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

#[test]
fn wrong_shape_is_reported_not_guessed() {
    assert_eq!(
        convert(&to("on"), &json!("true"), Some(&SettingKind::Switch)),
        Err(Skip::NoMatch("\"true\"".to_owned()))
    );
    assert_eq!(
        convert(&to("size"), &json!({ "a": 1 }), Some(&SettingKind::Number))
            .unwrap_err()
            .to_string(),
        "this value has no match in Plumecord"
    );
    assert_eq!(
        convert(&to("on"), &json!(null), None),
        Err(Skip::NoMatch("null".to_owned()))
    );
    let skipped = Rule {
        skip: Some("Phoenix has no such panel".to_owned()),
        ..Rule::default()
    };
    assert_eq!(
        convert(&skipped, &json!(true), None)
            .unwrap_err()
            .to_string(),
        "Phoenix has no such panel"
    );
}

#[test]
fn long_value_is_cut_in_the_report() {
    let long = "x".repeat(60);
    let shown = convert(&to("on"), &json!(long), Some(&SettingKind::Switch))
        .unwrap_err()
        .to_string();
    assert_eq!(
        shown,
        format!("\"{}... has no match in Plumecord", "x".repeat(39))
    );
}
