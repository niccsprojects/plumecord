use std::collections::{BTreeMap, BTreeSet};

use plumecord_import::{
    Chosen, FileError, LISTS, LeftOut, Loading, MAX_FILE, Saved, SettingKind, Specs, Target,
    Themes, load, loaded, log_may_shrink, save,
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

    fn all_off(self) -> Self {
        Self {
            plugins: views(&[], &[]),
            ran: false,
            ..self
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
fn a_file_holds_features_settings_and_lists_and_nothing_else() {
    let (saved, left_out) = Pc::used().save();
    assert_eq!(left_out, LeftOut::default());
    assert_eq!(
        saved.features,
        BTreeMap::from([
            ("Alpha".to_owned(), true),
            ("Beta".to_owned(), false),
            ("Risky".to_owned(), false),
            ("Words".to_owned(), true),
        ])
    );
    assert_eq!(saved.settings["chat"].len(), 2);
    assert_eq!(saved.settings["words"]["mode"], "b");
    assert_eq!(saved.lists.len(), 2);
    let text = String::from_utf8(saved.json()).unwrap();
    for private in ["anna", "dinner", "debug_shell"] {
        assert!(!text.contains(private), "{private}");
    }
    assert_eq!(Saved::parse(text.as_bytes()), Ok(saved));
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
fn loading_your_own_file_changes_nothing() {
    let pc = Pc::used();
    let (saved, _) = pc.save();
    let loading = pc.load(&saved);
    assert!(loading.is_empty(), "{loading:?}");
    assert_eq!(loading.report.len(), 0);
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
fn a_setting_the_file_leaves_at_its_default_goes_back_to_it() {
    let (saved, _) = Pc::fresh().save();
    let pc = Pc::used();
    let loading = pc.load(&saved);
    assert_eq!(section(&loading, "Turned off"), ["The Alpha", "The Words"]);
    let written = pc.written(&loading, &[]);
    assert_eq!(
        written["settings"]["chat"],
        json!({ "Alpha": false, "Beta": false })
    );
    assert_eq!(written["settings"]["words"], json!({}));
    assert!(
        loading.lists.is_empty(),
        "a file without lists takes none away"
    );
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
fn what_this_version_does_not_know_is_named_and_left() {
    let mut saved = Pc::fresh().save().0;
    saved.features.insert("FromTheFuture".to_owned(), true);
    saved.features.insert("OffInTheFuture".to_owned(), false);
    saved.features.remove("Beta");
    let words = saved.settings.get_mut("words").unwrap();
    words.insert("mode".to_owned(), json!("z"));
    words.insert("gone".to_owned(), json!(1));
    saved
        .lists
        .insert(LISTS[1].id(), json!([{ "word": "no text in it" }]));
    let mut pc = Pc::fresh();
    pc.plugins = views(&[("Beta", true)], &["chat"]);
    let loading = pc.load(&saved);
    assert_eq!(
        section(&loading, "Not in this version of Plumecord"),
        ["FromTheFuture", "The Words, 2 settings"]
    );
    assert_eq!(section(&loading, "Left as they are"), ["Keywords"]);
    assert!(loading.leaves_some());
    assert!(loading.is_empty(), "a feature the file does not name stays");
    assert_eq!(loading.settings, BTreeMap::<_, BTreeMap<_, Chosen>>::new());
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
fn a_file_with_more_than_plumecord_ever_saves_is_refused() {
    let features: BTreeMap<String, bool> = (0..20_000).map(|id| (format!("F{id}"), true)).collect();
    let entries = vec![keyword("a"); 20_000];
    for file in [
        json!({ "plumecord_settings": 1, "features": features }),
        json!({ "plumecord_settings": 1, "lists": { LISTS[1].id(): entries } }),
    ] {
        assert_eq!(
            Saved::parse(file.to_string().as_bytes()),
            Err(FileError::TooLarge)
        );
    }
}

#[test]
fn texts_from_a_file_are_shown_before_they_count() {
    let (mut saved, _) = Pc::used().save();
    let chat = saved.settings.get_mut("chat").unwrap();
    chat.insert(
        "webhookText".to_owned(),
        json!(r#"[{"name":"","find":"steam","replace":"st\u202eeam.example"}]"#),
    );
    let search = saved.settings.get_mut("words").unwrap();
    search.insert("server".to_owned(), json!("https://other.example/?q=%s"));
    saved.lists.insert(
        LISTS[0].id(),
        json!([{ "name": "hi", "message": "look\nhere ".repeat(60) }]),
    );
    let loading = Pc::used().load(&saved);
    let texts = section(&loading, "Texts and addresses in this file");
    assert_eq!(texts.len(), 3, "{texts:?}");
    assert!(
        texts
            .iter()
            .any(|line| line.ends_with(": steam, steam.example"))
    );
    assert!(
        texts
            .iter()
            .any(|line| line.ends_with(": https://other.example/?q=%s"))
    );
    let command = texts
        .iter()
        .find(|line| line.contains("look here"))
        .unwrap();
    assert!(command.ends_with('\u{2026}') && command.chars().count() < 240);

    let same = Pc::used().load(&Pc::used().save().0);
    assert_eq!(section(&same, "Texts and addresses in this file").len(), 0);
}

#[test]
fn a_new_pc_with_everything_off_takes_the_settings_too() {
    let (saved, _) = Pc::used().save();
    let pc = Pc::fresh().all_off();
    let loading = pc.load(&saved);
    assert!(
        section(&loading, "Not in this version of Plumecord").is_empty(),
        "{loading:?}"
    );
    let written = pc.written(&loading, &[]);
    assert_eq!(written["settings"]["chat"]["size"], 12.0);
    assert_eq!(written["settings"]["words"]["mode"], "b");
    assert_eq!(
        section(&loading, "Texts and addresses in this file").len(),
        5,
        "each text is shown, also where its kind is not known, {loading:?}"
    );
}

#[test]
fn a_feature_that_is_off_keeps_its_settings_in_the_file() {
    let mut pc = Pc::used().all_off();
    pc.choices["settings"]["words"]["apiKey"] = json!("0123456789abcdef0123");
    let (saved, left_out) = pc.save();
    assert_eq!(left_out, LeftOut { keys: 1, places: 0 });
    assert_eq!(saved.settings["words"]["mode"], "b");
    assert_eq!(saved.settings["chat"].len(), 2, "switches are features");
    let loading = Pc::used().load(&saved);
    assert!(loading.reset.is_empty(), "{loading:?}");
    let same = pc.load(&saved);
    assert!(same.is_empty(), "{same:?}");
}

#[test]
fn no_id_and_no_login_hides_in_rules() {
    let mut pc = Pc::used();
    for rules in [
        format!(r#"{{"stringRules":[{{"find":"a","replace":"b","onlyIn":"{PERSON}"}}]}}"#),
        format!(r#"{{"stringRules":[{{"onlyIn":"{PERSON}, 1045678901234567890"}}]}}"#),
    ] {
        pc.choices["settings"]["words"]["server"] = json!(rules);
        assert_eq!(pc.save().1, LeftOut { keys: 0, places: 1 }, "{rules}");
    }
    pc.choices["settings"]["words"]["server"] =
        json!(r#"[{"find":"https://a.example","replace":"https://me:secret@words.example/"}]"#);
    assert_eq!(pc.save().1, LeftOut { keys: 1, places: 0 });
    pc.choices["settings"]["words"]["server"] =
        json!(r#"[{"find":":wave:","replace":"<:wave:1045678901234567890>"}]"#);
    assert_eq!(pc.save().1, LeftOut::default(), "an emoji is nobody");
}

#[test]
fn what_go_back_cannot_bring_back_is_said() {
    let with = |settings: Value| json!({ "settings": { "message-logger": settings } }).to_string();
    let differs =
        |now: Value, then: Value| log_may_shrink(with(now).as_bytes(), with(then).as_bytes());
    assert!(differs(json!({}), json!({ "keepAcrossRestarts": false })));
    assert!(differs(
        json!({ "daysToKeep": 0 }),
        json!({ "daysToKeep": 7 })
    ));
    assert!(!differs(
        json!({ "logsPerPage": 50 }),
        json!({ "logsPerPage": 20 })
    ));
    assert!(!log_may_shrink(b"", b"{}"));
}

#[test]
fn a_file_says_when_it_can_shrink_the_log() {
    let index = json!({
        "schema": 1,
        "modules": [{
            "id": "message-logger",
            "name": "Message Logger",
            "summary": "Keeps messages",
            "tier": "P1",
            "version": "0.1.0",
            "authors": [],
            "toggle": [toggle("MessageLogger", &json!({}))]
        }]
    });
    let index = Index::from_json(&serde_json::to_vec(&index).unwrap()).unwrap();
    let plugins = [PluginView {
        name: "message-logger".to_owned(),
        bundled: true,
        ..PluginView::default()
    }];
    let mut saved = Saved::default();
    saved.settings.insert(
        "message-logger".to_owned(),
        BTreeMap::from([("daysToKeep".to_owned(), json!(7))]),
    );
    let warned = |here: Value| {
        let target = Target {
            index: &index,
            plugins: &plugins,
            specs: None,
        };
        let here = json!({ "settings": here }).to_string();
        let loading = load(
            &saved,
            &target,
            here.as_bytes(),
            &BTreeMap::new(),
            Vec::new(),
        );
        section(&loading, "Can't be undone").len()
    };
    assert_eq!(warned(json!({ "message-logger": { "daysToKeep": 0 } })), 1);
    assert_eq!(warned(json!({ "message-logger": { "daysToKeep": 7 } })), 0);
    assert_eq!(warned(json!({})), 0, "a new PC has no log to lose");
}
