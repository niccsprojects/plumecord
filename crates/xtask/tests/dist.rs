use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use plumecord_manifest::{Backend, Index, Source, Status, Upstream, build_index, parse};
use plumecord_update::{Channel, TrustStore};
use semver::Version;
use xtask::dist::{
    clean_commit, cross_check, discord_builds, dist, imports, load_modules, refuse_runtime_imports,
    refuse_user_paths, release_flags, write_legal,
};
use xtask::module::{docker_steps, refuse_sends, sends};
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
         title = \"Stream plus\"\ndescription = \"Makes streams look better\"\n\
         shows = \"In every stream you watch.\"\n{flags}\n\
         status = \"shipped\"\nupstream = {{ source = \"sunbird\", plugin = \"stream-plus\" }}\n\
         backend = {{ sunbird-plugin = {{ name = \"stream-plus\" }} }}\n"
    );
    build_index(vec![parse(&toml).unwrap_or_else(|err| panic!("{err}"))]).unwrap()
}

#[test]
fn paid_tweak_users_are_marked_paid() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("stream-plus/src");
    std::fs::create_dir_all(&src).unwrap();
    let source = |author: &str| {
        let text = format!(
            "#[sunbird_sdk::plugin({author}description: \"x\")]\nfn f() {{ Tweak::UnlockStreamQuality; }}\n"
        );
        std::fs::write(src.join("lib.rs"), text).unwrap();
    };
    source("");
    let err = cross_check(&paid_index(false), dir.path()).unwrap_err();
    assert!(err.to_string().contains("StreamPlus"), "{err}");
    cross_check(&paid_index(true), dir.path()).unwrap_or_else(|err| panic!("{err}"));
    source("author: \"ada, bob\", ");
    let err = cross_check(&paid_index(true), dir.path()).unwrap_err();
    assert!(err.to_string().contains("by ada, bob"), "{err}");
    let mut credited = paid_index(true);
    credited.modules[0].toggles[0].upstream = Some(Upstream {
        source: Source::Sunbird,
        plugin: "stream-plus".to_owned(),
        authors: vec!["ada".to_owned(), "bob".to_owned()],
    });
    cross_check(&credited, dir.path()).unwrap_or_else(|err| panic!("{err}"));
    credited.modules[0].toggles[0].upstream = None;
    let err = cross_check(&credited, dir.path()).unwrap_err();
    assert!(err.to_string().contains("StreamPlus"), "{err}");
}

