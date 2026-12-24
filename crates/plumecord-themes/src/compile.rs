use std::collections::BTreeMap;
use std::fmt::Write as _;

use phoenix_themes::Color;

use crate::derive::{index, resolve, token};
use crate::mapping::{Cap, SLOTS, Support};
use crate::slots::is_color_slot;
use crate::store::is_sha;
use crate::text::{capped, plain};
use crate::theme::{
    Area, FORMAT, Fit, MemberList, Messages, Panels, Side, Theme, Wallpaper, Word, ZOOM,
};
use crate::tokens::TOKENS;

pub const COMPILER: u32 = 5;
pub const MAX_RULES: usize = 256;

const MAX_META: usize = 280;
const GAP: u8 = 8;
const PANEL_RADIUS: u8 = 8;
const COMPOSER_RADIUS: u8 = 8;
const INSETS: [&str; 5] = [
    "chat-input-background",
    "channeltextarea-background",
    "redesign-chat-input-background",
    "embed-background",
    "background-code",
];
const WINDOW_INSETS: [&str; 1] = ["card-background-default"];
const UNTINTED: Color = Color::rgba(0, 0, 0, 153);
const TINT: &str = "chat-background-default";
const PAGES: [&str; 12] = [
    "app-frame-background",
    "background-base-low",
    "background-base-lower",
    "background-base-lowest",
    "background-secondary-alt",
    "channel-background-default",
    "chat-background",
    "chat-background-default",
    "chat-banner-bg",
    "panel-bg",
    "standalone-channel-content-background",
    "tab-bar-background",
];
const THEMED_PAGES: [&str; 1] = ["member-list.background"];
const POPOUTS: [&str; 4] = [
    "background-surface-high",
    "background-surface-higher",
    "background-surface-highest",
    "modal-background",
];
const PANEL_FILLS: [(&str, &str); 4] = [
    ("#rail", "background-base-lowest"),
    ("#sidebar-nav", "background-base-lower"),
    ("#chat-pane", "chat-background-default"),
    ("#app-right-side-panel", "background-base-lower"),
];

const CARD: (&str, &str) = ("#user-panels-card", "background-surface-high");
const VEILED: [&str; 3] = ["chat.header", "sidebar.header", "sidebar.user-panel"];

pub const GRADIENT_HOST: &str = "app-body";

#[must_use]
pub const fn wallpaper_host(area: Area) -> &'static str {
    match area {
        Area::Chat => "chat-pane",
        Area::Window => "app-body",
    }
}

pub fn wallpaper_surfaces(area: Area) -> impl Iterator<Item = &'static str> {
    let window: &[&str] = match area {
        Area::Chat => &[],
        Area::Window => &WINDOW_INSETS,
    };
    INSETS.into_iter().chain(window.iter().copied())
}

#[derive(Clone, Debug, PartialEq)]
pub struct Painted {
    pub sha: String,
    pub area: Area,
    pub fit: Fit,
    pub dim: f32,
    pub blur: u8,
    pub animate: bool,
    pub zoom: f32,
    pub focus: (f32, f32),
    pub tint: Color,
    pub pages: Vec<Color>,
    pub popouts: Vec<Color>,
    pub panes: bool,
}

#[must_use]
pub fn painted(root: &BTreeMap<String, String>) -> Option<Painted> {
    let get = |name: &str| {
        root.get(&format!("--plumecord-wallpaper{name}"))
            .map(|value| value.trim())
    };
    let sha = get("")?.trim_matches('"');
    if !is_sha(sha) {
        return None;
    }
    let word = |name: &str| get(name).unwrap_or_default();
    let area = Area::WORDS
        .iter()
        .find(|(text, _)| *text == word("-area"))?
        .1;
    let fit = Fit::WORDS.iter().find(|(text, _)| *text == word("-fit"))?.1;
    let dim = get("-dim")
        .and_then(|text| text.parse::<f32>().ok())
        .filter(|dim| (0.0..=0.9).contains(dim))
        .unwrap_or(0.0);
    let blur = get("-blur")
        .and_then(|text| text.parse::<u8>().ok())
        .filter(|blur| *blur <= 40)
        .unwrap_or(0);
    let part = |name: &str, low: f32, high: f32, unset: f32| {
        get(name)
            .and_then(|text| text.parse::<f32>().ok())
            .filter(|value| (low..=high).contains(value))
            .unwrap_or(unset)
    };
    let colors = |name: &str| {
        let text = get(name).unwrap_or_default();
        text.split_whitespace()
            .filter_map(crate::theme::hex)
            .collect::<Vec<_>>()
    };
    Some(Painted {
        sha: sha.to_owned(),
        area,
        fit,
        dim,
        blur,
        animate: get("-animate") != Some("off"),
        zoom: part("-zoom", ZOOM.0, ZOOM.1, 1.0),
        focus: (part("-x", 0.0, 1.0, 0.5), part("-y", 0.0, 1.0, 0.5)),
        tint: colors("-tint").first().copied().unwrap_or(UNTINTED),
        pages: colors("-pages"),
        popouts: colors("-popouts"),
        panes: get("-panes") == Some("on"),
    })
}

