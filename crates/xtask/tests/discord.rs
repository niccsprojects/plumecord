use std::fs;
use std::io::Cursor;
use std::path::Path;

use clap::Parser;
use minisign::{KeyAlgorithm, KeyPair};
use plumecord_discovery::DiscordChannel;
use plumecord_update::{Channel, DISCORD_BUILDS, DiscordBuilds, TrustStore};
use semver::Version;
use xtask::discord::{
    Checked, Current, DiscordBuildsCmd, DiscordCmd, Scan, Verdict, add_build, extract_exe, issue,
    manifest_url, next_release, official, overall, package_url, parse_check, parse_critical,
    parse_latest, read_release, verdict,
};
use xtask::release::{build_manifest, write_manifest};
use xtask::{Cli, Command, XtaskError};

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

fn version(text: &str) -> Version {
    text.parse().unwrap()
}

#[test]
fn reads_discords_public_manifest() {
    let latest = parse_latest(DiscordChannel::Stable, STABLE.as_bytes()).unwrap();
    assert_eq!(latest.version, Version::new(2, 0, 101_989));
    assert_eq!(
        latest.sha256.as_str(),
        "4872f0c8317f39320c6374387dd04417b77ea5ba38b9755d575bc2268393d9cb"
    );
    assert_eq!(
        latest.url,
        package_url(DiscordChannel::Stable, &latest.version)
    );
    assert!(official(&manifest_url(DiscordChannel::Canary)));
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
fn only_official_discord_hosts_are_fetched() {
    for url in [
        "https://discord.com/api/updates/distributions/phoenix/manifests/latest?channel=stable&platform=win&arch=x64",
        "https://stable.dl2.discordapp.net/distro/phoenix/stable/win/x64/2.0.101989/full.distro",
        "https://canary.dl2.discordapp.net/distro/phoenix/canary/win/x64/2.0.102028/full.distro",
    ] {
        assert!(official(url), "{url}");
    }
    for url in [
        "http://discord.com/api/updates/distributions/phoenix/manifests/latest?channel=stable",
        "https://discord.com.evil/api/updates/distributions/phoenix/manifests/latest?x",
        "https://discord.com/api/v9/users/@me",
        "https://evil.example?.dl2.discordapp.net/distro/phoenix/x",
        "https://user@stable.dl2.discordapp.net/distro/phoenix/x",
        "https://development.dl2.discordapp.net/distro/phoenix/development/win/x64/2.0.1/full.distro",
        "https://stable.dl2.discordapp.net/distro/app/stable/win/x64/1.0.9274/full.distro",
        "https://stable.dl2.discordapp.net/distro/phoenix/x?y",
        "https://stable.dl2.discordapp.net\\@evil.example/distro/phoenix/x",
        "https://github.com/niccsprojects/plumecord/releases/latest/download/manifest.json",
    ] {
        assert!(!official(url), "{url}");
    }
}

#[test]
fn reads_the_critical_list_from_sunbird() {
    assert_eq!(
        critical(),
        ["gateway registry", "http transport", "settings section"]
    );
    assert_eq!(
        parse_critical("pub const OTHER: [&str; 0] = [];"),
        Vec::<String>::new()
    );
    let vendored = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../vendor/sunbird/crates/sigs/src/supported.rs");
    if let Ok(source) = fs::read_to_string(vendored) {
        let names = parse_critical(&source);
        assert!(names.contains(&"gateway registry".to_owned()), "{names:?}");
        assert!(names.contains(&"native modal".to_owned()), "{names:?}");
    }
}

#[test]
fn sorts_locators_into_critical_and_feature() {
    let scan = parse_check(CHECK, &critical());
    assert!(scan.passes());
    assert_eq!(scan.critical.len(), 3);
    assert_eq!(scan.critical[1].detail, "0x140001000 request [1, 2]");
    let names: Vec<&str> = scan.feature.iter().map(|row| row.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "http transport hint",
            "http responses",
            "member row",
            "settings sidebar rows 0x140004000"
        ]
    );
    assert!(!scan.feature[2].ok);
    assert_eq!(scan.feature[2].detail, "member row id slot not found");
}

