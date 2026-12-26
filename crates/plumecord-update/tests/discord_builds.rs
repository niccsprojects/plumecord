mod common;

use common::{Signer, hash, manifest, signed, state, store};
use plumecord_update::{
    Channel, DISCORD_BUILDS, Decision, DiscordBuilds, InstallState, UpdateError, decide,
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
