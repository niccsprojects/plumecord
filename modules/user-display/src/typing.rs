use std::cell::RefCell;

use crate::sunbird::plugin::settings::{Kind, Spec, SwitchSpec, Value, get as setting};
use crate::sunbird::plugin::tweaks::{Held, take};

struct Part {
    key: &'static str,
    title: &'static str,
    description: &'static str,
    default: bool,
    tweak: &'static str,
}

const PARTS: [Part; 4] = [
    Part {
        key: "showAvatars",
        title: "Show profile pictures",
        description: "Before each name",
        default: true,
        tweak: "typing-avatars",
    },
    Part {
        key: "showRoleColors",
        title: "Show role colors",
        description: "In servers, for people whose role has a color",
        default: true,
        tweak: "typing-role-colors",
    },
    Part {
        key: "alternativeFormatting",
        title: "Name more than three people",
        description: "All but the last two, who are only counted",
        default: true,
        tweak: "typing-others",
    },
    Part {
        key: "amITyping",
        title: "Show yourself",
        description: "While other people can see that you're typing",
        default: false,
        tweak: "typing-myself",
    },
];

thread_local! {
    static HELD: RefCell<[Option<Held>; PARTS.len()]> = const { RefCell::new([const { None }; PARTS.len()]) };
}

pub fn settings() -> Vec<Spec> {
    PARTS
        .iter()
        .map(|part| Spec {
            key: part.key.to_owned(),
            title: part.title.to_owned(),
            description: Some(part.description.to_owned()),
            kind: Kind::Switch(SwitchSpec {
                default: part.default,
                holds: None,
            }),
        })
        .collect()
}

pub fn sync(on: bool) {
    HELD.with_borrow_mut(|held| {
        for (part, held) in PARTS.iter().zip(held) {
            let wanted = on
                && match setting(part.key) {
                    Value::Switch(wanted) => wanted,
                    _ => part.default,
                };
            if wanted != held.is_some() {
                *held = wanted.then(|| take(part.tweak).ok()).flatten();
            }
        }
    });
}
