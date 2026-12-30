use phoenix_themes::Color;

use crate::mapping::{SLOTS, slot};
use crate::slots::is_color_slot;
use crate::theme::{Area, Base, SURFACES, Theme};
use crate::tint::{is_neutral, tint};
use crate::tokens::{DARK, DARKER, LIGHT, MIDNIGHT, TOKENS};

pub const PAIRS: &[(&str, &str, f32)] = &[
    ("text.normal", "chat.background", 4.5),
    ("text.normal", "sidebar.background", 4.5),
    ("text.normal", "popouts.background", 4.5),
    ("text.normal", "member-list.background", 4.5),
    ("text.muted", "chat.background", 3.0),
    ("text.muted", "sidebar.background", 3.0),
    ("text.muted", "popouts.background", 3.0),
    ("text.muted", "member-list.background", 3.0),
    ("text.on-accent", "palette.accent", 4.5),
];

const READABLE: f32 = 4.5;
const STEPS: u8 = 32;
const BRAND_ON: [&str; 3] = [
    "chat-background-default",
    "background-base-lower",
    "background-surface-high",
];
const LISTS: [&str; 2] = ["sidebar.channel", "member-list.header"];

const PROBES: [(&str, &str); 8] = [
    ("text.normal", "text-default"),
    ("text.muted", "text-muted"),
    ("text.on-accent", "control-primary-text-default"),
    ("palette.accent", "background-brand"),
    ("chat.background", "chat-background-default"),
    ("sidebar.background", "background-base-lower"),
    ("popouts.background", "background-surface-high"),
    ("member-list.background", "background-base-lower"),
];

const BLACK: Color = Color::rgb(0, 0, 0);

const TINTS: [f32; 11] = [
    0.45, 0.5, 0.55, SURFACES, 0.65, 0.7, 0.75, 0.8, 0.85, 0.9, 0.95,
];
const EASY: f32 = 5.5;

const ACCENT_TINTS: [&str; 14] = [
    "mention-background",
    "message-highlight-background-default",
    "message-highlight-background-hover",
    "reaction-background-reacted-default",
    "reaction-background-reacted-hover",
    "togglebutton-background-selected",
    "togglebutton-background-selected-hover",
    "togglebutton-border-active",
    "polls-voted-fill",
    "datepicker-range-background-default",
    "datepicker-range-background-hover",
    "standard-tab-gradient-inner-ring",
    "standard-tab-gradient-outer-ring",
    "background-code",
];

pub(crate) fn index(name: &str) -> Option<usize> {
    TOKENS.binary_search(&name).ok()
}

pub(crate) fn token(table: &[u32; TOKENS.len()], name: &str) -> Color {
    index(name).map_or(Color::TRANSPARENT, |at| Color::from_rgba_u32(table[at]))
}

fn set(table: &mut [u32; TOKENS.len()], names: &[&str], color: Color) {
    for name in names {
        if let Some(at) = index(name) {
            table[at] = color.to_rgba_u32();
        }
    }
}

fn tokens_of(key: &str) -> &'static [&'static str] {
    slot(key).map_or(&[], |slot| slot.tokens)
}

#[must_use]
pub fn resolve(theme: &Theme) -> [u32; TOKENS.len()] {
    let base = match theme.base.unwrap_or(Base::Dark) {
        Base::Dark => &DARK,
        Base::Darker => &DARKER,
        Base::Midnight => &MIDNIGHT,
        Base::Light => &LIGHT,
    };
    let mut table = *base;
    let toward = if theme.base == Some(Base::Light) {
        BLACK
    } else {
        Color::WHITE
    };
    let palette = |key: &str| theme.colors.get(&format!("palette.{key}")).copied();
    if let Some(background) = palette("background") {
        let anchor = token(base, "chat-background-default");
        for (out, packed) in table.iter_mut().zip(base) {
            let default = Color::from_rgba_u32(*packed);
            if is_neutral(default) {
                *out = tint(default, background, anchor).to_rgba_u32();
            }
        }
    }
    if let Some(surface) = palette("surface") {
        let anchor = token(base, "background-surface-high");
        for name in tokens_of("palette.surface") {
            let default = token(base, name);
            set(&mut table, &[name], tint(default, surface, anchor));
        }
    }
    if let Some(text) = palette("text") {
        let background = token(&table, "chat-background-default").with_alpha(255);
        set(&mut table, tokens_of("palette.text"), text);
        set(
            &mut table,
            tokens_of("text.muted"),
            text.mix(background, 0.4),
        );
        set(&mut table, tokens_of("text.strong"), text.mix(toward, 0.3));
    }
    if let Some(accent) = palette("accent") {
        set(&mut table, tokens_of("palette.accent"), accent);
        set(&mut table, tokens_of("accent.hover"), darker(accent, 0.08));
        set(&mut table, tokens_of("accent.active"), darker(accent, 0.16));
        set(&mut table, tokens_of("text.on-accent"), on(accent));
        for name in ACCENT_TINTS {
            set(&mut table, &[name], accent.with_alpha(token(base, name).a));
        }
        set(
            &mut table,
            &["reaction-text-reacted-default"],
            accent.mix(toward, 0.4),
        );
    }
    if let Some(border) = palette("border") {
        set(&mut table, tokens_of("palette.border"), border);
        let strong = border.with_alpha(border.a.saturating_mul(2));
        set(&mut table, &["border-strong"], strong);
    }
    for slot in SLOTS {
        if slot.key.starts_with("palette.") || !is_color_slot(slot.key) {
            continue;
        }
        if let Some(color) = theme.colors.get(slot.key) {
            set(&mut table, slot.tokens, *color);
        }
    }
    if palette("accent").is_some() {
        let backs = BRAND_ON.map(|name| token(&table, name).with_alpha(255));
        let text = token(&table, "text-default");
        let brand = readable(token(&table, "text-brand"), text, &backs);
        set(&mut table, &["text-brand"], brand);
    }
    for (name, color) in &theme.tokens {
        set(&mut table, &[name], *color);
    }
    table
}

