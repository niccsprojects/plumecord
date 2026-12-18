use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use phoenix_themes::aliases::build_token_map;
use phoenix_themes::css::{parse_css, resolve_all_vars};
use phoenix_themes::{Color, ThemeMeta, ThemeMode, ThemeSpec};

use crate::imports::{Flat, Outcome, emoji_set};
use crate::read::{declarations, statements};
use crate::report::Report;
use crate::scope::{
    Cond, Flavor, Scope, container, global_mode, media_mode, split_top, surface, surface_family,
};
use crate::{evaluate, is_token, tokens, web_primitives};

pub const LEGACY: [(&str, &str); 6] = [
    ("bg-surface-overlay", "background-floating"),
    ("interactive-normal", "interactive-text-default"),
    ("interactive-hover", "interactive-text-hover"),
    ("interactive-active", "interactive-text-active"),
    ("header-primary", "text-strong"),
    ("header-secondary", "text-muted"),
];

pub const SUNBIRD_ALIASES: [&str; 16] = [
    "bg-base-primary",
    "bg-base-secondary",
    "bg-base-tertiary",
    "background-primary",
    "background-secondary",
    "background-tertiary",
    "background-floating",
    "background-modifier-hover",
    "background-modifier-accent",
    "channeltextarea-background",
    "brand-experiment",
    "brand-500",
    "text-normal",
    "text-primary",
    "text-muted",
    "text-secondary",
];

