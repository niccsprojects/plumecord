#[path = "../../../modules/composer-commands/src/tags.rs"]
#[expect(dead_code, reason = "the module's scenarios use the rest")]
mod tags;

use tags::{SavedTag, join};

fn tag(name: &str, message: &str) -> SavedTag {
    SavedTag {
        name: name.to_owned(),
        message: message.to_owned(),
    }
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
