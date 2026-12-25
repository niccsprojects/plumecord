#[path = "../../../modules/notifications-pings/src/rules.rs"]
mod rules;

use rules::{
    Kind, Mention, Message, OnePing, Places, Replies, Rules, Spot, Unread, Verdict, clipped,
    decide, ids, listed, mark, retyped,
};

const ANNA: u64 = 1;
const BEN: u64 = 2;
const CARL: u64 = 3;

const fn from(author: u64) -> Message {
    Message {
        author,
        own: false,
        kind: Kind::Server,
        mentions_me: false,
        everyone: false,
        answers_me: false,
        keyword: false,
        first_unread: true,
    }
}

fn silence() -> Rules {
    Rules {
        silenced: Some(vec![ANNA]),
        ..Rules::default()
    }
}

fn replies(always: bool) -> Rules {
    Rules {
        replies: Some(Replies {
            always,
            allowed: vec![BEN],
            refused: vec![CARL],
        }),
        ..Rules::default()
    }
}

const fn once() -> OnePing {
    OnePing {
        people: true,
        groups: true,
        mentions: false,
        everyone: false,
        never: Vec::new(),
    }
}

fn one_ping(rule: OnePing) -> Rules {
    Rules {
        one_ping: Some(rule),
        ..Rules::default()
    }
}

const NOTHING: Verdict = Verdict {
    mention: Mention::Keep,
    silenced: false,
    quiet: false,
};
const ADD: Verdict = Verdict {
    mention: Mention::Add,
    ..NOTHING
};
const REMOVE: Verdict = Verdict {
    mention: Mention::Remove,
    ..NOTHING
};
const SILENT: Verdict = Verdict {
    silenced: true,
    ..REMOVE
};
const QUIET: Verdict = Verdict {
    quiet: true,
    ..NOTHING
};

