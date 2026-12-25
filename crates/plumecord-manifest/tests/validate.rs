use std::collections::BTreeSet;

use plumecord_manifest::{
    Backend, EXCLUDED, Grant, ManifestError, Risk, Rule, Source, Status, Tier, Upstream,
    is_plain_key, is_secret_key, parse, required_risks,
};

fn manifest(id: &str, grants: &str, toggles: &str) -> String {
    format!(
        "id = \"{id}\"\nname = \"Privacy Shield\"\nsummary = \"Keeps Discord from watching you\"\n\
         tier = \"P0\"\nversion = \"0.1.0\"\nauthors = [\"Plumecord contributors\"]\n\
         grants = [{grants}]\n{toggles}"
    )
}

const DESCRIPTION: &str = "Keeps Discord from tracking you";
const SHOWS: &str = "Nothing on screen, from the moment it is on.";

fn toggle(id: &str, body: &str) -> String {
    format!(
        "\n[[toggle]]\nid = \"{id}\"\ntitle = \"Title\"\ndescription = \"{DESCRIPTION}\"\n\
         shows = \"{SHOWS}\"\nstatus = \"shipped\"\n{body}\n"
    )
}

fn cosmetic(id: &str) -> String {
    toggle(id, "risk = [\"cosmetic\"]\ndefault = false")
}

fn plugin(id: &str, name: &str, grants: &str, risk: &str) -> String {
    toggle(
        id,
        &format!(
            "risk = [{risk}]\ndefault = false\n\
             backend = {{ sunbird-plugin = {{ name = \"{name}\", grants = [{grants}] }} }}"
        ),
    )
}

fn single(body: &str) -> Result<plumecord_manifest::Module, ManifestError> {
    parse(&manifest("privacy-shield", "", &toggle("Thing", body)))
}

#[test]
fn parses_a_complete_manifest() {
    let text = manifest(
        "privacy-shield",
        "\"gateway\"",
        &format!(
            "{}{}",
            toggle(
                "NoRPC",
                "risk = [\"reads-data\"]\ndefault = true\n\
                 upstream = { source = \"vencord\", plugin = \"NoRPC\", authors = [\"Cynthia\"] }",
            ),
            plugin(
                "NoTrack",
                "no-telemetry",
                "\"discord_write\"",
                "\"sends-requests\""
            ),
        ),
    );
    let module = parse(&text).unwrap();
    assert_eq!(module.id.as_str(), "privacy-shield");
    assert_eq!(module.name, "Privacy Shield");
    assert_eq!(module.summary, "Keeps Discord from watching you");
    assert_eq!(module.tier, Tier::P0);
    assert_eq!(module.version, semver::Version::new(0, 1, 0));
    assert_eq!(module.authors, ["Plumecord contributors"]);
    assert_eq!(module.grants, BTreeSet::from([Grant::Gateway]));
    assert_eq!(module.toggles.len(), 2);

    let no_rpc = &module.toggles[0];
    assert_eq!(no_rpc.id.as_str(), "NoRPC");
    assert_eq!(no_rpc.title, "Title");
    assert_eq!(no_rpc.description, DESCRIPTION);
    assert_eq!(no_rpc.shows, SHOWS);
    assert!(!module.intercept_only);
    assert_eq!(no_rpc.risk, BTreeSet::from([Risk::ReadsData]));
    assert!(no_rpc.default);
    assert!(!no_rpc.paid_unlock);
    assert_eq!(no_rpc.status, Status::Shipped);
    assert_eq!(
        no_rpc.upstream,
        Some(Upstream {
            source: Source::Vencord,
            plugin: "NoRPC".into(),
            authors: vec!["Cynthia".into()],
        })
    );
    assert_eq!(no_rpc.backend, Backend::Module);

    let no_track = &module.toggles[1];
    assert_eq!(no_track.id.as_str(), "NoTrack");
    assert_eq!(no_track.risk, BTreeSet::from([Risk::SendsRequests]));
    assert_eq!(no_track.upstream, None);
    assert_eq!(
        no_track.backend,
        Backend::SunbirdPlugin {
            name: "no-telemetry".into(),
            grants: BTreeSet::from([Grant::DiscordWrite]),
        }
    );
}

