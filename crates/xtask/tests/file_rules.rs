#[path = "../../../modules/message-actions/src/files.rs"]
mod files;

use files::{Contact, NOT_TEXT, TEXT_CAP, TOO_LARGE, contact_list, is_discords, is_text, text_of};

#[test]
fn text_files_are_known_by_type_or_name() {
    for (name, kind) in [
        ("notes.txt", None),
        ("MAIN.RS", Some("application/octet-stream")),
        ("page", Some("text/html; charset=utf-8")),
        ("data", Some("application/json")),
    ] {
        assert!(is_text(name, kind), "{name}");
    }
    for (name, kind) in [
        ("a.png", Some("image/png")),
        ("txt", None),
        ("a.txt.exe", None),
        ("a.zip", Some("application/zip")),
    ] {
        assert!(!is_text(name, kind), "{name}");
    }
}

#[test]
fn only_whole_text_is_copied() {
    let text = |bytes: &[u8]| text_of(bytes.to_vec());
    assert_eq!(text("a\r\nü".as_bytes()), Ok("a\r\nü".to_owned()));
    assert_eq!(text(b"\xef\xbb\xbfa"), Ok("a".to_owned()));
    assert_eq!(text(b"\xff\xfea\0"), Err(NOT_TEXT));
    assert_eq!(text(b"MZ\0\0"), Err(NOT_TEXT));
    assert_eq!(
        text_of(vec![b'a'; TEXT_CAP]).map(|text| text.len()),
        Ok(TEXT_CAP)
    );
    assert_eq!(text_of(vec![b'a'; TEXT_CAP + 1]), Err(TOO_LARGE));
}

#[test]
fn contacts_are_grouped_as_equicord_groups_them() {
    let contact = |kind, username: &str, tag: Option<&str>| Contact {
        kind,
        username: username.to_owned(),
        discriminator: tag.map(str::to_owned),
    };
    let list = contact_list(&[
        contact(1, "one", Some("0")),
        contact(2, "two", None),
        contact(3, "three", Some("1234")),
        contact(4, "a\"b\\c\n", None),
        contact(1, "five", None),
        contact(9, "other", None),
    ]);
    assert_eq!(
        list,
        r#"{"friendsAdded":["one","five"],"blockedUsers":["two"],"incomingFriendRequests":["three#1234"],"outgoingFriendRequests":["a\"b\\c "]}"#
    );
}
