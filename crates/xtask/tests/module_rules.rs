#[path = "../../../modules/message-actions/src/actions.rs"]
#[expect(dead_code, reason = "the module's scenarios press these rows")]
mod actions;
#[path = "../../../modules/privacy-shield/src/blocklog.rs"]
mod blocklog;
#[path = "../../../modules/expressions/src/faces.rs"]
#[expect(
    dead_code,
    reason = "the module's scenarios block people and read channels"
)]
mod faces;
#[path = "../../../modules/links-embeds/src/links.rs"]
mod links;
#[path = "../../../modules/message-actions/src/local.rs"]
#[expect(dead_code, reason = "the module's scenarios compare the pages")]
mod local;
#[path = "../../../modules/message-logger/src/markup.rs"]
#[expect(dead_code, reason = "the edit diffs use the rest, see diff_rules.rs")]
mod logger_markup;
#[path = "../../../modules/message-logger/src/rules.rs"]
mod logger_rules;

use actions::Activity;
use blocklog::{BlockLog, FLUSH_MS, KEPT, Kind, WHAT_MAX, link_note};
use faces::{Emoji, Known as Reactors, emoji_in};
use links::{Access, Linked, ListMode, MessageLink, Overwrite, Picture, Place};
use local::{
    Hidden, MAX_HIDDEN, MAX_LINKS, Seen, Spot, bare_links, label, mentioned, place_in, replies_to,
};
use logger_markup::{Mention, Names, Piece, mentions, pictured, pieces, plain, unpictured};
use logger_rules::{
    CAPS, Caps, Key, PAGE, Query, SAVE_EVERY_MS, Size, Subject, TEXT_MAX, Tab, Term, clipped,
    export, ghost_ping, in_tab, keep, matches, parse_ids, parse_query, read_back, released,
    save_due, shown, shown_to, toggled,
};

use std::fs;
use std::time::{Duration, Instant};

use plumecord_manifest::{build_index, parse};
use xtask::module::import_targets;

const AT: u64 = 1_800_000_000_000;

#[test]
fn log_keeps_the_newest_200() {
    let mut log = BlockLog::new();
    for at in 0..=KEPT as u64 {
        log.record(AT + at, Kind::Analytics, &at.to_string());
    }

    let kept = log.entries().collect::<Vec<_>>();
    assert_eq!(kept.len(), KEPT);
    assert_eq!(kept[0].what, KEPT.to_string());
    assert_eq!(kept[0].at, AT + KEPT as u64);
    assert_eq!(kept[KEPT - 1].what, "1");
    assert!(kept.iter().all(|entry| entry.kind == Kind::Analytics));
}

#[test]
fn totals_outlive_the_ring() {
    let mut log = BlockLog::new();
    for at in 0..KEPT as u64 + 50 {
        log.record(AT + at, Kind::Metrics, "POST /metrics/v2");
    }
    log.record(AT, Kind::FileName, "1 upload renamed");

    assert_eq!(log.total(Kind::Metrics), KEPT as u64 + 50);
    assert_eq!(log.total(Kind::FileName), 1);
    assert_eq!(log.total(Kind::Analytics), 0);
}

#[test]
fn totals_round_trip() {
    let mut log = BlockLog::new();
    for (count, kind) in (1..).zip(Kind::ALL) {
        for _ in 0..count {
            log.record(AT, kind, "x");
        }
    }

    let read = BlockLog::with_totals(&log.totals_json());

    for (count, kind) in (1..).zip(Kind::ALL) {
        assert_eq!(read.total(kind), count, "{}", kind.label());
    }
}

#[test]
fn damaged_totals_read_as_zero() {
    for damaged in [
        "",
        "not json",
        "{\"analytics\":-3}",
        "{\"analytics\":\"7\"}",
    ] {
        let log = BlockLog::with_totals(damaged);
        assert!(
            Kind::ALL.iter().all(|kind| log.total(*kind) == 0),
            "{damaged}"
        );
    }

    let older = BlockLog::with_totals("{\"analytics\":4,\"metrics\":2}");
    assert_eq!(older.total(Kind::Analytics), 4);
    assert_eq!(older.total(Kind::Metrics), 2);
    assert_eq!(older.total(Kind::LinkReceived), 0);
}

#[test]
fn what_is_cut_at_120_characters() {
    let mut log = BlockLog::new();
    log.record(AT, Kind::LinkSent, &"ä".repeat(WHAT_MAX + 30));
    log.record(AT, Kind::LinkSent, "short");

    let whats = log
        .entries()
        .map(|entry| entry.what.chars().count())
        .collect::<Vec<_>>();
    assert_eq!(whats, [5, WHAT_MAX]);
}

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
fn clear_resets_ring_and_totals() {
    let mut log = BlockLog::new();
    log.record(AT, Kind::LinkReceived, "x.com: s, t");
    log.record(AT, Kind::Analytics, "POST /science");

    log.clear();

    assert_eq!(log.entries().count(), 0);
    assert!(Kind::ALL.iter().all(|kind| log.total(*kind) == 0));
}

#[test]
fn flush_is_due_once_per_30_seconds() {
    let mut log = BlockLog::new();
    assert!(!log.flush_due(AT), "nothing to save yet");

    log.record(AT, Kind::Analytics, "POST /science");
    assert!(log.flush_due(AT));
    assert!(!log.flush_due(AT), "saved already");

    log.record(AT + 1, Kind::Analytics, "POST /science");
    assert!(!log.flush_due(AT + FLUSH_MS - 1));
    assert!(log.flush_due(AT + FLUSH_MS));
    assert!(!log.flush_due(AT + 3 * FLUSH_MS), "nothing new since");
}

#[test]
fn ids_split_on_commas_and_spaces() {
    assert_eq!(parse_ids("1,2 3\t4\n5,, 6"), [1, 2, 3, 4, 5, 6]);
    assert_eq!(parse_ids(" , x, 7 "), [7]);
    assert_eq!(parse_ids("111,\u{a0}222"), [111, 222]);
    assert_eq!(parse_ids(""), [0_u64; 0]);
}

const DAY: u64 = 86_400_000;

const fn person(at: u64, bytes: usize) -> Size {
    Size {
        at,
        bytes,
        bot: false,
    }
}

#[test]
fn store_never_exceeds_its_caps() {
    let rows = (0..3_000_u64)
        .map(|at| person(AT + at, 1_500))
        .collect::<Vec<_>>();

    let kept = keep(&rows, &CAPS, 0);

    assert!(kept.iter().map(|&index| rows[index].bytes).sum::<usize>() <= CAPS.bytes);
    assert_eq!(kept[0], 2_999);
    assert_eq!(kept.len(), CAPS.bytes / 1_500);
}

