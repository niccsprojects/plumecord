use phoenix_runtime::{MenuTarget, MountSlot, Tweak};
use plugin_harness::{Api, Method, scenario};
use serde_json::{Value, json};

const TOP: &str = "JumpToTop";
const ROWS: &str = "JumpTo";
const FIRST: &str = "Jump To First Message";
const LAST: &str = "Jump To Last Message";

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