const GENERIC: [&str; 6] = [
    "sans-serif",
    "serif",
    "monospace",
    "system-ui",
    "inherit",
    "initial",
];
const DISCORD_FONTS: [&str; 6] = [
    "gg sans",
    "gg mono",
    "ggsans",
    "whitney",
    "abc ginto normal",
    "abc ginto nord",
];
const LAYOUT: [&str; 17] = [
    "display",
    "position",
    "top",
    "right",
    "bottom",
    "left",
    "width",
    "height",
    "gap",
    "row-gap",
    "column-gap",
    "order",
    "font-size",
    "line-height",
    "z-index",
    "visibility",
    "content",
];
const LAYOUT_PREFIXES: [&str; 12] = [
    "inset",
    "min-",
    "max-",
    "margin",
    "padding",
    "flex",
    "grid",
    "align-",
    "justify-",
    "overflow",
    "transform",
    "border-radius",
];
const MODES: [ThemeMode; 2] = [ThemeMode::Dark, ThemeMode::Light];
const MAX_SHOWN: usize = 64;
const SURFACE: &str = "surface ";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Converted {
    pub css: String,
    pub meta: ThemeMeta,
    pub report: Report,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConvertError {
    EmojiSet(&'static str),
    NoColors,
}

#[must_use]
pub fn cache_name(url: &str) -> String {
    url.bytes()
        .map(|byte| {
            if byte.is_ascii_alphanumeric() {
                char::from(byte)
            } else {
                '_'
            }
        })
        .collect()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Image,
    Animation,
    Layout,
    Web,
}

struct Global {
    scope: Scope,
    when: Vec<usize>,
    vars: Vec<(String, String)>,
}

struct Counted {
    kind: Kind,
    when: Vec<usize>,
}

#[derive(Default)]
struct Sheet {
    globals: Vec<Global>,
    surfaces: Vec<Global>,
    counted: Vec<Counted>,
    conds: Vec<Cond>,
    defaults: Vec<(String, String)>,
    unread: usize,
}

struct State {
    mode: ThemeMode,
    flavor: Flavor,
    resolved: BTreeMap<String, String>,
    declared: BTreeSet<String>,
    holds: Vec<bool>,
}

#[derive(Default)]
struct Written {
    own: BTreeMap<String, String>,
    derived: BTreeMap<String, String>,
    base: BTreeMap<String, String>,
}

impl Sheet {
    fn collect(&mut self, css: &str, mode: Option<ThemeMode>, when: &mut Vec<usize>) {
        for statement in statements(css) {
            let Some(body) = statement.body else {
                continue;
            };
            if statement.head.starts_with('@') {
                self.at_rule(statement.head, body, mode, when);
            } else {
                self.rule(statement.head, body, mode, when);
            }
        }
    }

    fn at_rule(&mut self, head: &str, body: &str, mode: Option<ThemeMode>, when: &mut Vec<usize>) {
        let word = head
            .split(|c: char| c.is_ascii_whitespace() || c == '(')
            .next()
            .unwrap_or_default()
            .to_ascii_lowercase();
        match word.as_str() {
            "@media" => {
                if let Some(media) = media_mode(head)
                    && mode.is_none_or(|mode| mode == media)
                {
                    self.collect(body, Some(media), when);
                }
            }
            "@supports" | "@layer" => self.collect(body, mode, when),
            "@container" => match container(head) {
                Some(cond) => {
                    self.conds.push(cond);
                    when.push(self.conds.len() - 1);
                    self.collect(body, mode, when);
                    when.pop();
                }
                None => self.unread += 1,
            },
            "@property" => {
                let name = head.get(word.len()..).unwrap_or_default().trim();
                let initial = declarations(body)
                    .into_iter()
                    .find(|(name, _)| name.eq_ignore_ascii_case("initial-value"));
                if name.starts_with("--")
                    && let Some((_, value)) = initial.filter(|(_, value)| !value.is_empty())
                {
                    self.defaults
                        .push((name.to_ascii_lowercase(), value.to_owned()));
                }
            }
            _ if word.ends_with("keyframes") => self.count(Kind::Animation, when),
            _ => {}
        }
    }

    fn rule(&mut self, head: &str, body: &str, mode: Option<ThemeMode>, when: &[usize]) {
        let found = declarations(body);
        let in_media = |scope: Scope| mode.map_or(Some(scope), |media| scope.in_mode(media));
        let Some(scope) = global_mode(head) else {
            if !found.is_empty() {
                self.count(kind(&found), when);
                self.surface(head, &found, when, in_media);
            }
            return;
        };
        let Some(scope) = in_media(scope) else {
            return;
        };
        let mut vars = Vec::new();
        let mut plain = Vec::new();
        for (name, value) in found {
            if !name.starts_with("--") {
                plain.push((name, value));
                continue;
            }
            if image_url(value) {
                self.count(Kind::Image, when);
            }
            if !value.is_empty() {
                vars.push((name.to_ascii_lowercase(), value.to_owned()));
            }
        }
        if !plain.is_empty() {
            self.count(kind(&plain), when);
        }
        if !vars.is_empty() {
            self.globals.push(Global {
                scope,
                when: when.to_vec(),
                vars,
            });
        }
    }

    fn surface(
        &mut self,
        head: &str,
        found: &[(&str, &str)],
        when: &[usize],
        in_media: impl Fn(Scope) -> Option<Scope>,
    ) {
        let Some(value) = found
            .iter()
            .rev()
            .find(|(name, _)| {
                name.eq_ignore_ascii_case("background")
                    || name.eq_ignore_ascii_case("background-color")
            })
            .map(|(_, value)| (*value).to_owned())
            .filter(|value| !value.is_empty())
        else {
            return;
        };
        for selector in split_top(head, b',') {
            if let Some((alias, scope)) = surface(selector)
                && let Some(scope) = in_media(scope)
            {
                self.surfaces.push(Global {
                    scope,
                    when: when.to_vec(),
                    vars: vec![(format!("{SURFACE}{alias}"), value.clone())],
                });
            }
        }
    }

    fn count(&mut self, kind: Kind, when: &[usize]) {
        self.counted.push(Counted {
            kind,
            when: when.to_vec(),
        });
    }

    fn flavor(&self) -> Flavor {
        let scopes: Vec<Scope> = self
            .globals
            .iter()
            .chain(&self.surfaces)
            .map(|global| global.scope)
            .collect();
        Flavor::of(&scopes)
    }

    fn vars(
        &self,
        mode: ThemeMode,
        flavor: Flavor,
        holds: Option<&[bool]>,
    ) -> (BTreeMap<String, String>, BTreeSet<String>) {
        let mut raw: BTreeMap<String, String> = web_primitives::PRIMITIVES
            .iter()
            .map(|(name, value)| (format!("--{name}"), (*value).to_owned()))
            .chain(
                tokens::TOKENS
                    .iter()
                    .zip(table(mode, flavor))
                    .map(|(name, &rgba)| {
                        (format!("--{name}"), Color::from_rgba_u32(rgba).to_hex())
                    }),
            )
            .chain(self.defaults.iter().cloned())
            .collect();
        let mut declared = BTreeSet::new();
        for both in [true, false] {
            for (list, theirs) in [(&self.globals, true), (&self.surfaces, false)] {
                let applying = list.iter().filter(|global| {
                    global.scope.both_modes() == both
                        && global.scope.applies(mode, flavor)
                        && holds.map_or(global.when.is_empty(), |holds| {
                            global.when.iter().all(|&cond| holds[cond])
                        })
                });
                for global in applying {
                    for (name, value) in &global.vars {
                        raw.insert(name.clone(), value.clone());
                        if theirs {
                            declared.insert(name.clone());
                        }
                    }
                }
            }
        }
        (raw, declared)
    }

    fn tally(&self, holds: &[Vec<bool>], report: &mut Report) {
        for counted in &self.counted {
            let applies = holds
                .iter()
                .any(|holds| counted.when.iter().all(|&cond| holds[cond]));
            if !applies {
                continue;
            }
            match counted.kind {
                Kind::Image => report.images += 1,
                Kind::Animation => report.animations += 1,
                Kind::Layout => report.layout += 1,
                Kind::Web => report.web_rules += 1,
            }
        }
    }

    fn mode(&self, mode: ThemeMode) -> State {
        let flavor = self.flavor();
        let (raw, declared) = self.vars(mode, flavor, None);
        let resolved = resolve_all_vars(&raw);
        if self.conds.is_empty() {
            return State {
                mode,
                flavor,
                resolved,
                declared,
                holds: Vec::new(),
            };
        }
        let holds: Vec<bool> = self
            .conds
            .iter()
            .map(|cond| cond.holds(&resolved))
            .collect();
        let (raw, declared) = self.vars(mode, flavor, Some(&holds));
        State {
            mode,
            flavor,
            resolved: resolve_all_vars(&raw),
            declared,
            holds,
        }
    }
}

const fn table(mode: ThemeMode, flavor: Flavor) -> &'static [u32; tokens::TOKENS.len()] {
    match (mode, flavor) {
        (ThemeMode::Light, _) => &tokens::LIGHT,
        (ThemeMode::Dark, Flavor::Dark) => &tokens::DARK,
        (ThemeMode::Dark, Flavor::Darker) => &tokens::DARKER,
        (ThemeMode::Dark, Flavor::Midnight) => &tokens::MIDNIGHT,
    }
}

fn kind(found: &[(&str, &str)]) -> Kind {
    let named = |test: fn(&str) -> bool| {
        found
            .iter()
            .any(|(name, _)| test(&name.to_ascii_lowercase()))
    };
    if found
        .iter()
        .any(|(_, value)| value.to_ascii_lowercase().contains("url("))
    {
        Kind::Image
    } else if named(|name| name.starts_with("animation") || name.starts_with("transition")) {
        Kind::Animation
    } else if named(|name| {
        LAYOUT.contains(&name)
            || LAYOUT_PREFIXES
                .iter()
                .any(|prefix| name.starts_with(prefix))
    }) {
        Kind::Layout
    } else {
        Kind::Web
    }
}

fn image_url(value: &str) -> bool {
    let lower = value.to_ascii_lowercase();
    let mut from = 0;
    while let Some(at) = lower[from..].find("url(") {
        let start = from + at + 4;
        let end = lower[start..]
            .find(')')
            .map_or(lower.len(), |close| start + close);
        if !value[start..end]
            .trim()
            .trim_matches(['"', '\''])
            .trim()
            .is_empty()
        {
            return true;
        }
        from = end;
    }
    false
}

fn written(mode: &State, gradients: &mut BTreeSet<String>) -> Written {
    let own = own(mode, gradients);
    let derived = derived(mode, &own);
    let base = base(mode, &own, &derived);
    Written { own, derived, base }
}

fn own(mode: &State, gradients: &mut BTreeSet<String>) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for name in &mode.declared {
        let Some(bare) = name.strip_prefix("--") else {
            continue;
        };
        let value = mode.resolved.get(name).map_or("", String::as_str);
        if bare == "radius-scale" {
            if let Some(scale) = radius(value) {
                out.insert(bare.to_owned(), scale);
            }
            continue;
        }
        let target = if is_token(bare) || SUNBIRD_ALIASES.contains(&bare) {
            bare
        } else if let Some(&(_, to)) = LEGACY.iter().find(|(from, _)| *from == bare) {
            if mode.declared.contains(&format!("--{to}")) {
                continue;
            }
            to
        } else {
            continue;
        };
        if value.to_ascii_lowercase().contains("gradient(") {
            gradients.insert(target.to_owned());
        } else if let Some(color) = evaluate(value) {
            out.insert(target.to_owned(), color.to_hex());
        }
    }
    out
}

