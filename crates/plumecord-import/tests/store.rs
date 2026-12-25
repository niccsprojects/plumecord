use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use plumecord_import::{
    Arrival, BACKUPS, Before, Chosen, Install, Kind, Noted, Pending, Plan, Plugin, STATE_FILE,
    Section, State, Target, and_list, arrived, bundled_off, latest, newest, note, restore,
    restore_from, settle, should_prompt, snapshot, undo, write_atomic,
};
use plumecord_manifest::Index;
use serde_json::{Value, json};

fn at(seconds: u64) -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(1_800_000_000 + seconds)
}

fn put(home: &Path, name: &str, bytes: &[u8]) {
    fs::write(home.join(name), bytes).unwrap();
}

fn get(home: &Path, name: &str) -> Option<Vec<u8>> {
    fs::read(home.join(name)).ok()
}

fn backups(home: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(home.join(BACKUPS))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

fn plugin(on: bool, settings: &Value) -> Plugin {
    Plugin {
        on,
        settings: settings.as_object().unwrap().clone().into_iter().collect(),
    }
}

fn pending(plugins: &[(&str, Plugin)]) -> State {
    State {
        prompted: true,
        pending: Pending {
            source: Some(Kind::Vencord),
            plugins: plugins
                .iter()
                .map(|(name, plugin)| ((*name).to_owned(), plugin.clone()))
                .collect(),
        },
        arrival: None,
    }
}

fn plan(title: &'static str, lines: &[&str]) -> Plan {
    Plan {
        source: Kind::Equicord,
        changes: Vec::new(),
        confirm: Vec::new(),
        settings: BTreeMap::new(),
        pending: Pending::default(),
        report: vec![Section {
            title,
            note: None,
            lines: lines.iter().map(|line| (*line).to_owned()).collect(),
        }],
    }
}

#[test]
fn an_import_is_announced_once_by_whichever_start_comes_first() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path();
    let before = pending(&[("Later", plugin(true, &json!({})))]);
    before.save(home).unwrap();
    assert_eq!(State::load(home).take_arrival(home).unwrap(), None);

    State::arrive(home, &plan("Themes", &["QuickCSS is not imported"])).unwrap();
    let mut killed_before_it_showed = State::load(home);
    assert!(killed_before_it_showed.arrival.is_some());
    assert_eq!(killed_before_it_showed.pending, before.pending);

    let mut state = State::load(home);
    let arrival = state.take_arrival(home).unwrap().unwrap();
    assert_eq!(
        (arrival.source, arrival.leaves_some),
        (Kind::Equicord, true)
    );
    state.save(home).unwrap();
    assert_eq!(State::load(home), before);

    fs::remove_file(home.join(STATE_FILE)).unwrap();
    fs::create_dir(home.join(STATE_FILE)).unwrap();
    assert!(killed_before_it_showed.take_arrival(home).is_err());
}

#[test]
fn an_import_that_was_put_back_is_not_announced() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path();
    for before in [None, Some(pending(&[]))] {
        if let Some(before) = &before {
            before.save(home).unwrap();
        }
        let backup = snapshot(home, at(0)).unwrap();
        State::arrive(home, &plan("Turned on", &["DeArrow"])).unwrap();
        undo(home, &backup).unwrap();
        assert_eq!(State::load(home).arrival, None);
    }
}

#[test]
fn the_announcement_says_what_is_on_and_only_a_real_loss() {
    let arrival = |title, lines: &[&str]| Arrival {
        source: Kind::Vencord,
        leaves_some: plan(title, lines).leaves_some(),
    };
    let whole = arrival("Turned on", &["DeArrow"]);
    assert_eq!(
        whole.text(34),
        (
            "Your Vencord setup is here".to_owned(),
            "34 features are on".to_owned()
        )
    );
    assert_eq!(whole.text(1).1, "1 feature is on");
    assert_eq!(whole.text(0).1, "No feature is on");
    let own = "6 parts Vencord needs for itself";
    assert!(!arrival("Not in Plumecord", &[own]).leaves_some);
    let some = arrival("Not in Plumecord", &["FakeNitro: a paid feature", own]);
    assert_eq!(
        some.text(2).1,
        "2 features are on. Not everything could come along. Import under General shows the list \
         again"
    );
}

