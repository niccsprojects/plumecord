mod media;

use std::cell::RefCell;

use plumecord_sdk::{Status, Switchboard, Unavailable};
use sunbird::plugin::entities::Message;
use sunbird::plugin::log::{Level, write};
use sunbird::plugin::settings::{Kind, Spec, SwitchSpec, Value, get as setting};
use sunbird::plugin::tweaks::{Held as Switch, take};
use sunbird::plugin::types::Icon;
use sunbird::plugin::ui::{Action, Choice, MessageAction, add_message_action, open_url};

include!(concat!(env!("OUT_DIR"), "/module.rs"));

#[derive(Clone, Copy, sunbird_sdk::Tag)]
enum Hook {
    Voice,
}

#[expect(
    dead_code,
    reason = "a switch or menu row stays in place while its toggle holds it"
)]
enum Held {
    Switch(Switch),
    VoiceRow(Action),
}

struct Extra {
    toggle: Toggle,
    key: &'static str,
    switch: &'static str,
    title: &'static str,
    description: &'static str,
    default: bool,
}

const EXTRAS: [Extra; 3] = [
    Extra {
        toggle: Toggle::NoMosaic,
        key: "inlineVideo",
        switch: "inline-video",
        title: "Play videos inline",
        description: "Videos play in the message, not in the media viewer",
        default: true,
    },
    Extra {
        toggle: Toggle::FixImagesQuality,
        key: "originalImagesInChat",
        switch: "original-images-in-chat",
        title: "Original images in chat",
        description: "Images in messages load full size too, uses more data and memory",
        default: false,
    },
    Extra {
        toggle: Toggle::ImageFilename,
        key: "showFullUrl",
        switch: "image-full-url",
        title: "Show full link",
        description: "The whole link instead of the file name",
        default: false,
    },
];

thread_local! {
    static SWITCHBOARD: RefCell<Switchboard<Toggle, Held>> = RefCell::new(Switchboard::new());
    static HELD_EXTRAS: RefCell<[Option<Switch>; EXTRAS.len()]> = const { RefCell::new([const { None }; EXTRAS.len()]) };
}

fn settings() -> Vec<Spec> {
    EXTRAS
        .iter()
        .map(|extra| Spec {
            key: extra.key.to_owned(),
            title: extra.title.to_owned(),
            description: Some(extra.description.to_owned()),
            kind: Kind::Switch(SwitchSpec {
                default: extra.default,
                holds: None,
            }),
        })
        .collect()
}

fn voice_row() -> MessageAction {
    MessageAction {
        row: Choice {
            label: "Download voice message".to_owned(),
            icon: Some(Icon::Mana("Download".to_owned())),
            danger: false,
        },
        priority: 0,
        conditional: true,
        children: Vec::new(),
    }
}

fn enable(toggle: Toggle) -> Result<Held, Unavailable> {
    let (switch, missing) = match toggle {
        Toggle::FixImagesQuality => (
            "original-images",
            "Discord's image links could not be changed in this Discord build, so images load at Discord's size",
        ),
        Toggle::NoMosaic => (
            "no-mosaic",
            "the image grid of messages was not found in this Discord build, so Discord's grid stays",
        ),
        Toggle::ImageLink => (
            "keep-image-links",
            "the rule that hides image links was not found in this Discord build, so they stay hidden",
        ),
        Toggle::ImageFilename => (
            "image-filename",
            "the images of messages were not found in this Discord build, so they show no name",
        ),
        Toggle::VoiceDownload => (
            "voice-download",
            "neither the voice message player nor the message menu was found in this Discord build",
        ),
    };
    match take(switch) {
        Ok(held) => Ok(Held::Switch(held)),
        Err(_) if toggle == Toggle::VoiceDownload => {
            add_message_action(Hook::Voice.into(), &voice_row())
                .map(Held::VoiceRow)
                .map_err(|_| missing.into())
        }
        Err(_) => Err(missing.into()),
    }
}

fn sync() -> Status {
    SWITCHBOARD.with_borrow_mut(|switchboard| {
        let status = switchboard.sync(host::wanted, enable);
        HELD_EXTRAS.with_borrow_mut(|held| {
            for (extra, held) in EXTRAS.iter().zip(held) {
                let wanted = switchboard.is_on(extra.toggle)
                    && matches!(setting(extra.key), Value::Switch(true));
                if !wanted {
                    *held = None;
                } else if held.is_none() {
                    *held = take(extra.switch)
                        .inspect_err(|err| {
                            write(Level::Warn, &format!("{}: {}", extra.switch, err.name()));
                        })
                        .ok();
                }
            }
        });
        status
    })
}

fn recording(message: &Message) -> Option<String> {
    if !media::is_voice_message(message.encode_flags(message.flags())) {
        return None;
    }
    message.attachments().first()?.url()
}

struct Module;

module! {
    tags: Hook,
    impl Plugin for Module {
        async fn init() -> Result<(), String> {
            host::define(settings());
            host::report(&sync());
            Ok(())
        }

        async fn setting_changed(_key: String, _value: Value) {
            host::report(&sync());
        }

        async fn account_switched(_user: u64) {
            host::report(&sync());
        }

        fn action_visible(_tag: Hook, message: &Message) -> bool {
            recording(message).is_some()
        }

        async fn message_action(_tag: Hook, _child: Option<u32>, message: &Message) {
            if let Some(url) = recording(message)
                && let Err(err) = open_url(&url)
            {
                write(Level::Warn, &format!("voice download: {err:?}"));
            }
        }
    }
}
