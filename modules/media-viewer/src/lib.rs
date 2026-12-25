mod files;
mod gifs;
mod zip;

use std::cell::RefCell;

use exports::sunbird::plugin::rewrite_handler::Verdict;
use exports::sunbird::plugin::ui_handler::Event;
use plumecord_sdk::{Status, Switchboard, Unavailable};
use sunbird::plugin::discord::{Request, Response};
use sunbird::plugin::entities::{Body, Message, MessageFlags};
use sunbird::plugin::gateway::Payload;
use sunbird::plugin::log::{Level, write};
use sunbird::plugin::settings::{Spec, Value, get as setting};
use sunbird::plugin::tweaks::{Held as Switch, take};
use sunbird::plugin::types::Place;
use sunbird::plugin::ui::{Action, add_message_action, open_url};

use gifs::Gifs;

include!(concat!(env!("OUT_DIR"), "/module.rs"));

plumecord_sdk::fields!(crate::sunbird::plugin);
plumecord_sdk::parts!(crate::sunbird::plugin);
plumecord_sdk::json!(crate::sunbird::plugin);
plumecord_sdk::rows!(crate::sunbird::plugin);

plumecord_sdk::tags! {
    enum Hook {
        Voice,
        Zip,
        ZipDialog,
        ZipPart,
        ZipCopy,
        ZipSave,
        Gif,
        ..ZipLink
    }
}

impl Hook {
    const LINKS: u32 = 1 << 30;
}

#[expect(
    dead_code,
    reason = "a switch or menu row stays in place while its toggle holds it"
)]
enum Held {
    Switch(Switch),
    VoiceRow(Action),
    Zip(Action, Switch),
    Gifs(Gifs),
    Zoom(String, Switch),
}