#[test]
fn rejects_unknown_field() {
    let top = format!("colour = \"red\"\n{}", manifest("a", "", &cosmetic("A")));
    assert!(matches!(parse(&top), Err(ManifestError::Parse(_))));
    let inner = manifest(
        "a",
        "",
        &toggle("A", "risk = [\"cosmetic\"]\ndefault = false\nx = 1"),
    );
    assert!(matches!(parse(&inner), Err(ManifestError::Parse(_))));
}

#[test]
fn rejects_bad_ids() {
    let long = "a".repeat(49);
    for id in ["Privacy Shield", "a--b", "", "-a", "a-", long.as_str()] {
        assert_eq!(
            parse(&manifest(id, "", &cosmetic("A"))),
            Err(ManifestError::BadId(id.into())),
            "{id:?}"
        );
    }
    assert!(parse(&manifest(&"a".repeat(48), "", &cosmetic("A"))).is_ok());
    let long = "A".repeat(65);
    for id in [
        "no track",
        "",
        "No-Track",
        "3D",
        "Self",
        "type",
        "fn",
        long.as_str(),
    ] {
        assert_eq!(
            parse(&manifest("a", "", &cosmetic(id))),
            Err(ManifestError::BadId(id.into())),
            "{id:?}"
        );
    }
    assert!(parse(&manifest("a", "", &cosmetic(&"A".repeat(64)))).is_ok());
    assert!(parse(&manifest("a", "", &cosmetic("D3"))).is_ok());
    for name in ["No-Telemetry", "no_telemetry", "", "no telemetry"] {
        assert_eq!(
            parse(&manifest(
                "a",
                "",
                &plugin("Fine", name, "", "\"cosmetic\"")
            )),
            Err(ManifestError::BadId(name.into())),
            "{name:?}"
        );
    }
}

#[test]
fn rejects_duplicate_toggle_ids() {
    let text = manifest("a", "", &format!("{}{}", cosmetic("A"), cosmetic("A")));
    assert_eq!(
        parse(&text),
        Err(ManifestError::DuplicateToggle("A".into()))
    );
}

#[test]
fn rejects_cosmetic_mixed_with_other_labels() {
    assert_eq!(
        single("risk = [\"cosmetic\", \"reads-data\"]\ndefault = false"),
        Err(ManifestError::CosmeticMixed("Thing".into()))
    );
}

#[test]
fn paid_unlock_must_be_off_and_account_risk() {
    assert_eq!(
        single("risk = [\"account-risk\"]\ndefault = true\npaid-unlock = true"),
        Err(ManifestError::PaidUnlock("Thing".into()))
    );
    assert_eq!(
        single("risk = [\"cosmetic\"]\ndefault = false\npaid-unlock = true"),
        Err(ManifestError::PaidUnlock("Thing".into()))
    );
    let paid = single("risk = [\"account-risk\"]\ndefault = false\npaid-unlock = true").unwrap();
    assert!(paid.toggles[0].paid_unlock);
}

#[test]
fn account_risk_must_default_off() {
    assert_eq!(
        single("risk = [\"account-risk\"]\ndefault = true"),
        Err(ManifestError::AccountRiskOn("Thing".into()))
    );
}

#[test]
fn asking_toggle_must_default_off_and_say_why() {
    let asking = |risk: &str, default: bool, text: &str| {
        single(&format!(
            "risk = [\"{risk}\"]\ndefault = {default}\nconfirm = \"{text}\""
        ))
    };
    let why = "Discord no longer asks you. Turn it on anyway?";
    let refused = |problem| {
        Err(ManifestError::Confirm {
            toggle: "Thing".into(),
            problem,
        })
    };
    assert_eq!(asking("cosmetic", true, why), refused("must default off"));
    assert_eq!(
        asking("account-risk", false, why),
        refused("must not carry account-risk, which asks with its own warning")
    );
    for text in [
        "",
        "Sure?",
        "Two lines of text\\nare one too many",
        &"x".repeat(201),
    ] {
        assert_eq!(
            asking("cosmetic", false, text),
            refused("needs one line of 20 to 200 characters saying what is lost"),
            "{text}"
        );
    }
    let module = asking("cosmetic", false, why).unwrap();
    assert_eq!(module.toggles[0].confirm.as_deref(), Some(why));
}