fn derived(mode: &State, own: &BTreeMap<String, String>) -> BTreeMap<String, String> {
    let backdrop = mode
        .resolved
        .get("--background-base-lowest")
        .and_then(|value| evaluate(value))
        .map(|color| color.with_alpha(u8::MAX));
    let mut out = BTreeMap::new();
    for (key, value) in mode.resolved.range(SURFACE.to_owned()..) {
        let Some(alias) = key.strip_prefix(SURFACE) else {
            break;
        };
        let set =
            |name: &str| own.contains_key(name) || mode.declared.contains(&format!("--{name}"));
        if set(alias) || surface_family(alias).iter().any(|token| set(token)) {
            continue;
        }
        let Some(color) = evaluate(value).filter(|color| color.a > 0) else {
            continue;
        };
        let color = match backdrop {
            Some(backdrop) if color.a < u8::MAX => backdrop
                .mix(color.with_alpha(u8::MAX), f32::from(color.a) / 255.0)
                .with_alpha(u8::MAX),
            _ => color,
        };
        out.insert(alias.to_owned(), color.to_hex());
    }
    out
}

fn base(
    mode: &State,
    own: &BTreeMap<String, String>,
    derived: &BTreeMap<String, String>,
) -> BTreeMap<String, String> {
    if mode.mode != ThemeMode::Dark || mode.flavor == Flavor::Dark {
        return BTreeMap::new();
    }
    let written: BTreeMap<String, String> = own
        .iter()
        .chain(derived)
        .map(|(name, value)| (format!("--{name}"), value.clone()))
        .collect();
    let covered = build_token_map(&written, mode.mode);
    tokens::TOKENS
        .iter()
        .zip(table(mode.mode, mode.flavor).iter().zip(&tokens::DARK))
        .filter(|(name, (base, dark))| base != dark && !covered.contains_key(**name))
        .map(|(name, (&base, _))| ((*name).to_owned(), Color::from_rgba_u32(base).to_hex()))
        .collect()
}