#[test]
fn decides_publish_block_or_skip() {
    let pass = parse_check(CHECK, &critical());
    assert_eq!(verdict(false, Some(&pass)), Verdict::Publish);
    assert_eq!(verdict(true, Some(&pass)), Verdict::Skip);
    assert_eq!(verdict(true, None), Verdict::Skip);

    let missed = CHECK.replace("ok    http transport", "MISS  http transport");
    let scan = parse_check(&missed, &critical());
    assert!(!scan.passes());
    assert_eq!(verdict(false, Some(&scan)), Verdict::Block);

    let absent = CHECK.replace("ok    settings section     0x140003000\n", "");
    let scan = parse_check(&absent, &critical());
    assert_eq!(scan.critical[2].detail, "not reported by sigscan");
    assert_eq!(verdict(false, Some(&scan)), Verdict::Block);

    assert_eq!(
        verdict(
            false,
            Some(&parse_check("error: not a PE file", &critical()))
        ),
        Verdict::Block
    );
    assert_eq!(verdict(false, Some(&Scan::default())), Verdict::Block);
    assert_eq!(verdict(false, None), Verdict::Block);

    assert_eq!(overall([]), Verdict::Skip);
    assert_eq!(overall([Verdict::Skip, Verdict::Publish]), Verdict::Publish);
    assert_eq!(
        overall([Verdict::Publish, Verdict::Block, Verdict::Skip]),
        Verdict::Block
    );
}

#[test]
fn a_blocked_build_opens_an_issue_with_the_report() {
    let missed = CHECK.replace("ok    http transport", "MISS  http transport");
    let checked = Checked {
        latest: parse_latest(DiscordChannel::Stable, STABLE.as_bytes()).unwrap(),
        verdict: Verdict::Block,
        scan: Some(parse_check(&missed, &critical())),
        raw: missed.repeat(5000),
        refused: None,
    };
    let issue = issue(&checked);
    assert_eq!(
        issue.title,
        "Discord stable 2.0.101989 fails critical locators"
    );
    assert!(issue.body.contains("| http transport | MISS |"));
    assert!(
        issue
            .body
            .contains("- member row: member row id slot not found")
    );
    assert!(issue.body.len() < 65_000);
}

fn builds() -> DiscordBuilds {
    DiscordBuilds {
        stable: vec![version("2.0.101652")],
        ptb: Vec::new(),
        canary: vec![version("2.0.101735")],
    }
}

fn current() -> Current {
    Current {
        channel: Channel::Alpha,
        serial: 9,
        version: version("0.1.0-alpha.3"),
        builds: builds(),
    }
}

#[test]
fn the_next_release_moves_serial_and_version_forward() {
    let added = [(DiscordChannel::Stable, version("2.0.101989"))];
    let next = next_release(&current(), &added).unwrap();
    assert_eq!(next.serial, 10);
    assert_eq!(next.version, version("0.1.0-alpha.3+compat.10"));
    assert_eq!(next.tag, "v0.1.0-alpha.3+compat.10");
    assert!(next.version > current().version);
    assert_eq!(
        next.builds.stable,
        [version("2.0.101652"), version("2.0.101989")]
    );

    let mut later = current();
    later.serial = next.serial;
    later.version = next.version.clone();
    later.builds = next.builds.clone();
    let after = next_release(&later, &[]).unwrap();
    assert!(after.version > next.version);
    assert_eq!(after.builds, next.builds);
    assert!(version("0.1.0-alpha.4") > after.version);

    let mut last = current();
    last.serial = u64::MAX;
    assert!(next_release(&last, &[]).is_err());
}

struct Release {
    manifest: Vec<u8>,
    minisig: String,
    builds: Vec<u8>,
    trust: TrustStore,
}

fn published(list: Option<&DiscordBuilds>) -> Release {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("plumecord.dll"), b"dll").unwrap();
    let builds = list.map_or_else(Vec::new, DiscordBuilds::to_json);
    if list.is_some() {
        fs::write(dir.path().join(DISCORD_BUILDS), &builds).unwrap();
    }
    let manifest = build_manifest(
        dir.path(),
        Channel::Alpha,
        version("0.1.0-alpha.3"),
        9,
        Vec::new(),
        plumecord_update::KeyChanges::default(),
    )
    .unwrap();
    let path = write_manifest(dir.path(), &manifest).unwrap();
    let manifest = fs::read(path).unwrap();
    let pair = KeyPair::generate_unencrypted_keypair(KeyAlgorithm::Ed25519).unwrap();
    let minisig = minisign::sign(None, &pair.sk, Cursor::new(&manifest), None, None)
        .unwrap()
        .into_string();
    Release {
        manifest,
        minisig,
        builds,
        trust: TrustStore::from_public_keys([pair.pk.to_base64()]).unwrap(),
    }
}

