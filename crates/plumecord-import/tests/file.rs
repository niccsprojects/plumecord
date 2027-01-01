use std::collections::{BTreeMap, BTreeSet};

use plumecord_import::{
    FileError, LISTS, LeftOut, Loading, MAX_FILE, Saved, SettingKind, Specs, Target, Themes, load,
    loaded, save,
};
use plumecord_manifest::{Index, ToggleId};
use plumecord_settings_ui::model::PluginView;
use serde_json::{Value, json};

const TOKEN: &str = concat!(
    "MTA0NTY3ODkwMTIzNDU2Nzg5MA",
    ".GhIjKl.",
    "abcdefghijklmnopqrstuvwxyz0123456789AB"
);

fn toggle(id: &str, extra: &Value) -> Value {
    let mut toggle = json!({
        "id": id,
        "title": format!("The {id}"),
        "description": "Something long enough to explain",
        "shows": "Something visible somewhere in Discord",
        "risk": ["cosmetic"],
        "default": false,
        "status": "shipped"
    });
    for (key, value) in extra.as_object().unwrap() {
        toggle[key] = value.clone();
    }
    toggle
}

fn index() -> Index {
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
                toggle("Alpha", &json!({})),
                toggle("Beta", &json!({})),
                toggle("Later", &json!({ "status": "planned" })),
                toggle("Risky", &json!({
                    "risk": ["account-risk"],
                    "backend": { "sunbird-plugin": { "name": "risky" } }
                })),
                toggle("Words", &json!({
                    "backend": { "sunbird-plugin": { "name": "words" } }
                }))
            ]
        }, {
            "id": "music",
            "name": "Music",
            "summary": "What is playing",
            "tier": "P2",
            "version": "0.1.0",
            "authors": [],
            "toggle": [toggle("Lyrics", &json!({
                "risk": ["third-party"],
                "confirm": "Titles of songs go to another service. Turn it on anyway?"
            }))]
        }]
    });
    Index::from_json(&serde_json::to_vec(&index).unwrap()).unwrap()
}

fn specs() -> Specs {
    let kinds = |kinds: &[(&str, SettingKind)]| {
        kinds
            .iter()
            .map(|(key, kind)| ((*key).to_owned(), kind.clone()))
            .collect::<BTreeMap<_, _>>()
    };
    BTreeMap::from([
        (
            "chat".to_owned(),
            kinds(&[
                ("Alpha", SettingKind::Switch),
                ("Beta", SettingKind::Switch),
                ("size", SettingKind::Number),
                ("webhookText", SettingKind::Text),
            ]),
        ),
        ("risky".to_owned(), kinds(&[])),
        (
            "music".to_owned(),
            kinds(&[
                ("Lyrics", SettingKind::Switch),
                ("sungLine", SettingKind::Switch),
                ("lineAbove", SettingKind::Switch),
            ]),
        ),
        (
            "words".to_owned(),
            kinds(&[
                (
                    "mode",
                    SettingKind::Select(vec!["a".to_owned(), "b".to_owned()]),
                ),
                ("server", SettingKind::Text),
                ("apiKey", SettingKind::Text),
            ]),
        ),
    ])
}

fn views(chat: &[(&str, bool)], on: &[&str]) -> Vec<PluginView> {
    ["chat", "risky", "words", "added-by-anna"]
        .map(|name| PluginView {
            name: name.to_owned(),
            on: on.contains(&name),
            bundled: name != "added-by-anna",
            switches: chat
                .iter()
                .filter(|_| name == "chat")
                .map(|(key, on)| ((*key).to_owned(), *on))
                .collect(),
            ..PluginView::default()
        })
        .into()
}

fn keyword(text: &str) -> Value {
    json!({
        "text": text,
        "ignore_case": true,
        "whole_words": false,
        "ignore_bots": true,
        "only_wins": false,
        "only": [],
        "not": []
    })
}

fn placed(text: &str, only: &Value, not: &Value) -> Value {
    let mut entry = keyword(text);
    entry["only"] = only.clone();
    entry["not"] = not.clone();
    entry
}

struct Pc {
    plugins: Vec<PluginView>,
    choices: Value,
    lists: BTreeMap<String, Value>,
    ran: bool,
}

