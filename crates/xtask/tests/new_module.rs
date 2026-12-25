use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use plumecord_manifest::{Backend, Grant, Module, Risk, Source, Status, parse};
use serde_json::json;
use xtask::NewModuleArgs;
use xtask::module::hand_written_unsafe;
use xtask::new_module::{
    Spec, adopt, create, planned_risk, register, scaffold, slug, spec, sunbird_plugin_grants,
    unregistered,
};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn manifest(files: &[(PathBuf, String)]) -> Module {
    let (_, text) = files
        .iter()
        .find(|(path, _)| path.ends_with("module.toml"))
        .expect("every scaffold has a module.toml");
    parse(text).unwrap_or_else(|err| panic!("{err}\n{text}"))
}

#[test]
fn reads_grants_from_plugin_source() {
    assert_eq!(
        sunbird_plugin_grants("grants: [discord_write],").unwrap(),
        BTreeSet::from([Grant::DiscordWrite])
    );
    assert_eq!(
        sunbird_plugin_grants("grants: [rewrite, messages]").unwrap(),
        BTreeSet::from([Grant::Rewrite, Grant::Messages])
    );
    assert_eq!(
        sunbird_plugin_grants("description: \"none\",").unwrap(),
        BTreeSet::new()
    );
    let source =
        std::fs::read_to_string(root().join("vendor/sunbird/plugins/no-telemetry/src/lib.rs"))
            .unwrap();
    assert_eq!(
        sunbird_plugin_grants(&source).unwrap(),
        BTreeSet::from([Grant::DiscordWrite])
    );
    assert!(sunbird_plugin_grants("grants: [discord_write, teleport]").is_err());
}

#[test]
fn scaffold_lists_every_file() {
    let paths: BTreeSet<PathBuf> = scaffold(&Spec::new("demo", false))
        .into_iter()
        .map(|(path, _)| path)
        .collect();
    let expected: BTreeSet<PathBuf> = [
        "modules/demo/Cargo.toml",
        "modules/demo/module.toml",
        "modules/demo/build.rs",
        "modules/demo/src/lib.rs",
        "modules/demo/tests/harness.rs",
    ]
    .into_iter()
    .map(PathBuf::from)
    .collect();
    assert_eq!(paths, expected);
}

#[test]
fn manifest_only_scaffold_has_one_file() {
    let files = scaffold(&Spec::new("demo", true));
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].0, PathBuf::from("modules/demo/module.toml"));
    assert_eq!(manifest(&files).toggles, []);
}

#[test]
fn scaffolded_manifest_validates() {
    let module = manifest(&scaffold(&Spec::new("demo", false)));
    assert_eq!(module.id.as_str(), "demo");
    assert_eq!(module.name, "Demo");
    assert_eq!(module.toggles.len(), 1);
    let example = &module.toggles[0];
    assert_eq!(example.id.as_str(), "Demo");
    assert_eq!(example.risk, BTreeSet::from([Risk::Cosmetic]));
    assert!(!example.default);
    assert_eq!(example.status, Status::Shipped);
    assert_eq!(example.backend, Backend::Module);
    let upstream = example.upstream.as_ref().unwrap();
    assert_eq!(
        (upstream.source, upstream.plugin.as_str()),
        (Source::Plumecord, "Demo")
    );
}

const REGISTRY: &str = "#[path = \"../../../modules/a/tests/harness.rs\"]
mod a;
#[path = \"../../../modules/c/tests/harness.rs\"]
mod c;

mod settings_belong_to_a_toggle {
    macro_rules! check {
        ($($name:ident: $folder:literal),* $(,)?) => {};
    }

    check! {
        a: \"a\",
        c: \"c\",
    }
}
";

#[test]
fn a_module_left_out_of_a_list_is_told() {
    let dir = scratch_root();
    let registry = dir.path().join("tools/module-harness/tests/modules.rs");
    std::fs::write(&registry, REGISTRY).unwrap();
    let demo = ["demo".to_owned()];
    assert_eq!(unregistered(dir.path(), &demo).unwrap().len(), 2);
    create(dir.path(), &Spec::new("demo", false)).unwrap();
    assert_eq!(
        unregistered(dir.path(), &demo).unwrap(),
        Vec::<String>::new()
    );
}

#[test]
fn the_scaffold_leaves_nothing_of_the_example_behind() {
    for (path, text) in scaffold(&Spec::new("word-count", false)) {
        let text = text.to_lowercase();
        assert!(
            !["example-module", "example module", "examplemodule", "{{"]
                .iter()
                .any(|left| text.contains(left)),
            "{}",
            path.display()
        );
    }
}