#[test]
fn reads_the_published_release_and_its_signed_list() {
    let release = published(Some(&builds()));
    let current = read_release(
        &release.manifest,
        &release.minisig,
        &release.trust,
        |asset| {
            assert_eq!(asset, DISCORD_BUILDS);
            Ok(release.builds.clone())
        },
    )
    .unwrap();
    assert_eq!(current, self::current());

    let mut more = builds();
    more.stable.push(version("2.0.101989"));
    let tampered = read_release(&release.manifest, &release.minisig, &release.trust, |_| {
        Ok(more.to_json())
    });
    assert!(matches!(tampered, Err(XtaskError::Discord(_))));

    let stranger = published(None).trust;
    assert!(
        read_release(&release.manifest, &release.minisig, &stranger, |_| Ok(
            Vec::new()
        ))
        .is_err()
    );

    let bare = published(None);
    let current = read_release(&bare.manifest, &bare.minisig, &bare.trust, |_| {
        panic!("a release without the list fetches no list")
    })
    .unwrap();
    assert_eq!(current.builds, DiscordBuilds::default());
}

fn package(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut builder = tar::Builder::new(Vec::new());
    for (path, bytes) in entries {
        let mut header = tar::Header::new_gnu();
        header.set_size(bytes.len() as u64);
        header.set_mode(0o644);
        header.set_cksum();
        builder.append_data(&mut header, path, *bytes).unwrap();
    }
    builder.into_inner().unwrap()
}

#[test]
fn extracts_only_the_channels_exe() {
    let archive = package(&[
        ("files/resources.pak", b"pak"),
        ("files/sub/Discord.exe", b"nested"),
        ("files/DiscordCanary.exe", b"canary"),
        ("files/Discord.exe", b"MZ stable"),
    ]);
    let out = tempfile::tempdir().unwrap();
    let exe = extract_exe(Cursor::new(&archive), "Discord.exe", out.path(), 1 << 20).unwrap();
    assert_eq!(exe, out.path().join("Discord.exe"));
    assert_eq!(fs::read(&exe).unwrap(), b"MZ stable");
    let names: Vec<_> = fs::read_dir(out.path()).unwrap().flatten().collect();
    assert_eq!(names.len(), 1);

    let small = tempfile::tempdir().unwrap();
    assert!(extract_exe(Cursor::new(&archive), "Discord.exe", small.path(), 4).is_err());
    assert_eq!(fs::read_dir(small.path()).unwrap().count(), 0);

    assert!(
        extract_exe(
            Cursor::new(&archive),
            "DiscordPTB.exe",
            small.path(),
            1 << 20
        )
        .is_err()
    );
    assert!(
        extract_exe(
            Cursor::new(b"not a tar"),
            "Discord.exe",
            small.path(),
            1 << 20
        )
        .is_err()
    );
}

#[test]
fn parses_the_pipeline_commands() {
    let cli = Cli::try_parse_from(["xtask", "discord", "latest"]).unwrap();
    assert!(
        matches!(cli.command, Command::Discord(DiscordCmd::Latest { channel }) if channel.len() == 3)
    );
    let cli = Cli::try_parse_from(["xtask", "discord", "stage"]).unwrap();
    let Command::Discord(DiscordCmd::Stage(stage)) = cli.command else {
        panic!("not a stage");
    };
    assert_eq!(stage.channel, [DiscordChannel::Stable]);
    assert!(!stage.dry_run);
    assert_eq!(stage.channel_url, xtask::discord::CHANNEL_URL);
    let cli = Cli::try_parse_from([
        "xtask",
        "discord",
        "stage",
        "--channel",
        "stable,canary",
        "--dry-run",
    ])
    .unwrap();
    assert!(matches!(
        cli.command,
        Command::Discord(DiscordCmd::Stage(stage))
            if stage.dry_run && stage.channel == [DiscordChannel::Stable, DiscordChannel::Canary]
    ));
    let cli =
        Cli::try_parse_from(["xtask", "discord", "fetch", "ptb=2.0.101966", "--out", "x"]).unwrap();
    assert!(matches!(
        cli.command,
        Command::Discord(DiscordCmd::Fetch { build, .. })
            if build == (DiscordChannel::Ptb, version("2.0.101966"))
    ));
    let cli = Cli::try_parse_from(["xtask", "discord", "publish", "--dry-run"]).unwrap();
    assert!(matches!(
        cli.command,
        Command::Discord(DiscordCmd::Publish(publish)) if publish.dry_run
    ));
    let cli = Cli::try_parse_from(["xtask", "discord-builds", "add", "canary=2.0.102028"]).unwrap();
    assert!(matches!(
        cli.command,
        Command::DiscordBuilds(DiscordBuildsCmd::Add { file, .. }) if file == Path::new(DISCORD_BUILDS)
    ));
    assert!(
        Cli::try_parse_from(["xtask", "discord", "stage", "--channel", "development"]).is_err()
    );
    let cli = Cli::try_parse_from(["xtask", "keygen", "--out", "keys", "--ci"]).unwrap();
    assert!(matches!(cli.command, Command::Keygen(args) if args.ci));
}

