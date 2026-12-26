#[path = "../../../modules/message-actions/src/actions.rs"]
#[expect(dead_code, reason = "the module's scenarios press these rows")]
mod actions;
#[path = "../../../modules/privacy-shield/src/blocklog.rs"]
#[expect(dead_code, reason = "the module's scenarios read the log")]
mod blocklog;
#[path = "../../../modules/links-embeds/src/links.rs"]
#[expect(dead_code, reason = "the module's scenarios use the rest")]
mod links;
#[path = "../../../modules/message-actions/src/local.rs"]
#[expect(dead_code, reason = "the module's scenarios compare the pages")]
mod local;
#[path = "../../../modules/message-logger/src/markup.rs"]
#[expect(dead_code, reason = "the module's scenarios show the rest")]
mod logger_markup;
#[path = "../../../modules/message-logger/src/rules.rs"]
#[expect(dead_code, reason = "the module's scenarios use the rest")]
mod logger_rules;

use actions::Activity;
use blocklog::link_note;
use links::{Access, Overwrite};
use local::bare_links;
use logger_markup::{Names, mentions, plain};
use logger_rules::{read_back, shown_to};

use std::time::{Duration, Instant};

#[test]
fn link_note_names_parameters_not_values() {
    assert_eq!(
        link_note("youtube.com", &["si", "utm_source"]),
        "youtube.com: si, utm_source"
    );
    assert_eq!(
        link_note("x.com", &["utm_source", "utm_source"]),
        "x.com: utm_source"
    );
    assert_eq!(link_note("amazon.de", &[]), "amazon.de");
}

#[test]
fn rows_from_one_account_never_show_to_another() {
    let owner = read_back(None, 1);

    assert!(shown_to(owner, Some(1)));
    assert!(!shown_to(owner, Some(2)));
    assert!(!shown_to(owner, None));
    assert!(
        shown_to(None, Some(2)),
        "unattributed entries show for the session"
    );
}

struct Known;

impl Names for Known {
    fn user(&self, id: u64) -> Option<&str> {
        (id == 1).then_some("Ada")
    }

    fn channel(&self, id: u64) -> Option<&str> {
        (id == 2).then_some("general")
    }

    fn role(&self, id: u64) -> Option<&str> {
        match id {
            3 => Some("Mods"),
            4 => Some("@everyone"),
            _ => None,
        }
    }

    fn time(&self, seconds: i64, style: u8) -> String {
        format!("{seconds} as {}", char::from(style))
    }
}

fn show(text: &str) -> String {
    plain(text, &Known, 1_765_000_000_000)
}

#[test]
fn odd_history_text_never_panics() {
    for text in [
        "",
        "<",
        ">",
        "<@",
        "<@>",
        "<t:>",
        "<t:1:x>",
        "<:a:>",
        "[",
        "[a](",
        "`",
        "``",
        "```",
        "*\u{e9}*",
        "_\u{e9}_",
        "\u{e9}_x_",
        "\\",
        "\\\u{e9}",
        "**\u{e9}**\u{e9}",
        "<t:-99999999999999:F>",
        "<t:99999999999999:R>",
        "||<@1>||",
        "> ",
        ">>> **a\nb**",
        "  - \u{e9}",
    ] {
        let _ = show(text);
        let _ = mentions(text);
    }
    assert_eq!(show("*\u{e9}*"), "\u{e9}");
    let stars = "*a ".repeat(4000);
    assert_eq!(show(&stars), stars);
}

fn activity(session: &str, application: u64, buttons: &[&str]) -> Activity {
    Activity {
        session: session.to_owned(),
        application,
        buttons: buttons.iter().map(|&label| label.to_owned()).collect(),
    }
}

#[test]
fn a_hostile_session_never_reaches_a_path() {
    for session in ["", "a/b", "../..", "a?x=1", "a b", &"a".repeat(65)] {
        assert_eq!(
            actions::status_buttons(7, &[activity(session, 5, &["Watch"])]),
            [],
            "{session}"
        );
    }
}

#[test]
fn odd_text_never_panics_the_link_search() {
    for text in [
        "https://discord.com/channels/\u{e9}/2/3",
        "\u{e9}https://discord.com/channels/1/2/3\u{e9}",
        "`",
        "```",
        "||",
        "\\`https://",
        "https://https://https://",
    ] {
        let _ = links::message_links(text);
    }
    let long = "`".repeat(4_000) + &"https://discord.com/channels/".repeat(200);
    let _ = links::message_links(&long);
}

const VIEW: u64 = 1 << 10;
const HISTORY: u64 = 1 << 16;

fn access(everyone: u64) -> Access {
    Access {
        me: 7,
        owner: Some(8),
        guild: 1,
        roles: vec![(1, everyone), (20, 0), (21, 0)],
        mine: Some(vec![20]),
        overwrites: Vec::new(),
        voice: false,
    }
}

const fn overwrite(id: u64, member: bool, allow: u64, deny: u64) -> Overwrite {
    Overwrite {
        id,
        member,
        allow,
        deny,
    }
}

#[test]
fn a_channel_is_readable_only_as_discord_decides() {
    let read = VIEW | HISTORY;
    assert!(links::can_read(&access(read)));
    assert!(!links::can_read(&access(0)));
    assert!(!links::can_read(&access(VIEW)), "no message history");
    assert!(!links::can_read(&access(HISTORY)));

    let with = |overwrites: &[Overwrite]| Access {
        overwrites: overwrites.to_vec(),
        ..access(read)
    };
    let hidden = overwrite(1, false, 0, VIEW);
    assert!(!links::can_read(&with(&[hidden])));
    assert!(links::can_read(&with(&[
        hidden,
        overwrite(20, false, VIEW, 0)
    ])));
    assert!(
        !links::can_read(&with(&[hidden, overwrite(21, false, VIEW, 0)])),
        "a role I do not have"
    );
    assert!(links::can_read(&with(&[
        hidden,
        overwrite(7, true, VIEW, 0)
    ])));
    assert!(
        !links::can_read(&with(&[
            hidden,
            overwrite(20, false, VIEW, 0),
            overwrite(7, true, 0, VIEW)
        ])),
        "my own overwrite comes last"
    );
    assert!(
        !links::can_read(&with(&[hidden, overwrite(7, false, VIEW, 0)])),
        "a role with my id is not me"
    );
}

#[test]
fn a_link_with_thousands_of_brackets_is_read_in_one_go() {
    let link = format!("https://e.example/(a){}", ")".repeat(200_000));
    let started = Instant::now();
    assert_eq!(bare_links(&link, &[]), ["https://e.example/(a)"]);
    assert!(started.elapsed() < Duration::from_secs(5));
}