#[test]
fn risk_must_cover_grants() {
    let below = |grants: &str, risk: &str| {
        parse(&manifest(
            "a",
            "",
            &plugin("Thing", "some-plugin", grants, risk),
        ))
    };
    let missing = |risk: Risk| ManifestError::RiskBelowGrants {
        toggle: "Thing".into(),
        missing: BTreeSet::from([risk]),
    };
    assert_eq!(
        below("\"discord_write\"", "\"reads-data\""),
        Err(missing(Risk::SendsRequests))
    );
    assert_eq!(
        below("\"http\"", "\"reads-data\""),
        Err(missing(Risk::ThirdParty))
    );
    assert_eq!(
        below("\"gateway\"", "\"sends-requests\""),
        Err(missing(Risk::ReadsData))
    );
    assert!(below("\"gateway\", \"http\"", "\"reads-data\", \"third-party\"").is_ok());

    let module_grants = manifest(
        "a",
        "\"http\"",
        &toggle("Thing", "risk = [\"reads-data\"]\ndefault = false"),
    );
    assert_eq!(parse(&module_grants), Err(missing(Risk::ThirdParty)));

    let plugin_ignores_module_grants = manifest(
        "a",
        "\"http\"",
        &plugin("Thing", "some-plugin", "\"discord_read\"", "\"reads-data\""),
    );
    assert!(parse(&plugin_ignores_module_grants).is_ok());

    assert_eq!(
        required_risks(
            &BTreeSet::from([
                Grant::Gateway,
                Grant::Rewrite,
                Grant::DiscordRead,
                Grant::Messages,
            ]),
            false
        ),
        BTreeSet::from([Risk::ReadsData])
    );
    assert_eq!(
        required_risks(
            &BTreeSet::from([Grant::DiscordWrite, Grant::GatewaySend]),
            false
        ),
        BTreeSet::from([Risk::SendsRequests])
    );
    assert_eq!(
        required_risks(&BTreeSet::from([Grant::Http]), false),
        BTreeSet::from([Risk::ThirdParty])
    );
    assert!(required_risks(&BTreeSet::new(), false).is_empty());
}

#[test]
fn native_grant_is_refused() {
    assert_eq!(
        parse(&manifest("a", "\"native\"", &cosmetic("A"))),
        Err(ManifestError::NativeGrant("a".into()))
    );
    assert_eq!(
        parse(&manifest(
            "a",
            "",
            &plugin("Thing", "some-plugin", "\"native\"", "\"cosmetic\"")
        )),
        Err(ManifestError::NativeGrant("Thing".into()))
    );
}

#[test]
fn rejects_excluded_plugins() {
    let upstream = |name: &str| {
        toggle(
            "Fine",
            &format!(
                "risk = [\"cosmetic\"]\ndefault = false\n\
                 upstream = {{ source = \"equicord\", plugin = \"{name}\" }}"
            ),
        )
    };
    let excluded = |text: String, name: &str| {
        assert_eq!(
            parse(&text),
            Err(ManifestError::Excluded(name.into())),
            "{name:?}"
        );
    };
    let pascal = |name: &str| -> String {
        name.split('-')
            .map(|part| part[..1].to_uppercase() + &part[1..])
            .collect()
    };
    for &name in EXCLUDED {
        let spellings = [
            name.to_owned(),
            name.to_uppercase(),
            name.to_lowercase(),
            pascal(name),
        ];
        for spelled in &spellings {
            if spelled.bytes().all(|byte| byte.is_ascii_alphanumeric()) {
                excluded(manifest("a", "", &cosmetic(spelled)), spelled);
            }
            excluded(manifest("a", "", &upstream(spelled)), spelled);
        }
        let slug = name.to_lowercase();
        excluded(
            manifest("a", "", &plugin("Fine", &slug, "", "\"cosmetic\"")),
            &slug,
        );
        if !slug.contains('-') {
            excluded(manifest(&slug, "", &cosmetic("Fine")), &slug);
        }
    }
    for name in ["Fake Nitro", "fake_nitro", "fake-nitro", "Emoji Spam"] {
        excluded(manifest("a", "", &upstream(name)), name);
    }
    for id in [
        "questify",
        "canary",
        "fake-nitro",
        "emoji-spam",
        "always-super",
    ] {
        excluded(manifest(id, "", &cosmetic("Fine")), id);
    }
    assert!(parse(&manifest("a", "", &cosmetic("Canarywood"))).is_ok());
    for name in ["F\u{430}ke Nitro", "", "Fake\tNitro", "Fake/Nitro"] {
        assert_eq!(
            parse(&manifest("a", "", &upstream(name))),
            Err(ManifestError::BadId(name.into())),
            "{name:?}"
        );
    }
    assert!(parse(&manifest("a", "", &upstream("Better Folders_v2.1-x"))).is_ok());
}

