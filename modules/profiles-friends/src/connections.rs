use std::cell::RefCell;
use std::collections::HashMap;

use crate::fields;
use crate::json::{flag, items, text};
use crate::sunbird::plugin::discord::{Endpoint, Interceptor, Method, Route, observe};
use crate::sunbird::plugin::json::Value as Json;
use crate::sunbird::plugin::settings::{Spec, Value, get as setting};
use crate::sunbird::plugin::ui::{
    Decorator, Glyph, GlyphArt, Piece, Rendered, add_profile_section, copy, open_url, toast,
};

pub const TITLE: &str = "Connections";
const ICON_SIZE: &str = "iconSize";
const ICON_SPACING: &str = "iconSpacing";
const IN_FULL: &str = "showOnModal";
const COMPACT: &str = "compact";
const COZY: &str = "cozy";
const ROOMY: &str = "roomy";
const DEFAULT_SIZE: f64 = 32.0;
const SMALLEST: f64 = 8.0;
const LARGEST: f64 = 128.0;
const MOST_PEOPLE: usize = 1_000;
const BEFORE_REVIEWS: i32 = -1;
const ACCOUNT: &str = "sunbird:account/";
const VERIFIED: &str = "sunbird:verified";
const OPENS: &str = "sunbird:opens";
const NAME: &str = "sunbird:username/";
const OPAQUE: u32 = 0xFF00_0000;

#[derive(Clone, PartialEq, Eq)]
struct Account {
    platform: String,
    id: String,
    name: String,
    verified: bool,
}

#[derive(Default, PartialEq, Eq)]
struct Person {
    accounts: Vec<Account>,
    theme: Option<u32>,
}

struct Shown {
    section: Decorator,
    _profiles: Interceptor,
    people: HashMap<u64, Person>,
}

thread_local! {
    static SHOWN: RefCell<Option<Shown>> = const { RefCell::new(None) };
}

fn encoded(text: &str) -> String {
    text.bytes()
        .fold(String::with_capacity(text.len()), |mut encoded, byte| {
            if byte.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&byte) {
                encoded.push(char::from(byte));
            } else {
                let hex = |half: u8| char::from(b"0123456789ABCDEF"[usize::from(half)]);
                encoded.extend(['%', hex(byte >> 4), hex(byte & 0xF)]);
            }
            encoded
        })
}

fn page(account: &Account) -> Option<String> {
    let (id, name) = (encoded(&account.id), encoded(&account.name));
    Some(match account.platform.as_str() {
        "bluesky" => format!("https://bsky.app/profile/{}", id.replace("%3A", ":")),
        "domain" => format!("https://{}/", account.id),
        "ebay" => format!("https://www.ebay.com/usr/{name}"),
        "github" => format!("https://github.com/{name}"),
        "instagram" => format!("https://www.instagram.com/{name}"),
        "letterboxd" => format!("https://letterboxd.com/{name}/"),
        "mastodon" if account.id.starts_with("https://") => account.id.clone(),
        "reddit" => format!("https://www.reddit.com/u/{name}"),
        "roblox" => format!("https://roblox.com/users/{id}/profile"),
        "spotify" => format!("https://open.spotify.com/user/{id}"),
        "steam" => format!("https://steamcommunity.com/profiles/{id}"),
        "tiktok" => format!("https://www.tiktok.com/@{name}"),
        "twitch" => format!("https://www.twitch.tv/{name}"),
        "twitter" => format!("https://x.com/{name}"),
        "twitter_legacy" => format!("https://twitter.com/{name}"),
        "xbox" => format!("https://www.xbox.com/en-US/play/user/{name}"),
        "youtube" => format!("https://www.youtube.com/channel/{id}"),
        _ => return None,
    })
}

pub fn settings() -> Vec<Spec> {
    vec![
        fields::number(ICON_SIZE, "Icon size", "In pixels, 8 to 128", DEFAULT_SIZE),
        fields::select_from(
            ICON_SPACING,
            "Space between icons",
            "",
            &[(COMPACT, "Compact"), (COZY, "Cozy"), (ROOMY, "Roomy")],
            COZY,
        ),
        fields::switch(
            IN_FULL,
            "Icons in the full profile",
            "Discord lists the accounts there too",
            false,
        ),
    ]
}

pub fn is_setting(key: &str) -> bool {
    [ICON_SIZE, ICON_SPACING, IN_FULL].contains(&key)
}

