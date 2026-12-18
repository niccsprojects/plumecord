use crate::theme::{Theme, parse};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BuiltIn {
    pub slug: &'static str,
    pub toml: &'static str,
}

pub const BUILT_IN: [BuiltIn; 3] = [
    BuiltIn {
        slug: "amoled",
        toml: include_str!("../themes/amoled.theme.toml"),
    },
    BuiltIn {
        slug: "nightfall",
        toml: include_str!("../themes/nightfall.theme.toml"),
    },
    BuiltIn {
        slug: "carbon",
        toml: include_str!("../themes/carbon.theme.toml"),
    },
];

#[must_use]
pub fn built_in(slug: &str) -> Option<Theme> {
    BUILT_IN
        .iter()
        .find(|built_in| built_in.slug == slug)
        .and_then(|built_in| parse(built_in.toml.as_bytes()).ok())
}