#[test]
fn planned_toggles_are_validated_too() {
    let planned = |body: &str| {
        parse(&manifest(
            "a",
            "",
            &toggle("Later", body).replace("\"shipped\"", "\"planned\""),
        ))
    };
    assert_eq!(
        planned("risk = []\ndefault = false"),
        Err(ManifestError::EmptyRisk("Later".into()))
    );
    assert_eq!(
        planned("risk = [\"account-risk\"]\ndefault = true\npaid-unlock = true"),
        Err(ManifestError::PaidUnlock("Later".into()))
    );
    assert_eq!(
        planned("risk = [\"cosmetic\"]\ndefault = false")
            .unwrap()
            .toggles[0]
            .status,
        Status::Planned
    );
}

#[test]
fn shipped_toggle_needs_description_and_shows() {
    let shipped = |description: &str, shows: &str| {
        parse(&manifest(
            "a",
            "",
            &cosmetic("Thing")
                .replace(DESCRIPTION, description)
                .replace(SHOWS, shows),
        ))
    };
    let missing = Err(ManifestError::MissingShows("Thing".into()));
    assert_eq!(shipped(DESCRIPTION, ""), missing);
    assert_eq!(shipped(DESCRIPTION, "In the chat bar"), missing);
    assert_eq!(shipped("Hides ads", SHOWS), missing);
    assert_eq!(shipped("", SHOWS), missing);
    assert_eq!(shipped(DESCRIPTION, "                         "), missing);
    let module = shipped(DESCRIPTION, "In the chat bar, always").unwrap();
    assert_eq!(module.toggles[0].shows, "In the chat bar, always");
    let unlisted = manifest(
        "a",
        "",
        &cosmetic("Thing").replace(&format!("shows = \"{SHOWS}\"\n"), ""),
    );
    assert_eq!(parse(&unlisted), missing);
}

#[test]
fn a_toggle_can_say_it_reaches_no_outside_service() {
    let tagged = "risk = [\"third-party\"]\ndefault = false";
    let module = single(tagged).unwrap();
    assert!(module.toggles[0].third_party());
    let module = single(&format!("{tagged}\noutside-service = false")).unwrap();
    assert!(!module.toggles[0].third_party());
    assert!(module.toggles[0].risk.contains(&Risk::ThirdParty));
    let module = single("risk = [\"cosmetic\"]\ndefault = false").unwrap();
    assert!(!module.toggles[0].third_party());
    assert_eq!(
        single("risk = [\"cosmetic\"]\ndefault = false\noutside-service = false"),
        Err(ManifestError::OutsideService("Thing".into()))
    );
}

#[test]
fn texts_stay_short() {
    let with = |from: &str, to: &str| {
        parse(&manifest("a", "", &cosmetic("Thing")).replace(from, to)).map(drop)
    };
    let wordy = |id: &str, problem| {
        Err(ManifestError::Wordy {
            id: id.to_owned(),
            problem,
        })
    };
    let summary = "Keeps Discord from watching you";
    let long = "needs a summary of one line and at most 45 characters";
    assert_eq!(with(summary, &"ä".repeat(45)), Ok(()));
    assert_eq!(with(summary, &"ä".repeat(46)), wordy("a", long));
    assert_eq!(with(summary, "Two\\nlines"), wordy("a", long));
    let long = "needs a description of one line and at most 70 characters";
    assert_eq!(with(DESCRIPTION, &"ä".repeat(70)), Ok(()));
    assert_eq!(with(DESCRIPTION, &"ä".repeat(71)), wordy("Thing", long));
    assert_eq!(
        with(DESCRIPTION, "Keeps Discord\\nfrom tracking you"),
        wordy("Thing", long)
    );
    assert_eq!(
        with(DESCRIPTION, "Keeps Discord from tracking you."),
        wordy("Thing", "needs a description without a period at its end")
    );
    assert_eq!(with(SHOWS, &"ä".repeat(200)), Ok(()));
    assert_eq!(
        with(SHOWS, &"ä".repeat(201)),
        wordy("Thing", "needs a `shows` text of at most 200 characters")
    );
}

