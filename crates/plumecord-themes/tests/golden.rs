use std::fs;
use std::path::{Path, PathBuf};

use phoenix_themes::ThemeSpec;
use plumecord_themes::imports::flatten;
use plumecord_themes::read::statements;
use plumecord_themes::{
    ConvertError, Converted, LEGACY, SUNBIRD_ALIASES, ThemeMode, cache_name, convert, is_token,
};

const FIXTURES: [&str; 6] = ["midnight", "amoled", "pyrite", "github", "softx", "emoji"];

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join(name)
}

fn figtree(family: &str) -> Option<String> {
    family
        .eq_ignore_ascii_case("figtree")
        .then(|| "Figtree".to_owned())
}

fn read(path: &Path) -> String {
    fs::read_to_string(path)
        .unwrap_or_default()
        .replace("\r\n", "\n")
}

#[test]
fn fixture_themes_match() {
    let bless = std::env::var_os("PLUMECORD_BLESS").is_some_and(|value| value == "1");
    for name in FIXTURES {
        let dir = fixture(name);
        let (css, report) = rendered(&run(name));
        if bless {
            fs::write(dir.join("expected.css"), &css).unwrap();
            fs::write(dir.join("expected.report"), &report).unwrap();
            continue;
        }
        assert_eq!(css, read(&dir.join("expected.css")), "{name} css");
        assert_eq!(report, read(&dir.join("expected.report")), "{name} report");
    }
}
