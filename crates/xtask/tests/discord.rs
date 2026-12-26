use plumecord_discovery::DiscordChannel;
use xtask::discord::{Scan, Verdict, parse_check, parse_critical, parse_latest, verdict};

const STABLE: &str = r#"{"modules": {}, "full": {"host_version": [2, 0, 101989], "package_sha256": "4872f0c8317f39320c6374387dd04417b77ea5ba38b9755d575bc2268393d9cb", "url": "https://stable.dl2.discordapp.net/distro/phoenix/stable/win/x64/2.0.101989/full.distro"}, "deltas": [{"host_version": [2, 0, 101652], "package_sha256": "25ee2956fc980d0f1d23e11506ec5e329c0439d3a2a8004149082e680641db62", "url": "https://stable.dl2.discordapp.net/distro/phoenix/stable/win/x64/2.0.101989/from/2.0.101652"}], "required_modules": []}"#;

const SUPPORTED: &str = r#"use crate::Found;

pub const CRITICAL: [&str; 3] = [
   "gateway registry",
   "http transport",
   "settings section",
];

fn listed() {}
"#;

const CHECK: &str = "\
ok    gateway registry     512 events
MISS  http transport hint  not this one
ok    http transport       0x140001000 request [1, 2]
ok    http responses       0x140002000
MISS  member row           member row id slot not found
ok    settings section     0x140003000
ok    settings sidebar rows 0x140004000
";

fn critical() -> Vec<String> {
    parse_critical(SUPPORTED)
}

#[test]
fn refuses_a_manifest_that_points_anywhere_else() {
    let swap = |from: &str, to: &str| STABLE.replace(from, to);
    let cases = [
        swap("https://stable.dl2", "http://stable.dl2"),
        swap("stable.dl2.discordapp.net", "evil.example"),
        swap("stable.dl2.discordapp.net", "canary.dl2.discordapp.net"),
        swap("x64/2.0.101989/full", "x64/2.0.101988/full"),
        swap("4872f0c8", "4872F0C8"),
        swap("[2, 0, 101989]", "[2, 0, 101989, 1]"),
        swap("\"full\"", "\"other\""),
    ];
    for case in cases {
        assert!(
            parse_latest(DiscordChannel::Stable, case.as_bytes()).is_err(),
            "{case}"
        );
    }
    assert!(parse_latest(DiscordChannel::Ptb, STABLE.as_bytes()).is_err());
}

#[test]
fn decides_publish_block_or_skip() {
    let pass = parse_check(CHECK, &critical());
    assert_eq!(verdict(&pass), Verdict::Publish);

    let missed = CHECK.replace("ok    http transport", "MISS  http transport");
    let scan = parse_check(&missed, &critical());
    assert!(!scan.passes());
    assert_eq!(verdict(&scan), Verdict::Block);

    let absent = CHECK.replace("ok    settings section     0x140003000\n", "");
    let scan = parse_check(&absent, &critical());
    assert_eq!(scan.critical[2].detail, "not reported by sigscan");
    assert_eq!(verdict(&scan), Verdict::Block);

    assert_eq!(
        verdict(&parse_check("error: not a PE file", &critical())),
        Verdict::Block
    );
    assert_eq!(verdict(&Scan::default()), Verdict::Block);
}