#[test]
fn planned_toggle_may_leave_shows_empty() {
    let planned = manifest(
        "a",
        "",
        &cosmetic("Later")
            .replace("\"shipped\"", "\"planned\"")
            .replace(DESCRIPTION, "")
            .replace(&format!("shows = \"{SHOWS}\"\n"), ""),
    );
    let module = parse(&planned).unwrap();
    assert_eq!(module.toggles[0].shows, "");
    assert_eq!(module.toggles[0].status, Status::Planned);
}

#[test]
fn intercept_only_reads_discord_write_as_reads_data() {
    assert_eq!(
        required_risks(&BTreeSet::from([Grant::DiscordWrite]), true),
        BTreeSet::from([Risk::ReadsData])
    );
    assert_eq!(
        required_risks(&BTreeSet::from([Grant::DiscordWrite, Grant::Http]), true),
        BTreeSet::from([Risk::ReadsData, Risk::ThirdParty])
    );
    assert_eq!(
        required_risks(&BTreeSet::from([Grant::GatewaySend]), true),
        BTreeSet::from([Risk::SendsRequests])
    );
    let reads = toggle("Thing", "risk = [\"reads-data\"]\ndefault = false");
    let intercepting = format!(
        "intercept-only = true\n{}",
        manifest("a", "\"discord_write\"", &reads)
    );
    assert!(parse(&intercepting).unwrap().intercept_only);
    assert_eq!(
        parse(&manifest("a", "\"discord_write\"", &reads)),
        Err(ManifestError::RiskBelowGrants {
            toggle: "Thing".into(),
            missing: BTreeSet::from([Risk::SendsRequests]),
        })
    );
}

#[test]
fn an_intercept_only_toggle_needs_no_sending_label() {
    let own = toggle(
        "Thing",
        "intercept-only = true\nrisk = [\"reads-data\"]\ndefault = false",
    );
    let module = parse(&manifest("a", "\"discord_write\"", &own)).unwrap();
    assert!(module.toggles[0].intercept_only && !module.intercept_only);
    assert!(matches!(
        parse(&manifest("a", "\"gateway_send\"", &own)),
        Err(ManifestError::RiskBelowGrants { .. })
    ));
    let beside = format!(
        "{own}\n{}",
        toggle("Other", "risk = [\"reads-data\"]\ndefault = false")
    );
    assert!(matches!(
        parse(&manifest("a", "\"discord_write\"", &beside)),
        Err(ManifestError::RiskBelowGrants { toggle, .. }) if toggle == "Other"
    ));
}

#[test]
fn intercept_only_does_not_soften_sunbird_plugins() {
    let text = format!(
        "intercept-only = true\n{}",
        manifest(
            "a",
            "",
            &plugin(
                "Thing",
                "some-plugin",
                "\"discord_write\"",
                "\"reads-data\""
            ),
        )
    );
    assert_eq!(
        parse(&text),
        Err(ManifestError::RiskBelowGrants {
            toggle: "Thing".into(),
            missing: BTreeSet::from([Risk::SendsRequests]),
        })
    );
}

fn importing(vencord: &str, tables: &str) -> Result<plumecord_manifest::Module, ManifestError> {
    single(&format!(
        "risk = [\"cosmetic\"]\ndefault = false\n{vencord}\n{tables}"
    ))
}

fn rule_error(
    key: &str,
    problem: &'static str,
) -> Result<plumecord_manifest::Module, ManifestError> {
    Err(ManifestError::ImportRule {
        toggle: "Thing".into(),
        key: key.into(),
        problem,
    })
}