const ZOOM: &str = "zoomMultiplier";
const ZOOMS: std::ops::RangeInclusive<u8> = 2..=16;
const DEFAULT_ZOOM: u8 = 4;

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
        title: "Play videos in the message",
        description: "Not in the media viewer",
        default: true,
    },
    Extra {
        toggle: Toggle::FixImagesQuality,
        key: "originalImagesInChat",
        switch: "original-images-in-chat",
        title: "Uncompressed images in chat",
        description: "Sharper, but uses more data and memory",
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

fn zoom() -> String {
    match setting(ZOOM) {
        Value::Text(zoom) if zoom.parse().is_ok_and(|zoom| ZOOMS.contains(&zoom)) => zoom,
        _ => DEFAULT_ZOOM.to_string(),
    }
}

fn zoom_setting() -> Spec {
    let zooms = ZOOMS.map(|zoom| (zoom.to_string(), format!("{zoom} times")));
    let options = zooms.collect::<Vec<_>>();
    let options = options
        .iter()
        .map(|(value, label)| (value.as_str(), label.as_str()))
        .collect::<Vec<_>>();
    fields::select_from(
        ZOOM,
        "Largest zoom",
        "Discord stops at 2 times",
        &options,
        &DEFAULT_ZOOM.to_string(),
    )
}

fn settings() -> Vec<Spec> {
    EXTRAS
        .iter()
        .map(|extra| fields::switch(extra.key, extra.title, extra.description, extra.default))
        .chain([zoom_setting()])
        .collect()
}

fn zip_button() -> Result<Held, Unavailable> {
    const MISSING: &str = "the file attachments were not found in this Discord version";
    let action = add_message_action(
        Hook::Zip.into(),
        &rows::row("Preview ZIP", Some("ChevronSmallDown")),
    )
    .map_err(|_| Unavailable::from(MISSING))?;
    take(&format!("attachment-fold-{}", u32::from(Hook::Zip)))
        .map(|arrow| Held::Zip(action, arrow))
        .map_err(|_| MISSING.into())
}

fn enable(toggle: Toggle) -> Result<Held, Unavailable> {
    let (switch, missing) = match toggle {
        Toggle::ZipPreview => return zip_button(),
        Toggle::BetterGifAltText => {
            return gifs::hook().map(Held::Gifs).map_err(|_| {
                "messages could not be read in this Discord version, so GIFs get no description"
                    .into()
            });
        }
        Toggle::UnlockedAvatarZoom => {
            let zoom = zoom();
            return take(&format!("avatar-crop-zoom-{zoom}"))
                .map(|held| Held::Zoom(zoom, held))
                .map_err(|_| {
                    "the crop step was not found in this Discord version, so it zooms 2 times"
                        .into()
                });
        }
        Toggle::FixImagesQuality => (
            "original-images",
            "Discord's image links could not be changed in this Discord version, so images load at Discord's size",
        ),
        Toggle::NoMosaic => (
            "no-mosaic",
            "the image grid of messages was not found in this Discord version, so Discord's grid stays",
        ),
        Toggle::ImageLink => (
            "keep-image-links",
            "the rule that hides image links was not found in this Discord version, so they stay hidden",
        ),
        Toggle::ImageFilename => (
            "image-filename",
            "the images of messages were not found in this Discord version, so they show no name",
        ),
        Toggle::DirectFileDownload => (
            "save-linked-files",
            "the step that opens a link was not found in this Discord version, so files open in your browser",
        ),
        Toggle::VoiceDownload => (
            "voice-download",
            "neither the voice message player nor the message menu was found in this Discord version",
        ),
    };
    match take(switch) {
        Ok(held) => Ok(Held::Switch(held)),
        Err(_) if toggle == Toggle::VoiceDownload => {
            let row = rows::row("Download voice message", Some("Download"));
            add_message_action(Hook::Voice.into(), &row)
                .map(Held::VoiceRow)
                .map_err(|_| missing.into())
        }
        Err(_) => Err(missing.into()),
    }
}

fn sync() -> Status {
    SWITCHBOARD.with_borrow_mut(|switchboard| {
        let zooms = Toggle::UnlockedAvatarZoom;
        let picked = zoom();
        if matches!(switchboard.held(zooms), Some(Held::Zoom(held, _)) if *held != picked) {
            switchboard.sync(|toggle| toggle != zooms && host::wanted(toggle), enable);
        }
        let status = switchboard.sync(host::wanted, enable);
        if !switchboard.is_on(Toggle::ZipPreview) {
            zip::close();
        }
        HELD_EXTRAS.with_borrow_mut(|held| {
            for (extra, held) in EXTRAS.iter().zip(held) {
                let wanted = switchboard.is_on(extra.toggle) && fields::is_on(extra.key);
                host::hold(held, wanted, extra.switch);
            }
        });
        status
    })
}

fn recording(message: &Message) -> Option<String> {
    if !message.flags().contains(MessageFlags::IS_VOICE_MESSAGE) {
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

        fn action_visible(tag: Hook, message: &Message) -> bool {
            match tag {
                Hook::Zip => zip::shows_on(message),
                Hook::Voice => recording(message).is_some(),
                _ => false,
            }
        }

        fn rewrite(_tag: Hook, payload: &Payload) -> Verdict {
            if let Some(message) = payload.message() {
                gifs::describe(&message);
            }
            Verdict::Keep
        }

        async fn discord_rewrite_response(
            _tag: Hook,
            _request: Request,
            status: u16,
            body: &Body,
        ) -> Option<Response> {
            if status == 200 {
                gifs::describe_all(body);
            }
            None
        }

        async fn ui_event(tag: Hook, event: Event, _place: Place) {
            zip::event(tag, &event).await;
        }

        async fn message_action(tag: Hook, _child: Option<u32>, message: &Message) {
            if tag == Hook::Zip {
                zip::toggle(message).await;
                return;
            }
            if let Some(url) = recording(message)
                && let Err(err) = open_url(&url)
            {
                write(Level::Warn, &format!("voice download: {err:?}"));
            }
        }
    }
}