fn install() -> Install {
    Install {
        kind: Kind::Vencord,
        settings: PathBuf::from("settings.json"),
        themes: PathBuf::from("themes"),
    }
}

#[test]
fn snapshot_then_restore_gives_back_the_same_bytes() {
    let home = tempfile::tempdir().unwrap();
    let home = home.path();
    let plugins = b"{\n  \"enabled\": [\"chat\"],\n  \"debug_shell\": true\n}";
    put(home, "plugins.json", plugins);
    pending(&[("Later", plugin(true, &json!({ "a": 1 })))])
        .save(home)
        .unwrap();
    let state = get(home, STATE_FILE).unwrap();

    snapshot(home, at(0)).unwrap();
    write_atomic(&home.join("plugins.json"), b"{\"enabled\": []}").unwrap();
    State::default().save(home).unwrap();
    restore(home).unwrap();

    assert_eq!(get(home, "plugins.json").unwrap(), plugins);
    assert_eq!(get(home, STATE_FILE).unwrap(), state);
    let mut left: Vec<String> = fs::read_dir(home)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    left.sort();
    assert_eq!(left, [BACKUPS, STATE_FILE, "plugins.json"]);
    assert!(backups(home).iter().all(|name| !name.starts_with('.')));
}

#[test]
fn restore_leaves_update_settings_alone() {
    let home = tempfile::tempdir().unwrap();
    let home = home.path();
    put(home, "plugins.json", b"{}");
    put(home, "launcher.conf", b"auto_update=1\n");
    let backup = snapshot(home, at(0)).unwrap();
    assert!(!backup.join("launcher.conf").exists());
    put(home, "launcher.conf", b"auto_update=0\n");
    restore(home).unwrap();
    assert_eq!(get(home, "launcher.conf").unwrap(), b"auto_update=0\n");

    fs::remove_file(home.join("launcher.conf")).unwrap();
    snapshot(home, at(1)).unwrap();
    put(home, "launcher.conf", b"auto_update=1\n");
    restore(home).unwrap();
    assert_eq!(get(home, "launcher.conf").unwrap(), b"auto_update=1\n");
}

#[test]
fn restore_removes_files_that_did_not_exist() {
    let home = tempfile::tempdir().unwrap();
    let home = home.path();
    snapshot(home, at(0)).unwrap();
    put(home, "plugins.json", b"{\"enabled\": [\"x\"]}");
    restore(home).unwrap();
    assert!(get(home, "plugins.json").is_none());
    fs::create_dir(home.join("plugins.json")).unwrap();
    fs::write(home.join("plugins.json").join("kept"), b"").unwrap();
    assert!(restore(home).is_err());
}

#[test]
fn restore_keeps_the_prompt_answered() {
    let home = tempfile::tempdir().unwrap();
    let home = home.path();
    snapshot(home, at(0)).unwrap();
    State::default().save(home).unwrap();
    restore(home).unwrap();
    assert_eq!(
        State::load(home),
        State {
            prompted: true,
            ..State::default()
        }
    );

    let mut before = pending(&[("Later", plugin(false, &json!({})))]);
    before.prompted = false;
    before.save(home).unwrap();
    snapshot(home, at(1)).unwrap();
    State::default().save(home).unwrap();
    restore(home).unwrap();
    before.prompted = true;
    assert_eq!(State::load(home), before);
}

#[test]
fn only_three_backups_are_kept() {
    let home = tempfile::tempdir().unwrap();
    let home = home.path();
    let mut made = Vec::new();
    for second in 0..5 {
        put(home, "plugins.json", second.to_string().as_bytes());
        made.push(snapshot(home, at(second)).unwrap());
    }
    let kept: Vec<String> = made[2..]
        .iter()
        .map(|path| path.file_name().unwrap().to_str().unwrap().to_owned())
        .collect();
    assert_eq!(backups(home), kept);
    assert_eq!(latest(home), made.last().cloned());
    restore(home).unwrap();
    assert_eq!(get(home, "plugins.json").unwrap(), b"4");
}

#[test]
fn latest_is_the_state_before_the_last_import() {
    let home = tempfile::tempdir().unwrap();
    let home = home.path();
    assert_eq!(latest(home), None);
    assert!(restore(home).is_err());
    put(home, "plugins.json", b"before");
    snapshot(home, at(10)).unwrap();
    put(home, "plugins.json", b"first import");
    let second = snapshot(home, at(5)).unwrap();
    put(home, "plugins.json", b"second import");
    assert_eq!(latest(home), Some(second));
    restore(home).unwrap();
    assert_eq!(get(home, "plugins.json").unwrap(), b"first import");
    restore(home).unwrap();
    assert_eq!(get(home, "plugins.json").unwrap(), b"first import");
}

