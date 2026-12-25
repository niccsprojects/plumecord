use phoenix_runtime::{MenuTarget, MountSlot, Tweak};
use plugin_harness::{Api, Message, Method, scenario};
use serde_json::{Value, json};

const TOP: &str = "JumpToTop";
const ROWS: &str = "JumpTo";
const KEEP: &str = "KeepCurrentChannel";
const FIRST: &str = "Jump To First Message";
const LAST: &str = "Jump To Last Message";
const HER: u64 = 420;
const UNKNOWN: u64 = 1_100_000_000_003;

fn messages(channel: u64, query: &str) -> Api {
    Api::Other {
        method: Method::Get,
        path: format!("/channels/{channel}/messages?{query}"),
    }
}

fn oldest(channel: u64) -> Api {
    messages(channel, "after=0&limit=1")
}

fn found(id: u64) -> Value {
    json!([{ "id": id.to_string() }])
}

fn link(server: u64, channel: u64, message: u64) -> String {
    format!("https://discord.com/channels/{server}/{channel}/{message}")
}

scenario!(off_adds_no_button_and_no_rows, |app| {
    assert_eq!(app.tweaks(), []);
    assert!(!app.has_menu_row(MenuTarget::Channel, FIRST));
    for on in [true, false] {
        app.setting(TOP).switch(on);
        app.setting(ROWS).switch(on);
    }
    assert_eq!(app.tweaks(), []);
    assert!(!app.has_menu_row(MenuTarget::Channel, FIRST));
    assert!(app.requests().is_empty());
});

scenario!(
    the_arrow_goes_to_the_oldest_message_of_its_own_chat,
    |app| {
        let server = app.server();
        let (open, thread, dm) = (server.channel().open(), server.channel(), app.dm());
        app.setting(TOP).switch(true);
        assert_eq!(app.tweaks(), [Tweak::JumpLinks]);
        let arrow = app.button(MountSlot::HeaderStart);
        assert_eq!(arrow.label(), "Jump To Top");
        assert!(app.requests().is_empty());

        for (channel, id) in [(open, 50), (thread, 60), (dm, 70)] {
            app.answer(oldest(channel.id()), 200, &found(id));
            arrow.press_in(channel.id());
        }
        assert_eq!(
            app.opened(),
            [
                link(server.id(), open.id(), 50),
                link(server.id(), thread.id(), 60),
                format!("https://discord.com/channels/@me/{}/70", dm.id()),
            ]
        );
        assert_eq!(app.requests().len(), 3);
    }
);

scenario!(a_chat_without_a_message_to_go_to_says_why, |app| {
    let (empty, closed) = (app.server().channel().id(), app.dm().id());
    app.setting(TOP).switch(true);
    let arrow = app.button(MountSlot::HeaderStart);
    app.answer(oldest(empty), 200, &json!([]));
    app.answer(oldest(closed), 403, &json!({}));
    app.answer(oldest(UNKNOWN), 200, &found(70));
    for channel in [empty, closed, UNKNOWN] {
        arrow.press_in(channel);
    }
    assert!(app.opened().is_empty());
    assert_eq!(
        app.toasts(),
        [
            "There are no messages here",
            "You can't read the messages there",
            "Couldn't jump there",
        ]
    );
});

scenario!(a_channel_that_holds_no_messages_says_so, |app| {
    let forum = app.server().channel().id();
    app.setting(ROWS).switch(true);
    app.answer(oldest(forum), 400, &json!({ "code": 50_024 }));
    app.menu_row(MenuTarget::Channel, FIRST).press(forum);
    assert!(app.opened().is_empty());
    assert_eq!(app.toasts(), ["This channel has no messages to jump to"]);
});

