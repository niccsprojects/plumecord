use std::fmt::Write as _;

use phoenix_themes::Hsla;

use crate::Color;
use crate::tokens::{DARK, LIGHT, TOKENS};

pub const DEFAULT: &str = "313338";

const DARK_BASE: usize = 68;
const LIGHT_BASE: usize = 1;

const NEUTRALS: [u32; 100] = [
    0xff_ffff, 0xfb_fbfb, 0xf7_f7f8, 0xf3_f3f4, 0xef_eff1, 0xeb_eced, 0xe8_e8ea, 0xe4_e4e6,
    0xe0_e0e3, 0xdc_dcdf, 0xd8_d9dc, 0xd4_d5d8, 0xd1_d1d5, 0xcd_cdd1, 0xc9_cace, 0xc5_c6ca,
    0xc2_c2c7, 0xbe_bec3, 0xba_bbc0, 0xb6_b7bc, 0xb3_b3b9, 0xaf_b0b6, 0xab_acb2, 0xa8_a8af,
    0xa4_a5ab, 0xa0_a1a8, 0x9d_9ea5, 0x99_9aa1, 0x96_979e, 0x92_939b, 0x8f_9097, 0x8b_8c94,
    0x88_8991, 0x84_858d, 0x81_828a, 0x7d_7e87, 0x7a_7b83, 0x76_7780, 0x73_747d, 0x70_717a,
    0x6c_6d76, 0x69_6a73, 0x66_6770, 0x62_636d, 0x5f_606a, 0x5c_5d67, 0x59_5a63, 0x55_5660,
    0x52_535d, 0x4f_505a, 0x4d_4e58, 0x4c_4d56, 0x4a_4b55, 0x49_4a53, 0x47_4851, 0x46_474f,
    0x44_454d, 0x43_434c, 0x41_424a, 0x3f_4048, 0x3e_3f46, 0x3c_3d45, 0x3b_3c43, 0x39_3a41,
    0x38_3940, 0x36_373e, 0x35_363c, 0x34_343a, 0x32_3339, 0x31_3137, 0x2f_3035, 0x2e_2e34,
    0x2c_2d32, 0x2b_2b31, 0x29_2a2f, 0x28_282d, 0x27_272c, 0x25_262a, 0x24_2429, 0x22_2327,
    0x21_2125, 0x20_2024, 0x1e_1f22, 0x1d_1d21, 0x1b_1c1f, 0x1a_1a1e, 0x19_191c, 0x17_181b,
    0x16_1619, 0x15_1518, 0x13_1416, 0x12_1214, 0x10_1013, 0x0e_0e10, 0x0c_0c0e, 0x0a_0a0c,
    0x07_0709, 0x05_0506, 0x02_0203, 0x00_0000,
];

#[must_use]
pub fn color(text: &str) -> Option<Color> {
    let hex = text.trim();
    let hex = hex.strip_prefix('#').unwrap_or(hex);
    if hex.len() != 6 || !hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    let rgb = u32::from_str_radix(hex, 16).ok()?;
    Some(opaque(rgb))
}

const fn opaque(rgb: u32) -> Color {
    Color::from_rgba_u32(rgb << 8 | 0xff)
}

#[must_use]
pub fn is_neutral(default: Color) -> bool {
    NEUTRALS[1..99].contains(&(default.to_rgba_u32() >> 8))
}

#[must_use]
pub fn tint(default: Color, pick: Color, base: Color) -> Color {
    let pick = pick.to_hsla();
    Color::from_hsla(Hsla {
        h: pick.h,
        s: pick.s,
        l: pick.l + default.to_hsla().l - base.to_hsla().l,
        a: f32::from(default.a) / 255.0,
    })
}

#[must_use]
pub fn sheet(pick: Color) -> String {
    let mut css = String::new();
    for (class, table, base) in [
        (".theme-dark", &DARK, DARK_BASE),
        (".theme-light", &LIGHT, LIGHT_BASE),
    ] {
        let base = opaque(NEUTRALS[base]);
        css.push_str(class);
        css.push_str(" {\n");
        for (name, packed) in TOKENS.iter().zip(table) {
            let default = Color::from_rgba_u32(*packed);
            if is_neutral(default) {
                let _ = writeln!(css, "  --{name}: {};", tint(default, pick, base).to_hex());
            }
        }
        css.push_str("}\n");
    }
    css
}
