use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use plumecord_manifest::{Backend, Index, Status, build_index, parse};
use plumecord_update::{Channel, TrustStore};
use semver::Version;
use xtask::dist::{cross_check, discord_builds, dist, load_modules, plugin_allowlist};
use xtask::module::{refuse_sends, sends};
use xtask::sunbird::with_patched;
use xtask::{DistArgs, XtaskError};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn repo_index() -> Index {
    load_modules(&root().join("modules")).unwrap_or_else(|err| panic!("{err}"))
}

#[test]
fn declared_grants_match_plugin_source() {
    with_patched("grants-test", |tree| {
        let plugins = tree.join("plugins");
        let index = repo_index();
        cross_check(&index, &plugins).unwrap_or_else(|err| panic!("{err}"));
        let mut stripped = index;
        let backend = stripped
            .modules
            .iter_mut()
            .flat_map(|module| &mut module.toggles)
            .find_map(|toggle| match &mut toggle.backend {
                Backend::SunbirdPlugin { name, grants } if name == "member-count" => Some(grants),
                _ => None,
            })
            .expect("member-count backs a toggle");
        backend.clear();
        let err = cross_check(&stripped, &plugins).unwrap_err();
        assert!(err.to_string().contains("member-count"), "{err}");
        Ok(())
    })
    .unwrap_or_else(|err| panic!("{err}"));
}

fn paid_index(paid: bool) -> Index {
    let flags = if paid {
        "risk = [\"account-risk\"]\ndefault = false\npaid-unlock = true"
    } else {
        "risk = [\"cosmetic\"]\ndefault = false"
    };
    let toml = format!(
        "id = \"streaming\"\nname = \"Streaming\"\nsummary = \"Streaming\"\ntier = \"P2\"\n\
         version = \"0.1.0\"\nauthors = []\n\n[[toggle]]\nid = \"StreamPlus\"\n\
         title = \"Stream plus\"\ndescription = \"Makes streams look better.\"\n\
         shows = \"In every stream you watch.\"\n{flags}\n\
         status = \"shipped\"\nbackend = {{ sunbird-plugin = {{ name = \"stream-plus\" }} }}\n"
    );
    build_index(vec![parse(&toml).unwrap_or_else(|err| panic!("{err}"))]).unwrap()
}

#[test]
fn paid_tweak_users_are_marked_paid() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("stream-plus/src");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(
        src.join("lib.rs"),
        "sunbird_sdk::plugin!(description: \"x\");\nfn f() { Tweak::UnlockStreamQuality; }\n",
    )
    .unwrap();
    let err = cross_check(&paid_index(false), dir.path()).unwrap_err();
    assert!(err.to_string().contains("StreamPlus"), "{err}");
    cross_check(&paid_index(true), dir.path()).unwrap_or_else(|err| panic!("{err}"));
}

#[test]
fn missing_plugins_fail_unless_planned() {
    let dir = tempfile::tempdir().unwrap();
    let err = cross_check(&paid_index(false), dir.path()).unwrap_err();
    assert!(err.to_string().contains("stream-plus"), "{err}");
    let mut planned = paid_index(false);
    planned.modules[0].toggles[0].status = Status::Planned;
    cross_check(&planned, dir.path()).unwrap_or_else(|err| panic!("{err}"));
}

fn module_toml(id: &str, plugin: Option<&str>) -> String {
    let toggle = plugin.map_or_else(String::new, |plugin| {
        format!(
            "\n[[toggle]]\nid = \"Counts\"\ntitle = \"Counts\"\n\
             description = \"Shows how many members a server has.\"\n\
             shows = \"In the server's tooltip in the server list.\"\n\
             risk = [\"cosmetic\"]\ndefault = false\nstatus = \"shipped\"\n\
             backend = {{ sunbird-plugin = {{ name = \"{plugin}\" }} }}\n"
        )
    });
    format!(
        "id = \"{id}\"\nname = \"Demo\"\nsummary = \"Demo\"\ntier = \"P3\"\n\
         version = \"0.1.0\"\nauthors = []\n{toggle}"
    )
}

