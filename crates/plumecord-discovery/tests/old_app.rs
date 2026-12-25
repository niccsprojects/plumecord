use std::fs;
use std::path::{Path, PathBuf};

use plumecord_discovery::old_app::{Blocker, any_blocker, blocker, needs_phoenix};
use tempfile::TempDir;

struct Pc {
    dir: TempDir,
}

impl Pc {
    fn new() -> Self {
        Self {
            dir: tempfile::tempdir().unwrap(),
        }
    }

    fn local(&self) -> PathBuf {
        self.dir.path().join("Local")
    }

    fn root(&self) -> PathBuf {
        self.local().join("Discord")
    }

    fn app(&self, version: &str, loader: Option<&Path>) {
        let resources = self.root().join(format!("app-{version}")).join("resources");
        fs::create_dir_all(&resources).unwrap();
        let Some(loader) = loader else {
            fs::write(resources.join("app.asar"), vec![b'x'; 80 * 1024]).unwrap();
            return;
        };
        fs::write(resources.join("_app.asar"), "discord").unwrap();
        let script = format!("require({})", serde_json::to_string(loader).unwrap());
        fs::write(
            resources.join("app.asar"),
            [
                b"\x04\0\0\0\xff\xfe{\"files\":{}}".as_slice(),
                script.as_bytes(),
                b"{\"name\":\"discord\",\"main\":\"index.js\"}",
            ]
            .concat(),
        )
        .unwrap();
    }

    fn vencord(&self, folder: &str, settings: Option<&str>, build: &str) -> PathBuf {
        let base = self.dir.path().join("Roaming").join(folder);
        let dist = base.join("dist");
        fs::create_dir_all(&dist).unwrap();
        fs::write(dist.join("renderer.js"), build).unwrap();
        write_settings(&base, settings);
        dist.join("patcher.js")
    }

    fn equicord(&self, settings: Option<&str>, build: &str) -> PathBuf {
        let base = self.dir.path().join("Roaming").join("Equicord");
        fs::create_dir_all(&base).unwrap();
        fs::write(base.join("equicord.asar"), build).unwrap();
        write_settings(&base, settings);
        base.join("equicord.asar")
    }
}

fn write_settings(base: &Path, settings: Option<&str>) {
    if let Some(text) = settings {
        fs::create_dir_all(base.join("settings")).unwrap();
        fs::write(base.join("settings").join("settings.json"), text).unwrap();
    }
}

const NEW: &str = "x.blockPhoenix&&y";
const OLD: &str = "nothing about it";

#[test]
fn the_setting_decides_and_the_build_when_it_was_never_saved() {
    for (settings, build, on) in [
        (Some(r#"{"blockPhoenix":true,"plugins":{}}"#), OLD, true),
        (Some(r#"{"blockPhoenix":false,"plugins":{}}"#), NEW, false),
        (Some(r#"{"plugins":{}}"#), NEW, true),
        (Some(r#"{"plugins":{}}"#), OLD, false),
        (Some("not json"), NEW, true),
        (None, NEW, true),
        (None, OLD, false),
    ] {
        let pc = Pc::new();
        pc.app("1.0.9275", Some(&pc.vencord("Vencord", settings, build)));
        let want = on.then_some(Blocker::Vencord);
        assert_eq!(blocker(&pc.root()), want, "{settings:?} {build}");
        assert_eq!(any_blocker(&pc.local()), want, "{settings:?} {build}");
    }
}

#[test]
fn settings_left_behind_mean_nothing_without_the_mod_in_discord() {
    let pc = Pc::new();
    assert_eq!(blocker(&pc.root()), None);
    pc.vencord("Vencord", Some(r#"{"blockPhoenix":true}"#), NEW);
    assert_eq!(any_blocker(&pc.local()), None);
    pc.app("1.0.9275", None);
    assert_eq!(blocker(&pc.root()), None);
}

#[test]
fn only_the_newest_old_app_counts() {
    let pc = Pc::new();
    let loader = pc.vencord("Vencord", None, NEW);
    pc.app("1.0.999", Some(&loader));
    assert_eq!(blocker(&pc.root()), Some(Blocker::Vencord));
    pc.app("1.0.9275", None);
    assert_eq!(blocker(&pc.root()), None);
}

#[test]
fn equicord_is_named_once_it_has_the_setting() {
    let pc = Pc::new();
    pc.app("1.0.9275", Some(&pc.equicord(None, OLD)));
    assert_eq!(blocker(&pc.root()), None);
    pc.equicord(None, NEW);
    assert_eq!(blocker(&pc.root()), Some(Blocker::Equicord));
    pc.equicord(Some(r#"{"blockPhoenix":false}"#), NEW);
    assert_eq!(blocker(&pc.root()), None);
}

#[test]
fn another_mod_or_a_damaged_loader_is_left_out() {
    let pc = Pc::new();
    pc.app("1.0.9275", Some(&pc.vencord("BetterMod", None, NEW)));
    assert_eq!(blocker(&pc.root()), None);
    let app = pc.root().join("app-1.0.9275/resources/app.asar");
    for text in ["", "require(", "require(5)"] {
        fs::write(&app, text).unwrap();
        assert_eq!(blocker(&pc.root()), None, "{text}");
    }
}

#[test]
fn the_mod_that_keeps_the_old_app_is_named() {
    for blocker in [Blocker::Vencord, Blocker::Equicord] {
        let needs = needs_phoenix(Path::new("nowhere"), Some(blocker), true);
        assert!(
            needs.contains(&format!("{}'s settings", blocker.name())),
            "{needs}"
        );
    }
}

#[test]
fn a_missing_new_app_says_who_gets_it_and_what_to_do_next() {
    let pc = Pc::new();
    let local = pc.root().parent().unwrap().to_owned();
    let none = needs_phoenix(&local, None, true);
    assert!(none.contains("found no Discord on this PC"), "{none}");
    fs::create_dir_all(pc.root()).unwrap();
    fs::write(pc.root().join("Update.exe"), "").unwrap();
    let setup = needs_phoenix(&local, None, true);
    assert!(setup.contains("still uses the old one. Nothing was installed."));
    assert!(setup.contains("Then open this setup again."), "{setup}");
    let later = needs_phoenix(&local, None, false);
    assert!(!later.contains("Nothing was installed"), "{later}");
    assert!(later.contains("Then open Plumecord again."), "{later}");
    for text in [none, setup, later] {
        assert!(text.contains("people with full Nitro and a few others"));
        assert!(!text.contains([':', '\u{2014}']), "{text}");
    }
}
