#[path = "../../../modules/message-logger/src/diffs.rs"]
mod diffs;
#[path = "../../../modules/message-logger/src/markup.rs"]
#[expect(dead_code, reason = "only what the diffs need is used here")]
mod markup;

use diffs::{apart, merged, painted};

#[test]
fn an_edit_is_marked_word_by_word() {
    for (old, new, marked) in [
        (
            "see you at nine",
            "see you at ten",
            "see you at ~~nine~~ __ten__",
        ),
        ("teh cat", "the cat", "~~teh~~ __the__ cat"),
        (
            "I am here now",
            "I was there now",
            "I ~~am here~~ __was there__ now",
        ),
        ("lunch", "lunch today", "lunch __today__"),
        ("lunch today", "lunch", "lunch ~~today~~"),
        ("(foo)", "(bar)", "(~~foo~~ __bar__)"),
        (
            "one\ntwo\nthree",
            "one\n2\nthree",
            "one\n~~two~~ __2__\nthree",
        ),
    ] {
        assert_eq!(merged(old, new).as_deref(), Some(marked));
    }
}

#[test]
fn mentions_and_links_stay_whole() {
    assert_eq!(
        merged("ask <@5> about it", "ask <@6> about it").as_deref(),
        Some("ask ~~<@5>~~ __<@6>__ about it")
    );
    assert_eq!(
        merged("https://a.b/c_d.", "https://a.b/c_e.").as_deref(),
        Some("~~https://a.b/c_d~~ __https://a.b/c_e__.")
    );
    assert_eq!(
        merged("a_b *5", "a_b *6").as_deref(),
        Some("a\\_b \\*~~5~~ __6__")
    );
}

#[test]
fn both_sides_can_stand_alone() {
    let both = apart("I am here now", "I was there now");
    let (old, new) = ("I ~~am here~~ now", "I __was there__ now");
    assert_eq!(both, Some((old.to_owned(), new.to_owned())));
}

#[test]
fn text_with_formatting_is_left_alone() {
    for styled in [
        "**bold** move",
        "`code`",
        "> quote",
        "# title",
        "- point",
        "1. point",
        "an *old* one",
        "a [link](https://a.b)",
        "||secret||",
    ] {
        assert_eq!(merged(styled, "plain"), None, "{styled}");
        assert_eq!(merged("plain", styled), None, "{styled}");
    }
    for (old, new) in [("", "text"), ("text", " "), ("same", "same")] {
        assert_eq!(merged(old, new), None);
    }
}

#[test]
fn colors_leave_the_text_as_it_was() {
    let (old, new) = ("see a_b at 9 \u{1F600}", "see a_b at 10,\nor <@7>");
    let texts = |apart| {
        let parts = painted(old, new, apart).unwrap();
        parts.into_iter().map(|(text, _)| text).collect::<String>()
    };
    assert_eq!(texts(true), format!("{old}\n{new}"));
    let colored = painted("teh cat", "the cat", false).unwrap();
    let colors = colored.iter().filter_map(|(_, color)| *color);
    assert_eq!(colors.collect::<Vec<_>>(), [0x00F4_7068, 0x0085_E89D]);
}

#[test]
fn a_rewritten_wall_of_text_is_one_change() {
    let wall = |word: &str| {
        (0..400)
            .map(|at| format!("{word}{at}"))
            .collect::<Vec<_>>()
            .join(" ")
    };
    let marked = merged(&wall("a"), &wall("b")).unwrap();
    assert_eq!(marked.matches("~~").count(), 2);
    assert_eq!(marked.matches("__").count(), 2);
}
