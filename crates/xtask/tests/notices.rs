use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use xtask::notices::{DATA, Package, allowed, chosen, data, library, render, shipped, texts};

fn known() -> BTreeSet<String> {
    let deny = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../patches/sunbird/deny.toml");
    allowed(&fs::read_to_string(deny).unwrap()).unwrap()
}

fn package(license: Option<&str>, dir: &Path) -> Package {
    Package {
        name: "demo".to_owned(),
        version: "1.0.0".to_owned(),
        license: license.map(str::to_owned),
        authors: vec!["Ada <ada@example.com>".to_owned(), "Bob".to_owned()],
        repository: None,
        dir: dir.to_path_buf(),
        git: false,
    }
}

fn toolchain() -> tempfile::TempDir {
    let docs = tempfile::tempdir().unwrap();
    let licenses = docs.path().join("licenses");
    fs::create_dir(&licenses).unwrap();
    for (name, text) in [
        (
            "MIT",
            "MIT License\n\nCopyright (c) <year> <copyright holders>\n\nmit terms",
        ),
        ("Apache-2.0", "apache terms"),
        ("LLVM-exception", "llvm terms"),
        ("BSD-2-Clause", "Copyright (c) <year> <owner>\nbsd"),
    ] {
        fs::write(licenses.join(format!("{name}.txt")), text).unwrap();
    }
    docs
}

