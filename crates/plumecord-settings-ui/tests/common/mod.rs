#![allow(dead_code)]

use std::collections::BTreeMap;

use plumecord_manifest::{Grant, Index};
use plumecord_settings_ui::model::PluginView;
use serde_json::json;

pub fn index() -> Index {
    let index = json!({
        "schema": 1,
        "modules": [
            {
                "id": "privacy-shield",
                "name": "Privacy Shield",
                "summary": "Blocks tracking and analytics",
                "tier": "P0",
                "version": "0.1.0",
                "authors": [],
                "toggle": [
                    {
                        "id": "NoTelemetry",
                        "title": "Block Discord analytics",
                        "description": "Stops analytics events",
                        "shows": "Nothing on screen, from the moment it is on",
                        "risk": ["sends-requests"],
                        "default": false,
                        "status": "shipped",
                        "upstream": { "source": "vencord", "plugin": "NoTrack", "authors": ["Vendicated", "Sqaaakoi"] },
                        "backend": { "sunbird-plugin": { "name": "no-telemetry", "grants": ["discord_write"] } }
                    },
                    {
                        "id": "ClearUrls",
                        "title": "Clean links",
                        "description": "Removes tracking parameters",
                        "shows": "Links in chat lose their tracking parts",
                        "risk": ["reads-data"],
                        "default": false,
                        "status": "shipped",
                        "backend": { "sunbird-plugin": { "name": "clear-urls", "grants": ["rewrite", "messages"] } }
                    },
                    {
                        "id": "LaterToggle",
                        "title": "Later toggle",
                        "description": "",
                        "risk": ["third-party"],
                        "default": false,
                        "status": "planned",
                        "upstream": { "source": "vencord", "plugin": "LaterToggle" }
                    }
                ]
            },
            {
                "id": "message-actions",
                "name": "Message Actions",
                "summary": "Extra things to do with messages",
                "tier": "P1",
                "version": "0.1.0",
                "authors": [],
                "grants": ["discord_write"],
                "toggle": [
                    {
                        "id": "QuickReply",
                        "title": "Quick reply",
                        "description": "Reply with one click",
                        "shows": "A Reply button on every message",
                        "risk": ["sends-requests"],
                        "default": false,
                        "status": "shipped",
                        "upstream": { "source": "equicord", "plugin": "QuickReply" }
                    },
                    {
                        "id": "PaidThemes",
                        "title": "Paid themes",
                        "description": "Unlocks themes Discord sells",
                        "shows": "Every theme in Appearance settings",
                        "risk": ["sends-requests", "account-risk"],
                        "default": false,
                        "paid-unlock": true,
                        "status": "shipped"
                    },
                    {
                        "id": "ReadAll",
                        "title": "Mark all read",
                        "description": "Marks every server read",
                        "shows": "A button under Home in the server list",
                        "risk": ["sends-requests"],
                        "default": true,
                        "status": "shipped"
                    }
                ]
            }
        ]
    });
    Index::from_json(&serde_json::to_vec(&index).unwrap()).unwrap()
}

pub fn plugin(name: &str, on: bool, grants: &[Grant]) -> PluginView {
    PluginView {
        name: name.to_owned(),
        on,
        bundled: true,
        grants: grants.iter().copied().collect(),
        ..PluginView::default()
    }
}

pub fn module(name: &str, on: bool, switches: &[(&str, bool)]) -> PluginView {
    PluginView {
        switches: switches
            .iter()
            .map(|(key, on)| ((*key).to_owned(), *on))
            .collect::<BTreeMap<_, _>>(),
        ..plugin(name, on, &[Grant::DiscordWrite])
    }
}

pub fn installed() -> Vec<PluginView> {
    vec![
        plugin("no-telemetry", true, &[Grant::DiscordWrite]),
        plugin("clear-urls", false, &[Grant::Rewrite, Grant::Messages]),
        module(
            "message-actions",
            true,
            &[("QuickReply", true), ("ReadAll", false)],
        ),
    ]
}