fn modules_dir(entries: &[(&str, Option<String>)]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("target/debug")).unwrap();
    std::fs::write(dir.path().join("Cargo.toml"), "[workspace]\n").unwrap();
    for (name, manifest) in entries {
        let module = dir.path().join(name);
        std::fs::create_dir_all(&module).unwrap();
        if let Some(manifest) = manifest {
            std::fs::write(module.join("module.toml"), manifest).unwrap();
        }
    }
    dir
}

#[test]
fn module_id_must_match_its_directory() {
    let dir = modules_dir(&[("demo", Some(module_toml("demo", None)))]);
    load_modules(dir.path()).unwrap_or_else(|err| panic!("{err}"));
    let dir = modules_dir(&[("demo", Some(module_toml("other", None)))]);
    let err = load_modules(dir.path()).unwrap_err();
    assert!(matches!(err, XtaskError::Modules(_)), "{err}");
    assert!(err.to_string().contains("other"), "{err}");
}

#[test]
fn crate_without_manifest_is_refused() {
    let dir = modules_dir(&[("demo", None)]);
    load_modules(dir.path()).unwrap_or_else(|err| panic!("{err}"));
    std::fs::write(dir.path().join("demo/Cargo.toml"), "[package]\n").unwrap();
    let err = load_modules(dir.path()).unwrap_err();
    assert!(matches!(err, XtaskError::Modules(_)), "{err}");
    assert!(err.to_string().contains("demo"), "{err}");
}

#[test]
fn module_may_not_share_a_plugin_name() {
    let dir = modules_dir(&[("counts", Some(module_toml("counts", Some("member-count"))))]);
    load_modules(dir.path()).unwrap_or_else(|err| panic!("{err}"));
    let dir = modules_dir(&[
        ("counts", Some(module_toml("counts", Some("member-count")))),
        ("member-count", Some(module_toml("member-count", None))),
    ]);
    let err = load_modules(dir.path()).unwrap_err();
    assert!(matches!(err, XtaskError::Modules(_)), "{err}");
    assert!(err.to_string().contains("member-count"), "{err}");
}

#[test]
fn dist_refuses_without_pinned_keys() {
    let out = tempfile::tempdir().unwrap();
    let marker = out.path().join("files/keep.txt");
    std::fs::create_dir_all(marker.parent().unwrap()).unwrap();
    std::fs::write(&marker, b"untouched").unwrap();
    let args = DistArgs {
        channel: Channel::Alpha,
        version: Version::parse("0.1.0-alpha.1").unwrap(),
        serial: 1,
        downgrade_from: Vec::new(),
        add_key: Vec::new(),
        revoke_key: Vec::new(),
        discord_build: Vec::new(),
        out: Some(out.path().to_path_buf()),
    };
    let err = dist(&args, &TrustStore::default()).unwrap_err();
    assert!(matches!(err, XtaskError::Unpinned), "{err}");
    assert!(err.to_string().contains("xtask keygen"));
    assert_eq!(std::fs::read(&marker).unwrap(), b"untouched");
}

const NONE: [&str; 0] = [];

#[test]
fn intercept_only_module_may_not_send() {
    assert!(sends("discord_write::send(0, &message);").contains(&"discord_write::send"));
    assert_eq!(sends("use sunbird::plugin::http::fetch;"), ["http::"]);
    assert_eq!(sends("let id = gateway_send(op);"), ["gateway_send"]);
    assert_eq!(sends("mark_read(channel).await;"), ["mark_read"]);
    assert_eq!(sends("authorize(app).await;"), ["authorize"]);
    assert_eq!(sends("send(text);"), ["send("]);
    assert_eq!(sends("queue.send(text);"), ["send("]);
    assert_eq!(sends("let hook = hook_send(0);"), NONE);
    assert_eq!(sends("intercept_responses(0, &route);"), NONE);
    assert_eq!(sends("fn resend() {}"), NONE);
}

