use std::time::Duration;

use phoenix_runtime::{FolderAct, MenuTarget, MountSlot, Tweak};
use plugin_harness::{App, Event, scenario};
use serde_json::json;

const FOLDERS: &str = "BetterFolders";
const PLAIN: &str = "PlainFolderIcon";
const HIDE: &str = "HideServers";
const SERVER: u64 = 5_000;
const CHANNEL: u64 = 6_000;
const SETTLED: Duration = Duration::from_secs(10);

fn mentions(app: &App, count: u32) {
    app.store(
        "read_states",
        &format!("{CHANNEL:020}"),
        &json!({ "mention_count": count }),
    );
}

fn is_hidden(app: &App) -> bool {
    app.tweaks().contains(&Tweak::HideServer(SERVER))
}

scenario!(folders_change_only_while_their_toggles_are_on, |app| {
    assert_eq!(app.tweaks(), []);
    app.setting(PLAIN).switch(true);
    assert_eq!(app.tweaks(), [Tweak::PlainFolderIcons]);
    app.setting(PLAIN).switch(false);
    app.setting(FOLDERS).switch(true);
    assert_eq!(app.tweaks(), [Tweak::FolderColumn]);
    app.setting("closeOthers").switch(true);
    app.setting("sidebar").switch(false);
    assert_eq!(app.tweaks(), [Tweak::Folders(FolderAct::CloseOthers)]);
    app.setting(FOLDERS).switch(false);
    assert_eq!(app.tweaks(), []);
});

scenario!(a_hidden_server_is_never_lost, |app| {
    app.store(
        "guilds",
        &format!("{SERVER:020}"),
        &json!({ "properties": { "name": "Home" } }),
    );
    app.store(
        "channels",
        &format!("{SERVER:020}:{CHANNEL:020}"),
        &json!({ "id": CHANNEL.to_string(), "type": 0 }),
    );
    mentions(app, 1);
    app.setting(HIDE).switch(true);
    app.menu_row(MenuTarget::Guild, "Hide Server").press(SERVER);
    assert!(is_hidden(app));

    app.setting(HIDE).switch(false);
    assert_eq!(app.tweaks(), []);
    app.setting(HIDE).switch(true);
    assert!(is_hidden(app));

    mentions(app, 2);
    let message = json!({
        "id": "7000",
        "channel_id": CHANNEL.to_string(),
        "guild_id": SERVER.to_string(),
        "author": { "id": "8000", "username": "anna" },
        "content": "",
        "mentions": [{ "id": app.me().to_string(), "username": "me" }],
    });
    app.gateway_json(Event::MessageCreate, &message.to_string());
    app.elapse(SETTLED);
    assert!(!is_hidden(app));

    app.menu_row(MenuTarget::Guild, "Hide Server").press(SERVER);
    assert!(is_hidden(app));
    app.button(MountSlot::ServerListEnd).press();
    let page = app.page();
    let show = page.buttons().iter().position(|label| *label == "Show");
    page.press(show.unwrap());
    assert!(!is_hidden(app));
});