fn radius(value: &str) -> Option<String> {
    let value = value.trim();
    let scale = match value.strip_suffix('%') {
        Some(percent) => percent.trim().parse::<f32>().ok()? / 100.0,
        None => value.parse::<f32>().ok()?,
    };
    (0.0..=2.5).contains(&scale).then(|| format!("{scale}"))
}

fn first_family(value: &str) -> Option<String> {
    let family = split_top(value, b',').into_iter().find_map(|family| {
        let family = family.trim();
        let family = ['"', '\'']
            .into_iter()
            .find_map(|quote| family.strip_prefix(quote)?.strip_suffix(quote))
            .unwrap_or(family)
            .trim();
        (!family.is_empty()).then_some(family)
    })?;
    let lower = family.to_ascii_lowercase();
    let skipped = family.contains(['(', '"', '\'', '\\'])
        || lower.starts_with("ui-")
        || GENERIC.contains(&lower.as_str())
        || DISCORD_FONTS.contains(&lower.as_str());
    (!skipped).then(|| family.to_owned())
}

fn family(resolved: &BTreeMap<String, String>, names: &[&str]) -> Option<String> {
    names
        .iter()
        .find_map(|name| first_family(resolved.get(*name)?))
}

fn plain(name: &str) -> bool {
    !name.is_empty()
        && !name
            .chars()
            .any(|c| c.is_control() || matches!(c, '"' | '\\' | '{' | '}' | ';'))
}

