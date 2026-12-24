#[path = "../../../modules/composer-commands/src/tags.rs"]
mod tags;

use tags::{
    Argument, EPHEMERAL, LONGEST_NAME, MANAGE, MOST_ARGUMENTS, SavedTag, arguments, can_run, clean,
    fill, join, listed, notice, put,
};

fn tag(name: &str, message: &str) -> SavedTag {
    SavedTag {
        name: name.to_owned(),
        message: message.to_owned(),
    }
}

fn argument(name: &str, default: Option<&str>) -> Argument {
    Argument {
        name: name.to_owned(),
        default: default.map(str::to_owned),
    }
}

fn given(name: &str, value: &str) -> Vec<(String, String)> {
    vec![(name.to_owned(), value.to_owned())]
}

fn stops(name: &str, message: &str) -> bool {
    notice(&[], None, name, message).is_some_and(|notice| notice.stops)
}

#[test]
fn arguments_are_read_as_vencord_reads_them() {
    assert_eq!(
        arguments("Hello {{user}}! I am feeling {{ mood = great }}. {{user}}"),
        [argument("user", None), argument("mood", Some("great"))]
    );
    assert_eq!(arguments("{{a=b=c}}"), [argument("a", Some("b"))]);
    assert_eq!(arguments("{{a=}}"), [argument("a", Some(""))]);
    for message in ["{{}}", "{{=x}}", "{{open {one}"] {
        assert_eq!(arguments(message), [], "{message}");
    }
    assert_eq!(arguments("{{two\nlines}} {{ok}}"), [argument("ok", None)]);
}

#[test]
fn upper_case_names_find_their_value() {
    assert_eq!(arguments("{{User}} {{user}}"), [argument("user", None)]);
    assert_eq!(fill("Hi {{User}}", &given("user", "Ada")), "Hi Ada");
    assert_eq!(arguments("{{First Name}}"), [argument("first-name", None)]);
    assert_eq!(fill("{{First Name}}", &given("first-name", "Ada")), "Ada");
}

#[test]
fn a_value_beats_the_default_and_the_default_the_raw_text() {
    let message = "{{mood = great}} {{user}}";
    assert_eq!(fill(message, &[]), "great {{user}}");
    assert_eq!(fill(message, &given("mood", "tired")), "tired {{user}}");
    assert_eq!(fill("{{=x}}", &[]), "x");
    assert_eq!(fill("{{{a}}}", &given("{a", "b")), "b}");
    assert_eq!(fill("a\\nb", &[]), "a\nb");
    assert_eq!(fill("grüße {{wer = ä}} ✓", &[]), "grüße ä ✓");
}

#[test]
fn a_value_is_not_read_for_arguments_again() {
    let values = [
        ("a".to_owned(), "{{b}}".to_owned()),
        ("b".to_owned(), "secret".to_owned()),
    ];
    assert_eq!(fill("{{a}}", &values), "{{b}}");
}

#[test]
fn names_become_what_discord_takes() {
    assert_eq!(clean(" /Good  Morning "), "good-morning");
    assert_eq!(clean("  "), "");
}

#[test]
fn a_notice_says_what_can_not_be_saved() {
    assert!(stops("greet", "{{Ephemeral}}"), "{EPHEMERAL}");
    assert!(stops(MANAGE, "hi"));
    assert!(stops("Shrug", "hi"));
    assert!(stops(&"a".repeat(LONGEST_NAME + 1), "hi"));
    let many = |count: usize| {
        (0..count)
            .map(|index| format!("{{{{a{index}}}}}"))
            .collect::<Vec<_>>()
            .concat()
    };
    assert!(!stops("greet", &many(MOST_ARGUMENTS)));
    assert!(stops("greet", &many(MOST_ARGUMENTS + 1)));

    let tags = [tag("greet", "hi")];
    let overwrites = notice(&tags, None, "Greet", "yo").expect("the name is there already");
    assert!(!overwrites.stops);
    assert_eq!(notice(&tags, Some("greet"), "greet", "yo"), None);
    assert!(notice(&tags, Some("bye"), "greet", "yo").is_some());
    assert!(!can_run(&tag("greet", "")));
}

#[test]
fn saving_keeps_the_order_and_a_new_name_replaces_the_old() {
    let mut tags = vec![tag("a", "1"), tag("b", "2"), tag("c", "3")];
    put(&mut tags, Some("b"), tag("b", "4"));
    assert_eq!(tags, [tag("a", "1"), tag("b", "4"), tag("c", "3")]);
    put(&mut tags, Some("a"), tag("c", "5"));
    assert_eq!(tags, [tag("b", "4"), tag("c", "5")]);
    put(&mut tags, None, tag("d", "6"));
    assert_eq!(tags.len(), 3);
}

#[test]
fn brought_tags_never_replace_your_own() {
    let mut tags = vec![tag("greet", "mine")];
    let brought = vec![
        tag("greet", "theirs"),
        tag("Good Morning", "hi"),
        tag("shrug", "no"),
        tag("empty", ""),
    ];
    assert_eq!(join(&mut tags, brought), 2);
    assert_eq!(tags, [tag("greet", "mine"), tag("good-morning", "hi")]);
}

#[test]
fn the_list_shows_the_start_of_each_text() {
    assert!(listed(&[], "`").contains("/tags create"));
    let long = "ä".repeat(80);
    let list = listed(&[tag("a", "one\\ntwo\nthree"), tag("b", &long)], "`");
    let lines = list.lines().collect::<Vec<_>>();
    assert_eq!(lines[0], "`a`: one two three");
    assert_eq!(lines[1], format!("`b`: {}...", "ä".repeat(72)));
}