#[test]
fn every_workflow_job_waits_for_the_owner_switch() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.github/workflows/discord.yml");
    let workflow = fs::read_to_string(path).unwrap();
    let (triggers, jobs) = workflow.split_once("\njobs:\n").unwrap();
    assert!(triggers.contains("\n  workflow_dispatch:\n"));
    for event in [
        "schedule:",
        "push:",
        "pull_request",
        "pull_request_target",
        "workflow_run",
    ] {
        assert!(!triggers.contains(event), "{event}");
    }
    let mut count = 0;
    let mut lines = jobs.lines().peekable();
    while let Some(line) = lines.next() {
        let is_job = line.starts_with("  ") && !line.starts_with("   ") && line.ends_with(':');
        if !is_job {
            continue;
        }
        count += 1;
        let mut guarded = false;
        while let Some(body) = lines.next_if(|next| next.is_empty() || next.starts_with("   ")) {
            guarded |= body
                .strip_prefix("    if: vars.DISCORD_PIPELINE == 'on'")
                .is_some_and(|rest| {
                    rest.is_empty() || (rest.starts_with(" && ") && !rest.contains("||"))
                });
        }
        assert!(guarded, "job {line} runs without the owner switch");
    }
    assert!(count > 0);
    let (_, upload) = workflow.split_once("upload-artifact@").unwrap();
    let (_, files) = upload.split_once("path: |\n").unwrap();
    let files: Vec<&str> = files
        .lines()
        .take_while(|line| line.starts_with("            "))
        .map(str::trim)
        .collect();
    assert_eq!(
        files,
        [
            "${{ env.WORK }}/plan.json",
            "${{ env.WORK }}/report.md",
            "${{ env.WORK }}/dist/release/",
            "${{ env.WORK }}/dist/Plumecord-*-source.zip",
        ]
    );
    let secrets: Vec<&str> = workflow
        .lines()
        .filter(|line| line.contains("secrets."))
        .collect();
    assert_eq!(secrets.len(), 2, "{secrets:?}");
    assert!(secrets.iter().all(|line| line.contains("PLUMECORD_CI_KEY")));
    let (build, release) = workflow.split_once("\n  release:\n").unwrap();
    assert!(!build.contains("secrets.") && !build.contains("contents: write"));
    assert!(release.contains("\n    environment: release\n"));
}

#[test]
fn keygen_writes_only_a_ci_key() {
    let out = tempfile::tempdir().unwrap();
    let dir = out.path().join("keys");
    xtask::release::keygen(&dir, "primary pw", "backup pw").unwrap();
    assert!(matches!(
        xtask::release::keygen_ci(&dir, ""),
        Err(XtaskError::EmptyPassword)
    ));
    let ci = xtask::release::keygen_ci(&dir, "ci pw").unwrap();
    let on_disk = minisign::PublicKey::from_file(dir.join("ci.pub")).unwrap();
    assert_eq!(on_disk.to_base64(), ci);
    let sk = minisign::SecretKey::from_file(dir.join("ci.key"), Some("ci pw".into())).unwrap();
    assert_eq!(
        minisign::PublicKey::from_secret_key(&sk)
            .unwrap()
            .to_base64(),
        ci
    );
    let primary = minisign::PublicKey::from_file(dir.join("primary.pub")).unwrap();
    assert_ne!(primary.to_base64(), ci);
    assert!(matches!(
        xtask::release::keygen_ci(&dir, "again"),
        Err(XtaskError::WouldOverwrite(_))
    ));
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("ci-keys-must-not-exist");
    assert!(matches!(
        xtask::release::keygen_ci(&repo, "x"),
        Err(XtaskError::InsideRepo(_))
    ));
    assert!(!repo.exists());
}
