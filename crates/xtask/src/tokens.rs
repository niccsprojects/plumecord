use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use plumecord_discovery::{DiscordChannel, find_installs};
use serde_json::{Map, Value};

use crate::{XtaskError, sunbird};

const OUT: &str = "crates/plumecord-themes/src/tokens.rs";
const NEEDLE: &[u8] = b"{\n  \"name\": \"Mana\"";

#[must_use]
pub fn mana_table(bytes: &[u8]) -> Option<Value> {
    let start = bytes
        .windows(NEEDLE.len())
        .position(|window| window == NEEDLE)?;
    serde_json::Deserializer::from_slice(&bytes[start..])
        .into_iter::<Value>()
        .next()?
        .ok()
}

pub fn generate(exe: Option<&Path>) -> Result<(), XtaskError> {
    let (exe, build) = exe_and_build(exe)?;
    let bytes = fs::read(&exe).map_err(|source| XtaskError::Io {
        context: exe.display().to_string(),
        source,
    })?;
    let table = mana_table(&bytes).ok_or_else(|| {
        XtaskError::Tokens(format!("{} holds no Mana token table", exe.display()))
    })?;
    write(OUT, &render(&table, &build)?)?;
    println!("Wrote {OUT} from Discord {build}");
    Ok(())
}

pub(crate) fn write(out: &str, source: &str) -> Result<(), XtaskError> {
    let out = sunbird::root().join(out);
    fs::write(&out, source).map_err(|source| XtaskError::Io {
        context: out.display().to_string(),
        source,
    })?;
    let status = Command::new("rustfmt")
        .args(["--edition", "2024"])
        .arg(&out)
        .status()
        .map_err(|source| XtaskError::Io {
            context: "rustfmt".to_owned(),
            source,
        })?;
    if !status.success() {
        return Err(XtaskError::Tokens(format!(
            "rustfmt failed on {}",
            out.display()
        )));
    }
    Ok(())
}

pub(crate) fn exe_and_build(exe: Option<&Path>) -> Result<(PathBuf, String), XtaskError> {
    match exe {
        Some(exe) => Ok((exe.to_path_buf(), build_of(exe)?)),
        None => newest_stable(),
    }
}

pub(crate) fn newest_stable() -> Result<(PathBuf, String), XtaskError> {
    let local = std::env::var_os("LOCALAPPDATA")
        .ok_or_else(|| XtaskError::Tokens("LOCALAPPDATA is not set, pass --exe".to_owned()))?;
    find_installs(Path::new(&local))
        .into_iter()
        .find(|install| install.channel == DiscordChannel::Stable)
        .map(|install| (install.exe, install.version.to_string()))
        .ok_or_else(|| XtaskError::Tokens("no Discord Stable install found, pass --exe".to_owned()))
}

fn build_of(exe: &Path) -> Result<String, XtaskError> {
    exe.parent()
        .and_then(Path::file_name)
        .and_then(|name| name.to_str())
        .and_then(|name| name.strip_prefix("phoenix-"))
        .and_then(|version| semver::Version::parse(version).ok())
        .map(|version| version.to_string())
        .ok_or_else(|| {
            XtaskError::Tokens(format!(
                "{} is not inside a phoenix-<version> folder",
                exe.display()
            ))
        })
}

fn colors<'a>(table: &'a Value, id: &str) -> Result<&'a Map<String, Value>, XtaskError> {
    table["themes"]
        .as_array()
        .and_then(|themes| themes.iter().find(|theme| theme["id"] == id))
        .and_then(|theme| theme["colors"].as_object())
        .ok_or_else(|| XtaskError::Tokens(format!("the Mana table has no {id} colors")))
}

fn rgba(name: &str, value: Option<&Value>) -> Result<u32, XtaskError> {
    value
        .and_then(Value::as_str)
        .and_then(|hex| hex.strip_prefix('#'))
        .filter(|hex| hex.len() == 8)
        .and_then(|hex| u32::from_str_radix(hex, 16).ok())
        .ok_or_else(|| XtaskError::Tokens(format!("{name} is not a #rrggbbaa color")))
}

fn literal(value: u32) -> String {
    format!("0x{:04x}_{:04x}", value >> 16, value & 0xffff)
}

fn render(table: &Value, build: &str) -> Result<String, XtaskError> {
    let mut names: Vec<&String> = colors(table, "dark")?.keys().collect();
    names.sort();
    let count = names.len();
    let mut tokens = String::new();
    for name in &names {
        let _ = write!(tokens, "{name:?},");
    }
    let mut out = format!(
        "pub const BUILD: &str = {build:?};\npub const TOKENS: [&str; {count}] = [{tokens}];\n"
    );
    for id in ["dark", "light", "midnight", "darker"] {
        let colors = colors(table, id)?;
        let mut values = String::new();
        for name in &names {
            let _ = write!(values, "{},", literal(rgba(name, colors.get(*name))?));
        }
        let _ = writeln!(
            out,
            "pub const {}: [u32; {count}] = [{values}];",
            id.to_ascii_uppercase()
        );
    }
    Ok(out)
}