#[test]
fn undone_import_leaves_the_earlier_backup_latest() {
    let home = tempfile::tempdir().unwrap();
    let home = home.path();
    put(home, "plugins.json", b"before");
    let first = snapshot(home, at(0)).unwrap();
    put(home, "plugins.json", b"first import");
    let second = snapshot(home, at(1)).unwrap();
    put(home, "plugins.json", b"half written");
    pending(&[("Later", plugin(true, &json!({})))])
        .save(home)
        .unwrap();
    undo(home, &second).unwrap();
    assert_eq!(get(home, "plugins.json").unwrap(), b"first import");
    assert!(State::load(home).pending.plugins.is_empty());
    assert_eq!(latest(home), Some(first));
    restore(home).unwrap();
    assert_eq!(get(home, "plugins.json").unwrap(), b"before");
}

#[test]
fn failed_write_leaves_the_old_state() {
    let home = tempfile::tempdir().unwrap();
    let home = home.path();
    let target = home.join("plugins.json");
    fs::create_dir(&target).unwrap();
    put(&target, "inside", b"old");
    assert!(write_atomic(&target, b"new").is_err());
    assert_eq!(get(&target, "inside").unwrap(), b"old");
    assert_eq!(fs::read_dir(home).unwrap().count(), 1);
}

#[test]
fn damaged_state_file_reads_as_fresh() {
    let home = tempfile::tempdir().unwrap();
    let home = home.path();
    assert_eq!(State::load(home), State::default());
    for damaged in [&b"{\"prompted\": tr"[..], b"{\"prompted\": \"yes\"}", b"[]"] {
        put(home, STATE_FILE, damaged);
        assert_eq!(State::load(home), State::default());
    }
    put(home, STATE_FILE, b"{\"prompted\": true, \"later\": 1}");
    assert!(State::load(home).prompted);
}

#[test]
fn prompt_only_once_and_only_with_an_install() {
    let fresh = State::default();
    assert!(!should_prompt(&fresh, &[]));
    assert!(should_prompt(&fresh, &[install()]));
    let answered = State {
        prompted: true,
        ..State::default()
    };
    assert!(!should_prompt(&answered, &[install()]));
}

fn index() -> Index {
    let toggle = |id: &str, status: &str, extra: Value| {
        let mut toggle = json!({
            "id": id,
            "title": format!("{id} title"),
            "description": "Something long enough to explain",
            "shows": "Something visible somewhere in Discord",
            "risk": ["cosmetic"],
            "default": false,
            "status": status
        });
        for (key, value) in extra.as_object().unwrap() {
            toggle[key] = value.clone();
        }
        toggle
    };
    let index = json!({
        "schema": 1,
        "modules": [{
            "id": "chat",
            "name": "Chat",
            "summary": "Chat helpers",
            "tier": "P1",
            "version": "0.1.0",
            "authors": [],
            "toggle": [
                toggle("Arrived", "shipped", json!({
                    "vencord": ["Arrived", "ArrivedToo"],
                    "backend": { "sunbird-plugin": { "name": "arrived" } },
                    "import": { "Arrived": {
                        "level": { "to": "level" },
                        "mode": { "to": "mode", "values": { "a": "alpha" } },
                        "shown": { "skip": "Plumecord keeps its own value" }
                    } }
                })),
                toggle("Quiet", "shipped", json!({})),
                toggle("MessageLogger", "shipped", json!({
                    "backend": { "sunbird-plugin": { "name": "logger" } }
                })),
                toggle("MessageLoggerEnhanced", "shipped", json!({
                    "backend": { "sunbird-plugin": { "name": "enhanced" } }
                })),
                toggle("Watch", "shipped", json!({
                    "backend": { "sunbird-plugin": { "name": "watch" } }
                })),
                toggle("Watched", "shipped", json!({
                    "import": { "Watched": {
                        "watch": { "toggle": "Watch" },
                        "every": { "toggle": "Watch", "to": "interval" }
                    } }
                })),
                toggle("Someday", "planned", json!({})),
                toggle("BuiltIn", "native", json!({}))
            ]
        }]
    });
    Index::from_json(&serde_json::to_vec(&index).unwrap()).unwrap()
}

