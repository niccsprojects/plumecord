use std::collections::BTreeSet;

use plumecord_manifest::{
    Grant, ManifestError, Risk, is_plain_key, is_secret_key, parse, required_risks,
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
fn account_risk_must_default_off() {
    assert_eq!(
        single("risk = [\"account-risk\"]\ndefault = true"),
        Err(ManifestError::AccountRiskOn("Thing".into()))
    );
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

fn importing(vencord: &str, tables: &str) -> Result<plumecord_manifest::Module, ManifestError> {
    single(&format!(
        "risk = [\"cosmetic\"]\ndefault = false\n{vencord}\n{tables}"
    ))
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
