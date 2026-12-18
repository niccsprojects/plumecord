use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use phoenix_themes::css::resolve_all_vars;
use phoenix_themes::{ThemeMode, ThemeSpec};
use plumecord_themes::imports::{MAX_FILE, emoji_set, flatten};
use plumecord_themes::read::{declarations, statements};
use plumecord_themes::{ConvertError, cache_name, convert, evaluate, is_token};

use crate::{XtaskError, sunbird};

const OUT: &str = "crates/plumecord-themes/src/web_primitives.rs";
const SURFACES: [&str; 9] = [
    "background-base-lowest",
    "background-base-lower",
    "background-base-low",
    "chat-background-default",
    "background-surface-high",
    "background-secondary-alt",
    "text-default",
    "text-muted",
    "background-brand",
];

fn io(context: &Path) -> impl FnOnce(std::io::Error) -> XtaskError + '_ {
    move |source| XtaskError::Io {
        context: context.display().to_string(),
        source,
    }
}

#[must_use]
pub fn primitives(css: &str) -> BTreeMap<String, String> {
    let mut raw = BTreeMap::new();
    for statement in statements(css) {
        let Some(body) = statement.body else {
            continue;
        };
        let head = statement.head.trim();
        if !head.eq_ignore_ascii_case(":root") && !head.eq_ignore_ascii_case("html") {
            continue;
        }
        for (name, value) in declarations(body) {
            if name.starts_with("--") && !value.is_empty() {
                raw.insert(name.to_ascii_lowercase(), value.to_owned());
            }
        }
    }
    resolve_all_vars(&raw)
        .into_iter()
        .filter_map(|(name, value)| {
            let bare = name.strip_prefix("--")?.to_owned();
            if is_token(&bare) {
                return None;
            }
            if let Some(color) = evaluate(&value) {
                return Some((bare, color.to_hex()));
            }
            let triple = value.split_ascii_whitespace().collect::<Vec<_>>().join(" ");
            let bare_triple =
                !triple.contains([',', '/']) && evaluate(&format!("hsl({triple})")).is_some();
            bare_triple.then_some((bare, triple))
        })
        .collect()
}

pub fn web_primitives(css: &Path) -> Result<(), XtaskError> {
    let text = fs::read_to_string(css).map_err(io(css))?;
    let found = primitives(&text);
    let file = css
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default();
    let mut entries = String::new();
    for (name, value) in &found {
        let _ = write!(entries, "({name:?}, {value:?}),");
    }
    let out = sunbird::root().join(OUT);
    fs::write(
        &out,
        format!(
            "pub const WEB_CSS: &str = {file:?};\npub const PRIMITIVES: &[(&str, &str)] = &[{entries}];\n"
        ),
    )
    .map_err(io(&out))?;
    let status = Command::new("rustfmt")
        .args(["--edition", "2024"])
        .arg(&out)
        .status()
        .map_err(io(Path::new("rustfmt")))?;
    if !status.success() {
        return Err(XtaskError::Tokens(format!(
            "rustfmt failed on {}",
            out.display()
        )));
    }
    println!("Wrote {OUT} with {} primitives from {file}", found.len());
    Ok(())
}

fn vencord_themes() -> Result<PathBuf, XtaskError> {
    std::env::var_os("APPDATA")
        .map(|appdata| Path::new(&appdata).join("Vencord").join("themes"))
        .ok_or_else(|| XtaskError::Tokens("APPDATA is not set, pass --vencord".to_owned()))
}

pub fn report(
    vencord: Option<&Path>,
    imports: Option<&Path>,
    fonts: &[String],
) -> Result<(), XtaskError> {
    let folder = match vencord {
        Some(folder) => folder.to_path_buf(),
        None => vencord_themes()?,
    };
    let mut files: Vec<PathBuf> = fs::read_dir(&folder)
        .map_err(io(&folder))?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("css"))
        })
        .collect();
    files.sort();
    let installed = |family: &str| {
        fonts
            .iter()
            .find(|font| font.eq_ignore_ascii_case(family))
            .cloned()
    };
    for path in files {
        let bytes = fs::read(&path).map_err(io(&path))?;
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        if bytes.len() > MAX_FILE {
            println!("{name}: larger than 1 MB\n");
            continue;
        }
        let text = String::from_utf8_lossy(&bytes);
        if let Some(set) = emoji_set(&text) {
            println!("{name}: emoji set {set}\n");
            continue;
        }
        let mut missing = Vec::new();
        let flat = flatten(&text, None, &mut |url: &str| {
            let cached = imports.map(|dir| dir.join(cache_name(url)));
            cached.and_then(|file| fs::read(file).ok()).ok_or_else(|| {
                missing.push(url.to_owned());
                "offline".to_owned()
            })
        });
        println!("{name}");
        for url in &missing {
            println!("  missing {url}");
        }
        match convert(&flat, None, &installed) {
            Ok(converted) => {
                let report = &converted.report;
                println!("  {}", report.carried());
                for line in [report.left_out(), report.downloaded_line()]
                    .into_iter()
                    .flatten()
                {
                    println!("  {line}");
                }
                for name in &report.derived {
                    println!("  derived {name}");
                }
                if let Some(base) = &report.base {
                    println!("  base {base}, {} colors", report.base_colors);
                }
                let dark = ThemeSpec::parse_css(&converted.css).resolve(ThemeMode::Dark);
                for token in SURFACES {
                    let value = dark
                        .tokens
                        .get(token)
                        .map_or_else(|| "not set".to_owned(), |color| color.to_hex());
                    println!("  dark {token} {value}");
                }
            }
            Err(ConvertError::EmojiSet(set)) => println!("  emoji set {set}"),
            Err(ConvertError::NoColors) => println!("  no colors"),
        }
        println!();
    }
    Ok(())
}