#[test]
fn only_what_ends_up_in_the_binaries_is_listed() {
    let package = |name: &str, source: &str, license: &str| {
        format!(
            r#"{{"id":"{name}","name":"{name}","version":"1.0.0","license":{license},"source":{source},"authors":[],"repository":null,"manifest_path":"/x/{name}/Cargo.toml"}}"#
        )
    };
    let dep =
        |name: &str, kind: &str| format!(r#"{{"pkg":"{name}","dep_kinds":[{{"kind":{kind}}}]}}"#);
    let node =
        |name: &str, deps: &[String]| format!(r#"{{"id":"{name}","deps":[{}]}}"#, deps.join(","));
    let registry = r#""registry+x""#;
    let json = format!(
        r#"{{"packages":[{}],"resolve":{{"nodes":[{}]}}}}"#,
        [
            package("app", "null", r#""EUPL-1.2""#),
            package("own", "null", r#""GPL-3.0-or-later""#),
            package("copied", "null", r#""MIT""#),
            package("used", registry, "null"),
            package("forked", r#""git+https://x""#, r#""MIT""#),
            package("tests", registry, r#""MIT""#),
            package("builds", registry, r#""MIT""#),
        ]
        .join(","),
        [
            node(
                "app",
                &[
                    dep("own", "null"),
                    dep("copied", "null"),
                    dep("tests", r#""dev""#),
                    dep("builds", r#""build""#)
                ]
            ),
            node("own", &[dep("used", "null")]),
            node("copied", &[dep("forked", "null")]),
            node("used", &[]),
            node("forked", &[]),
            node("tests", &[]),
            node("builds", &[]),
        ]
        .join(",")
    );
    let roots = BTreeSet::from(["app".to_owned()]);
    let found = shipped(json.as_bytes(), &roots).unwrap();
    let names: Vec<(&str, bool)> = found.iter().map(|p| (p.name.as_str(), p.git)).collect();
    assert_eq!(
        names,
        [("copied", false), ("forked", true), ("used", false)]
    );
    let missing = BTreeSet::from(["other".to_owned()]);
    let err = shipped(json.as_bytes(), &missing).unwrap_err().to_string();
    assert!(err.contains("no crate other"), "{err}");
}

#[test]
fn a_crate_without_a_known_licence_stops_the_release() {
    let known = known();
    let ids = |license: &str| chosen(&package(Some(license), Path::new("x")), &known);
    assert_eq!(ids("MIT").unwrap(), ["MIT"]);
    assert_eq!(ids("Unlicense OR MIT").unwrap(), ["MIT"]);
    assert_eq!(ids("Proprietary/Apache-2.0").unwrap(), ["Apache-2.0"]);
    assert_eq!(
        ids("(MIT OR Apache-2.0) AND Unicode-3.0").unwrap(),
        ["MIT", "Unicode-3.0"]
    );
    assert_eq!(
        ids("Apache-2.0 WITH LLVM-exception").unwrap(),
        ["Apache-2.0 WITH LLVM-exception"]
    );
    for bad in [
        "GPL-2.0-only",
        "MIT AND Proprietary",
        "MIT OR",
        "(MIT",
        "",
        "MIT MIT",
    ] {
        let err = ids(bad).unwrap_err().to_string();
        assert!(err.contains("demo 1.0.0"), "{bad}: {err}");
    }
    let err = chosen(&package(None, Path::new("x")), &known).unwrap_err();
    assert!(err.to_string().contains("names no licence"), "{err}");
}

#[test]
fn notices_come_from_the_crate_or_the_standard_texts() {
    let (docs, dir) = (toolchain(), tempfile::tempdir().unwrap());
    let known = known();
    let read = |license: &str| texts(&package(Some(license), dir.path()), &known, docs.path());
    assert_eq!(
        read("MIT").unwrap(),
        ["MIT License\n\nCopyright (c) Ada, Bob\n\nmit terms"]
    );
    fs::create_dir(dir.path().join("src")).unwrap();
    fs::write(
        dir.path().join("src/lib.rs"),
        "// SPDX\n// Copyright (C) 2018 demo project\n",
    )
    .unwrap();
    assert!(read("MIT").unwrap()[0].contains("\nCopyright (C) 2018 demo project\n"));
    assert_eq!(
        read("Apache-2.0 WITH LLVM-exception").unwrap(),
        ["apache terms", "llvm terms"]
    );
    for bare in ["BSD-2-Clause", "Zlib"] {
        let err = read(bare).unwrap_err().to_string();
        assert!(err.contains("demo 1.0.0 ships no licence text"), "{err}");
    }
    fs::create_dir(dir.path().join("engine")).unwrap();
    fs::write(dir.path().join("engine/COPYING"), "engine terms\r\n").unwrap();
    fs::write(dir.path().join("src/copying.rs"), "code").unwrap();
    let found = read("MIT").unwrap();
    assert_eq!(found.len(), 2);
    assert_eq!(found[1], "engine terms");
    fs::write(dir.path().join("LICENSE-MIT"), "\u{feff}own terms  \r\n").unwrap();
    assert_eq!(read("MIT").unwrap(), ["own terms", "engine terms"]);
}

#[test]
fn a_git_crate_uses_the_texts_of_its_repository() {
    let (docs, repo) = (toolchain(), tempfile::tempdir().unwrap());
    let dir: PathBuf = repo.path().join("rust/demo");
    fs::create_dir_all(&dir).unwrap();
    fs::create_dir(repo.path().join(".git")).unwrap();
    fs::write(repo.path().join("LICENSE"), "repo terms").unwrap();
    let mut package = package(Some("MIT"), &dir);
    package.git = true;
    assert_eq!(
        texts(&package, &known(), docs.path()).unwrap(),
        ["repo terms"]
    );
}

#[test]
fn the_standard_library_brings_its_own_notices() {
    let sysroot = tempfile::tempdir().unwrap();
    let docs = sysroot.path().join("share/doc/rust");
    fs::create_dir_all(docs.parent().unwrap()).unwrap();
    fs::rename(toolchain().keep(), &docs).unwrap();
    let html = "<body><p>Licensed under MIT, see &#60;x&#62;</p>\
                <h2 id=\"out-of-tree-dependencies\">Out</h2>";
    fs::write(docs.join("COPYRIGHT-library.html"), html).unwrap();
    let source = sysroot.path().join("lib/rustlib/src/rust/library");
    fs::create_dir_all(source.join("proc-macro")).unwrap();
    for (folder, license) in [("cfg-if-1.0.4", "MIT"), ("sgx-1.0.0", "Odd")] {
        let dir = source.join("vendor").join(folder);
        fs::create_dir_all(&dir).unwrap();
        let (name, version) = folder.rsplit_once('-').unwrap();
        fs::write(
            dir.join("Cargo.toml"),
            format!(
                "[package]\nname = \"{name}\"\nversion = \"{version}\"\nlicense = \"{license}\"\n"
            ),
        )
        .unwrap();
        fs::write(dir.join("LICENSE"), format!("{name} terms")).unwrap();
    }
    let read = |names: &[&str]| {
        let linked = names.iter().map(|name| (*name).to_owned()).collect();
        library(sysroot.path(), &linked, &known())
    };
    let found = read(&["proc_macro", "cfg_if"]).unwrap();
    assert_eq!(found.len(), 2);
    assert_eq!(found[0].2[0], "Licensed under MIT, see <x>");
    assert!(found[0].2[1].contains("Copyright (c) The Rust Project Developers"));
    assert_eq!(found[1].0, "cfg-if 1.0.4 (in the Rust standard library)");
    assert_eq!(found[1].2, ["cfg-if terms"]);
    let err = read(&["gimli"]).unwrap_err().to_string();
    assert!(err.contains("links gimli"), "{err}");
    let err = read(&["sgx"]).unwrap_err().to_string();
    assert!(err.contains("sgx 1.0.0 is under `Odd`"), "{err}");
}

#[test]
fn equal_texts_are_printed_once() {
    let line = |name: &str, texts: &[&str]| {
        (
            name.to_owned(),
            "MIT".to_owned(),
            texts.iter().map(|text| (*text).to_owned()).collect(),
        )
    };
    let text = render(&[line("a 1", &["one"]), line("b 2", &["two", "one"])]);
    assert!(
        text.contains("a 1, MIT [1]\r\nb 2, MIT [1, 2]\r\n"),
        "{text}"
    );
    assert_eq!(text.matches("\r\none\r\n").count(), 1);
    assert!(!text.replace("\r\n", "").contains('\n'));
}

#[test]
fn every_notice_of_our_data_names_its_licence_and_text() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    for file in DATA {
        let notices = data(&fs::read_to_string(root.join(file)).unwrap()).unwrap();
        assert!(!notices.is_empty(), "{file}");
    }
}

#[test]
fn every_code_theme_and_icon_set_has_its_notice() {
    let code = Path::new(env!("CARGO_MANIFEST_DIR")).join("../plumecord-themes/src/code");
    let notices = data(&fs::read_to_string(code.join("NOTICE")).unwrap()).unwrap();
    let themes = fs::read_to_string(code.join("themes.tsv")).unwrap();
    let listed = |title: &str| {
        notices.iter().any(|(name, ..)| {
            name.split_once(" (").is_some_and(|(names, _)| {
                names
                    .trim_start_matches("Code themes ")
                    .trim_start_matches("Code theme ")
                    .split(", ")
                    .flat_map(|names| names.split(" and "))
                    .any(|name| name == title)
            })
        })
    };
    let missing: Vec<&str> = themes
        .lines()
        .filter_map(|line| line.split('\t').nth(1))
        .filter(|title| !listed(title))
        .collect();
    assert!(missing.is_empty(), "{missing:?}");
    assert!(notices.iter().any(|(name, ..)| name.contains("Devicon")));
    assert!(data(&format!("{}\nNo licence\n\ntext\n", "-".repeat(80))).is_err());
}
