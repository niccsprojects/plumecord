#[path = "../../../modules/command-palette/tests/harness.rs"]
mod command_palette;
#[path = "../../../modules/composer-commands/tests/harness.rs"]
mod composer_commands;
#[path = "../../../modules/declutter/tests/harness.rs"]
mod declutter;
#[path = "../../../modules/expressions/tests/harness.rs"]
mod expressions;
#[path = "../../../modules/filters-blocking/tests/harness.rs"]
mod filters_blocking;
#[path = "../../../modules/links-embeds/tests/harness.rs"]
mod links_embeds;
#[path = "../../../modules/media-viewer/tests/harness.rs"]
mod media_viewer;
#[path = "../../../modules/message-actions/tests/harness.rs"]
mod message_actions;
#[path = "../../../modules/message-logger/tests/harness.rs"]
mod message_logger;
#[path = "../../../modules/notifications-pings/tests/harness.rs"]
mod notifications_pings;
#[path = "../../../modules/privacy-shield/tests/harness.rs"]
mod privacy_shield;
#[path = "../../../modules/profiles-friends/tests/harness.rs"]
mod profiles_friends;
#[path = "../../../modules/reading/tests/harness.rs"]
mod reading;
#[path = "../../../modules/server-tools/tests/harness.rs"]
mod server_tools;
#[path = "../../../modules/sound-studio/tests/harness.rs"]
mod sound_studio;
#[path = "../../../modules/uploads/tests/harness.rs"]
mod uploads;
#[path = "../../../modules/user-display/tests/harness.rs"]
mod user_display;

mod settings_belong_to_a_toggle {
    macro_rules! check {
        ($($name:ident: $folder:literal),* $(,)?) => {$(
            mod $name {
                plugin_harness::scenario!(settings, |app| {
                    let manifest = plumecord_manifest::parse(include_str!(concat!(
                        "../../../modules/",
                        $folder,
                        "/module.toml"
                    )))
                    .expect("the manifest parses");
                    let plugin = phoenix_runtime::plugins()
                        .into_iter()
                        .find(|plugin| plugin.name == $folder)
                        .expect("the module runs");
                    assert!(app.running());
                    let keys = plugin.settings.iter().map(|setting| setting.key.as_str());
                    assert_eq!(
                        manifest.unclaimed(keys),
                        Vec::<&str>::new(),
                        "these settings show on every toggle's page, list them under one"
                    );
                });
            }
        )*

            #[test]
            fn every_module_is_listed() {
                let listed = [$($folder),*];
                let modules = concat!(env!("CARGO_MANIFEST_DIR"), "/../../modules");
                for entry in std::fs::read_dir(modules).expect("the modules are there") {
                    let folder = entry.expect("a folder").path();
                    let name = folder.file_name().and_then(|name| name.to_str()).unwrap_or_default();
                    assert!(
                        listed.contains(&name) || !folder.join("Cargo.toml").exists(),
                        "{name} is missing below"
                    );
                }
            }
        };
    }

    check! {
        command_palette: "command-palette",
        composer_commands: "composer-commands",
        declutter: "declutter",
        expressions: "expressions",
        filters_blocking: "filters-blocking",
        links_embeds: "links-embeds",
        media_viewer: "media-viewer",
        message_actions: "message-actions",
        message_logger: "message-logger",
        notifications_pings: "notifications-pings",
        privacy_shield: "privacy-shield",
        profiles_friends: "profiles-friends",
        reading: "reading",
        server_tools: "server-tools",
        sound_studio: "sound-studio",
        uploads: "uploads",
        user_display: "user-display",
    }
}