impl Pc {
    fn fresh() -> Self {
        Self {
            plugins: views(&[], &[]),
            choices: json!({}),
            lists: BTreeMap::new(),
            ran: true,
        }
    }

    fn used() -> Self {
        Self {
            plugins: views(
                &[("Alpha", true), ("Beta", false)],
                &["chat", "words", "added-by-anna"],
            ),
            choices: json!({
                "enabled": ["chat", "words", "added-by-anna"],
                "disabled": [],
                "debug_shell": true,
                "settings": {
                    "chat": { "Alpha": true, "Beta": false, "size": 12.0, "webhookText": "HOOK" },
                    "words": { "mode": "b", "server": "https://words.example/?q=%s" },
                    "added-by-anna": { "note": "dinner at eight" }
                }
            }),
            lists: BTreeMap::from([
                (
                    LISTS[0].id(),
                    json!([{ "name": "hi", "message": "Hello there" }]),
                ),
                (LISTS[1].id(), json!([keyword("plume")])),
            ]),
            ran: true,
        }
    }

    fn with<T>(&self, run: impl FnOnce(&Target<'_>, &[u8]) -> T) -> T {
        let (index, mut specs) = (index(), specs());
        if !self.ran {
            specs.values_mut().for_each(BTreeMap::clear);
        }
        run(
            &Target {
                index: &index,
                plugins: &self.plugins,
                specs: Some(&specs),
            },
            self.choices.to_string().as_bytes(),
        )
    }

    fn save(&self) -> (Saved, LeftOut) {
        self.with(|target, choices| save(target, choices, &self.lists, Themes::default(), "0.1.0"))
    }

    fn load(&self, saved: &Saved) -> Loading {
        self.with(|target, choices| load(saved, target, choices, &self.lists, Vec::new()))
    }

    fn written(&self, loading: &Loading, confirmed: &[&str]) -> Value {
        let confirmed: BTreeSet<ToggleId> = confirmed
            .iter()
            .map(|id| ToggleId((*id).to_owned()))
            .collect();
        self.with(|target, choices| {
            serde_json::from_slice(&loaded(choices, loading, &confirmed, target.index)).unwrap()
        })
    }
}

fn section<'a>(loading: &'a Loading, title: &str) -> &'a [String] {
    loading
        .report
        .iter()
        .find(|section| section.title == title)
        .map_or(&[], |section| section.lines.as_slice())
}

#[test]
fn no_secret_gets_into_a_file() {
    let mut pc = Pc::used();
    pc.choices["settings"]["words"] = json!({
        "server": "https://words.example/?key=0123456789abcdef",
        "apiKey": "0123456789abcdef0123",
        "hidden": "a password field is in no list of kinds",
    });
    pc.choices["settings"]["chat"]["webhookText"] = json!(TOKEN);
    pc.lists.insert(
        LISTS[0].id(),
        json!([
            { "name": "hi", "message": "Hello there" },
            { "name": "login", "message": format!("use {TOKEN}") },
            { "name": "link", "message": "https://me:secret@words.example/" }
        ]),
    );
    let (saved, left_out) = pc.save();
    assert_eq!(left_out, LeftOut { keys: 5, places: 0 });
    let text = String::from_utf8(saved.json()).unwrap();
    for secret in [TOKEN, "0123456789abcdef", "me:secret", "password field"] {
        assert!(!text.contains(secret), "{secret}");
    }
    assert_eq!(
        saved.lists[&LISTS[0].id()],
        json!([{ "name": "hi", "message": "Hello there" }])
    );
}

#[test]
fn a_file_moves_everything_to_a_new_pc() {
    let (saved, _) = Pc::used().save();
    let pc = Pc::fresh();
    let loading = pc.load(&saved);
    assert_eq!(section(&loading, "Turned on"), ["The Alpha", "The Words"]);
    assert_eq!(
        section(&loading, "Settings that change"),
        ["Chat, 2 settings", "The Words, 2 settings"]
    );
    assert_eq!(
        section(&loading, "Lists that are replaced"),
        ["Your own commands, 1 entry", "Keywords, 1 entry"]
    );
    assert_eq!(loading.confirm.len(), 0);
    let written = pc.written(&loading, &[]);
    assert_eq!(written["enabled"], json!(["chat", "words"]));
    assert_eq!(
        written["settings"]["chat"],
        json!({ "Alpha": true, "size": 12.0, "webhookText": "HOOK" })
    );
    assert_eq!(written["settings"]["words"]["mode"], "b");
    assert_eq!(loading.lists.len(), 2);
}

