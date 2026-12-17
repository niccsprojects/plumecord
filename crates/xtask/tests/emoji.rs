use std::collections::BTreeMap;

use xtask::emoji::{css_names, records, render, stem};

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

#[test]
fn emoji_records_are_read_from_a_binary() {
    let base = 0x1_4000_0000_u64;
    let rva = 0x1000_u32;
    let at = |offset: u64| base + u64::from(rva) + offset;
    let mut rdata = vec![0_u8; 0x100];
    let text = "\u{1f600}grinninggrinning_face";
    rdata[0x80..0x80 + text.len()].copy_from_slice(text.as_bytes());
    let words = [
        at(0x80),
        4,
        at(0x40),
        2,
        0x1_003d,
        0,
        0,
        0,
        at(0x84),
        8,
        at(0x8c),
        13,
    ];
    for (index, word) in words.iter().enumerate() {
        rdata[index * 8..index * 8 + 8].copy_from_slice(&word.to_le_bytes());
    }
    let found = records(&image(&rdata, base, rva));
    assert_eq!(
        found,
        [(
            "1f600".to_owned(),
            vec!["grinning".to_owned(), "grinning_face".to_owned()]
        )]
    );
    assert_eq!(records(b"MZ"), Vec::new());
    assert_eq!(records(&[]), Vec::new());

    let names = BTreeMap::from([("grinning_face".to_owned(), "people".to_owned())]);
    let table = render(&names, &found);
    assert!(table.contains("(\"grinning_face\", \"people\")"));
    assert!(table.contains("(\"1f600\", \"grinning_face\")"));
}