#[test]
fn oldest_rows_go_first() {
    let caps = Caps {
        rows: 2,
        bytes: 100,
    };
    let rows = [
        person(AT + 2, 10),
        person(AT, 10),
        person(AT + 3, 10),
        person(AT + 1, 10),
    ];

    assert_eq!(keep(&rows, &caps, 0), [2, 0]);
}

#[test]
fn one_huge_row_does_not_push_out_the_rest() {
    let caps = Caps {
        rows: 10,
        bytes: 100,
    };
    let rows = [
        person(AT, 10),
        person(AT + 1, 10),
        person(AT + 2, 500),
        person(AT + 3, 10),
    ];

    assert_eq!(keep(&rows, &caps, 0), [3, 1, 0]);
}

#[test]
fn rows_read_back_belong_to_the_key_account() {
    assert_eq!(read_back(Some(1), 1), Some(1));
    assert_eq!(read_back(None, 1), Some(1), "rows saved before owners");
    assert_eq!(read_back(Some(2), 1), None);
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

#[test]
fn turning_logging_off_releases_every_held_delete() {
    for (kept, owner) in [
        (true, Some(1)),
        (true, None),
        (false, Some(2)),
        (false, None),
    ] {
        assert!(released(false, kept, owner, Some(1)));
    }
}

#[test]
fn held_deletes_go_back_once_the_front_account_stops_keeping_them() {
    assert!(!released(true, true, Some(1), Some(1)));
    assert!(!released(true, true, None, Some(1)));
    assert!(released(true, false, Some(1), Some(1)));
    assert!(released(true, false, None, Some(1)));
    assert!(
        !released(true, false, Some(2), Some(1)),
        "another account's held deletes wait for that account"
    );
    assert!(!released(true, false, Some(2), None));
}

#[test]
fn old_rows_leave_after_the_retention_days() {
    let cutoff = AT - 30 * DAY;
    let rows = [person(cutoff - 1, 10), person(cutoff, 10), person(AT, 10)];

    assert_eq!(keep(&rows, &CAPS, cutoff), [2, 1]);
}

#[test]
fn saves_are_debounced() {
    assert!(!save_due(10_000, 0, true));
    assert!(save_due(SAVE_EVERY_MS, 0, true));
    assert!(!save_due(60_000, 0, false));
    assert!(
        save_due(0, AT, true),
        "a clock that went back cannot wait it out"
    );
}

#[test]
fn toggled_adds_then_removes_an_id() {
    let added = toggled("", 7);
    assert_eq!(parse_ids(&added), [7]);
    let both = toggled(&added, 9);
    assert_eq!(parse_ids(&both), [7, 9]);
    assert_eq!(parse_ids(&toggled(&both, 7)), [9]);
    assert_eq!(parse_ids(&toggled("7, 7 x 9", 7)), [9]);
}

#[test]
fn long_versions_are_cut() {
    let long = "é".repeat(TEXT_MAX + 5);

    assert_eq!(clipped(&long).chars().count(), TEXT_MAX);
    assert_eq!(clipped("short"), "short");
}

#[test]
fn export_wraps_rows_with_version_and_account() {
    assert_eq!(
        export(42, AT, "[{\"id\":\"1\"}]"),
        format!(
            "{{\"version\":1,\"account\":\"42\",\"exported_at\":{AT},\"messages\":[{{\"id\":\"1\"}}]}}"
        )
    );
}

const ME: u64 = 42;
const THEM: u64 = 7;

#[test]
fn tabs_partition_rows() {
    let rows = [
        (true, false, false),
        (false, true, false),
        (true, true, false),
        (true, false, true),
    ];
    let listed = |tab| {
        rows.iter()
            .filter(|&&(deleted, edited, ghost)| in_tab(tab, deleted, edited, ghost))
            .count()
    };

    assert_eq!(listed(Tab::All), 4);
    assert_eq!(listed(Tab::Deleted), 3);
    assert_eq!(listed(Tab::Edited), 2);
    assert_eq!(listed(Tab::GhostPings), 1);
    assert!(!in_tab(Tab::All, false, false, false));
}

fn subject(text: &str) -> Subject {
    Subject {
        id: (AT - 1_420_070_400_000) << 22,
        text: text.to_owned(),
        author: Some(12),
        author_names: vec!["Bob".to_owned(), "bobby".to_owned()],
        channel: Some(34),
        channel_name: Some("general".to_owned()),
        server: Some(56),
        server_name: Some("Garden".to_owned()),
        has: vec!["image"],
    }
}

#[test]
fn query_splits_filters_from_words() {
    let query = parse_query("  See from:12 !in:34 TOMORROW near: odd:5 ");
    assert_eq!(query.words, ["see", "tomorrow", "near:", "odd:5"]);
    assert_eq!(
        query.terms,
        [
            Term {
                key: Key::User,
                value: "12".to_owned(),
                not: false,
            },
            Term {
                key: Key::Channel,
                value: "34".to_owned(),
                not: true,
            },
        ]
    );
    assert_eq!(parse_query(""), Query::default());
}

#[test]
fn words_must_all_match() {
    let query = parse_query("see TOMORROW");

    assert!(matches(&query, &subject("See you tomorrow")));
    assert!(!matches(&query, &subject("see you later")));
    assert!(matches(&parse_query(" "), &subject("anything")));
}

#[test]
fn filters_match_whole_ids_and_parts_of_names() {
    let found = |query: &str| matches(&parse_query(query), &subject(""));

    for query in [
        "user:12",
        "from:BOB",
        "channel:34 server:56",
        "in:gener guild:garden",
        "has:image",
        "!has:file !user:1",
    ] {
        assert!(found(query), "{query}");
    }
    for query in ["user:1", "in:3", "server:6", "!from:bob", "has:file"] {
        assert!(!found(query), "{query}");
    }
}

#[test]
fn filters_match_when_a_message_was_written() {
    let found = |query: &str| matches(&parse_query(query), &subject(""));

    assert!(found("after:2027-01-14 before:2027-01-16"));
    assert!(found("during:2027-01-15"));
    assert!(found("before:2027-01-15T08:01") && found("after:2027-01-15T07:59"));
    assert!(!found("before:2027-01-14") && !found("near:2027-01-12"));
    assert!(!found("after:whenever"));
}

#[test]
fn pages_hold_a_page_of_rows_each() {
    assert_eq!(shown(PAGE * 3, 1, PAGE), PAGE);
    assert_eq!(shown(PAGE * 3, 2, PAGE), PAGE * 2);
    assert_eq!(shown(PAGE + 1, 2, PAGE), PAGE + 1);
    assert_eq!(shown(0, 1, PAGE), 0);
}

#[test]
fn deleted_mention_of_me_is_a_ghost_ping() {
    assert!(ghost_ping(true, &[THEM, ME], Some(THEM), Some(ME)));
    assert!(!ghost_ping(true, &[THEM], Some(THEM), Some(ME)));
}

#[test]
fn my_own_deleted_mention_is_not() {
    assert!(!ghost_ping(true, &[ME], Some(ME), Some(ME)));
}

#[test]
fn an_edit_is_not_a_ghost_ping() {
    assert!(!ghost_ping(false, &[ME], Some(THEM), Some(ME)));
}

#[test]
fn unknown_account_has_no_ghost_pings() {
    assert!(!ghost_ping(true, &[ME], Some(THEM), None));
    assert!(!ghost_ping(true, &[ME], None, Some(ME)));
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
fn server_emoji_in_the_log_are_pictures_and_never_lose_the_text() {
    let shown = pictured("hi <:cat:42> <a:dog:43>! <@1>", &Known, 0);
    assert_eq!(
        pieces(&shown),
        [
            Piece::Text("hi "),
            Piece::Emoji {
                id: 42,
                animated: false
            },
            Piece::Text(" "),
            Piece::Emoji {
                id: 43,
                animated: true
            },
            Piece::Text("! "),
            Piece::Text("@Ada"),
        ]
    );
    assert_eq!(unpictured(&shown), "hi :cat: :dog:! @Ada");
    assert_eq!(show("<:cat:42>"), ":cat:");

    let forged = pictured("a\u{F8F0}a:x:7\u{F8F1}b `<:cat:42>`", &Known, 0);
    assert_eq!(unpictured(&forged), "aa:x:7b <:cat:42>");
    assert!(
        pieces(&forged)
            .iter()
            .all(|piece| matches!(piece, Piece::Text(_)))
    );
    assert_eq!(pieces(""), []);
}

#[test]
fn history_mentions_show_names() {
    assert_eq!(show("hi <@1> and <@!1>"), "hi @Ada and @Ada");
    assert_eq!(show("<#2> <@&3> <@&4>"), "#general @Mods @everyone");
    assert_eq!(
        show("<@9> <#9> <@&9>"),
        "@unknown-user #unknown @deleted-role"
    );
    assert_eq!(
        mentions("<@1> `<@2>` <#2> <@&3>"),
        [
            Mention::User(1),
            Mention::User(2),
            Mention::Channel(2),
            Mention::Role(3),
        ]
    );
    let saved =
        r#"{"content":"","embeds":[{"description":"<#2>"}],"components":[{"content":"<@&3>"}]}"#;
    assert_eq!(mentions(saved), [Mention::Channel(2), Mention::Role(3)]);
}

#[test]
fn history_tokens_read_as_discord_shows_them() {
    assert_eq!(show("<:blob:123> <a:party:456>"), ":blob: :party:");
    assert_eq!(show("</ban user:789>"), "/ban user");
    assert_eq!(show("<id:customize>"), "Channels & Roles");
    assert_eq!(show("<https://example.com/a>"), "https://example.com/a");
    assert_eq!(show("a < b > c"), "a < b > c");
    assert_eq!(show("<t:0:F>"), "0 as F");
    assert_eq!(show("<t:1765000000>"), "1765000000 as f");
    assert_eq!(show("<t:1765000000:d>"), "1765000000 as d");
    assert_eq!(show("<t:1765000000:s>"), "1765000000 as s");
    assert_eq!(show("<t:1765000000:S>"), "1765000000 as S");
    assert_eq!(show("<t:1764996400:R>"), "1 hour ago");
    assert_eq!(show("<t:1765172800:R>"), "in 2 days");
}

#[test]
fn history_markdown_loses_its_marks() {
    assert_eq!(
        show("**bold** *it* _it_ __u__ ~~s~~ ||sp||"),
        "bold it it u s sp"
    );
    assert_eq!(show("***both***"), "both");
    assert_eq!(
        show("snake_case_name 2*3*4 a * b * c"),
        "snake_case_name 234 a * b * c"
    );
    assert_eq!(show("`<@1> **x**` \\*no\\*"), "<@1> **x** *no*");
    assert_eq!(show("[site](https://example.com) [x](y)"), "site [x](y)");
    assert_eq!(
        show("[Edit] see [docs](https://example.com)"),
        "[Edit] see docs"
    );
    assert_eq!(
        show("# Title\n> quote **<@1>**\n- item\n-# small"),
        "Title\nquote @Ada\n\u{2022} item\nsmall"
    );
    assert_eq!(
        show("before\n```rs\nlet x = *y*;\n```\nafter"),
        "before\nlet x = *y*;\nafter"
    );
    assert_eq!(show("**unclosed"), "**unclosed");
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

#[test]
fn import_target_must_exist_in_the_backing_code() {
    let dir = tempfile::tempdir().unwrap();
    let (plugins, modules) = (dir.path().join("plugins"), dir.path().join("modules"));
    fs::create_dir_all(plugins.join("message-latency/src/ui")).unwrap();
    fs::create_dir_all(plugins.join("member-count/src")).unwrap();
    fs::create_dir_all(modules.join("reading/src")).unwrap();
    fs::write(
        plugins.join("message-latency/src/ui/settings.rs"),
        "setting(\n  key = \"threshold\",\n)\nconst MODE: &str = \"mode\";\n",
    )
    .unwrap();
    fs::write(
        plugins.join("member-count/src/lib.rs"),
        "const TOOL_TIP: &str = \"toolTip\";\ndefine(&[switch(TOOL_TIP)]);\n",
    )
    .unwrap();
    fs::write(
        modules.join("reading/src/lib.rs"),
        "const KEY: &str = \"mode\";\n",
    )
    .unwrap();
    let manifest = |toggles: &str| {
        parse(&format!(
            "id = \"reading\"\nname = \"Reading\"\nsummary = \"Reading\"\ntier = \"P1\"\n\
             version = \"1.0.0\"\nauthors = []\n{toggles}"
        ))
        .unwrap()
    };
    let toggle = |id: &str, extra: &str, rules: &str| {
        format!(
            "\n[[toggle]]\nid = \"{id}\"\ntitle = \"T\"\ndescription = \"A toggle used in tests\"\n\
             shows = \"Nowhere, it only exists in tests.\"\nrisk = [\"cosmetic\"]\ndefault = false\n\
             status = \"shipped\"\n{extra}\n[toggle.import.{id}]\n{rules}\n"
        )
    };
    let index = build_index(vec![manifest(&format!(
        "{}{}{}",
        toggle(
            "MessageLatency",
            "backend = { sunbird-plugin = { name = \"message-latency\" } }",
            "latency = { to = \"threshold\" }\nshowBots = { to = \"showBots\" }\n\
             mode = { to = \"mode\" }\nother = { skip = \"Phoenix shows this natively\" }",
        ),
        toggle(
            "Reader",
            "",
            "mode = { to = \"mode\" }\nstyle = { to = \"style\" }"
        ),
        toggle(
            "MemberCount",
            "backend = { sunbird-plugin = { name = \"member-count\" } }",
            "toolTip = { to = \"toolTip\" }\nmemberList = { to = \"memberList\" }",
        ),
    ))])
    .unwrap();
    assert_eq!(
        import_targets(&index, &plugins, &modules),
        [
            "MessageLatency: mode",
            "MessageLatency: showBots",
            "Reader: style",
            "MemberCount: memberList"
        ]
    );
}

fn activity(session: &str, application: u64, buttons: &[&str]) -> Activity {
    Activity {
        session: session.to_owned(),
        application,
        buttons: buttons.iter().map(|&label| label.to_owned()).collect(),
    }
}

#[test]
fn colors_are_six_digit_hex() {
    assert_eq!(
        actions::profile_colors(0, 0xff),
        "Primary-color #000000, Secondary-Color #0000ff"
    );
    assert_eq!(
        actions::profile_colors(0xff12_3456, 0x00ab_cdef),
        "Primary-color #123456, Secondary-Color #abcdef"
    );
}

#[test]
fn buttons_keep_their_order() {
    let found = actions::status_buttons(
        7,
        &[
            activity("abc", 5, &["Watch", " Join "]),
            activity("def", 6, &["Listen"]),
        ],
    );
    let shown = found
        .iter()
        .map(|button| (button.label.as_str(), button.path.as_str(), button.index))
        .collect::<Vec<_>>();
    assert_eq!(
        shown,
        [
            ("Watch", "/users/7/sessions/abc/activities/5/metadata", 0),
            ("Join", "/users/7/sessions/abc/activities/5/metadata", 1),
            ("Listen", "/users/7/sessions/def/activities/6/metadata", 0),
        ]
    );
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
fn status_rows_hold_their_places() {
    let buttons = actions::status_buttons(7, &[activity("abc", 5, &["a", "b", "c", "d", "e"])]);
    assert_eq!(actions::labels(&buttons), ["a", "b", "c", "d"]);
    assert_eq!(actions::labels(&buttons[..1]), ["a", "", "", ""]);
}

#[test]
fn only_web_links_are_copied() {
    for url in ["https://example.com/a", "HTTP://example.com"] {
        assert!(actions::is_web_link(url), "{url}");
    }
    for url in [
        "",
        "javascript:alert(1)",
        "https://a b",
        "http",
        "ftp://a",
        "\u{e9}https://",
    ] {
        assert!(!actions::is_web_link(url), "{url}");
    }
}

#[test]
fn discord_hosts_are_the_four_discord_uses() {
    for host in [
        "discord.com",
        "PTB.discord.com",
        "canary.discord.com",
        "discordapp.com",
    ] {
        assert!(links::is_discord_host(host), "{host}");
    }
}

const fn link(guild: Option<u64>, channel: u64, message: u64) -> MessageLink {
    MessageLink {
        guild,
        channel,
        message,
    }
}

#[test]
fn finds_links_on_every_discord_host() {
    for host in links::DISCORD_HOSTS {
        assert_eq!(
            links::message_links(&format!("see https://{host}/channels/1/2/3, ok")),
            [link(Some(1), 2, 3)],
            "{host}"
        );
    }
    assert_eq!(
        links::message_links("https://discord.com/channels/@me/2/3?x=1"),
        [link(None, 2, 3)]
    );
    assert_eq!(
        link(None, 2, 3).url(),
        "https://discord.com/channels/@me/2/3"
    );
    assert_eq!(
        link(Some(1), 2, 3).url(),
        "https://discord.com/channels/1/2/3"
    );
    for text in [
        "",
        "https://discord.com/channels/1/2",
        "https://discord.com/channels/1/2/",
        "https://discord.com/channels/1/2/x",
        "https://discord.com/channels/1/2/3/4",
        "https://discord.com/channels/0/2/3",
        "https://discord.com/channels/1/2/99999999999999999999999",
        "https://discord.com/channels/../2/3",
        "https://discord.com.evil.example/channels/1/2/3",
        "https://me@discord.com/channels/1/2/3",
        "https://cdn.discordapp.com/channels/1/2/3",
        "xhttps://discord.com/channels/1/2/3",
    ] {
        assert_eq!(links::message_links(text), [], "{text}");
    }
}

#[test]
fn angle_bracket_links_are_skipped() {
    assert_eq!(
        links::message_links(
            "<https://discord.com/channels/1/2/3> https://discord.com/channels/1/2/4"
        ),
        [link(Some(1), 2, 4)]
    );
    assert_eq!(
        links::message_links("[here](https://discord.com/channels/1/2/3)"),
        [link(Some(1), 2, 3)]
    );
}

#[test]
fn links_in_code_are_skipped_but_not_in_spoilers() {
    for text in [
        "`https://discord.com/channels/1/2/3`",
        "```\nhttps://discord.com/channels/1/2/3\n```",
    ] {
        assert_eq!(links::message_links(text), [], "{text}");
    }
    for text in [
        "||https://discord.com/channels/1/2/3||",
        "http://discord.com/channels/1/2/3",
    ] {
        assert_eq!(links::message_links(text), [link(Some(1), 2, 3)], "{text}");
    }
    assert_eq!(
        links::message_links("a ` b https://discord.com/channels/1/2/3"),
        [link(Some(1), 2, 3)]
    );
}

#[test]
fn five_links_at_most() {
    let text = (1..=20)
        .map(|id| format!("https://discord.com/channels/1/2/{id}"))
        .collect::<Vec<_>>()
        .join("\n");
    let found = links::message_links(&text);
    assert_eq!(found.len(), links::MOST_LINKS);
    assert_eq!(found[4].message, 5);
    assert_eq!(
        links::message_links(&"https://discord.com/channels/1/2/3 ".repeat(200)),
        [link(Some(1), 2, 3)]
    );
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

#[test]
fn whitelist_and_blacklist_follow_ids() {
    let found = link(Some(1), 2, 3);
    let ids = links::parse_ids(" 1, 9 x,");
    assert_eq!(ids, [1, 9]);
    assert!(!links::allowed(&found, 7, ListMode::Blacklist, &ids));
    assert!(links::allowed(&found, 7, ListMode::Whitelist, &ids));
    for listed in [1, 2, 7] {
        assert!(!links::allowed(&found, 7, ListMode::Blacklist, &[listed]));
        assert!(links::allowed(&found, 7, ListMode::Whitelist, &[listed]));
    }
    assert!(links::allowed(&found, 7, ListMode::Blacklist, &[]));
    assert!(!links::allowed(&found, 7, ListMode::Whitelist, &[]));
    assert!(links::allowed(&found, 7, ListMode::Blacklist, &[3]));
}

const VIEW: u64 = 1 << 10;
const CONNECT: u64 = 1 << 20;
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
fn owners_and_admins_read_everything() {
    let hidden = vec![overwrite(1, false, 0, VIEW)];
    assert!(links::can_read(&Access {
        owner: Some(7),
        overwrites: hidden.clone(),
        ..access(0)
    }));
    assert!(links::can_read(&Access {
        roles: vec![(1, 0), (20, 1 << 3)],
        overwrites: hidden,
        ..access(0)
    }));
}

#[test]
fn what_is_unknown_is_not_readable() {
    assert!(!links::can_read(&Access::default()));
    assert!(!links::can_read(&Access {
        mine: None,
        ..access(VIEW | HISTORY)
    }));
    assert!(!links::can_read(&Access {
        roles: vec![(20, VIEW | HISTORY)],
        ..access(0)
    }));
    let voice = Access {
        voice: true,
        ..access(VIEW | HISTORY)
    };
    assert!(!links::can_read(&voice));
    assert!(links::can_read(&Access {
        voice: true,
        ..access(VIEW | HISTORY | CONNECT)
    }));
}

fn embeds(linked: &Linked, title: &str) -> Vec<serde_json::Value> {
    let place = Place {
        title: title.to_owned(),
        ..Place::default()
    };
    links::embeds_json(&link(Some(1), 2, 3), linked, &place)
        .iter()
        .map(|embed| serde_json::from_str(embed).unwrap())
        .collect()
}

#[test]
fn embed_keeps_discords_description_limit() {
    let long = embeds(
        &Linked {
            content: "\u{e4}".repeat(5_000),
            ..Linked::default()
        },
        "",
    );
    let text = long[0]["description"].as_str().unwrap();
    assert_eq!(text.chars().count(), links::DESCRIPTION_MAX);
}

#[test]
fn previews_never_link_outside_discord() {
    for (text, plain) in [
        (
            "see https://example.com/a?b=1 now",
            "see example.com/a?b=1 now",
        ),
        ("HTTP://example.com", "example.com"),
        ("[here](https://evil.example/x)", "[here](evil.example/x)"),
        ("https:\\\\evil.example", "evil.example"),
        ("https:evil.example", "evil.example"),
        ("hthttps://tps://evil.example/", "evil.example/"),
        ("hthttps:tps://evil.example/", "evil.example/"),
        (
            "https://discord.com@evil.example/",
            "discord.com@evil.example/",
        ),
        (
            "https://discord.com.evil.example/",
            "discord.com.evil.example/",
        ),
        ("https://discord.gg", "discord.gg"),
        ("\u{e9}:https:\u{e9}", "\u{e9}:\u{e9}"),
        ("12:30 a:b", "12:30 a:b"),
    ] {
        assert_eq!(links::without_outside_links(text), plain, "{text}");
    }
    for kept in [
        "https://discord.com/channels/1/2/3",
        "https://discord.gg/abc",
        "https://cdn.discordapp.com/attachments/1/2/a.png?ex=1",
    ] {
        assert_eq!(links::without_outside_links(kept), kept);
    }
    let shown = embeds(
        &Linked {
            author: "https://evil.example".to_owned(),
            content: "https://evil.example/a".to_owned(),
            embeds: vec!["https://evil.example/b".to_owned()],
            ..Linked::default()
        },
        "http://evil.example",
    );
    assert!(
        shown
            .iter()
            .all(|embed| !embed.to_string().contains("//evil")),
        "{shown:?}"
    );
}

#[test]
fn pictures_load_only_through_discord() {
    let some = |url: &str| Some(url.to_owned());
    let cdn = "https://cdn.discordapp.com/attachments/1/2/a.png?ex=1";
    let proxy = "https://images-ext-1.discordapp.net/external/abc/https/example.com/a.png";
    let twice = |url: &str| Some((url.to_owned(), url.to_owned()));
    assert_eq!(
        links::discord_media(some(cdn), some(proxy)),
        Some((cdn.to_owned(), proxy.to_owned()))
    );
    assert_eq!(links::discord_media(some(cdn), None), twice(cdn));
    assert_eq!(
        links::discord_media(some("https://example.com/a.png"), some(proxy)),
        twice(proxy)
    );
    assert_eq!(
        links::discord_media(some("https://example.com/a.png"), None),
        None
    );
    assert_eq!(
        links::discord_media(None, some("http://cdn.discordapp.com/a")),
        None
    );
}

#[test]
fn embed_says_where_who_what_and_when() {
    let picture = |name: &str| Picture {
        url: format!("https://cdn.discordapp.com/attachments/2/9/{name}.png?ex=1&is=2"),
        proxy_url: format!("https://media.discordapp.net/attachments/2/9/{name}.png"),
        width: Some(400),
        height: Some(300),
    };
    let linked = Linked {
        author: "A \"quoted\" name".to_owned(),
        content: "back\\slash\nline\u{2028}</script>".to_owned(),
        files: 1,
        pictures: vec![picture("a"), picture("b")],
        timestamp: Some("2026-12-22T10:00:00.000000+00:00".to_owned()),
        ..Linked::default()
    };
    let shown = embeds(&linked, "Server - #general");
    assert_eq!(shown.len(), 2, "one more for the second picture");
    let first = &shown[0];
    assert_eq!(first["type"], "rich");
    assert_eq!(first["url"], "https://discord.com/channels/1/2/3");
    assert_eq!(first["author"]["name"], "Server - #general");
    assert_eq!(first["author"]["url"], first["url"]);
    let text = first["description"].as_str().unwrap();
    assert!(text.starts_with("**A \"quoted\" name**\n"), "{text}");
    assert!(text.contains(&linked.content), "{text}");
    assert_eq!(first["image"]["width"], 400);
    assert_eq!(first["timestamp"], linked.timestamp.as_deref().unwrap());
    assert!(first.get("color").is_none());
    for (embed, picture) in shown.iter().zip(&linked.pictures) {
        assert_eq!(embed["url"], first["url"], "one address joins the pictures");
        assert_eq!(embed["image"]["url"], picture.url.as_str());
    }

    let empty = &embeds(&Linked::default(), "Direct Message")[0];
    assert!(empty["description"].as_str().unwrap().ends_with("No text"));
    assert!(empty.get("image").is_none());
    assert!(empty.get("timestamp").is_none());

    let files = |files| {
        let linked = Linked {
            files,
            ..Linked::default()
        };
        embeds(&linked, "")[0]["description"].clone()
    };
    assert!(files(1).as_str().unwrap().ends_with("\n1 file"));
    assert!(files(3).as_str().unwrap().ends_with("\n3 files"));
}

const fn spot(id: u64) -> Spot {
    Spot {
        id,
        channel: 9,
        guild: None,
    }
}

#[test]
fn hidden_list_drops_the_oldest_past_the_cap() {
    let mut hidden = Hidden::new(MAX_HIDDEN);
    for id in 1..=MAX_HIDDEN as u64 {
        assert_eq!(hidden.hide(spot(id)), None);
    }
    assert_eq!(hidden.hide(spot(3)), None, "hiding twice drops nothing");
    assert_eq!(hidden.hide(spot(u64::MAX)), Some(spot(1)));
    assert!(!hidden.contains(1));
    assert!(hidden.contains(2) && hidden.contains(u64::MAX));
    assert_eq!(hidden.show_all().len(), MAX_HIDDEN);
    assert_eq!(hidden.show_all(), []);
}

#[test]
fn hidden_list_survives_saving_and_skips_damage() {
    let mut hidden = Hidden::new(3);
    hidden.hide(Spot {
        guild: Some(5),
        ..spot(1)
    });
    hidden.hide(spot(2));
    assert_eq!(hidden.save(), "1:9:5,2:9:0");
    let read = Hidden::load(3, "1:9:5,oops,7,2:9:0,3:9:0:4,");
    assert_eq!(
        read.spots().collect::<Vec<_>>(),
        hidden.spots().collect::<Vec<_>>()
    );
    assert_eq!(hidden.show(1).and_then(|spot| spot.guild), Some(5));
    assert_eq!(hidden.show(1), None);
}

const fn reply(id: u64, to: u64, replied: u64) -> Seen {
    Seen {
        id,
        channel: 9,
        author: 50,
        reply_to: Some(to),
        replied: Some(replied),
        mentions: Vec::new(),
    }
}

#[test]
fn replies_come_oldest_first() {
    let other_channel = Seen {
        channel: 8,
        ..reply(11, 10, 7)
    };
    let seen = [
        reply(30, 10, 7),
        reply(20, 10, 7),
        other_channel,
        reply(5, 10, 7),
        reply(15, 12, 7),
    ];
    assert_eq!(replies_to(spot(10), 7, &seen, false, false), [20, 30]);
    assert_eq!(replies_to(spot(10), 7, &seen, false, true)[0], 15);
    assert_eq!(replies_to(spot(30), 7, &seen, true, true), [0; 0]);
}

#[test]
fn pings_count_only_when_asked() {
    let ping = Seen {
        id: 11,
        channel: 9,
        author: 50,
        mentions: mentioned("hey <@7> and <@!8>, not <@&6> or <@x>"),
        ..Seen::default()
    };
    assert_eq!(ping.mentions, [7, 8]);
    assert_eq!(
        replies_to(spot(10), 7, [&ping], false, true),
        [0; 0],
        "a ping is no reply"
    );
    assert_eq!(replies_to(spot(10), 7, [&ping], true, false), [11]);
}

#[test]
fn only_links_without_a_preview_are_offered() {
    let shown = |urls: &[&str]| urls.iter().map(|&url| url.to_owned()).collect::<Vec<_>>();
    let text = "see https://example.com/a. (https://example.com/b_(c)) `https://no.example/code` \
                <https://example.com/d> https://example.com/a http nothttp https://";
    assert_eq!(
        bare_links(text, &[]),
        [
            "https://example.com/a",
            "https://example.com/b_(c)",
            "https://example.com/d",
        ]
    );
    assert_eq!(
        bare_links(
            text,
            &shown(&["https://www.example.com/a/", "https://example.com/d"])
        ),
        ["https://example.com/b_(c)"]
    );
    for (link, embed) in [
        (
            "https://youtu.be/dQw4w9WgXcQ?t=5",
            "https://www.youtube.com/watch?v=dQw4w9WgXcQ&start=5",
        ),
        ("https://x.com/a/status/1", "https://twitter.com/a/status/1"),
        (
            "https://www.tiktok.com/@a/video/1",
            "https://www.tiktok.com/@a/video/1?enable_tiktok_webview=true",
        ),
    ] {
        assert_eq!(
            bare_links(link, &shown(&[embed])),
            Vec::<String>::new(),
            "{link}"
        );
        assert_eq!(
            place_in(&format!("https://a.example {link}"), embed),
            Some(1)
        );
    }
    assert_eq!(
        bare_links("don`t miss https://e.example/a", &[]),
        ["https://e.example/a"]
    );
    assert_eq!(
        bare_links("`https://a.example/` it`s https://b.example/", &[]),
        ["https://b.example/"]
    );
    let many = (0..40)
        .map(|n| format!("https://e.example/{n}"))
        .collect::<Vec<_>>()
        .join(" ");
    assert_eq!(bare_links(&many, &[]).len(), MAX_LINKS);
}

#[test]
fn a_link_with_thousands_of_brackets_is_read_in_one_go() {
    let link = format!("https://e.example/(a){}", ")".repeat(200_000));
    let started = Instant::now();
    assert_eq!(bare_links(&link, &[]), ["https://e.example/(a)"]);
    assert!(started.elapsed() < Duration::from_secs(5));
}

#[test]
fn marks_inside_marks_end_at_some_depth() {
    for mark in ["|", "_", "*", "~", "[**", "**__~~||"] {
        let text = mark.repeat(4_000 / mark.len());
        let read = std::thread::Builder::new()
            .stack_size(128 << 10)
            .spawn(move || plain(&text, &Known, 0).len());
        assert!(read.unwrap().join().is_ok(), "{mark}");
    }
    assert_eq!(plain("**a __b ~~c ||d *e*||~~__**", &Known, 0), "a b c d e");
}

#[test]
fn odd_text_never_panics_the_embed_search() {
    for text in [
        "http",
        "https://ä.ö",
        "httpä://",
        "https://youtu.be/ääääääääää",
        "https://youtube.com/watch?v=ä",
        "`http`http`",
        "https://.)))",
        "<@",
        "<@>",
        "<@!",
    ] {
        let _ = bare_links(text, &[text.to_owned()]);
        let _ = (mentioned(text), label(text), place_in(text, text));
    }
    assert_eq!(
        label(&format!("https://{}", "ä".repeat(80)))
            .chars()
            .count(),
        60
    );
}

#[test]
fn jump_links_name_server_or_direct_messages() {
    assert_eq!(spot(3).link(), "https://discord.com/channels/@me/9/3");
    let in_server = Spot {
        guild: Some(4),
        ..spot(3)
    };
    assert_eq!(in_server.link(), "https://discord.com/channels/4/9/3");
    assert_eq!(
        in_server.head(),
        r#""id":"3","channel_id":"9","guild_id":"4""#
    );
}

const LINK_PATH: &str = "channels/1/2/3";

#[test]
fn ptb_and_canary_links_become_discord_com() {
    for host in ["ptb.discord.com", "canary.discord.com", "discordapp.com"] {
        assert_eq!(
            links::normalize(&format!("see https://{host}/{LINK_PATH}, ok?")).as_deref(),
            Some("see https://discord.com/channels/1/2/3, ok?")
        );
    }
    let both =
        format!("<https://ptb.discord.com/{LINK_PATH}> ||https://canary.discord.com/{LINK_PATH}||");
    assert_eq!(
        links::normalize(&both).as_deref(),
        Some("<https://discord.com/channels/1/2/3> ||https://discord.com/channels/1/2/3||")
    );
    assert_eq!(
        links::normalize(&format!("ü https://ptb.discord.com/{LINK_PATH} ü")).as_deref(),
        Some("ü https://discord.com/channels/1/2/3 ü")
    );
}

#[test]
fn other_text_is_untouched() {
    for text in [
        "",
        "hello",
        "https://discord.com/channels/1/2/3",
        "https://ptb.discord.com/channels/1/2",
        "https://ptb.discord.com/invite/abc",
        "http://ptb.discord.com/channels/1/2/3",
        "https://ptb.discord.com.evil.example/channels/1/2/3",
        "https://evil.example/?u=//ptb.discord.com/channels/1/2/3",
        "`https://ptb.discord.com/channels/1/2/3`",
        "a ||b `https://ptb.discord.com/channels/1/2/3`|| c",
        "```\nhttps://canary.discord.com/channels/1/2/3\n```",
    ] {
        assert_eq!(links::normalize(text), None, "{text}");
    }
}

fn emoji(id: Option<u64>, name: &str) -> Emoji {
    Emoji {
        id,
        name: name.to_owned(),
        burst: false,
    }
}

fn reaction(name: &str, count: usize) -> faces::Reaction {
    faces::Reaction::new(emoji(None, name), count)
}

#[test]
fn an_emoji_is_read_from_the_address_of_its_reactors() {
    let read = |path: &str| emoji_in(path, false);
    let base = "/channels/1/messages/2/reactions/";
    assert_eq!(
        read(&format!("{base}%F0%9F%91%8D?limit=100&type=0")),
        Some(emoji(None, "\u{1f44d}"))
    );
    for path in ["pog%3A123", "pog:123?limit=3"] {
        assert_eq!(
            read(&format!("{base}{path}")),
            Some(emoji(Some(123), "pog"))
        );
    }
    for odd in ["", "%", "%F0", "%zz", "%ff"] {
        assert_eq!(read(&format!("{base}{odd}")), None, "{odd}");
    }
    assert_eq!(read("/channels/1/messages/2"), None);
}

#[test]
fn an_emoji_has_one_address_and_one_name_in_its_pill() {
    for (emoji, path, key) in [
        (emoji(None, "\u{1f44d}"), "%F0%9F%91%8D", "\u{1f44d}"),
        (emoji(Some(123), "po_g"), "po_g%3A123", "123"),
        (emoji(Some(123), ""), "_%3A123", "123"),
        (emoji(None, "a/../b?c"), "a%2F%2E%2E%2Fb%3Fc", "a/../b?c"),
    ] {
        for burst in [false, true] {
            let emoji = Emoji {
                burst,
                ..emoji.clone()
            };
            let mut known = Reactors::default();
            known.look(2, 1, vec![faces::Reaction::new(emoji.clone(), 1)]);
            known.mark_drawn(2);
            let job = known.next().unwrap();
            assert_eq!(
                job.path,
                format!(
                    "/channels/1/messages/2/reactions/{path}?limit=10&type={}",
                    u8::from(burst)
                )
            );
            let sign = if burst { "+" } else { "" };
            assert_eq!(emoji.key(), format!("{sign}{key}"));
        }
    }
}

#[test]
fn people_come_and_go_with_their_reaction() {
    let mut known = Reactors::default();
    let (joy, pog) = (emoji(None, "joy"), emoji(Some(5), "pog"));
    let faces = |known: &Reactors| {
        known
            .faces(1)
            .into_iter()
            .map(|(key, faces)| (key, faces.len()))
            .collect::<Vec<_>>()
    };
    assert!(!known.joined(1, &joy, 7), "nobody looked at the message");
    known.look(1, 9, Vec::new());
    known.mark_drawn(1);
    known.meet(7, Some("a_b"));
    known.meet(8, None);
    assert!(known.joined(1, &joy, 7));
    assert!(!known.joined(1, &joy, 7));
    assert!(known.joined(1, &joy, 8));
    assert!(known.joined(1, &pog, 7));
    assert_eq!(faces(&known), [("joy".to_owned(), 2), ("5".to_owned(), 1)]);
    assert_eq!(
        known.faces(1)[0].1,
        [
            (7, "https://cdn.discordapp.com/avatars/7/a_b.webp?size=40"),
            (8, "https://cdn.discordapp.com/embed/avatars/0.png"),
        ]
    );
    assert!(!known.has_work());

    assert!(known.joined(1, &joy, 9), "a stranger counts");
    assert_eq!(faces(&known)[0].1, 2);
    assert_eq!(known.next().unwrap().emoji, joy);
    known.meet(9, None);
    assert!(!known.has_work());

    assert!(known.left(1, &joy, 7));
    assert_eq!(faces(&known)[0].1, 2);
    assert!(known.clear_emoji(1, &pog));
    assert_eq!(faces(&known), [("joy".to_owned(), 2)]);
    assert!(known.left(1, &joy, 8));
    assert!(known.left(1, &joy, 9));
    assert!(!known.left(1, &joy, 9));
    assert_eq!(faces(&known).len(), 0);
    assert!(!known.clear(1));
}

#[test]
fn a_reaction_is_loaded_only_while_drawn_and_only_once() {
    let mut known = Reactors::default();
    let joy = emoji(None, "joy");
    known.look(1, 9, vec![reaction("joy", 200)]);
    known.look(2, 9, vec![reaction("joy", 1)]);
    known.look(3, 9, vec![reaction("joy", 0)]);
    assert!(!known.has_work());
    for id in 1..=3 {
        known.mark_drawn(id);
    }
    assert_eq!(known.next().unwrap().message, 2);
    assert!(!known.answered(2, &joy, &[]));
    assert_eq!(known.next().unwrap().message, 1);
    known.look_away();
    assert!(!known.has_work());
    known.mark_drawn(1);
    for person in 10..20 {
        known.meet(person, None);
    }
    assert!(known.answered(1, &joy, &(10..20).collect::<Vec<_>>()));
    assert!(!known.has_work());
    assert_eq!(known.faces(1)[0].1.len(), 5);

    for person in 10..15 {
        assert!(known.left(1, &joy, person));
        assert!(!known.has_work(), "five are still known");
    }
    assert!(known.left(1, &joy, 15));
    assert!(known.has_work(), "four are known of many");
}

#[test]
fn a_message_with_many_different_reactions_shows_nobody() {
    let mut known = Reactors::default();
    let names = ["a", "b", "c", "d", "e", "f", "g", "h"];
    let mut reactions = names.map(|name| reaction(name, 1)).to_vec();
    reactions.push(faces::Reaction::new(
        Emoji {
            burst: true,
            ..emoji(None, "a")
        },
        1,
    ));
    known.look(1, 9, reactions.clone());
    known.mark_drawn(1);
    assert!(known.has_work(), "a super reaction is no other emoji");
    reactions.push(reaction("i", 1));
    known.look(2, 9, reactions);
    known.look_away();
    known.mark_drawn(2);
    assert!(!known.has_work());
}

#[test]
fn old_messages_and_strangers_are_let_go() {
    let mut known = Reactors::default();
    let joy = emoji(None, "joy");
    for at in 0..5_000 {
        known.meet(at, None);
        known.look(at, 9, Vec::new());
        assert!(known.joined(at, &joy, at), "{at}");
    }
    assert_eq!(known.faces(4_699).len(), 0);
    assert_eq!(known.faces(4_700).len(), 1);
    assert!(!known.is_met(0));
    assert!(known.is_met(4_999));
    assert!(!known.is_looked_at(4_699));
    assert!(known.is_looked_at(4_700));
    known.delete(4_700);
    assert!(!known.is_looked_at(4_700));
}

#[test]
fn a_frame_carries_the_place_and_the_link_and_no_text() {
    let place = Place {
        title: "Server - #general".to_owned(),
        icon: None,
        age_restricted: false,
    };
    assert_eq!(
        links::frame_json(&link(Some(1), 2, 3), &place),
        r#"{"type":"rich","url":"https://discord.com/channels/1/2/3","author":{"name":"Server - #general","url":"https://discord.com/channels/1/2/3"}}"#
    );
}

#[test]
fn an_edit_time_reads_as_milliseconds() {
    for (iso, instant) in [
        ("1970-01-01T00:00:00+00:00", Some(0)),
        ("2024-02-29T23:59:59.123000+00:00", Some(1_709_251_199_000)),
        ("2026-12-23T12:00:00+00:00", Some(1_798_027_200_000)),
        ("2026-13-23T12:00:00+00:00", None),
        ("18446744073709551615-01-01T00:00:00+00:00", None),
        ("50539024859478223-01-01T00:00:00+00:00", None),
        ("1969-12-31T23:59:59+00:00", None),
        ("2026-12-23", None),
        ("", None),
    ] {
        assert_eq!(logger_rules::instant(iso), instant, "{iso}");
    }
}

#[test]
fn a_query_knows_what_it_asks_for() {
    let query = parse_query("hello user:5 !has:link");
    assert!(query.asks(Key::User));
    assert!(query.asks(Key::Has));
    assert!(!query.asks(Key::Channel));
    assert!(!parse_query("user").asks(Key::User));
}

#[test]
fn a_reaction_limit_changes_what_is_looked_up() {
    let mut known = Reactors::default();
    known.look(1, 1, vec![reaction("a", 1), reaction("b", 1)]);
    known.mark_drawn(1);
    let few = faces::Limits {
        reactions: 1.0,
        ..faces::Limits::default()
    };
    assert!(known.has_work());
    assert!(known.limit(few));
    assert!(!known.has_work());
    assert!(!known.limit(few));
}

#[test]
fn only_files_on_discords_own_servers_are_taken_from_a_log() {
    assert!(logger_rules::discord_file(
        "https://cdn.discordapp.com/attachments/1/2/cat.png?ex=1&is=2"
    ));
    assert!(logger_rules::discord_file(
        "https://media.discordapp.net/attachments/1/2/cat.png"
    ));
    for address in [
        "",
        "http://cdn.discordapp.com/attachments/1/2/cat.png",
        "https://cdn.discordapp.com.evil.example/attachments/1/2/cat.png",
        "https://cdn.discordapp.com@evil.example/attachments/1/2/cat.png",
        "https://cdn.discordapp.com/attachments/../emojis/1.png",
        "https://cdn.discordapp.com/attachments/1/2/a cat.png",
        "https://cdn.discordapp.com/attachments/1/2/cat.png\n",
        "https://example.com/?https://cdn.discordapp.com/attachments/1/2/cat.png",
        "file:///C:/Windows/win.ini",
    ] {
        assert!(!logger_rules::discord_file(address), "{address}");
    }
    let long = format!(
        "https://cdn.discordapp.com/attachments/{}",
        "a".repeat(2_048)
    );
    assert!(!logger_rules::discord_file(&long));
}

#[test]
fn ids_names_and_times_from_a_log_are_checked() {
    let id = 1_585_374_743_484_309_629;
    assert!(logger_rules::sane(id, AT));
    assert!(!logger_rules::sane(
        id,
        logger_rules::written_at(id).saturating_sub(1)
    ));
    assert!(!logger_rules::sane(0, AT));
    assert!(!logger_rules::sane(u64::MAX, u64::MAX));

    assert_eq!(logger_rules::plain_name("a\u{0}b\nc"), "abc");
    assert_eq!(
        logger_rules::plain_name(&"ä".repeat(500)).chars().count(),
        120
    );

    let time = "2026-12-24T09:30:00.000+00:00";
    assert_eq!(logger_rules::copied(time).as_deref(), Some(time));
    for time in ["", "yesterday", "2026-12-24T09:30:00Z<b>", "2026"] {
        assert_eq!(logger_rules::copied(time), None, "{time}");
    }
}

#[test]
fn reading_a_log_says_what_became_of_it() {
    let read = logger_rules::Read::default();
    assert_eq!(
        logger_rules::told(&read),
        "That file holds no logged messages"
    );
    assert_eq!(
        logger_rules::told(&logger_rules::Read { added: 1, ..read }),
        "Added 1 message"
    );
    assert_eq!(
        logger_rules::told(&logger_rules::Read {
            added: 340,
            known: 12,
            left_out: 95,
            broken: 3,
        }),
        "Added 340 messages, 12 already there, 95 ignored, too old or too many, 3 not readable"
    );
    assert_eq!(logger_rules::AT_MOST, 10);
}
