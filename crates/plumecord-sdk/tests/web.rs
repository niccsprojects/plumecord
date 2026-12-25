use plumecord_sdk::{
    avatar, civil, default_avatar, is_discords, message_link, percent_decoded, quoted, tags,
    written_at,
};

tags! {
    enum Tag {
        First,
        Second,
        ..Row
    }
}

#[test]
fn tags_come_back_from_their_numbers() {
    assert_eq!(u32::from(Tag::Second), 1);
    for tag in [Tag::First, Tag::Second, Tag::Row(0), Tag::Row(7)] {
        assert_eq!(Tag::try_from(u32::from(tag)), Ok(tag));
    }
    assert_eq!(Tag::try_from(2), Err(2));
}

#[test]
fn only_whole_percent_codes_are_decoded() {
    assert_eq!(percent_decoded("a%20b%C3%A9").as_deref(), Some("a b\u{e9}"));
    for odd in ["%", "%2", "%+5", "%zz", "%ff"] {
        assert_eq!(percent_decoded(odd), None, "{odd}");
    }
}

#[test]
fn addresses_are_discords_own() {
    assert!(is_discords(
        "https://cdn.discordapp.com/attachments/1/2/a.txt?ex=1"
    ));
    assert!(is_discords("https://media.discordapp.net/a.png"));
    for other in [
        "http://cdn.discordapp.com/a.zip",
        "https://cdn.discordapp.com.example.com/a.zip",
        "https://cdn.discordapp.com@example.com/a.zip",
        "https://example.com/https://cdn.discordapp.com/a.zip",
        "",
    ] {
        assert!(!is_discords(other), "{other}");
    }
    assert_eq!(
        default_avatar(7 << 22),
        "https://cdn.discordapp.com/embed/avatars/1.png"
    );
    assert_eq!(avatar(7 << 22, None, 64), default_avatar(7 << 22));
    assert_eq!(
        avatar(5, Some("ab"), 64),
        "https://cdn.discordapp.com/avatars/5/ab.webp?size=64"
    );
    assert_eq!(
        message_link(None, 2, 3),
        "https://discord.com/channels/@me/2/3"
    );
    assert_eq!(
        message_link(Some(1), 2, 3),
        "https://discord.com/channels/1/2/3"
    );
}

#[test]
fn days_become_dates() {
    assert_eq!(civil(0), (1970, 1, 1));
    assert_eq!(written_at(175_928_847_299_117_063), 1_462_015_105_796);
    assert_eq!(civil(-1), (1969, 12, 31));
    assert_eq!(civil(19_782), (2024, 2, 29));
    assert_eq!(civil(20_088), (2024, 12, 31));
}

#[test]
fn text_is_quoted_for_json() {
    assert_eq!(quoted("a\"\\\n\u{1}"), r#""a\"\\\n\u0001""#);
}