fn readable(front: Color, goal: Color, backs: &[Color]) -> Color {
    let worst = |color: Color| {
        backs
            .iter()
            .map(|back| flat(color, *back).contrast_ratio(*back))
            .fold(f32::MAX, f32::min)
    };
    (0..=STEPS)
        .map(|step| front.mix(goal, f32::from(step) / f32::from(STEPS)))
        .find(|color| worst(*color) >= READABLE)
        .unwrap_or(goal)
}

#[must_use]
pub fn over_picture(theme: &Theme) -> Theme {
    let mut out = theme.clone();
    let Some((wallpaper, tones)) = theme
        .wallpaper
        .as_ref()
        .filter(|wallpaper| wallpaper.image.is_some())
        .and_then(|wallpaper| Some((wallpaper, wallpaper.tones?)))
    else {
        return out;
    };
    let table = resolve(theme);
    let panel = token(&table, "chat-background-default").with_alpha(255);
    let backs = [tones.dark, tones.bright].map(|tone| {
        tone.mix(BLACK, wallpaper.dim)
            .mix(panel, wallpaper.surfaces)
    });
    let text = token(&table, "text-default");
    let lists = LISTS
        .iter()
        .copied()
        .filter(|_| wallpaper.area == Area::Window);
    for key in ["text.muted", "text.link"].into_iter().chain(lists) {
        for name in tokens_of(key) {
            if !theme.tokens.contains_key(*name) {
                let color = readable(token(&table, name), text, &backs);
                out.tokens.insert((*name).to_owned(), color);
            }
        }
        if let Some(color) = out.colors.get_mut(key) {
            *color = readable(*color, text, &backs);
        }
    }
    let pill = token(&table, "mention-background");
    let name = "mention-foreground";
    if !theme.tokens.contains_key(name) {
        let strong = token(&table, "text-strong");
        let color = readable(
            token(&table, name),
            strong,
            &backs.map(|back| flat(pill, back)),
        );
        out.tokens.insert(name.to_owned(), color);
    }
    out
}

fn on(accent: Color) -> Color {
    if accent.contrast_ratio(Color::WHITE) >= accent.contrast_ratio(BLACK) {
        Color::WHITE
    } else {
        BLACK
    }
}

fn dot(row: [f32; 3], v: [f32; 3]) -> f32 {
    row[0].mul_add(v[0], row[1].mul_add(v[1], row[2] * v[2]))
}

fn linear(channel: u8) -> f32 {
    let s = f32::from(channel) / 255.0;
    if s <= 0.040_45 {
        s / 12.92
    } else {
        ((s + 0.055) / 1.055).powf(2.4)
    }
}

#[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn encoded(value: f32) -> u8 {
    let value = value.clamp(0.0, 1.0);
    let s = if value <= 0.003_130_8 {
        value * 12.92
    } else {
        1.055f32.mul_add(value.powf(1.0 / 2.4), -0.055)
    };
    (s.clamp(0.0, 1.0) * 255.0).round() as u8
}