fn check(cases: impl IntoIterator<Item = (&'static str, Rules, Message, Verdict)>) {
    for (what, rules, message, expected) in cases {
        assert_eq!(decide(&rules, &message), expected, "{what}");
    }
}

#[test]
fn mentions_and_replies() {
    let mention = |author| Message {
        mentions_me: true,
        ..from(author)
    };
    let reply = |author| Message {
        answers_me: true,
        ..from(author)
    };
    let pinging = |author| Message {
        mentions_me: true,
        ..reply(author)
    };
    check([
        ("no rules", Rules::default(), pinging(ANNA), NOTHING),
        ("a silenced person", silence(), mention(ANNA), SILENT),
        (
            "a silenced person mentions a role",
            silence(),
            from(ANNA),
            Verdict {
                silenced: true,
                ..NOTHING
            },
        ),
        ("anybody else", silence(), mention(BEN), NOTHING),
        ("replies by default", replies(false), pinging(ANNA), REMOVE),
        (
            "a quiet reply stays so",
            replies(false),
            reply(ANNA),
            NOTHING,
        ),
        ("an allowed person", replies(false), pinging(BEN), NOTHING),
        ("an allowed quiet reply", replies(false), reply(BEN), ADD),
        ("every reply", replies(true), reply(ANNA), ADD),
        ("refused before every", replies(true), pinging(CARL), REMOVE),
        (
            "a mention that is no reply to me",
            replies(false),
            mention(CARL),
            NOTHING,
        ),
        (
            "my own message",
            Rules {
                silenced: Some(vec![ANNA]),
                ..replies(true)
            },
            Message {
                own: true,
                ..reply(ANNA)
            },
            NOTHING,
        ),
    ]);
}

#[test]
fn rules_that_meet() {
    let both = Rules {
        silenced: Some(vec![ANNA]),
        ..replies(true)
    };
    let reply = Message {
        answers_me: true,
        ..from(ANNA)
    };
    let pinging = Message {
        mentions_me: true,
        ..reply
    };
    let keyword = Message {
        keyword: true,
        ..reply
    };
    let all = Rules {
        one_ping: Some(OnePing {
            mentions: true,
            ..once()
        }),
        ..both.clone()
    };
    let later = Message {
        kind: Kind::Person,
        first_unread: false,
        ..pinging
    };
    check([
        (
            "silence before every reply",
            both.clone(),
            reply,
            Verdict {
                silenced: true,
                ..NOTHING
            },
        ),
        (
            "silence takes a reply's ping",
            both.clone(),
            pinging,
            SILENT,
        ),
        (
            "silence before a keyword",
            both,
            keyword,
            Verdict {
                silenced: true,
                ..NOTHING
            },
        ),
        (
            "a refused reply with a keyword",
            replies(false),
            Message {
                author: CARL,
                mentions_me: true,
                ..keyword
            },
            NOTHING,
        ),
        (
            "a silenced mention is none for one ping either",
            all.clone(),
            later,
            Verdict {
                quiet: true,
                ..SILENT
            },
        ),
        (
            "a silenced keyword is no mention",
            all,
            Message {
                keyword: true,
                ..later
            },
            Verdict {
                quiet: true,
                ..SILENT
            },
        ),
    ]);
}

#[test]
fn one_ping_for_each_chat() {
    let later = Message {
        kind: Kind::Person,
        first_unread: false,
        ..from(ANNA)
    };
    let group = Message {
        kind: Kind::Group,
        ..later
    };
    let mention = Message {
        mentions_me: true,
        ..group
    };
    let everyone = Message {
        everyone: true,
        ..group
    };
    let first = Message {
        first_unread: true,
        ..later
    };
    let server = Message {
        kind: Kind::Server,
        ..later
    };
    let people = OnePing {
        groups: false,
        ..once()
    };
    let groups = OnePing {
        people: false,
        ..once()
    };
    let mentions = OnePing {
        mentions: true,
        ..once()
    };
    let all = OnePing {
        everyone: true,
        ..once()
    };
    let never = OnePing {
        never: vec![ANNA],
        ..once()
    };
    check([
        ("the first", one_ping(once()), first, NOTHING),
        ("a later one", one_ping(once()), later, QUIET),
        ("a later one in a group", one_ping(once()), group, QUIET),
        ("servers", one_ping(once()), server, NOTHING),
        (
            "a group, only people",
            one_ping(people.clone()),
            group,
            NOTHING,
        ),
        ("a person, only people", one_ping(people), later, QUIET),
        (
            "a person, only groups",
            one_ping(groups.clone()),
            later,
            NOTHING,
        ),
        ("a group, only groups", one_ping(groups), group, QUIET),
        ("a mention", one_ping(once()), mention, QUIET),
        (
            "a mention let through",
            one_ping(mentions),
            mention,
            NOTHING,
        ),
        ("everyone", one_ping(once()), everyone, QUIET),
        ("everyone let through", one_ping(all), everyone, NOTHING),
        ("somebody always heard", one_ping(never), later, NOTHING),
    ]);
}

#[test]
fn a_chat_rings_again_once_it_was_read() {
    let mut chats = Unread::new();
    assert!(chats.arrived(7, 100));
    assert!(chats.arrived(7, 100), "the same message again");
    assert!(!chats.arrived(7, 101));
    assert!(chats.arrived(8, 102), "another chat");

    chats.read(7, 99);
    assert!(!chats.arrived(7, 103), "only older ones were read");
    chats.read(7, 103);
    assert!(chats.arrived(7, 104));

    chats.read(7, 104);
    chats.marked_unread(7, 103);
    assert!(!chats.arrived(7, 105), "marked unread by hand");
    chats.read(7, 105);
    assert!(chats.arrived(7, 106));

    let mut chats = Unread::new();
    assert!(chats.arrived(9, 50));
    chats.left_over([(9, 40), (10, 40)]);
    assert!(chats.arrived(9, 50), "what came meanwhile stays first");
    assert!(!chats.arrived(10, 51), "unread since before the start");
    chats.read(10, 51);
    assert!(chats.arrived(10, 52));
}

#[test]
fn a_right_click_changes_a_typed_list() {
    let typed = "1, 2 3,x";
    assert_eq!(ids(typed), [1, 2, 3]);
    assert_eq!(listed(typed, ""), [1, 2, 3]);

    let marked = mark(typed, "", 4, true);
    assert_eq!(listed(typed, &marked), [1, 2, 3, 4]);
    let marked = mark(typed, &marked, 2, false);
    assert_eq!(listed(typed, &marked), [1, 3, 4]);
    let marked = mark(typed, &marked, 2, true);
    assert_eq!(marked, "+4", "a typed one needs no mark");
    assert_eq!(mark(typed, &marked, 4, false), "");

    let marked = mark(typed, "+4", 1, false);
    assert_eq!(listed(typed, &retyped(&marked)), [1, 2, 3, 4]);
}

#[test]
fn a_keyword_counts_where_its_lists_say() {
    const CHANNEL: u64 = 10;
    const SERVER: u64 = 20;
    const ELSEWHERE: u64 = 30;
    let spot = Spot {
        author: ANNA,
        bot: false,
        channel: CHANNEL,
        server: Some(SERVER),
    };
    let bot = Spot { bot: true, ..spot };
    let direct = Spot {
        server: None,
        ..spot
    };
    let none: &[u64] = &[];
    for (what, only, not, only_wins, spot, expected) in [
        ("no lists", none, none, false, spot, true),
        ("only this server", &[SERVER], none, false, spot, true),
        ("only this channel", &[CHANNEL], none, false, spot, true),
        ("only this person", &[ANNA], none, false, spot, true),
        ("only elsewhere", &[ELSEWHERE], none, false, spot, false),
        ("not elsewhere", none, &[ELSEWHERE], false, spot, true),
        ("not this server", none, &[SERVER], false, spot, false),
        (
            "not this server, in a chat",
            none,
            &[SERVER],
            false,
            direct,
            true,
        ),
        (
            "only this server, in a chat",
            &[SERVER],
            none,
            false,
            direct,
            false,
        ),
        ("both lists", &[ANNA], &[SERVER], false, spot, false),
        (
            "both lists, only wins",
            &[ANNA],
            &[SERVER],
            true,
            spot,
            true,
        ),
        (
            "refused, only wins",
            &[ELSEWHERE],
            &[SERVER],
            true,
            spot,
            false,
        ),
        ("a bot", none, none, false, bot, false),
        (
            "a bot in a picked server",
            &[SERVER],
            none,
            false,
            bot,
            false,
        ),
        ("a picked bot", &[ANNA], none, false, bot, true),
    ] {
        let places = Places {
            only,
            not,
            only_wins,
            skip_bots: true,
        };
        assert_eq!(places.take(&spot), expected, "{what}");
    }
    let places = Places {
        only: none,
        not: none,
        only_wins: false,
        skip_bots: false,
    };
    assert!(places.take(&bot), "bots count when asked to");
}

#[test]
fn long_texts_are_cut_between_letters() {
    assert_eq!(clipped("\u{e4}\u{f6}\u{fc}", 2), "\u{e4}\u{f6}");
    assert_eq!(clipped("abc", 3), "abc");
}
