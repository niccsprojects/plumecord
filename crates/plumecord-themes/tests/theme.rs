use plumecord_themes::theme::{FormatError, Theme, parse, write, write_shared};
use proptest::prelude::*;

fn read(text: &str) -> Theme {
    parse(text.as_bytes()).unwrap()
}

#[test]
fn deep_nesting_is_refused_without_parsing() {
    for text in [
        format!("plumecord-theme = 1\nx = {}", "[".repeat(10_000)),
        format!("plumecord-theme = 1\n{}", "[".repeat(10_000)),
        format!("plumecord-theme = 1\nx = {}", "{a = ".repeat(10_000)),
        format!("plumecord-theme = 1\n{} = 1", vec!["a"; 10_000].join(".")),
        format!("plumecord-theme = 1\n[{}]", vec!["a"; 10_000].join(".")),
        "plumecord-theme = 1\n[a.b.c.d]\ne.f.g.h.i = 1\n".to_owned(),
    ] {
        assert_eq!(parse(text.as_bytes()), Err(FormatError::TooDeep));
    }
    let fine = read(
        "plumecord-theme = 1\ndescription = \"[[[[[[[[[[{{{{{{{{{{\"\n[effects.accent-gradient]\nfrom = \"#fff\"\nto = \"#000\"\n",
    );
    assert!(fine.accent_gradient.is_some());
}

#[test]
fn unknown_keys_survive_a_round_trip() {
    let theme = read(
        "plumecord-theme = 1\nmood = \"calm\"\n[chat]\nglow = \"#fff\"\nbackground = \"#101010\"\n[future]\nx = 1\n[future.deep]\ny = [1, 2]\n[shape.corners]\ntail = 3\n[layout.header]\nshadow = true\n[tokens]\nnew-token = \"#123456\"\n",
    );
    assert_eq!(
        theme.unknown,
        [
            "chat.glow",
            "future",
            "layout.header.shadow",
            "mood",
            "shape.corners.tail",
            "tokens.new-token"
        ]
    );
    let written = write(&theme);
    assert!(
        written.contains("[chat]\nbackground = \"#101010\"\nglow = \"#fff\"\n"),
        "{written}"
    );
    let again = read(&written);
    assert_eq!(again, theme);
    assert_eq!(
        again.kept["future"]["deep"]["y"].as_array().unwrap().len(),
        2
    );
}

fn holds(bytes: &[u8]) {
    if let Ok(theme) = parse(bytes) {
        let written = write(&theme);
        let again = parse(written.as_bytes()).expect("written theme reads back");
        assert_eq!(write(&again), written);
        let shared = write_shared(&theme, Some(b"x"));
        parse(shared.as_bytes()).expect("shared theme reads back");
    }
}

proptest! {
    #[test]
    fn parser_never_panics(bytes in proptest::collection::vec(any::<u8>(), 0..4096)) {
        holds(&bytes);
    }
}