scenario!(rows_on_a_forum_go_to_the_post_that_is_open, |app| {
    let server = app.server();
    let (forum, news) = (server.channel().id(), server.channel().id());
    let post = server.channel().open().id();
    let put = |id: u64, kind: u8, parent: Option<u64>| {
        app.store(
            "channels",
            &format!("{:020}:{id:020}", server.id()),
            &json!({
                "id": id.to_string(),
                "guild_id": server.id().to_string(),
                "type": kind,
                "parent_id": parent.map(|parent| parent.to_string()),
            }),
        );
    };
    put(forum, 15, None);
    put(news, 0, None);
    put(post, 11, Some(forum));
    app.setting(ROWS).switch(true);
    app.answer(oldest(post), 200, &found(60));
    app.answer(oldest(news), 200, &found(70));

    app.menu_row(MenuTarget::Channel, FIRST).press(forum);
    app.menu_row(MenuTarget::Channel, FIRST).press(news);
    assert_eq!(
        app.opened(),
        [link(server.id(), post, 60), link(server.id(), news, 70)]
    );
});

scenario!(rows_on_a_channel_go_to_both_ends, |app| {
    let server = app.server();
    let channel = server.channel().id();
    app.setting(ROWS).switch(true);
    let held = app.tweaks();
    assert!(held.contains(&Tweak::JumpLinks));
    let also_in = held
        .iter()
        .filter(|held| matches!(held, Tweak::ChannelAction(_)));
    assert_eq!(also_in.count(), 2);

    app.answer(oldest(channel), 200, &found(50));
    app.answer(messages(channel, "limit=1"), 200, &found(99));
    app.menu_row(MenuTarget::Channel, FIRST).press(channel);
    app.menu_row(MenuTarget::Channel, LAST).press(channel);
    assert_eq!(
        app.opened(),
        [50, 99].map(|id| link(server.id(), channel, id))
    );
});

scenario!(rows_on_a_message_go_by_its_author, |app| {
    let server = app.server();
    let channel = server.channel().id();
    let search = |order: &str| Api::Other {
        method: Method::Get,
        path: format!(
            "/guilds/{}/messages/search?author_id={HER}&channel_id={channel}\
             &sort_by=timestamp&sort_order={order}&include_nsfw=true",
            server.id()
        ),
    };
    let hits = |id: u64| {
        json!({ "messages": [[
            { "id": "1" },
            { "id": id.to_string(), "hit": true },
        ]] })
    };
    app.setting(ROWS).switch(true);
    let message = Message::new(80)
        .by(HER)
        .in_server(server)
        .in_channel(channel);
    let press = |label: &str| {
        let row = app.action_labeled(label);
        assert!(row.shown_on(&message));
        row.press(&message);
    };
    app.answer(search("asc"), 200, &hits(51));
    app.answer(search("desc"), 200, &hits(98));
    press(FIRST);
    press(LAST);
    assert_eq!(
        app.opened(),
        [51, 98].map(|id| link(server.id(), channel, id))
    );

    app.answer(search("asc"), 200, &json!({ "messages": [] }));
    press(FIRST);
    app.answer(search("asc"), 202, &json!({ "retry_after": 2 }));
    press(FIRST);
    assert_eq!(app.opened().len(), 2);
    assert_eq!(
        app.toasts(),
        [
            "No messages found from this person in this channel",
            "Discord is still getting its search ready, try again in a moment",
        ]
    );
});

scenario!(messages_in_a_dm_get_no_rows, |app| {
    app.setting(ROWS).switch(true);
    assert!(!app.action_labeled(FIRST).shown_on(&Message::new(50)));
});

scenario!(missing_places_say_so, |app| {
    app.refuse("header-start");
    app.refuse("channel-action-1");
    app.setting(TOP).switch(true);
    app.setting(ROWS).switch(true);
    assert_eq!(app.tweaks(), []);
    assert!(!app.has_menu_row(MenuTarget::Channel, FIRST));
    assert!(app.running());
    let stored = app.stored();
    for text in [
        "The bar over the chat was not found in this Discord version",
        "Not all menus on channels and DMs were found in this Discord version",
    ] {
        assert!(stored.contains(text), "{text}");
    }
});

scenario!(the_channel_is_kept_only_while_the_toggle_is_on, |app| {
    assert_eq!(app.tweaks(), []);
    app.setting(KEEP).switch(true);
    assert_eq!(app.tweaks(), [Tweak::KeepChannel]);
    app.setting(KEEP).switch(false);
    assert_eq!(app.tweaks(), []);
});
