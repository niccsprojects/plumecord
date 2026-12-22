use std::fmt::Write as _;
use std::fs;
use std::path::Path;

use phoenix_themes::Hsla;
use plumecord_themes::Color;
use plumecord_themes::compile::{Caps, compile, shown};
use plumecord_themes::derive::low_contrast;
use plumecord_themes::mapping::{Support, slot};
use plumecord_themes::slots::{COLORS, HIDEABLE};
use plumecord_themes::theme::{FormatError, Theme, merge, parse};
use sha2::{Digest, Sha256};

use crate::XtaskError;

const PROBE: &str = "probe.theme.css";
const LAYOUT: &str = "probe-layout.theme.css";

fn io(context: &Path) -> impl FnOnce(std::io::Error) -> XtaskError + '_ {
    move |source| XtaskError::Io {
        context: context.display().to_string(),
        source,
    }
}

fn refused(path: &Path) -> impl FnOnce(FormatError) -> XtaskError + '_ {
    move |error| XtaskError::Build(format!("{}: {error}", path.display()))
}

fn installed(family: &str) -> Option<String> {
    (!family.is_empty()).then(|| family.to_owned())
}

#[must_use]
pub fn color(index: usize) -> Color {
    let step = u16::try_from(index % 360).unwrap_or_default();
    let hue = f32::from(step.wrapping_mul(137) % 360) / 360.0;
    let light = if index % 2 == 0 { 0.45 } else { 0.62 };
    Color::from_hsla(Hsla {
        h: hue,
        s: 0.8,
        l: light,
        a: 1.0,
    })
}

#[must_use]
pub fn probe_theme() -> Theme {
    let mut theme = Theme {
        name: "Plumecord probe".to_owned(),
        ..Theme::default()
    };
    for (index, key) in COLORS.iter().enumerate() {
        if !key.starts_with("palette.") {
            theme.colors.insert((*key).to_owned(), color(index));
        }
    }
    theme
}

fn layout_theme() -> Result<Theme, FormatError> {
    let hide: Vec<String> = HIDEABLE.iter().map(|name| format!("\"{name}\"")).collect();
    parse(
        format!(
            "plumecord-theme = 1\nname = \"Plumecord layout probe\"\n[shape.corners]\npanels = 16\nchat-input = 12\n[layout]\npanels = \"floating\"\ngap = 12\nmember-list = \"left\"\nmember-list-width = 300\nchat-max-width = 900\nhide = [{}]\n[layout.header]\nheight = 56\n[layout.composer]\nfloating = true\n",
            hide.join(", ")
        )
        .as_bytes(),
    )
}

#[must_use]
pub fn legend() -> String {
    let mut text = String::new();
    for (index, key) in COLORS.iter().enumerate() {
        if key.starts_with("palette.") {
            continue;
        }
        let Some(slot) = slot(key) else {
            continue;
        };
        let support = match slot.support {
            Support::Yes => "tokens".to_owned(),
            Support::Needs(cap) => format!("needs {cap:?}"),
            Support::No(_) => "not drawn".to_owned(),
        };
        let _ = writeln!(
            text,
            "{:<28} {}  {:<26} {support}",
            key,
            color(index).to_hex(),
            slot.label
        );
    }
    text
}

pub fn theme_probe(out: &Path) -> Result<(), XtaskError> {
    fs::create_dir_all(out).map_err(io(out))?;
    let probe = out.join(PROBE);
    fs::write(&probe, compile(&probe_theme(), "", &installed)).map_err(io(&probe))?;
    let layout = out.join(LAYOUT);
    let theme = layout_theme().map_err(refused(&layout))?;
    fs::write(&layout, compile(&theme, "", &installed)).map_err(io(&layout))?;
    println!("wrote {} and {}", probe.display(), layout.display());
    print!("{}", legend());
    for line in shown(&theme, &Caps::ALL, &installed).lines() {
        println!("{LAYOUT}: {line}");
    }
    Ok(())
}

pub fn theme_compile(file: &Path, look: Option<&Path>) -> Result<(), XtaskError> {
    let bytes = fs::read(file).map_err(io(file))?;
    let mut hash = Sha256::new();
    hash.update(&bytes);
    let mut theme = parse(&bytes).map_err(refused(file))?;
    if let Some(look) = look {
        let extra = fs::read(look).map_err(io(look))?;
        hash.update(&extra);
        theme = merge(&theme, &parse(&extra).map_err(refused(look))?);
    }
    let sha = hash
        .finalize()
        .iter()
        .fold(String::with_capacity(64), |mut hex, byte| {
            let _ = write!(hex, "{byte:02x}");
            hex
        });
    print!("{}", compile(&theme, &sha, &installed));
    for line in shown(&theme, &Caps::ALL, &installed).lines() {
        eprintln!("{line}");
    }
    for (front, back, ratio) in low_contrast(&theme, None) {
        eprintln!("Low contrast: {front} on {back} is {ratio:.2}");
    }
    Ok(())
}
