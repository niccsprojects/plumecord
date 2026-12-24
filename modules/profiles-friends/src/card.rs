use std::cell::RefCell;
use std::collections::HashMap;

use crate::sunbird::plugin::host::defer;
use crate::sunbird::plugin::log::{Level, write};
use crate::sunbird::plugin::ui::{
    Decorator, Glyph, GlyphArt, Piece, Rendered, add_profile_section,
};

const FACES: usize = 4;
const PLAIN: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M0 0h24v24H0z"/></svg>"#;

#[derive(Default)]
pub struct Card {
    pub title: Option<String>,
    pub faces: Vec<String>,
    pub count: usize,
    pub words: Option<&'static str>,
    pub off: bool,
}

struct Shown {
    section: Decorator,
    cards: HashMap<u64, Option<Card>>,
}

thread_local! {
    static SHOWN: RefCell<HashMap<u32, Shown>> = RefCell::new(HashMap::new());
}

pub fn show(tag: u32, title: &str) -> Result<(), String> {
    let section = add_profile_section(tag, title, 0).map_err(|err| {
        format!(
            "profiles have no room for a card in this Discord version ({})",
            err.name()
        )
    })?;
    SHOWN.with_borrow_mut(|shown| {
        shown.insert(
            tag,
            Shown {
                section,
                cards: HashMap::new(),
            },
        )
    });
    Ok(())
}

pub fn hide(tag: u32) {
    SHOWN.with_borrow_mut(|shown| shown.remove(&tag));
}

pub fn forget() {
    SHOWN.with_borrow_mut(|shown| {
        for shown in shown.values_mut() {
            shown.cards.clear();
            shown.section.invalidate(None);
        }
    });
}

pub fn learn(tag: u32, user: u64, card: Result<Card, String>) {
    SHOWN.with_borrow_mut(|shown| {
        let Some(shown) = shown.get_mut(&tag) else {
            return;
        };
        match card {
            Ok(card) => {
                if let Some(held) = shown.cards.get_mut(&user) {
                    *held = Some(card);
                    shown.section.invalidate(Some(user));
                }
            }
            Err(err) => {
                shown.cards.remove(&user);
                write(Level::Warn, &format!("a card on a profile: {err}"));
            }
        }
    });
}

fn piece(text: String, picture: Option<String>) -> Piece {
    Piece {
        text,
        color: None,
        icons: picture
            .map(|uri| Glyph {
                art: GlyphArt::Svg(PLAIN.to_owned()),
                color: None,
                uri: Some(uri),
            })
            .into_iter()
            .collect(),
    }
}

pub fn render(tag: u32, user: u64) -> Option<Rendered> {
    SHOWN.with_borrow_mut(|shown| {
        let cards = &mut shown.get_mut(&tag)?.cards;
        let Some(card) = cards.get(&user) else {
            cards.insert(user, None);
            defer(tag, user);
            return None;
        };
        let card = card.as_ref()?;
        let words = card.words.map(str::to_owned);
        let mut pieces = card
            .title
            .clone()
            .or(words)
            .map(|text| piece(text, None))
            .into_iter()
            .collect::<Vec<_>>();
        for (at, face) in card.faces.iter().take(FACES).enumerate() {
            let more = if at + 1 == FACES && card.count > FACES {
                format!("+{}", card.count - at)
            } else {
                String::new()
            };
            pieces.push(piece(more, Some(face.clone())));
        }
        (!pieces.is_empty()).then(|| Rendered {
            pieces,
            tint: card.off.then_some(0),
        })
    })
}