#[test]
fn messages_handler_definition_passes() {
    assert_eq!(
        sends("fn send(_tag: u32, text: String, _place: Place) -> Verdict {"),
        NONE
    );
    assert_eq!(sends("fn\n    send(x: u8) {}"), NONE);
    assert_eq!(sends("fn send(x: u8) { send(x) }"), ["send("]);
}

#[test]
fn repo_intercept_only_modules_never_send() {
    let index = repo_index();
    let intercepting: BTreeSet<&str> = index
        .modules
        .iter()
        .filter(|module| module.intercept_only)
        .map(|module| module.id.as_str())
        .collect();
    for id in ["privacy-shield", "message-logger"] {
        assert!(intercepting.contains(id), "{intercepting:?}");
    }
    refuse_sends(&index, &root().join("modules")).unwrap_or_else(|err| panic!("{err}"));
}

fn intercepting(grants: &str) -> Index {
    let toml = format!(
        "id = \"shield\"\nname = \"Shield\"\nsummary = \"Shield\"\ntier = \"P0\"\n\
         version = \"0.1.0\"\nauthors = []\nintercept-only = true\ngrants = [{grants}]\n"
    );
    build_index(vec![parse(&toml).unwrap_or_else(|err| panic!("{err}"))]).unwrap()
}

#[test]
fn check_refuses_an_intercept_only_module_that_sends() {
    let dir = tempfile::tempdir().unwrap();
    let err = refuse_sends(&intercepting("\"discord_write\""), dir.path()).unwrap_err();
    assert!(matches!(err, XtaskError::Modules(_)), "{err}");
    let src = dir.path().join("shield/src/nested");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(
        dir.path().join("shield/src/lib.rs"),
        "fn send(_tag: u32) {}\nfn f() { hook_send(0); }\n",
    )
    .unwrap();
    refuse_sends(&intercepting("\"discord_write\""), dir.path())
        .unwrap_or_else(|err| panic!("{err}"));
    std::fs::write(src.join("out.rs"), "fn g() { mark_read(1); }\n").unwrap();
    let err = refuse_sends(&intercepting("\"discord_write\""), dir.path()).unwrap_err();
    assert!(
        matches!(&err, XtaskError::ModuleSends { module, file, token }
            if module == "shield" && file.ends_with("out.rs") && *token == "mark_read"),
        "{err}"
    );
    for grant in ["\"gateway_send\"", "\"http\""] {
        let err = refuse_sends(&intercepting(grant), dir.path()).unwrap_err();
        assert!(matches!(err, XtaskError::Modules(_)), "{err}");
    }
}

#[test]
fn lists_checked_discord_builds_per_channel() {
    use clap::Parser as _;
    use plumecord_discovery::DiscordChannel;

    let cli = xtask::Cli::try_parse_from([
        "xtask",
        "dist",
        "--channel",
        "alpha",
        "--version",
        "0.1.0",
        "--serial",
        "2",
        "--discord-build",
        "stable=2.0.101652",
        "--discord-build",
        "canary=2.0.101735",
    ])
    .unwrap();
    let xtask::Command::Dist(args) = cli.command else {
        panic!("not the dist command");
    };
    let mut checked = args.discord_build;
    checked.push((DiscordChannel::Stable, Version::new(2, 0, 101_321)));
    checked.push((DiscordChannel::Stable, Version::new(2, 0, 101_652)));
    let builds = discord_builds(checked);
    assert_eq!(
        builds.stable,
        [Version::new(2, 0, 101_321), Version::new(2, 0, 101_652)]
    );
    assert_eq!(builds.ptb, [] as [Version; 0]);
    assert_eq!(builds.canary, [Version::new(2, 0, 101_735)]);
    assert!(
        xtask::Cli::try_parse_from([
            "xtask",
            "dist",
            "--channel",
            "alpha",
            "--version",
            "0.1.0",
            "--serial",
            "2",
            "--discord-build",
            "nightly=2.0.1",
        ])
        .is_err()
    );
}
