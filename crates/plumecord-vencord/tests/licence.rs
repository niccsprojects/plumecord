use plumecord_vencord::scripts::{SPOTIFY_VOLUME, YOUTUBE_ADS, YOUTUBE_UNBLOCK};

#[test]
fn every_script_keeps_the_header_of_its_authors() {
    for script in [YOUTUBE_ADS, YOUTUBE_UNBLOCK, SPOTIFY_VOLUME] {
        assert!(script.contains("Vendicated and contributors"), "{script}");
        assert!(
            script.contains("SPDX-License-Identifier: GPL-3.0-or-later"),
            "{script}"
        );
    }
}