#[test]
fn import_rules_parse() {
    let module = importing(
        "",
        "[toggle.import.Thing]\nlatency = { to = \"threshold\" }\n\
         method = { to = \"method\", values = { \"0\" = \"random\" } }\n\
         detectDiscordKotlin = { skip = \"Phoenix has no Kotlin client to detect\" }",
    )
    .unwrap();
    let rules = &module.toggles[0].import["Thing"];
    assert_eq!(
        rules["latency"],
        Rule {
            to: Some("threshold".into()),
            ..Rule::default()
        }
    );
    assert_eq!(rules["method"].values["0"], "random");
    assert!(rules["detectDiscordKotlin"].skip.is_some());
    assert!(matches!(
        importing("", "[toggle.import.Thing]\nx = { to = \"y\", flip = true }"),
        Err(ManifestError::Parse(_))
    ));
}

#[test]
fn rule_needs_to_or_skip() {
    let both = "[toggle.import.Thing]\nx = { to = \"y\", skip = \"a reason that is long\" }";
    let neither = "[toggle.import.Thing]\nx = {}";
    for tables in [both, neither] {
        assert_eq!(
            importing("", tables),
            rule_error("x", "needs exactly one of to and skip")
        );
    }
}

#[test]
fn skip_needs_a_reason() {
    assert_eq!(
        importing("", "[toggle.import.Thing]\nx = { skip = \"  no  \" }"),
        rule_error("x", "skip needs a reason")
    );
}

#[test]
fn values_that_turn_a_setting_off_need_a_reason_for_the_rest() {
    let off = "off = { \"1\" = \"titles\" }";
    let rule = |rest: &str| {
        importing(
            "",
            &format!("[toggle.import.Thing]\nx = {{ {rest}, {off} }}"),
        )
    };
    assert_eq!(
        rule("to = \"y\""),
        rule_error("x", "off belongs to a skip, for the values it leaves")
    );
    assert!(rule("skip = \"Phoenix always replaces both\"").is_ok());
}

#[test]
fn one_converter_per_rule() {
    let tables = [
        "x = { to = \"y\", invert = true, split = \",\" }",
        "x = { to = \"y\", invert = true, values = { \"0\" = \"a\" } }",
        "x = { to = \"y\", lines = true, split = \",\" }",
        "x = { skip = \"Phoenix does this natively\", lines = true }",
    ];
    for table in tables {
        assert_eq!(
            importing("", &format!("[toggle.import.Thing]\n{table}")),
            rule_error("x", "one converter per rule")
        );
    }
    assert!(
        importing(
            "",
            "[toggle.import.Thing]\nx = { to = \"y\", invert = true, values = {} }"
        )
        .is_ok()
    );
}

#[test]
fn an_older_key_fills_a_setting() {
    for table in [
        "x = { skip = \"Phoenix does this natively\", older = true }",
        "x = { to = \"y\", bundle = true, older = true }",
    ] {
        assert_eq!(
            importing("", &format!("[toggle.import.Thing]\n{table}")),
            rule_error("x", "older needs a setting of its own to fill")
        );
    }
    assert!(
        importing(
            "",
            "[toggle.import.Thing]\nx = { to = \"y\", invert = true, older = true }"
        )
        .is_ok()
    );
}

#[test]
fn import_table_must_name_a_vencord_name() {
    assert_eq!(
        importing(
            "vencord = [\"ClearURLs\"]",
            "[toggle.import.Thing]\nx = { to = \"y\" }"
        ),
        rule_error(
            "Thing",
            "import names a plugin the toggle does not take over"
        )
    );
    assert!(
        importing(
            "vencord = [\"ClearURLs\"]",
            "[toggle.import.ClearURLs]\nx = { to = \"y\" }"
        )
        .is_ok()
    );
}

#[test]
fn secret_keys_cannot_be_imported() {
    for key in ["deeplApiKey", "authToken", "webhook_url"] {
        assert_eq!(
            importing(
                "",
                &format!("[toggle.import.Thing]\n{key} = {{ to = \"y\" }}")
            ),
            Err(ManifestError::SecretImport {
                toggle: "Thing".into(),
                key: key.into(),
            })
        );
    }
    assert!(is_plain_key("MoreUserTags", "tagSettings.WEBHOOK.text"));
    for key in ["webhookUrl", "tagSettings.WEBHOOK.url", "tagSettings.token"] {
        assert!(!is_plain_key("MoreUserTags", key), "{key}");
    }
    assert!(!is_plain_key("Thing", "tagSettings.WEBHOOK.text"));
    assert!(is_secret_key("API-Key"));
    assert!(is_secret_key("session_id"));
    assert!(is_secret_key("kagiSession"));
    assert!(!is_secret_key("showAuthor"));
    assert!(!is_secret_key("backgroundCheck"));
}