fn font(
    family: Option<String>,
    installed: &dyn Fn(&str) -> Option<String>,
    web: &[&str],
    report: &mut Report,
) -> Option<String> {
    let family = family?;
    if let Some(name) = installed(&family).filter(|name| plain(name)) {
        return Some(name);
    }
    match web.iter().find(|seen| seen.eq_ignore_ascii_case(&family)) {
        Some(seen) => push_new(&mut report.web_fonts, shown(seen)),
        None => push_new(&mut report.missing_fonts, shown(&family)),
    }
    None
}

pub fn host(url: &str) -> String {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let host = authority
        .rsplit_once(':')
        .map_or(authority, |(host, _)| host);
    host.to_ascii_lowercase()
}

#[must_use]
pub fn shown(text: &str) -> String {
    text.chars()
        .filter(|&c| !c.is_control() && !invisible(c))
        .collect::<String>()
        .trim()
        .chars()
        .take(MAX_SHOWN)
        .collect::<String>()
        .trim_end()
        .to_owned()
}

const fn invisible(c: char) -> bool {
    matches!(
        c,
        '\u{ad}'
            | '\u{61c}'
            | '\u{180e}'
            | '\u{200b}'..='\u{200f}'
            | '\u{202a}'..='\u{202e}'
            | '\u{2060}'..='\u{206f}'
            | '\u{feff}'
            | '\u{fff9}'..='\u{fffb}'
    )
}

fn push_new(list: &mut Vec<String>, item: String) {
    if !list.contains(&item) {
        list.push(item);
    }
}

fn comment(meta: &ThemeMeta) -> String {
    let mode = meta.mode.map(|mode| match mode {
        ThemeMode::Dark => "dark",
        ThemeMode::Light => "light",
    });
    let tags = [
        (
            "name",
            Some(meta.name.as_str()).filter(|name| !name.is_empty()),
        ),
        ("author", meta.author.as_deref()),
        ("version", meta.version.as_deref()),
        ("description", meta.description.as_deref()),
        ("source", meta.source.as_deref()),
        ("mode", mode),
    ];
    let mut out = String::new();
    for (tag, value) in tags {
        if let Some(value) = value {
            let _ = writeln!(out, " * @{tag} {}", value.replace("*/", "* /"));
        }
    }
    if out.is_empty() {
        out
    } else {
        format!("/**\n{out} */\n")
    }
}

const fn flavor_name(flavor: Flavor) -> &'static str {
    match flavor {
        Flavor::Dark => "Dark",
        Flavor::Darker => "Darker",
        Flavor::Midnight => "Midnight",
    }
}

const fn mode_name(mode: ThemeMode) -> &'static str {
    match mode {
        ThemeMode::Dark => "dark",
        ThemeMode::Light => "light",
    }
}

fn render(
    meta: &ThemeMeta,
    blocks: &[(ThemeMode, BTreeMap<String, String>)],
    report: &Report,
) -> String {
    let mut css = comment(meta);
    for (mode, values) in blocks {
        if values.is_empty() {
            continue;
        }
        let _ = writeln!(css, ".theme-{} {{", mode_name(*mode));
        for (name, value) in values {
            let _ = writeln!(css, "  --{name}: {value};");
        }
        css.push_str("}\n");
    }
    for (family, face) in [
        ("gg sans", &report.font),
        ("gg sans mono", &report.code_font),
    ] {
        if let Some(face) = face {
            let _ = writeln!(
                css,
                "@font-face {{ font-family: \"{family}\"; src: local(\"{face}\"); }}"
            );
        }
    }
    css
}

