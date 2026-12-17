mod common;

use common::{Signer, bytes, hash, manifest, signed, state, store};
use plumecord_update::{
    Channel, DISCORD_BUILDS, Decision, DiscordBuilds, InstallState, UpdateError, decide,
    verify_manifest,
};
use semver::Version;
use serde_json::json;

fn builds() -> DiscordBuilds {
    DiscordBuilds {
        stable: vec![Version::new(2, 0, 101_321), Version::new(2, 0, 101_652)],
        ptb: Vec::new(),
        canary: vec![Version::new(2, 0, 101_735)],
    }
}

fn release(list: &[u8]) -> serde_json::Value {
    let mut manifest = manifest();
    manifest["files"].as_array_mut().unwrap().push(json!({
        "path": DISCORD_BUILDS,
        "sha256": hash(std::str::from_utf8(list).unwrap()),
        "size": list.len(),
    }));
    manifest
}

fn installed(list: &[u8]) -> InstallState {
    let signer = Signer::new();
    let trust = store(&[&signer]);
    let verified = signed(&release(list), &signer, &trust).unwrap();
    let mut state = state(7, "0.2.0", Channel::Alpha, trust);
    assert!(matches!(
        decide(&verified, &state),
        Ok(Decision::Update { .. })
    ));
    state.files = verified
        .manifest()
        .files
        .iter()
        .map(|entry| (entry.path.clone(), entry.sha256.clone()))
        .collect();
    state
}

#[test]
fn the_list_round_trips() {
    let json = builds().to_json();
    assert_eq!(
        serde_json::from_slice::<DiscordBuilds>(&json).unwrap(),
        builds()
    );
    assert_eq!(
        serde_json::from_slice::<DiscordBuilds>(b"{}").unwrap(),
        DiscordBuilds::default()
    );
    let later = br#"{"stable":["2.0.101652"],"development":["2.0.1"],"schema":2}"#;
    assert_eq!(
        serde_json::from_slice::<DiscordBuilds>(later)
            .unwrap()
            .stable,
        [Version::new(2, 0, 101_652)]
    );
}

#[test]
fn the_signed_manifest_covers_the_list() {
    let json = builds().to_json();
    let state = installed(&json);
    assert_eq!(DiscordBuilds::installed(&state, &json), Ok(builds()));
}

#[test]
fn a_changed_list_is_refused() {
    let json = builds().to_json();
    let state = installed(&json);
    let mut more = builds();
    more.stable.push(Version::new(2, 0, 101_700));
    assert!(matches!(
        DiscordBuilds::installed(&state, &more.to_json()),
        Err(UpdateError::HashMismatch { .. })
    ));
}

#[test]
fn a_release_without_the_list_supports_nothing_new() {
    let signer = Signer::new();
    let trust = store(&[&signer]);
    assert!(signed(&manifest(), &signer, &trust).is_ok());
    let state = state(8, "0.3.0", Channel::Alpha, trust);
    assert!(matches!(
        DiscordBuilds::installed(&state, &builds().to_json()),
        Err(UpdateError::Malformed(_))
    ));
}