#[must_use]
pub fn plays(root: &BTreeMap<String, String>) -> bool {
    root.get("--plumecord-wallpaper-video")
        .is_some_and(|value| value.trim() == "on")
}

#[must_use]
pub fn background_gradient(root: &BTreeMap<String, String>) -> Option<(Color, Color, u16)> {
    let value = root.get("--plumecord-background-gradient")?;
    let [from, to, angle] = value.split_whitespace().collect::<Vec<_>>()[..] else {
        return None;
    };
    let color = crate::theme::hex;
    let angle = angle.parse::<u16>().ok().filter(|angle| *angle < 360)?;
    Some((color(from)?, color(to)?, angle))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[expect(clippy::struct_excessive_bools)]
pub struct Caps {
    pub tokens: bool,
    pub element_rules: bool,
    pub fonts: bool,
    pub gradients: bool,
    pub wallpaper: bool,
}

impl Caps {
    pub const ALL: Self = Self {
        tokens: true,
        element_rules: true,
        fonts: true,
        gradients: true,
        wallpaper: true,
    };

    const fn has(self, cap: Cap) -> bool {
        match cap {
            Cap::ElementRules => self.element_rules,
            Cap::Fonts => self.fonts,
            Cap::Gradients => self.gradients,
            Cap::Wallpaper => self.wallpaper,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Shown {
    pub left_out: Vec<(&'static str, String)>,
    pub missing_fonts: Vec<String>,
    pub skipped: usize,
    pub unknown: usize,
}

impl Shown {
    #[must_use]
    pub fn lines(&self) -> Vec<String> {
        let mut lines = Vec::new();
        if !self.left_out.is_empty() {
            let labels: Vec<&str> = self.left_out.iter().map(|(label, _)| *label).collect();
            lines.push(format!(
                "Not shown on this Discord version: {}",
                labels.join(", ")
            ));
        }
        for font in &self.missing_fonts {
            lines.push(format!("Font {font} is not installed"));
        }
        match self.skipped {
            0 => {}
            1 => lines.push("Skipped 1 value that is not valid".to_owned()),
            n => lines.push(format!("Skipped {n} values that are not valid")),
        }
        match self.unknown {
            0 => {}
            1 => lines.push("Kept but not used: 1 setting from a newer Plumecord".to_owned()),
            n => lines.push(format!(
                "Kept but not used: {n} settings from a newer Plumecord"
            )),
        }
        lines
    }
}

#[must_use]
pub fn shown(theme: &Theme, caps: &Caps, installed: &dyn Fn(&str) -> Option<String>) -> Shown {
    let mut left_out: Vec<(&'static str, String)> = Vec::new();
    for slot in SLOTS.iter().filter(|slot| is_set(theme, slot.key)) {
        let reason = match slot.support {
            Support::Yes => {
                (!caps.tokens).then(|| "Colors are off on this Discord version".to_owned())
            }
            Support::Needs(cap) => (!caps.has(cap)).then(|| cap.to_string()),
            Support::No(why) => Some(why.to_string()),
        };
        if let Some(reason) = reason
            && !left_out.iter().any(|(label, _)| *label == slot.label)
        {
            left_out.push((slot.label, reason));
        }
    }
    let missing_fonts = [&theme.font, &theme.code_font]
        .into_iter()
        .flatten()
        .filter(|family| caps.fonts && face(family, installed).is_none())
        .cloned()
        .collect();
    Shown {
        left_out,
        missing_fonts,
        skipped: theme.skipped.len(),
        unknown: theme.unknown.len(),
    }
}

#[must_use]
pub fn compile(theme: &Theme, sha: &str, installed: &dyn Fn(&str) -> Option<String>) -> String {
    let solid = resolve(theme);
    let mut table = solid;
    if let Some((wallpaper, _)) = wallpaper(theme) {
        for name in wallpaper_surfaces(wallpaper.area) {
            if let Some(at) = index(name) {
                table[at] = veil(Color::from_rgba_u32(table[at]), wallpaper).to_rgba_u32();
            }
        }
    }
    let sha: String = sha
        .chars()
        .filter(char::is_ascii_hexdigit)
        .take(64)
        .collect();
    let mut css = String::from("/**\n");
    let _ = writeln!(css, " * @name {}", neutral(&theme.name));
    if let Some(author) = &theme.author {
        let _ = writeln!(css, " * @author {}", neutral(author));
    }
    if let Some(description) = &theme.description {
        let _ = writeln!(css, " * @description {}", neutral(description));
    }
    let _ = writeln!(css, " * @plumecord {FORMAT} {COMPILER} {sha}\n */");
    let mut body = String::new();
    for (name, packed) in TOKENS.iter().zip(&table) {
        let _ = writeln!(
            body,
            "  --{name}: {};",
            Color::from_rgba_u32(*packed).to_hex()
        );
    }
    for class in [".theme-dark", ".theme-light"] {
        let _ = write!(css, "{class} {{\n{body}}}\n");
    }
    root(&mut css, theme, &solid);
    rules(&mut css, theme, &table, &solid);
    for (family, chosen) in [("gg sans", &theme.font), ("gg sans mono", &theme.code_font)] {
        if let Some(found) = chosen.as_deref().and_then(|chosen| face(chosen, installed)) {
            let _ = writeln!(
                css,
                "@font-face {{ font-family: \"{family}\"; src: local(\"{found}\"); }}"
            );
        }
    }
    css
}

#[must_use]
pub fn header(css: &str) -> Option<(u32, u32, String)> {
    let comment = css.trim_start().strip_prefix("/*")?.split("*/").next()?;
    comment.lines().find_map(|line| {
        let rest = line
            .trim_start()
            .trim_start_matches('*')
            .trim_start()
            .strip_prefix("@plumecord ")?;
        let mut parts = rest.split_whitespace();
        let format = parts.next()?.parse().ok()?;
        let compiler = parts.next()?.parse().ok()?;
        Some((
            format,
            compiler,
            parts.next().unwrap_or_default().to_owned(),
        ))
    })
}

fn face(family: &str, installed: &dyn Fn(&str) -> Option<String>) -> Option<String> {
    plain(family)
        .and_then(|family| installed(&family))
        .and_then(|found| plain(&found))
}

fn neutral(text: &str) -> String {
    capped(text, MAX_META).replace("*/", "* /")
}

#[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn times(alpha: u8, by: f32) -> u8 {
    (f32::from(alpha) * by.clamp(0.0, 1.0)).round() as u8
}

fn veil(color: Color, wallpaper: &Wallpaper) -> Color {
    color.with_alpha(times(color.a, wallpaper.surfaces))
}

fn distinct(colors: impl Iterator<Item = Color>) -> String {
    let mut words: Vec<String> = Vec::new();
    for word in colors.filter(|color| color.a == u8::MAX).map(Color::to_hex) {
        if !words.contains(&word) {
            words.push(word);
        }
    }
    words.join(" ")
}

fn window(theme: &Theme) -> Option<&Wallpaper> {
    wallpaper(theme)
        .map(|(wallpaper, _)| wallpaper)
        .filter(|wallpaper| wallpaper.area == Area::Window)
}

fn wallpaper(theme: &Theme) -> Option<(&Wallpaper, String)> {
    let wallpaper = theme.wallpaper.as_ref()?;
    let image = wallpaper.image.as_deref()?;
    let sha: String = image.chars().filter(char::is_ascii_hexdigit).collect();
    (sha.len() == 64).then_some((wallpaper, sha))
}

fn float(value: f32) -> String {
    format!("{:.2}", f64::from(value))
}

fn px(value: impl std::fmt::Display) -> String {
    format!("{value}px")
}

fn root(css: &mut String, theme: &Theme, solid: &[u32; TOKENS.len()]) {
    let mut lines = Vec::new();
    if let Some(radius) = theme.radius {
        lines.push(format!("--radius-scale: {}", float(radius)));
    }
    if let Some((wallpaper, sha)) = wallpaper(theme) {
        lines.push(format!("--plumecord-wallpaper: \"{sha}\""));
        lines.push(format!(
            "--plumecord-wallpaper-area: {}",
            wallpaper.area.word()
        ));
        lines.push(format!(
            "--plumecord-wallpaper-fit: {}",
            wallpaper.fit.word()
        ));
        lines.push(format!(
            "--plumecord-wallpaper-dim: {}",
            float(wallpaper.dim)
        ));
        let blur = if wallpaper.plays() { 0 } else { wallpaper.blur };
        lines.push(format!("--plumecord-wallpaper-blur: {blur}"));
        if wallpaper.plays() {
            lines.push("--plumecord-wallpaper-video: on".to_owned());
        }
        if wallpaper.fit == Fit::Custom {
            lines.push(format!(
                "--plumecord-wallpaper-zoom: {}",
                float(wallpaper.zoom)
            ));
            for (axis, at) in [("x", wallpaper.focus.0), ("y", wallpaper.focus.1)] {
                lines.push(format!(
                    "--plumecord-wallpaper-{axis}: {:.4}",
                    f64::from(at)
                ));
            }
        }
        let themed = THEMED_PAGES
            .iter()
            .filter_map(|key| theme.colors.get(*key).copied());
        let pages = PAGES.iter().map(|name| token(solid, name));
        let popouts = POPOUTS.iter().map(|name| token(solid, name));
        let tint = veil(token(solid, TINT), wallpaper);
        for (name, colors) in [
            ("tint", tint.to_hex()),
            ("pages", distinct(pages.chain(themed))),
            ("popouts", distinct(popouts)),
        ] {
            if !colors.is_empty() {
                lines.push(format!("--plumecord-wallpaper-{name}: {colors}"));
            }
        }
        if wallpaper.area == Area::Window && is_set(theme, "layout.panels") {
            lines.push("--plumecord-wallpaper-panes: on".to_owned());
        }
        if !wallpaper.animate {
            lines.push("--plumecord-wallpaper-animate: off".to_owned());
        }
    }
    for (name, gradient) in [
        ("background-gradient", theme.background_gradient),
        ("accent-gradient", theme.accent_gradient),
    ] {
        if let Some(gradient) = gradient {
            lines.push(format!(
                "--plumecord-{name}: {} {} {}",
                gradient.from.to_hex(),
                gradient.to.to_hex(),
                gradient.angle
            ));
        }
    }
    if !lines.is_empty() {
        css.push_str(":root {\n");
        for line in lines {
            let _ = writeln!(css, "  {line};");
        }
        css.push_str("}\n");
    }
}

fn rules(
    css: &mut String,
    theme: &Theme,
    table: &[u32; TOKENS.len()],
    solid: &[u32; TOKENS.len()],
) {
    let mut count = 0;
    for slot in SLOTS {
        let ruled = matches!(
            slot.support,
            Support::Needs(Cap::ElementRules | Cap::Gradients)
        );
        if !ruled || !is_set(theme, slot.key) {
            continue;
        }
        let mut blocks: Vec<(&str, String)> = Vec::new();
        for (selector, property) in slot.rules {
            let Some(value) = value(theme, table, solid, slot.key, selector, property) else {
                continue;
            };
            let declaration = format!(" {property}: {value};");
            match blocks.iter_mut().find(|(known, _)| known == selector) {
                Some((_, body)) => body.push_str(&declaration),
                None => blocks.push((selector, declaration)),
            }
        }
        for (selector, body) in blocks {
            if count == MAX_RULES {
                return;
            }
            let _ = writeln!(css, "{selector} {{{body} }}");
            count += 1;
        }
    }
    let Some((wallpaper, _)) = wallpaper(theme) else {
        return;
    };
    let mut extra = vec![format!(
        "#{}::before {{ content: \"\"; position: absolute; inset: 0px; }}",
        wallpaper_host(wallpaper.area)
    )];
    if wallpaper.area == Area::Window && !is_set(theme, "sidebar.user-panel") {
        extra.push(format!(
            "{} {{ background: {}; }}",
            CARD.0,
            veil(token(solid, CARD.1), wallpaper).to_hex()
        ));
    }
    for rule in extra.into_iter().take(MAX_RULES - count) {
        let _ = writeln!(css, "{rule}");
    }
}

fn value(
    theme: &Theme,
    table: &[u32; TOKENS.len()],
    solid: &[u32; TOKENS.len()],
    key: &str,
    selector: &str,
    property: &str,
) -> Option<String> {
    let layout = &theme.layout;
    let corner = |name: &str, fallback: u8| theme.corners.get(name).copied().unwrap_or(fallback);
    if is_color_slot(key) {
        let veiled = window(theme).filter(|_| VEILED.contains(&key));
        return theme.colors.get(key).map(|color| {
            veiled
                .map_or(*color, |wallpaper| veil(*color, wallpaper))
                .to_hex()
        });
    }
    if let Some(name) = key.strip_prefix("shape.corners.") {
        return theme.corners.get(name).map(px);
    }
    if key.starts_with("layout.hide.") {
        return Some("none".to_owned());
    }
    if key == "effects.background-gradient" {
        return theme
            .background_gradient
            .map(|gradient| gradient.from.to_hex());
    }
    match (key, property) {
        ("layout.panels", "background") if selector == "#app-body" => window(theme)
            .is_none()
            .then(|| token(table, "background-base-lowest").to_hex()),
        ("layout.panels", "background") => {
            let fill = if let Some(wallpaper) = window(theme) {
                veil(token(solid, TINT), wallpaper)
            } else {
                let (_, name) = PANEL_FILLS.iter().find(|(panel, _)| *panel == selector)?;
                token(table, name)
            };
            Some(fill.to_hex())
        }
        ("layout.panels", "border-radius") => Some(px(corner("panels", PANEL_RADIUS))),
        ("layout.panels", "overflow") => Some("hidden".to_owned()),
        ("layout.panels", _) => Some(px(layout.gap.unwrap_or(GAP))),
        ("layout.member-list-width", _) => layout.member_list_width.map(px),
        ("layout.chat-max-width", "margin-inline") => Some("auto".to_owned()),
        ("layout.chat-max-width", "width") => Some("100%".to_owned()),
        ("layout.chat-max-width", _) => layout.chat_max_width.map(px),
        ("layout.header.height", _) => layout.header_height.map(px),
        ("layout.composer.floating", "margin") => Some("0px 16px 16px".to_owned()),
        ("layout.composer.floating", "border-radius") => {
            Some(px(corner("chat-input", COMPOSER_RADIUS)))
        }
        ("layout.composer.floating", "border") => Some(format!(
            "1px solid {}",
            token(table, "border-normal").to_hex()
        )),
        _ => None,
    }
}

pub(crate) fn is_set(theme: &Theme, key: &str) -> bool {
    let layout = &theme.layout;
    if is_color_slot(key) {
        return theme.colors.contains_key(key);
    }
    if let Some(name) = key.strip_prefix("shape.corners.") {
        return theme.corners.contains_key(name);
    }
    if let Some(name) = key.strip_prefix("layout.hide.") {
        return layout.hide.contains(&name);
    }
    if key.starts_with("wallpaper.") {
        return theme.wallpaper.is_some();
    }
    match key {
        "shape.radius" => theme.radius.is_some(),
        "type.font" => theme.font.is_some(),
        "type.code-font" => theme.code_font.is_some(),
        "type.size" => theme.size.is_some(),
        "density.messages" => theme.density_messages.is_some(),
        "density.lists" => theme.density_lists.is_some(),
        "effects.accent-gradient" => theme.accent_gradient.is_some(),
        "effects.background-gradient" => theme.background_gradient.is_some(),
        "layout.panels" => layout.panels == Some(Panels::Floating),
        "layout.gap" => layout.gap.is_some(),
        "layout.server-list" => layout.server_list == Some(Side::Right),
        "layout.member-list" => matches!(
            layout.member_list,
            Some(MemberList::Left | MemberList::Hidden)
        ),
        "layout.channel-list-width" => layout.channel_list_width.is_some(),
        "layout.member-list-width" => layout.member_list_width.is_some(),
        "layout.chat-max-width" => layout.chat_max_width.is_some(),
        "layout.messages" => layout.messages == Some(Messages::Compact),
        "layout.header.height" => layout.header_height.is_some(),
        "layout.composer.floating" => layout.floating_composer == Some(true),
        _ => false,
    }
}
