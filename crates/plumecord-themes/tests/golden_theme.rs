use std::fs;
use std::path::{Path, PathBuf};

use plumecord_themes::compile::{Caps, compile, shown};
use plumecord_themes::theme::parse;

const FIXTURES: [&str; 4] = ["palette-only", "full", "layout", "hostile"];
const SHA: &str = "ab12cd34ef56ab12cd34ef56ab12cd34ef56ab12cd34ef56ab12cd34ef56ab12";

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("themes")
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
        let theme = parse(&fs::read(dir.join("theme.toml")).unwrap()).unwrap();
        let css = compile(&theme, SHA, &figtree);
        let mut lines = shown(&theme, &Caps::ALL, &figtree).lines().join("\n");
        lines.push('\n');
        if bless {
            fs::write(dir.join("expected.css"), &css).unwrap();
            fs::write(dir.join("expected.shown"), &lines).unwrap();
            continue;
        }
        assert_eq!(css, read(&dir.join("expected.css")), "{name} css");
        assert_eq!(lines, read(&dir.join("expected.shown")), "{name} shown");
    }
}