fn arrivals(state: &State) -> plumecord_import::Arrived {
    let index = index();
    let plugins = bundled_off(&index);
    arrived(
        state,
        &Target {
            index: &index,
            plugins: &plugins,
            specs: None,
        },
    )
}

#[test]
fn arrived_toggle_is_offered_once() {
    let mut state = pending(&[
        ("Arrived", plugin(true, &json!({}))),
        ("ArrivedToo", plugin(false, &json!({}))),
    ]);
    let first = arrivals(&state);
    assert_eq!(first.on.len(), 1);
    assert_eq!(first.on[0].toggle.as_str(), "Arrived");
    assert_eq!(first.on[0].title, "Arrived title");
    assert!(first.on[0].on);
    assert_eq!(first.off, []);
    assert_eq!(first.names, ["Arrived", "ArrivedToo"]);
    settle(&mut state, &first);
    assert!(state.pending.plugins.is_empty());
    let again = arrivals(&state);
    assert!(again.on.is_empty() && again.off.is_empty() && again.names.is_empty());
}

#[test]
fn an_entry_that_became_native_is_settled_without_asking() {
    let mut state = pending(&[("BuiltIn", plugin(true, &json!({})))]);
    let arrived = arrivals(&state);
    assert_eq!((arrived.on.len(), arrived.off.len()), (0, 0));
    assert_eq!(arrived.names, ["BuiltIn"]);
    settle(&mut state, &arrived);
    assert!(state.pending.plugins.is_empty());
}

#[test]
fn arrived_off_entry_turns_off_without_asking() {
    let state = pending(&[("Quiet", plugin(false, &json!({})))]);
    let arrived = arrivals(&state);
    assert_eq!(arrived.on, []);
    assert_eq!(arrived.off.len(), 1);
    assert_eq!(arrived.off[0].toggle.as_str(), "Quiet");
    assert!(!arrived.off[0].on);
}

#[test]
fn arrived_settings_go_through_the_rules() {
    let state = pending(&[(
        "Arrived",
        plugin(
            true,
            &json!({
                "level": 2,
                "mode": "a",
                "other": "b",
                "shown": true,
                "unknown": 1
            }),
        ),
    )]);
    let arrived = arrivals(&state);
    assert_eq!(
        arrived.settings,
        BTreeMap::from([(
            "arrived".to_owned(),
            BTreeMap::from([
                ("level".to_owned(), Chosen::Number(2.0)),
                ("mode".to_owned(), Chosen::Text("alpha".to_owned())),
            ])
        )])
    );
    let unmatched = pending(&[("Arrived", plugin(true, &json!({ "mode": "z" })))]);
    assert!(arrivals(&unmatched).settings.is_empty());
}

#[test]
fn arrived_enhanced_turns_on_the_logger() {
    let ids = |changes: &[plumecord_import::Change]| -> Vec<String> {
        let mut ids: Vec<String> = changes
            .iter()
            .map(|change| change.toggle.as_str().to_owned())
            .collect();
        ids.sort();
        ids
    };
    let enhanced = ("MessageLoggerEnhanced", plugin(true, &json!({})));
    let both = ["MessageLogger", "MessageLoggerEnhanced"];

    let alone = arrivals(&pending(std::slice::from_ref(&enhanced)));
    assert_eq!(ids(&alone.on), both);
    assert!(alone.on.iter().all(|change| change.on));
    assert_eq!(alone.names, ["MessageLoggerEnhanced"]);

    let logger_off = arrivals(&pending(&[
        ("MessageLogger", plugin(false, &json!({}))),
        enhanced.clone(),
    ]));
    assert_eq!(ids(&logger_off.on), both);
    assert!(logger_off.on.iter().all(|change| change.on));
    assert_eq!(logger_off.off, []);

    let off = arrivals(&pending(&[(
        "MessageLoggerEnhanced",
        plugin(false, &json!({})),
    )]));
    assert_eq!(off.on, []);
    assert_eq!(ids(&off.off), ["MessageLoggerEnhanced"]);

    let index = index();
    let mut plugins = bundled_off(&index);
    plugins
        .iter_mut()
        .find(|view| view.name == "logger")
        .unwrap()
        .on = true;
    let running = arrived(
        &pending(&[enhanced]),
        &Target {
            index: &index,
            plugins: &plugins,
            specs: None,
        },
    );
    assert_eq!(ids(&running.on), ["MessageLoggerEnhanced"]);
}

