use std::fmt::Write as _;

const ROLES: usize = 11;
type Palette = [u32; ROLES];

#[derive(Debug, PartialEq, Eq)]
pub struct CodeTheme {
    pub id: &'static str,
    dark: Palette,
    light: Option<Palette>,
}

const TOKENS: [(&str, usize); 19] = [
    ("comment", 0),
    ("keyword", 1),
    ("string", 2),
    ("link", 2),
    ("number", 3),
    ("title", 4),
    ("builtin", 4),
    ("decorator", 4),
    ("type", 5),
    ("namespace", 5),
    ("variable", 6),
    ("property", 6),
    ("attribute", 7),
    ("operator", 8),
    ("tag", 9),
    ("section", 9),
    ("bullet", 9),
    ("escape", 10),
    ("regexp", 10),
];

pub const THEMES: [CodeTheme; 8] = [
    CodeTheme {
        id: "vscode",
        dark: [
            0x006a_9955,
            0x0056_9cd6,
            0x00ce_9178,
            0x00b5_cea8,
            0x00dc_dcaa,
            0x004e_c9b0,
            0x009c_dcfe,
            0x009c_dcfe,
            0x00d4_d4d4,
            0x0056_9cd6,
            0x00d7_ba7d,
        ],
        light: Some([
            0x0000_8000,
            0x0000_00ff,
            0x00a3_1515,
            0x0009_8658,
            0x0079_5e26,
            0x0026_7f99,
            0x0000_1080,
            0x00e5_0000,
            0x0000_0000,
            0x0080_0000,
            0x00ee_0000,
        ]),
    },
    CodeTheme {
        id: "github",
        dark: [
            0x0091_98a1,
            0x00ff_7b72,
            0x00a5_d6ff,
            0x0079_c0ff,
            0x00d2_a8ff,
            0x00ff_a657,
            0x00f0_f6fc,
            0x0079_c0ff,
            0x00ff_7b72,
            0x007e_e787,
            0x0079_c0ff,
        ],
        light: Some([
            0x0059_636e,
            0x00cf_222e,
            0x000a_3069,
            0x0005_50ae,
            0x0066_39ba,
            0x0095_3800,
            0x001f_2328,
            0x0005_50ae,
            0x00cf_222e,
            0x0005_50ae,
            0x0005_50ae,
        ]),
    },
    CodeTheme {
        id: "one",
        dark: [
            0x007f_848e,
            0x00c6_78dd,
            0x0098_c379,
            0x00d1_9a66,
            0x0061_afef,
            0x00e5_c07b,
            0x00e0_6c75,
            0x00d1_9a66,
            0x00ab_b2bf,
            0x00e0_6c75,
            0x0056_b6c2,
        ],
        light: Some([
            0x00a0_a1a7,
            0x00a6_26a4,
            0x0050_a14f,
            0x0098_6801,
            0x0040_78f2,
            0x00c1_8401,
            0x00e4_5649,
            0x0098_6801,
            0x0038_3a42,
            0x00e4_5649,
            0x0001_84bc,
        ]),
    },
    CodeTheme {
        id: "dracula",
        dark: [
            0x0062_72a4,
            0x00ff_79c6,
            0x00f1_fa8c,
            0x00bd_93f9,
            0x0050_fa7b,
            0x008b_e9fd,
            0x00f8_f8f2,
            0x0050_fa7b,
            0x00ff_79c6,
            0x00ff_79c6,
            0x00ff_79c6,
        ],
        light: None,
    },
    CodeTheme {
        id: "monokai",
        dark: [
            0x0088_846f,
            0x00f9_2672,
            0x00e6_db74,
            0x00ae_81ff,
            0x00a6_e22e,
            0x0066_d9ef,
            0x00f8_f8f2,
            0x00a6_e22e,
            0x00f9_2672,
            0x00f9_2672,
            0x00ae_81ff,
        ],
        light: None,
    },
    CodeTheme {
        id: "nord",
        dark: [
            0x0061_6e88,
            0x0081_a1c1,
            0x00a3_be8c,
            0x00b4_8ead,
            0x0088_c0d0,
            0x008f_bcbb,
            0x00d8_dee9,
            0x008f_bcbb,
            0x0081_a1c1,
            0x0081_a1c1,
            0x00eb_cb8b,
        ],
        light: None,
    },
    CodeTheme {
        id: "solarized",
        dark: [
            0x0058_6e75,
            0x0085_9900,
            0x002a_a198,
            0x00d3_3682,
            0x0026_8bd2,
            0x00cb_4b16,
            0x0083_9496,
            0x0093_a1a1,
            0x0085_9900,
            0x0026_8bd2,
            0x00cb_4b16,
        ],
        light: Some([
            0x0093_a1a1,
            0x0085_9900,
            0x002a_a198,
            0x00d3_3682,
            0x0026_8bd2,
            0x00cb_4b16,
            0x0065_7b83,
            0x0093_a1a1,
            0x0085_9900,
            0x0026_8bd2,
            0x00cb_4b16,
        ]),
    },
    CodeTheme {
        id: "catppuccin",
        dark: [
            0x0093_99b2,
            0x00cb_a6f7,
            0x00a6_e3a1,
            0x00fa_b387,
            0x0089_b4fa,
            0x00f9_e2af,
            0x00cd_d6f4,
            0x00f9_e2af,
            0x0094_e2d5,
            0x0089_b4fa,
            0x00f5_c2e7,
        ],
        light: Some([
            0x007c_7f93,
            0x0088_39ef,
            0x0040_a02b,
            0x00fe_640b,
            0x001e_66f5,
            0x00df_8e1d,
            0x004c_4f69,
            0x00df_8e1d,
            0x0017_9299,
            0x001e_66f5,
            0x00ea_76cb,
        ]),
    },
];

#[must_use]
pub fn sheet(theme: &CodeTheme) -> String {
    let mut css = String::new();
    let palettes = [("dark", Some(&theme.dark)), ("light", theme.light.as_ref())];
    for (mode, palette) in palettes {
        let Some(palette) = palette else { continue };
        let _ = write!(css, ".theme-{mode} {{");
        for (token, role) in TOKENS {
            let _ = write!(css, "--text-code-{token}:#{:06x};", palette[role]);
        }
        css.push('}');
    }
    css
}