#[test]
fn excluded_name_cannot_be_claimed() {
    assert_eq!(
        importing("vencord = [\"FakeNitro\"]", ""),
        Err(ManifestError::Excluded("FakeNitro".into()))
    );
}

#[test]
fn planned_toggles_follow_the_import_rules() {
    let text = manifest(
        "a",
        "",
        &toggle(
            "Thing",
            "risk = [\"cosmetic\"]\ndefault = false\nstatus = \"planned\"\n\
             [toggle.import.Thing]\nx = {}",
        )
        .replace("status = \"shipped\"\n", ""),
    );
    assert_eq!(
        parse(&text),
        rule_error("x", "needs exactly one of to and skip")
    );
}

#[test]
fn an_idea_of_ones_own_comes_from_plumecord() {
    let module = single(
        "risk = [\"cosmetic\"]\ndefault = false\n\
         upstream = { source = \"plumecord\", plugin = \"WordCount\", authors = [\"ada\"] }",
    )
    .unwrap();
    assert_eq!(
        module.toggles[0].upstream,
        Some(Upstream {
            source: Source::Plumecord,
            plugin: "WordCount".into(),
            authors: vec!["ada".into()],
        })
    );
}

const WHERE: &str = "Open an image, then press Zoom In in the media viewer.";

fn native(body: &str) -> Result<plumecord_manifest::Module, ManifestError> {
    parse(&manifest(
        "media-viewer",
        "\"http\"",
        &format!(
            "\n[[toggle]]\nid = \"ImageZoom\"\ntitle = \"Image zoom\"\ndescription = \"\"\n\
             status = \"native\"\n{body}\n"
        ),
    ))
}

fn native_error(problem: &'static str) -> ManifestError {
    ManifestError::NativeToggle {
        toggle: "ImageZoom".into(),
        problem,
    }
}

#[test]
fn native_toggle_needs_where() {
    let plain = format!("shows = \"{WHERE}\"\nrisk = [\"cosmetic\"]\ndefault = false");
    let module = native(&plain).unwrap();
    assert_eq!(module.toggles[0].status, Status::Native);
    assert_eq!(module.toggles[0].grants, None);

    assert_eq!(
        native("risk = [\"cosmetic\"]\ndefault = false"),
        Err(native_error(
            "needs a `shows` line of at least 20 characters saying where Discord has it"
        ))
    );
    assert_eq!(
        native("shows = \"In the viewer.\"\nrisk = [\"cosmetic\"]\ndefault = false"),
        Err(native_error(
            "needs a `shows` line of at least 20 characters saying where Discord has it"
        ))
    );
    assert_eq!(
        native(&plain.replace("false", "true")),
        Err(native_error("must default off, it has no switch"))
    );
    assert_eq!(
        native(&plain.replace("cosmetic", "reads-data")),
        Err(native_error(
            "must be labeled cosmetic, Plumecord does nothing for it"
        ))
    );
}

#[test]
fn native_toggle_cannot_hold_a_backend_or_import() {
    let plain = format!("shows = \"{WHERE}\"\nrisk = [\"cosmetic\"]\ndefault = false");
    assert_eq!(
        native(&format!(
            "{plain}\nbackend = {{ sunbird-plugin = {{ name = \"image-zoom\", grants = [] }} }}"
        )),
        Err(native_error("must not name a backend"))
    );
    assert_eq!(
        native(&format!("{plain}\ngrants = []")),
        Err(native_error("must not declare grants"))
    );
    assert_eq!(
        native(&format!(
            "{plain}\n[toggle.import.ImageZoom]\nsize = {{ to = \"size\" }}"
        )),
        Err(native_error(
            "must not hold import rules, it has no settings"
        ))
    );
    assert!(native(&format!("{plain}\nvencord = [\"ImageZoom\", \"Zoomify\"]")).is_ok());
}

fn granted(module: &str, body: &str) -> Result<plumecord_manifest::Module, ManifestError> {
    parse(&manifest("a", module, &toggle("Thing", body)))
}

