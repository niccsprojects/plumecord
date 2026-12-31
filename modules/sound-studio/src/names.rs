pub struct Group {
    pub title: &'static str,
    pub sounds: &'static [(&'static str, &'static str)],
}

pub const GROUPS: [Group; 6] = [
    Group {
        title: "Messages",
        sounds: &[
            ("message1", "New message"),
            ("message2", "Reply to you"),
            ("message3", "Message in a DM or group"),
            ("mention2", "@everyone"),
            ("mention3", "@here"),
        ],
    },
    Group {
        title: "Calls",
        sounds: &[
            ("call_ringing", "Somebody calls you"),
            ("call_calling", "You call somebody"),
            ("user_join", "Somebody joins your channel"),
            ("user_leave", "Somebody leaves your channel"),
            ("user_moved", "Somebody gets moved"),
            ("disconnect", "You leave a call"),
            ("reconnect", "Connected again"),
            ("stage_waiting", "Waiting for a stage"),
        ],
    },
    Group {
        title: "Microphone and camera",
        sounds: &[
            ("mute", "Mute"),
            ("unmute", "Unmute"),
            ("deafen", "Deafen"),
            ("undeafen", "Undeafen"),
            ("ptt_start", "Push to talk starts"),
            ("ptt_stop", "Push to talk stops"),
            ("camera_on", "Camera on"),
            ("camera_off", "Camera off"),
            ("voice_message_recording_stopped", "Voice message recorded"),
        ],
    },
    Group {
        title: "Streams and clips",
        sounds: &[
            ("stream_started", "Stream starts"),
            ("stream_ended", "Stream ends"),
            ("stream_user_joined", "Somebody watches your stream"),
            ("stream_user_left", "Somebody stops watching"),
            ("clip_save", "Clip saved"),
            ("clip_error", "Clip not saved"),
        ],
    },
    Group {
        title: "Activities",
        sounds: &[
            ("activity_launch", "Activity starts"),
            ("activity_end", "Activity ends"),
            ("activity_user_join", "Somebody joins the activity"),
            ("activity_user_left", "Somebody leaves the activity"),
        ],
    },
    Group {
        title: "More",
        sounds: &[
            ("hang_status_select", "Hang status"),
            ("success", "Success"),
            ("discodo", "Discodo"),
            ("vibing_wumpus", "Vibing Wumpus"),
            ("poggermode_enabled", "Poggermode on"),
            ("poggermode_applause", "Poggermode applause"),
            ("poggermode_achievement_unlock", "Poggermode achievement"),
        ],
    },
];

const RING: &str = "call_ringing";

pub fn label(sound: &str) -> Option<&'static str> {
    GROUPS
        .iter()
        .flat_map(|group| group.sounds)
        .find(|(name, _)| *name == sound)
        .map(|&(_, label)| label)
}

pub fn versions<'a>(sound: &str, all: &'a [String]) -> Vec<&'a str> {
    let ending = format!("_{sound}");
    let ring = format!("{RING}_");
    all.iter()
        .map(String::as_str)
        .filter(|name| {
            let other = name.ends_with(&ending) || (sound == RING && name.starts_with(&ring));
            *name == sound || (other && label(name).is_none())
        })
        .collect()
}
