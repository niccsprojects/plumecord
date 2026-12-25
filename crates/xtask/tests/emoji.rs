use std::collections::BTreeSet;

use plumecord_themes::emoji_names::{STEMS, UNNAMED};
use xtask::emoji::{Emoji, GAPS, is_gap, records, render, stem};

#[test]
fn stems_follow_twemoji() {
    assert_eq!(stem("\u{1f600}"), "1f600");
    assert_eq!(stem("\u{2764}\u{fe0f}"), "2764");
    assert_eq!(stem("\u{1f44d}\u{1f3fd}"), "1f44d-1f3fd");
    assert_eq!(
        stem("\u{1f574}\u{fe0f}\u{200d}\u{2642}\u{fe0f}"),
        "1f574-fe0f-200d-2642-fe0f"
    );
}

fn image(rdata: &[u8], base: u64, rva: u32) -> Vec<u8> {
    let mut exe = vec![0_u8; 0x200];
    exe[0x3c..0x40].copy_from_slice(&0x80_u32.to_le_bytes());
    exe[0x80 + 6..0x80 + 8].copy_from_slice(&1_u16.to_le_bytes());
    exe[0x80 + 20..0x80 + 22].copy_from_slice(&0xf0_u16.to_le_bytes());
    exe[0x80 + 48..0x80 + 56].copy_from_slice(&base.to_le_bytes());
    let section = 0x80 + 24 + 0xf0;
    exe[section..section + 8].copy_from_slice(b".rdata\0\0");
    exe[section + 12..section + 16].copy_from_slice(&rva.to_le_bytes());
    exe[section + 16..section + 20]
        .copy_from_slice(&u32::try_from(rdata.len()).unwrap().to_le_bytes());
    exe[section + 20..section + 24].copy_from_slice(&0x200_u32.to_le_bytes());
    exe.extend_from_slice(rdata);
    exe
}

fn registry(emoji: &[(&str, &[&str], u8)], hole: Option<usize>) -> Vec<u8> {
    let base = 0x1_4000_0000_u64;
    let rva = 0x1000_u32;
    let mut rows = Vec::new();
    let mut lists = Vec::new();
    let mut text = Vec::new();
    let lists_at = emoji.len() * 48;
    let text_at = lists_at
        + emoji
            .iter()
            .map(|(_, names, _)| names.len() * 16)
            .sum::<usize>();
    let at = |offset: usize| base + u64::from(rva) + u64::try_from(offset).unwrap();
    for (index, (surrogates, names, category)) in emoji.iter().enumerate() {
        let mut row = Vec::new();
        for word in [
            at(text_at + text.len()),
            surrogates.len() as u64,
            at(lists_at + lists.len()),
            names.len() as u64,
            u64::from(*category) << 48 | 0x1_003c,
            0,
        ] {
            row.extend(word.to_le_bytes());
        }
        if hole == Some(index) {
            row.fill(0);
        }
        rows.extend(row);
        text.extend(surrogates.bytes());
        for name in *names {
            lists.extend(at(text_at + text.len()).to_le_bytes());
            lists.extend((name.len() as u64).to_le_bytes());
            text.extend(name.bytes());
        }
    }
    rows.extend(lists);
    rows.extend(text);
    rows.resize(rows.len().next_multiple_of(8), 0);
    image(&rows, base, rva)
}

fn emoji(stem: &str, names: &[&str], category: Option<&'static str>) -> Emoji {
    Emoji {
        stem: stem.to_owned(),
        names: names.iter().map(|&name| name.to_owned()).collect(),
        category,
        marked: false,
    }
}

const REGISTRY: &[(&str, &[&str], u8)] = &[
    ("\u{1f600}", &["grinning", "grinning_face"], 0),
    ("\u{1fa85}", &["pi\u{f1}ata"], 3),
    ("\u{1f1fa}\u{1f1f8}", &["flag_us"], 7),
    ("\u{1f3fb}", &["skin-tone-1"], 8),
];

#[test]
fn emoji_records_are_read_from_a_binary() {
    assert_eq!(
        records(&registry(REGISTRY, None)),
        [
            emoji("1f600", &["grinning", "grinning_face"], Some("people")),
            emoji("1fa85", &["pi\u{f1}ata"], Some("activity")),
            emoji("1f1fa-1f1f8", &["flag_us"], Some("flags")),
            emoji("1f3fb", &["skin-tone-1"], None),
        ]
    );
    assert_eq!(records(&registry(REGISTRY, Some(1))).len(), 2);
    assert_eq!(records(b"MZ"), []);
    assert_eq!(records(&[]), []);
}

#[test]
fn the_table_holds_named_emoji_and_lists_the_rest() {
    let found = records(&registry(REGISTRY, None));
    let table = render(&found, &["pi\u{f1}ata", "skin-tone-1"], "2.0.1").unwrap();
    for part in [
        "BUILD: &str = \"2.0.1\"",
        "NAMES: &[(&str, &str)] = &[(\"flag_us\", \"flags\"),(\"grinning\", \"people\"),]",
        "STEMS: &[(&str, &str)] = &[(\"1f1fa-1f1f8\", \"flag_us\"),(\"1f600\", \"grinning\"),]",
        "UNNAMED: &[(&str, &str)] = &[(\"1f3fb\", \"skin-tone-1\"),(\"1fa85\", \"pi\u{f1}ata\"),]",
    ] {
        assert!(table.contains(part), "{part} in {table}");
    }
}

#[test]
fn emoji_without_a_usable_name_must_be_a_listed_gap() {
    let found = records(&registry(REGISTRY, None));
    assert!(render(&found, &["pi*", "skin-tone-1"], "2.0.1").is_ok());
    for gaps in [
        &["skin-tone-1"][..],
        &["pi\u{f1}ata"],
        &["pi\u{f1}ata", "skin-tone-1", "gone"],
    ] {
        assert!(render(&found, gaps, "2.0.1").is_err(), "{gaps:?}");
    }
    let twice = [found[0].clone(), found[0].clone()];
    assert!(render(&twice, &[], "2.0.1").is_err());
}

#[test]
fn every_emoji_of_the_shipped_build_has_a_name_or_is_a_known_gap() {
    for &(stem, name) in UNNAMED {
        assert!(is_gap(GAPS, name), "{stem} {name}");
    }
    for &(stem, name) in STEMS {
        assert!(!is_gap(GAPS, name), "{stem} {name}");
    }
    for gap in GAPS {
        assert!(
            UNNAMED.iter().any(|&(_, name)| is_gap(&[gap], name)),
            "{gap}"
        );
    }
    let stems: BTreeSet<&str> = STEMS.iter().chain(UNNAMED).map(|&(stem, _)| stem).collect();
    assert_eq!(stems.len(), STEMS.len() + UNNAMED.len());
    assert_eq!(stems.len(), 3975);
    assert_eq!(UNNAMED.len(), 616);
}