fn walk_report(flat: &Flat, report: &mut Report) {
    for walked in &flat.walked {
        match walked.outcome {
            Outcome::Read => push_new(&mut report.downloaded, host(&walked.url)),
            Outcome::Failed(_) => push_new(&mut report.unreachable, host(&walked.url)),
            Outcome::OverLimit => report.over_limit += 1,
            Outcome::Font(_) | Outcome::Refused(_) => {}
        }
    }
}

fn carried(
    meta: &ThemeMeta,
    blocks: Vec<(ThemeMode, Written)>,
    flavor: Flavor,
    report: &mut Report,
) -> String {
    let own: Vec<_> = blocks
        .iter()
        .map(|(mode, written)| (*mode, written.own.clone()))
        .collect();
    let spec = ThemeSpec::parse_css(&render(meta, &own, report));
    let colors: BTreeSet<String> = MODES
        .into_iter()
        .flat_map(|mode| spec.resolve(mode).tokens.into_keys())
        .filter(|name| is_token(name))
        .collect();
    report.colors = colors.len();
    let mut all = Vec::new();
    for (mode, written) in blocks {
        for name in written.derived.keys() {
            push_new(&mut report.derived, name.clone());
        }
        if !written.base.is_empty() {
            report.base_colors = written.base.len();
            report.base = Some(flavor_name(flavor).to_owned());
        }
        let mut values = written.own;
        values.extend(written.derived);
        values.extend(written.base);
        all.push((mode, values));
    }
    render(meta, &all, report)
}

pub fn convert(
    flat: &Flat,
    only: Option<ThemeMode>,
    installed: &dyn Fn(&str) -> Option<String>,
) -> Result<Converted, ConvertError> {
    let emoji = emoji_set(&flat.css).or_else(|| {
        flat.walked
            .iter()
            .find_map(|walked| emoji_set(&format!("@import url(\"{}\");", walked.url)))
    });
    if let Some(set) = emoji {
        return Err(ConvertError::EmojiSet(set));
    }
    let mut sheet = Sheet::default();
    sheet.collect(&flat.css, None, &mut Vec::new());
    let mut report = Report {
        unread: sheet.unread,
        ..Report::default()
    };
    let modes: Vec<ThemeMode> = only.map_or_else(|| MODES.to_vec(), |mode| vec![mode]);
    let mut gradients = BTreeSet::new();
    let mut blocks = Vec::new();
    let mut holds = Vec::new();
    let mut dark = None;
    for &mode in &modes {
        let state = sheet.mode(mode);
        blocks.push((mode, written(&state, &mut gradients)));
        holds.push(state.holds.clone());
        if mode == ThemeMode::Dark {
            dark = Some(state);
        }
    }
    report.gradients = gradients.len();
    report.roundness = blocks
        .iter()
        .any(|(_, written)| written.own.contains_key("radius-scale"));
    sheet.tally(&holds, &mut report);
    walk_report(flat, &mut report);
    let dark = dark.unwrap_or_else(|| sheet.mode(ThemeMode::Dark));
    let web: Vec<&str> = flat
        .walked
        .iter()
        .filter_map(|walked| match &walked.outcome {
            Outcome::Font(family) => Some(family.as_str()),
            _ => None,
        })
        .collect();
    let main = family(
        &dark.resolved,
        &["--font-primary", "--font-display", "--font-headline"],
    );
    let code = family(&dark.resolved, &["--font-code"]);
    report.font = font(main, installed, &web, &mut report);
    report.code_font = font(code, installed, &web, &mut report);

    let mut meta = parse_css(&flat.css).meta;
    meta.params.clear();
    meta.name = shown(&meta.name);
    let css = carried(&meta, blocks, dark.flavor, &mut report);
    let spec = ThemeSpec::parse_css(&css);
    if report.colors == 0
        && report.derived.is_empty()
        && report.base_colors == 0
        && !report.roundness
    {
        return Err(ConvertError::NoColors);
    }
    Ok(Converted {
        css,
        meta: spec.meta,
        report,
    })
}