#[test]
fn loading_puts_back_what_changed_since_and_keeps_the_rest() {
    let (saved, _) = Pc::used().save();
    let mut pc = Pc::used();
    pc.plugins = views(&[("Alpha", false), ("Beta", true)], &["chat", "risky"]);
    pc.choices["enabled"] = json!(["chat", "risky"]);
    pc.choices["disabled"] = json!(["words"]);
    pc.choices["settings"]["chat"] =
        json!({ "Alpha": false, "Beta": true, "size": 20.0, "webhookText": "HOOK" });
    pc.choices["settings"]["words"] = json!({ "mode": "a", "apiKey": "0123456789abcdef0123" });
    let loading = pc.load(&saved);
    assert_eq!(section(&loading, "Turned on"), ["The Alpha", "The Words"]);
    assert_eq!(section(&loading, "Turned off"), ["The Beta", "The Risky"]);
    assert_eq!(
        section(&loading, "Settings that change"),
        ["Chat, 1 setting", "The Words, 2 settings"]
    );
    let written = pc.written(&loading, &[]);
    assert_eq!(written["enabled"], json!(["chat", "words"]));
    assert_eq!(written["settings"]["chat"]["size"], 12.0);
    assert_eq!(
        written["settings"]["words"]["apiKey"], "0123456789abcdef0123",
        "a key of this PC is not in the file and stays"
    );
    assert_eq!(
        written["settings"]["added-by-anna"]["note"],
        "dinner at eight"
    );
    assert_eq!(written["debug_shell"], true);
}

#[test]
fn a_risky_feature_waits_for_a_yes() {
    let mut saved = Pc::fresh().save().0;
    saved.features.insert("Risky".to_owned(), true);
    let pc = Pc::fresh();
    let loading = pc.load(&saved);
    assert_eq!(section(&loading, "Needs your confirmation"), ["The Risky"]);
    assert_eq!(
        pc.written(&loading, &["Risky"])["enabled"],
        json!(["risky"])
    );
    assert_eq!(pc.written(&loading, &[])["enabled"], json!([]));
}

#[test]
fn a_file_says_when_it_has_every_song_looked_up() {
    for key in ["sungLine", "lineAbove"] {
        let playing = |on: bool, sung: bool| {
            let mut pc = Pc::fresh();
            pc.plugins.push(PluginView {
                name: "music".to_owned(),
                on: true,
                bundled: true,
                switches: BTreeMap::from([("Lyrics".to_owned(), on)]),
                ..PluginView::default()
            });
            pc.choices = json!({
                "enabled": ["music"],
                "settings": { "music": { "Lyrics": on, key: sung } }
            });
            pc
        };
        let told = |here: Pc, file: Pc| {
            !section(&here.load(&file.save().0), "Others can notice this").is_empty()
        };
        assert!(told(playing(true, false), playing(true, true)));
        assert!(told(playing(false, true), playing(true, true)));
        assert!(!told(playing(true, true), playing(true, true)));
        assert!(!told(playing(true, false), playing(false, true)));
    }
}

const PERSON: &str = "343383572805058560";

fn with_places() -> Pc {
    let mut pc = Pc::used();
    pc.choices["settings"]["words"]["server"] = json!(format!("{PERSON}, 1045678901234567890"));
    pc.lists.insert(
        LISTS[1].id(),
        json!([
            placed("here", &json!([PERSON]), &json!([])),
            keyword("plume"),
            placed("there", &json!([]), &json!([1_045_678_901_234_567_890_u64]))
        ]),
    );
    pc
}

#[test]
fn lists_of_people_and_chats_stay_out() {
    let (saved, left_out) = with_places().save();
    assert_eq!(left_out, LeftOut { keys: 0, places: 3 });
    let text = String::from_utf8(saved.json()).unwrap();
    assert!(!text.contains(PERSON) && !text.contains("1045678901234567890"));
    assert!(!saved.settings["words"].contains_key("server"));
    assert_eq!(saved.lists[&LISTS[1].id()].as_array().unwrap().len(), 1);
    let mut pc = Pc::used();
    pc.choices["settings"]["words"]["server"] = json!("20251225 and 0.123456789012345678");
    assert_eq!(pc.save().1, LeftOut::default(), "other numbers are no IDs");
}