#[must_use]
pub fn oklab(color: Color) -> [f32; 3] {
    let rgb = [linear(color.r), linear(color.g), linear(color.b)];
    let lms = [
        dot([0.412_221_46, 0.536_332_55, 0.051_445_995], rgb).cbrt(),
        dot([0.211_903_5, 0.680_699_5, 0.107_396_96], rgb).cbrt(),
        dot([0.088_302_46, 0.281_718_85, 0.629_978_7], rgb).cbrt(),
    ];
    [
        dot([0.210_454_26, 0.793_617_8, -0.004_072_047], lms),
        dot([1.977_998_5, -2.428_592_2, 0.450_593_7], lms),
        dot([0.025_904_037, 0.782_771_77, -0.808_675_77], lms),
    ]
}

pub(crate) fn rgb_of(lab: [f32; 3]) -> [f32; 3] {
    let cube = |v: f32| v * v * v;
    let lms = [
        cube(dot([1.0, 0.396_337_78, 0.215_803_76], lab)),
        cube(dot([1.0, -0.105_561_346, -0.063_854_17], lab)),
        cube(dot([1.0, -0.089_484_18, -1.291_485_5], lab)),
    ];
    [
        dot([4.076_741_7, -3.307_711_6, 0.230_969_94], lms),
        dot([-1.268_438, 2.609_757_4, -0.341_319_38], lms),
        dot([-0.004_196_086_3, -0.703_418_6, 1.707_614_7], lms),
    ]
}

fn from_oklab(lab: [f32; 3], alpha: u8) -> Color {
    let [r, g, b] = rgb_of(lab).map(encoded);
    Color::rgba(r, g, b, alpha)
}

#[must_use]
pub fn darker(color: Color, by: f32) -> Color {
    let [l, a, b] = oklab(color);
    from_oklab([(l - by).max(0.0), a, b], color.a)
}

fn flat(over: Color, under: Color) -> Color {
    under
        .with_alpha(255)
        .mix(over.with_alpha(255), f32::from(over.a) / 255.0)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tones {
    pub dark: Color,
    pub bright: Color,
}

fn covered(theme: &Theme, back: &str) -> bool {
    theme
        .wallpaper
        .as_ref()
        .filter(|wallpaper| wallpaper.image.is_some())
        .is_some_and(|wallpaper| match wallpaper.area {
            Area::Chat => back == "chat.background",
            Area::Window => matches!(
                back,
                "chat.background" | "sidebar.background" | "member-list.background"
            ),
        })
}

fn ratio(
    theme: &Theme,
    table: &[u32; TOKENS.len()],
    pair: (&str, &str),
    tones: Option<Tones>,
) -> f32 {
    let color = |key: &str| {
        theme.colors.get(key).copied().unwrap_or_else(|| {
            PROBES
                .iter()
                .find(|(probe, _)| *probe == key)
                .map_or(Color::TRANSPARENT, |(_, name)| token(table, name))
        })
    };
    let (front, back) = pair;
    let on = |back: Color| flat(color(front), back).contrast_ratio(back);
    match (&theme.wallpaper, tones) {
        (Some(wallpaper), Some(tones)) if covered(theme, back) => {
            let tint = token(table, "chat-background-default").with_alpha(255);
            let over =
                |tone: Color| on(tone.mix(BLACK, wallpaper.dim).mix(tint, wallpaper.surfaces));
            over(tones.dark).min(over(tones.bright))
        }
        _ => on(color(back).with_alpha(255)),
    }
}

#[must_use]
pub fn low_contrast(theme: &Theme, tones: Option<Tones>) -> Vec<(&'static str, &'static str, f32)> {
    let table = resolve(theme);
    PAIRS
        .iter()
        .filter_map(|&(front, back, min)| {
            let ratio = ratio(theme, &table, (front, back), tones);
            (ratio < min).then_some((front, back, ratio))
        })
        .collect()
}

#[must_use]
pub fn hard_over_picture(theme: &Theme, tones: Tones) -> bool {
    let theme = &over_picture(theme);
    let solid = low_contrast(theme, None);
    low_contrast(theme, Some(tones))
        .iter()
        .any(|(front, back, _)| {
            covered(theme, back)
                && !solid
                    .iter()
                    .any(|(known, on, _)| (known, on) == (front, back))
        })
}

#[must_use]
pub fn starting_tint(theme: &Theme, tones: Tones) -> f32 {
    let mut theme = theme.clone();
    let easy = |theme: &Theme| {
        let table = resolve(theme);
        let text = |tones| ratio(theme, &table, ("text.normal", "chat.background"), tones);
        text(None) < EASY || text(Some(tones)) >= EASY
    };
    TINTS
        .into_iter()
        .find(|tint| {
            if let Some(wallpaper) = &mut theme.wallpaper {
                wallpaper.surfaces = *tint;
                wallpaper.tones = Some(tones);
            }
            easy(&theme) && !hard_over_picture(&theme, tones)
        })
        .unwrap_or(TINTS[TINTS.len() - 1])
}