#[test]
fn toggle_grants_must_be_in_the_module() {
    assert_eq!(
        granted(
            "\"http\"",
            "risk = [\"reads-data\", \"third-party\"]\ndefault = false\n\
             grants = [\"gateway\", \"http\", \"messages\"]",
        ),
        Err(ManifestError::GrantsOutsideModule {
            toggle: "Thing".into(),
            extra: BTreeSet::from([Grant::Gateway, Grant::Messages]),
        })
    );
    assert_eq!(
        parse(&manifest(
            "a",
            "\"http\"",
            &toggle(
                "Thing",
                "risk = [\"third-party\"]\ndefault = false\ngrants = [\"http\"]\n\
                 backend = { sunbird-plugin = { name = \"some-plugin\", grants = [\"http\"] } }",
            ),
        )),
        Err(ManifestError::ToggleGrants {
            toggle: "Thing".into()
        })
    );
    let module = granted(
        "\"gateway\", \"http\"",
        "risk = [\"third-party\"]\ndefault = false\ngrants = [\"http\"]",
    )
    .unwrap();
    assert_eq!(
        module.toggles[0].grants,
        Some(BTreeSet::from([Grant::Http]))
    );
}

#[test]
fn component_grants_follow_the_shipped_toggles() {
    let shipped = granted(
        "\"gateway\", \"http\"",
        "risk = [\"third-party\"]\ndefault = false\ngrants = [\"http\"]",
    )
    .unwrap();
    assert_eq!(shipped.component_grants(), BTreeSet::from([Grant::Http]));
    let unscoped = granted(
        "\"gateway\", \"http\"",
        "risk = [\"reads-data\", \"third-party\"]\ndefault = false",
    )
    .unwrap();
    assert_eq!(
        unscoped.component_grants(),
        BTreeSet::from([Grant::Gateway, Grant::Http])
    );
}

#[test]
fn toggle_grants_decide_its_risk() {
    assert!(
        granted(
            "\"http\"",
            "risk = [\"cosmetic\"]\ndefault = false\ngrants = []"
        )
        .is_ok()
    );
    assert_eq!(
        granted(
            "\"gateway\", \"http\"",
            "risk = [\"third-party\"]\ndefault = false\ngrants = [\"gateway\"]",
        ),
        Err(ManifestError::RiskBelowGrants {
            toggle: "Thing".into(),
            missing: BTreeSet::from([Risk::ReadsData]),
        })
    );
    let intercepting = manifest(
        "a",
        "\"discord_write\", \"http\"",
        &toggle(
            "Thing",
            "risk = [\"reads-data\"]\ndefault = false\ngrants = [\"discord_write\"]",
        ),
    )
    .replacen("grants = [", "intercept-only = true\ngrants = [", 1);
    assert!(parse(&intercepting).is_ok());
}

#[test]
fn a_setting_belongs_to_a_shipped_toggle() {
    let named = |id: &str, status: &str, setting: &str| {
        cosmetic(id).replace("\"shipped\"", &format!("\"{status}\""))
            + &format!("settings = [\"{setting}\"]\n")
    };
    let first = named("First", "shipped", "mine");
    let second = cosmetic("Second");
    let later = named("Later", "planned", "early");
    let unclaimed = |toggles: &str| {
        parse(&manifest("privacy-shield", "", toggles))
            .unwrap()
            .unclaimed(["First", "Later", "mine", "early", "nobodys"])
    };

    assert_eq!(
        unclaimed(&format!("{first}{second}{later}")),
        ["early", "nobodys"]
    );
    assert_eq!(unclaimed(&format!("{first}{later}")), [] as [&str; 0]);
}

#[test]
fn an_import_rule_may_name_a_shipped_toggle_of_its_module() {
    assert!(
        importing(
            "",
            "[toggle.import.Thing]\nx = { toggle = \"Thing\", to = \"y\" }"
        )
        .is_ok()
    );
    assert_eq!(
        importing("", "[toggle.import.Thing]\nx = { toggle = \"Nobody\" }"),
        rule_error("x", "names no shipped toggle of its module")
    );
    assert_eq!(
        importing(
            "",
            "[toggle.import.Thing]\nx = { toggle = \"Thing\", skip = \"a reason that is long\" }"
        ),
        rule_error("x", "needs exactly one of to and skip")
    );
}