#[test]
fn what_stayed_out_of_a_file_stays_on_the_pc() {
    let pc = with_places();
    let own = pc.load(&pc.save().0);
    assert!(own.is_empty(), "{own:?}");
    let mut other = Pc::used().save().0;
    other.lists.insert(LISTS[1].id(), json!([keyword("new")]));
    let loading = pc.load(&other);
    assert_eq!(
        section(&loading, "Lists that are replaced"),
        ["Keywords, 3 entries"]
    );
    let words: Vec<_> = loading.lists[&LISTS[1].id()]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["text"].as_str().unwrap())
        .collect();
    assert_eq!(words, ["new", "here", "there"]);
    assert!(
        !loading.reset.contains_key("words"),
        "the list of people was not touched"
    );
}

#[test]
fn only_our_files_are_read() {
    assert_eq!(Saved::parse(b"{}"), Err(FileError::NotOurs));
    assert_eq!(Saved::parse(b"not json"), Err(FileError::NotOurs));
    assert_eq!(
        Saved::parse(br#"{"plugins":{"Alpha":{"enabled":true}}}"#),
        Err(FileError::NotOurs),
        "a file from Vencord goes through the import"
    );
    assert_eq!(
        Saved::parse(br#"{"plumecord_settings":1,"features":"all"}"#),
        Err(FileError::NotOurs)
    );
    assert_eq!(
        Saved::parse(br#"{"plumecord_settings":2}"#),
        Err(FileError::Newer)
    );
    assert_eq!(
        Saved::parse(&vec![b' '; MAX_FILE + 1]),
        Err(FileError::TooLarge)
    );
    assert!(Saved::parse(b"\xEF\xBB\xBF{\"plumecord_settings\":1}").is_ok());
}

#[test]
fn keywords_the_feature_can_not_read_never_replace_the_ones_here() {
    let pc = Pc::used();
    for (key, broken) in [
        ("text", json!(5)),
        ("ignore_bots", Value::Null),
        ("whole_words", json!("yes")),
        ("only", json!("a server")),
        ("not", json!(["a server"])),
    ] {
        let (mut saved, _) = pc.save();
        let mut entry = keyword("other");
        entry[key] = broken;
        saved
            .lists
            .insert(LISTS[1].id(), json!([keyword("new"), entry]));
        let loading = pc.load(&saved);
        assert!(loading.lists.is_empty(), "{key}");
        assert_eq!(section(&loading, "Left as they are"), ["Keywords"], "{key}");
    }
}

#[test]
fn a_folder_of_this_pc_stays_out_and_an_old_file_with_one_still_loads() {
    let mut pc = Pc::used();
    pc.choices["settings"]["words"] = json!({ "server": "C:\\Users\\Anna\\words" });
    let (mut saved, left_out) = pc.save();
    assert_eq!(left_out, LeftOut { keys: 0, places: 1 });
    let file = String::from_utf8(saved.clone().open().json()).unwrap();
    assert!(!file.contains("Anna"));
    saved
        .settings
        .entry("words".to_owned())
        .or_default()
        .insert("server".to_owned(), json!("D:\\words"));
    let written = pc.written(&pc.load(&saved), &[]);
    assert_eq!(written["settings"]["words"]["server"], "D:\\words");
}

#[test]
fn a_rule_with_an_id_costs_no_other_config_its_rules() {
    let with_id = "https://words.example/ 123456789012345678";
    let mut pc = Pc::used();
    let theirs = pc.save().0;
    pc.choices["settings"]["words"]["server"] = json!(with_id);
    let mine = pc.save().0;
    let round = |pc: &mut Pc, to: &Saved, name: &str| {
        let loading = pc.load(to);
        pc.choices = pc.written(&loading, &[]);
        assert_eq!(pc.choices["settings"]["words"]["server"], with_id, "{name}");
        pc.save()
            .0
            .over(to.clone(), pc.choices.to_string().as_bytes())
    };
    let theirs_after = round(&mut pc, &theirs, "there");
    assert_eq!(theirs_after.settings, theirs.settings);
    let mine_after = round(&mut pc, &mine, "and back");
    assert_eq!(mine_after.settings, mine.settings);
}