#[test]
fn register_keeps_lists_sorted() {
    let workspace = "[workspace]\nresolver = \"3\"\nmembers = [\n    \"a\",\n    \"c\",\n]\n\n[profile.release]\nlto = true\n";
    let tests = "#[path = \"../../../modules/a/tests/harness.rs\"]\nmod a;\n#[path = \"../../../modules/c/tests/harness.rs\"]\nmod c;\n";
    let (workspace, tests) = register(workspace, tests, "b");
    assert_eq!(
        workspace,
        "[workspace]\nresolver = \"3\"\nmembers = [\n    \"a\",\n    \"b\",\n    \"c\",\n]\n\n[profile.release]\nlto = true\n"
    );
    assert_eq!(
        tests,
        "#[path = \"../../../modules/a/tests/harness.rs\"]\nmod a;\n#[path = \"../../../modules/b/tests/harness.rs\"]\nmod b;\n#[path = \"../../../modules/c/tests/harness.rs\"]\nmod c;\n"
    );
    let (_, tests) = register("members = []\n", REGISTRY, "b-b");
    assert_eq!(
        tests,
        REGISTRY
            .replace(
                "mod a;\n",
                "mod a;\n#[path = \"../../../modules/b-b/tests/harness.rs\"]\nmod b_b;\n"
            )
            .replace(
                "        c: \"c\",",
                "        b_b: \"b-b\",\n        c: \"c\","
            )
    );
    let (workspace, tests) = register("members = []\n", "", "my-module");
    assert_eq!(workspace, "members = [\n    \"my-module\",\n]\n");
    assert_eq!(
        tests,
        "#[path = \"../../../modules/my-module/tests/harness.rs\"]\nmod my_module;\n"
    );
}

fn scratch_root() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("modules")).unwrap();
    std::fs::create_dir_all(dir.path().join("tools/module-harness/tests")).unwrap();
    std::fs::write(dir.path().join("modules/Cargo.toml"), "members = []\n").unwrap();
    std::fs::write(dir.path().join("tools/module-harness/tests/modules.rs"), "").unwrap();
    dir
}

#[test]
fn refuses_a_keyword_slug() {
    let dir = scratch_root();
    assert!(create(dir.path(), &Spec::new("type", false)).is_err());
    assert!(!dir.path().join("modules/type").exists());
}

#[test]
fn refuses_an_existing_module() {
    let dir = scratch_root();
    std::fs::create_dir_all(dir.path().join("modules/demo")).unwrap();
    assert!(create(dir.path(), &Spec::new("demo", false)).is_err());
    assert!(!dir.path().join("modules/demo/module.toml").exists());
    assert_eq!(
        std::fs::read_to_string(dir.path().join("modules/Cargo.toml")).unwrap(),
        "members = []\n"
    );
}

#[test]
fn creates_and_registers_a_module_without_unsafe() {
    let dir = scratch_root();
    create(dir.path(), &Spec::new("demo", false)).unwrap();
    for file in [
        "Cargo.toml",
        "module.toml",
        "build.rs",
        "src/lib.rs",
        "tests/harness.rs",
    ] {
        assert!(
            dir.path().join("modules/demo").join(file).is_file(),
            "{file}"
        );
    }
    assert!(!dir.path().join("docs").exists());
    let workspace = std::fs::read_to_string(dir.path().join("modules/Cargo.toml")).unwrap();
    assert!(workspace.contains("\"demo\""));
    assert_eq!(
        hand_written_unsafe(&dir.path().join("modules/demo")),
        Vec::<PathBuf>::new()
    );
}

#[test]
fn adopt_keeps_the_manifest_and_adds_the_crate() {
    let dir = scratch_root();
    assert!(adopt(dir.path(), "demo").is_err());
    let manifest = scaffold(&Spec::new("demo", true)).remove(0).1 + "\n# kept as written\n";
    let path = dir.path().join("modules/demo/module.toml");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, &manifest).unwrap();
    adopt(dir.path(), "demo").unwrap();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), manifest);
    for file in ["Cargo.toml", "build.rs", "src/lib.rs", "tests/harness.rs"] {
        assert!(
            dir.path().join("modules/demo").join(file).is_file(),
            "{file}"
        );
    }
    let workspace = std::fs::read_to_string(dir.path().join("modules/Cargo.toml")).unwrap();
    assert!(workspace.contains("\"demo\""), "{workspace}");
    let registry =
        std::fs::read_to_string(dir.path().join("tools/module-harness/tests/modules.rs")).unwrap();
    assert!(registry.contains("mod demo;"), "{registry}");
    assert!(adopt(dir.path(), "demo").is_err());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), manifest);
}

#[test]
fn adopt_refuses_a_manifest_named_for_another_module() {
    let dir = scratch_root();
    let path = dir.path().join("modules/other/module.toml");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, scaffold(&Spec::new("demo", true)).remove(0).1).unwrap();
    assert!(adopt(dir.path(), "other").is_err());
    assert!(!dir.path().join("modules/other/Cargo.toml").exists());
}

#[test]
fn finds_hand_written_unsafe() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src/nested");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(
        dir.path().join("src/lib.rs"),
        "fn unsafety() {}\nconst UNSAFE: u8 = 0;\n",
    )
    .unwrap();
    std::fs::write(src.join("raw.rs"), "fn f() { unsafe { g() } }\n").unwrap();
    std::fs::write(src.join("notes.txt"), "unsafe\n").unwrap();
    std::fs::write(dir.path().join("build.rs"), "unsafe fn f() {}\n").unwrap();
    std::fs::create_dir_all(dir.path().join("target")).unwrap();
    std::fs::write(dir.path().join("target/out.rs"), "unsafe fn f() {}\n").unwrap();
    let mut expected = vec![dir.path().join("build.rs"), src.join("raw.rs")];
    expected.sort();
    assert_eq!(hand_written_unsafe(dir.path()), expected);
}

#[test]
fn generated_files_have_no_comments() {
    for (path, text) in scaffold(&Spec::new("demo", false)) {
        if path.extension().is_some_and(|ext| ext == "rs") {
            assert!(
                text.lines().all(|line| !line.trim().starts_with("//")),
                "{}",
                path.display()
            );
        }
    }
}
