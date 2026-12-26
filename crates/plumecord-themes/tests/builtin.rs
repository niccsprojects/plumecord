use phoenix_themes::ThemeSpec;
use plumecord_themes::builtin::BUILT_IN;
use plumecord_themes::compile::{COMPILER, compile, header};
use plumecord_themes::derive::resolve;
use plumecord_themes::theme::{FORMAT, Theme, parse};
use plumecord_themes::{Color, ThemeMode, tokens};

const SHA: &str = "0f1e2d3c4b5a69788796a5b4c3d2e1f00f1e2d3c4b5a69788796a5b4c3d2e1f0";

const fn none(_: &str) -> Option<String> {
    None
}

fn themes() -> Vec<(&'static str, Theme)> {
    BUILT_IN
        .iter()
        .map(|built_in| (built_in.slug, parse(built_in.toml.as_bytes()).unwrap()))
        .collect()
}

fn at(table: &[u32; tokens::TOKENS.len()], name: &str) -> Color {
    Color::from_rgba_u32(table[tokens::TOKENS.binary_search(&name).unwrap()])
}

#[test]
fn built_ins_compile_and_read_back() {
    for (slug, theme) in themes() {
        let css = compile(&theme, SHA, &none);
        assert_eq!(header(&css), Some((FORMAT, COMPILER, SHA.to_owned())));
        let spec = ThemeSpec::parse_css(&css);
        let table = resolve(&theme);
        for mode in [ThemeMode::Dark, ThemeMode::Light] {
            let resolved = spec.resolve(mode);
            for name in tokens::TOKENS {
                assert_eq!(
                    resolved.tokens.get(name),
                    Some(&at(&table, name)),
                    "{slug}: {name}"
                );
            }
            assert_eq!(resolved.radius_scale, theme.radius, "{slug}");
        }
        let problems = spec.elements().problems;
        assert!(problems.is_empty(), "{slug}: {problems:?}");
    }
}