#[test]
fn still_planned_stays_pending() {
    let mut state = pending(&[
        ("Someday", plugin(true, &json!({}))),
        ("NobodyKnows", plugin(true, &json!({}))),
        ("Quiet", plugin(true, &json!({}))),
    ]);
    let arrived = arrivals(&state);
    assert_eq!(arrived.names, ["Quiet"]);
    settle(&mut state, &arrived);
    let left: Vec<&String> = state.pending.plugins.keys().collect();
    assert_eq!(left, ["NobodyKnows", "Someday"]);
}

#[test]
fn names_read_naturally() {
    let names =
        |items: &[&str]| -> Vec<String> { items.iter().map(|item| (*item).to_owned()).collect() };
    assert_eq!(and_list(&names(&[])), "");
    assert_eq!(and_list(&names(&["A"])), "A");
    assert_eq!(and_list(&names(&["A", "B"])), "A and B");
    assert_eq!(and_list(&names(&["A", "B", "C"])), "A, B and C");
}

#[test]
fn only_an_older_import_backup_puts_the_theme_choice_back() {
    let home = tempfile::tempdir().unwrap();
    let home = home.path();
    put(home, "plugins.json", b"old");
    put(home, "themes.json", b"{\"active\":\"mine.theme.css\"}");
    let backup = snapshot(home, at(0)).unwrap();
    assert!(!backup.join("themes-added.json").exists());
    put(home, "plugins.json", b"new");
    put(home, "themes.json", b"{\"active\":\"later.theme.css\"}");
    restore(home).unwrap();
    assert_eq!(get(home, "plugins.json").unwrap(), b"old");
    assert_eq!(
        get(home, "themes.json").unwrap(),
        b"{\"active\":\"later.theme.css\"}"
    );
}

#[test]
fn an_arrived_setting_turns_on_the_toggle_it_names() {
    let settings = json!({ "watch": true, "every": 30 });
    let arrived = arrivals(&pending(&[("Watched", plugin(true, &settings))]));
    let on: Vec<_> = arrived
        .on
        .iter()
        .map(|change| change.toggle.as_str())
        .collect();
    assert_eq!(on, ["Watched", "Watch"]);
    assert_eq!(arrived.settings["watch"]["interval"], Chosen::Number(30.0));
    let off = arrivals(&pending(&[("Watched", plugin(false, &settings))]));
    assert_eq!(off.on, []);
}

#[test]
fn a_backup_says_what_it_was_made_before() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path();
    assert_eq!(newest(home), None);
    put(home, "plugins.json", b"one");
    let first = snapshot(home, at(0)).unwrap();
    let older = newest(home).unwrap();
    assert_eq!(older.noted.before, Before::Import, "older ones say nothing");
    assert_eq!(older.taken, 1_800_000_000_000);
    let noted = Noted {
        before: Before::File,
        lists: BTreeMap::from([
            ("chat/words".to_owned(), Some(json!(["a"]))),
            ("chat/none".to_owned(), None),
        ]),
        theme: Some("mine/dusk".to_owned()),
    };
    let second = snapshot(home, at(1)).unwrap();
    note(&second, &noted).unwrap();
    let backup = newest(home).unwrap();
    assert_eq!((backup.path, backup.noted), (second, noted));
    put(home, "plugins.json", b"two");
    restore_from(home, &first).unwrap();
    assert_eq!(get(home, "plugins.json").unwrap(), b"one");
}

#[test]
fn going_back_can_be_taken_back() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path();
    put(home, "plugins.json", b"before");
    snapshot(home, at(0)).unwrap();
    put(home, "plugins.json", b"after");
    for expected in [b"before".as_slice(), b"after"] {
        let back = newest(home).unwrap();
        let own = snapshot(home, at(1)).unwrap();
        note(
            &own,
            &Noted {
                before: Before::Back,
                ..Noted::default()
            },
        )
        .unwrap();
        restore_from(home, &back.path).unwrap();
        assert_eq!(get(home, "plugins.json").unwrap(), expected);
    }
}