pub fn enable(section: u32, profiles: u32) -> Result<(), String> {
    let section = add_profile_section(section, TITLE, BEFORE_REVIEWS).map_err(|err| {
        format!(
            "profiles have no room for icons in this Discord build ({})",
            err.name()
        )
    })?;
    let profiles = observe(
        profiles,
        &Route {
            method: Some(Method::Get),
            endpoint: Endpoint::Named("profile".to_owned()),
        },
    );
    SHOWN.set(Some(Shown {
        section,
        _profiles: profiles,
        people: HashMap::new(),
    }));
    Ok(())
}

pub fn disable() {
    SHOWN.set(None);
}

pub fn forget() {
    SHOWN.with_borrow_mut(|shown| {
        if let Some(shown) = shown {
            shown.people.clear();
            shown.section.invalidate(None);
        }
    });
}

pub fn redraw() {
    SHOWN.with_borrow(|shown| {
        if let Some(shown) = shown {
            shown.section.invalidate(None);
        }
    });
}

fn account(json: &Json) -> Option<Account> {
    Some(Account {
        platform: text(json, "type")?,
        id: text(json, "id").unwrap_or_default(),
        name: text(json, "name")?,
        verified: flag(json, "verified"),
    })
}

fn theme(profile: &Json) -> Option<u32> {
    ["guild_member_profile", "user_profile"]
        .iter()
        .find_map(|key| {
            let colors = profile.get(key)?.get("theme_colors")?.items();
            u32::try_from(colors.first()?.unsigned()?).ok()
        })
        .map(|color| color & !OPAQUE | OPAQUE)
}

pub fn learn(profile: &Json) {
    let Some(user) = profile
        .get("user")
        .and_then(|user| user.get("id")?.unsigned())
    else {
        return;
    };
    let person = Person {
        accounts: items(profile, "connected_accounts")
            .iter()
            .filter_map(account)
            .collect(),
        theme: theme(profile),
    };
    SHOWN.with_borrow_mut(|shown| {
        let Some(shown) = shown else {
            return;
        };
        if shown.people.get(&user) == Some(&person) {
            return;
        }
        if shown.people.len() >= MOST_PEOPLE {
            shown.people.clear();
        }
        shown.people.insert(user, person);
        shown.section.invalidate(Some(user));
    });
}

const fn icon(uri: String, color: Option<u32>) -> Glyph {
    Glyph {
        art: GlyphArt::Svg(String::new()),
        color,
        uri: Some(uri),
    }
}

pub fn render(user: u64) -> Option<Rendered> {
    let size = match setting(ICON_SIZE) {
        Value::Number(size) if size.is_finite() => size.clamp(SMALLEST, LARGEST).round(),
        _ => DEFAULT_SIZE,
    };
    let gap = match setting(ICON_SPACING) {
        Value::Text(spacing) if spacing == COMPACT => 4,
        Value::Text(spacing) if spacing == ROOMY => 8,
        _ => 6,
    };
    let place = if fields::is_on(IN_FULL) {
        "full"
    } else {
        "popout"
    };
    SHOWN.with_borrow(|shown| {
        let person = shown.as_ref()?.people.get(&user)?;
        let pieces = person
            .accounts
            .iter()
            .map(|account| {
                let first = format!("{ACCOUNT}{size}/{gap}/{place}/{}", account.platform);
                let mut icons = vec![icon(first, person.theme)];
                if account.verified {
                    icons.push(icon(VERIFIED.to_owned(), None));
                }
                if page(account).is_some() {
                    icons.push(icon(OPENS.to_owned(), None));
                }
                icons.push(icon(format!("{NAME}{}", account.name), None));
                Piece {
                    text: account.name.clone(),
                    color: None,
                    icons,
                }
            })
            .collect::<Vec<_>>();
        (!pieces.is_empty()).then_some(Rendered { pieces, tint: None })
    })
}

pub fn press(pressed: &str) {
    let account = SHOWN.with_borrow(|shown| {
        let (user, at) = pressed.split_once(' ')?;
        let person = shown.as_ref()?.people.get(&user.parse().ok()?)?;
        person.accounts.get(at.parse::<usize>().ok()?).cloned()
    });
    let Some(account) = account else {
        return;
    };
    if page(&account).is_none_or(|address| open_url(&address).is_err()) {
        copy(&account.name);
        toast("Copied to clipboard");
    }
}