#[test]
fn every_shipped_toggle_names_its_origin() {
    let silent: Vec<String> = repo_index()
        .modules
        .iter()
        .flat_map(|module| &module.toggles)
        .filter(|toggle| toggle.status == Status::Shipped && toggle.upstream.is_none())
        .map(|toggle| toggle.id.to_string())
        .collect();
    assert_eq!(
        silent,
        Vec::<String>::new(),
        "a shipped toggle names the plugin it follows as its upstream. An idea of your own is `upstream = {{ source = \"plumecord\", plugin = \"<its id>\", authors = [\"<you>\"] }}`"
    );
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
             description = \"Shows how many members a server has\"\n\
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
fn every_broken_manifest_is_told_at_once() {
    let dir = modules_dir(&[
        ("one", Some(module_toml("other", None))),
        ("two", Some("id = 1".to_owned())),
        ("three", Some(module_toml("three", None))),
    ]);
    let err = load_modules(dir.path()).unwrap_err().to_string();
    assert!(err.contains("`other` differs"), "{err}");
    assert!(err.contains("malformed manifest"), "{err}");
    assert!(!err.contains("three"), "{err}");
}

#[test]
fn only_names_reach_the_docker_shell() {
    let names = |list: &[&str]| {
        list.iter()
            .map(|name| (*name).to_owned())
            .collect::<Vec<_>>()
    };
    assert_eq!(
        docker_steps(&names(&[
            "word-count",
            "reading::code_follows_its_settings"
        ]))
        .unwrap(),
        "cargo xtask module test word-count reading::code_follows_its_settings"
    );
    assert!(docker_steps(&names(&["a; rm -rf ."])).is_err());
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
        discord_exe: Vec::new(),
        out: Some(out.path().to_path_buf()),
    };
    let err = dist(&args, &TrustStore::default()).unwrap_err();
    assert!(matches!(err, XtaskError::Unpinned), "{err}");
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
    for id in ["privacy-shield", "message-logger", "notifications-pings"] {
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
fn an_intercept_only_toggle_may_download_but_not_send() {
    let toml = "id = \"shield\"\nname = \"Shield\"\nsummary = \"Shield\"\ntier = \"P0\"\n\
         version = \"0.1.0\"\nauthors = []\ngrants = [\"discord_write\", \"http\"]\n\
         [[toggle]]\nid = \"Thing\"\ntitle = \"Thing\"\n\
         description = \"Shows what a picture is about\"\n\
         shows = \"Under each picture in chat, for you alone\"\n\
         risk = [\"reads-data\"]\ndefault = false\nstatus = \"shipped\"\n\
         grants = [\"discord_write\"]\nintercept-only = true\n";
    let module = parse(toml).unwrap_or_else(|err| panic!("{err}"));
    let index = build_index(vec![module]).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("shield/src");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(src.join("lib.rs"), "use sunbird::plugin::http::fetch;\n").unwrap();
    refuse_sends(&index, dir.path()).unwrap_or_else(|err| panic!("{err}"));
    std::fs::write(src.join("lib.rs"), "fn f() { send(write); }\n").unwrap();
    let err = refuse_sends(&index, dir.path()).unwrap_err();
    assert!(
        matches!(&err, XtaskError::ModuleSends { module, .. } if module == "shield"),
        "{err}"
    );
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

#[test]
fn the_welcome_names_every_toggle_that_starts_on() {
    let on: Vec<String> = repo_index()
        .modules
        .iter()
        .flat_map(|module| &module.toggles)
        .filter(|toggle| toggle.status == Status::Shipped && toggle.default)
        .map(|toggle| toggle.title.clone())
        .collect();
    assert_eq!(on, ["Open account badge"]);
}

fn image(delayed: bool, dll: &str) -> Vec<u8> {
    let mut image = vec![0u8; 0x400];
    let mut put = |at: usize, bytes: &[u8]| image[at..at + bytes.len()].copy_from_slice(bytes);
    let word = |value: u32| value.to_le_bytes();
    put(0, b"MZ");
    put(0x3c, &word(0x40));
    put(0x40, b"PE\0\0");
    put(0x46, &1u16.to_le_bytes());
    put(0x54, &0xf0u16.to_le_bytes());
    put(0x58, &0x20bu16.to_le_bytes());
    let (directory, name) = if delayed { (13, 4) } else { (1, 12) };
    put(0x58 + 112 + directory * 8, &word(0x1000));
    put(0x148 + 12, &word(0x1000));
    put(0x148 + 16, &word(0x200));
    put(0x148 + 20, &word(0x200));
    put(0x200 + name, &word(0x1100));
    put(0x300, dll.as_bytes());
    image
}

#[test]
fn a_binary_that_needs_the_visual_c_runtime_is_refused() {
    for delayed in [false, true] {
        assert_eq!(
            imports(&image(delayed, "KERNEL32.dll")).unwrap(),
            ["kernel32.dll"]
        );
        refuse_runtime_imports("plumecord.exe", &image(delayed, "KERNEL32.dll")).unwrap();
        let err = refuse_runtime_imports("plumecord.exe", &image(delayed, "VCRUNTIME140.dll"))
            .unwrap_err()
            .to_string();
        assert!(
            err.contains("plumecord.exe imports vcruntime140.dll"),
            "{err}"
        );
    }
    assert!(refuse_runtime_imports("plumecord.dll", b"MZ").is_err());
}

#[test]
fn release_binaries_carry_their_runtime_and_no_user_paths() {
    let flags = release_flags(Path::new("tree")).unwrap();
    assert_eq!(flags[0], "-Ctarget-feature=+crt-static");
    let home = std::env::home_dir().unwrap();
    assert!(flags.contains(&format!("--remap-path-prefix={}=home", home.display())));
    assert_eq!(flags.last().unwrap(), "--remap-path-prefix=tree=sunbird");
}

#[test]
fn a_release_names_no_folder_of_the_pc_it_was_built_on() {
    let home = Path::new(r"C:\Users\someone");
    let file = b"\0c:\\users\\Someone\\.cargo\\registry\\src\0";
    let err = refuse_user_paths("plugins/reading.wasm", file, home).unwrap_err();
    assert!(err.to_string().contains("plugins/reading.wasm"), "{err}");
    refuse_user_paths("plumecord.dll", b"cargo\\registry\\src", home).unwrap();
    refuse_user_paths("plumecord.dll", b"", Path::new("")).unwrap();
}

#[test]
fn releases_carry_every_licence_and_the_source_note() {
    let files = tempfile::tempdir().unwrap();
    write_legal(&root(), files.path(), "notices", "source").unwrap();
    let read = |name: &str| std::fs::read_to_string(files.path().join(name)).unwrap();
    assert!(read("LICENSE.txt").contains("GNU GENERAL PUBLIC LICENSE"));
    assert!(read("LICENSE-Sunbird.txt").contains("EUROPEAN UNION PUBLIC LICENCE"));
    assert_eq!(read("THIRD-PARTY.txt"), "notices");
    assert_eq!(read("SOURCE.txt"), "source");
}

#[test]
fn a_release_needs_committed_sources() {
    let dir = tempfile::tempdir().unwrap();
    let git = |args: &[&str]| {
        let done = std::process::Command::new("git")
            .args([
                "-c",
                "user.name=Plumecord",
                "-c",
                "user.email=plumecord@users.noreply.github.com",
            ])
            .arg("-C")
            .arg(dir.path())
            .args(args)
            .output()
            .unwrap();
        assert!(
            done.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&done.stderr)
        );
        String::from_utf8(done.stdout).unwrap().trim().to_owned()
    };
    let write = |path: &str, text: &str| {
        let path = dir.path().join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    git(&["init", "--quiet"]);
    write("crates/a/src/lib.rs", "");
    write("docs/a.toml", "");
    git(&["add", "crates/a/src/lib.rs"]);
    git(&["commit", "--quiet", "-m", "feat: a"]);
    write("crates/a/README.md", "notes");
    assert_eq!(
        clean_commit(dir.path()).unwrap(),
        git(&["rev-parse", "HEAD"])
    );
    write("patches/sunbird/0001-a.patch", "new");
    let err = clean_commit(dir.path()).unwrap_err().to_string();
    assert!(err.contains("patches/sunbird/0001-a.patch"), "{err}");
    std::fs::remove_file(dir.path().join("patches/sunbird/0001-a.patch")).unwrap();
    write("crates/a/src/lib.rs", "changed");
    assert!(clean_commit(dir.path()).is_err());
    write("crates/a/src/lib.rs", "");
    assert!(clean_commit(dir.path()).is_ok());
    git(&["mv", "crates/a/src/lib.rs", "crates/a/src/lib.md"]);
    let err = clean_commit(dir.path()).unwrap_err().to_string();
    assert!(err.contains("crates/a/src/lib.rs"), "{err}");
    git(&["mv", "crates/a/src/lib.md", "crates/a/src/lib.rs"]);
    write("vendor/sunbird.pin", "another");
    let err = clean_commit(dir.path()).unwrap_err().to_string();
    assert!(err.contains("vendor/sunbird.pin"), "{err}");
}
