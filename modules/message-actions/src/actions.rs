pub const ROWS: usize = 4;
const LABEL_MAX: usize = 32;
const SESSION_MAX: usize = 64;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Activity {
    pub session: String,
    pub application: u64,
    pub buttons: Vec<String>,
}

impl Activity {
    #[must_use]
    pub fn metadata_path(&self, user: u64) -> Option<String> {
        let session = &self.session;
        let plain = (1..=SESSION_MAX).contains(&session.len())
            && session
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'));
        plain.then(|| {
            format!(
                "/users/{user}/sessions/{session}/activities/{}/metadata",
                self.application
            )
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StatusButton {
    pub label: String,
    pub path: String,
    pub index: usize,
}

#[must_use]
pub fn status_buttons(user: u64, activities: &[Activity]) -> Vec<StatusButton> {
    activities
        .iter()
        .filter_map(|activity| Some((activity, activity.metadata_path(user)?)))
        .flat_map(|(activity, path)| {
            activity
                .buttons
                .iter()
                .enumerate()
                .filter_map(move |(index, label)| {
                    let label = label.trim().chars().take(LABEL_MAX).collect::<String>();
                    (!label.is_empty()).then(|| StatusButton {
                        label,
                        path: path.clone(),
                        index,
                    })
                })
        })
        .take(ROWS)
        .collect()
}

#[must_use]
pub fn labels(buttons: &[StatusButton]) -> [String; ROWS] {
    std::array::from_fn(|index| {
        buttons
            .get(index)
            .map_or_default(|button| button.label.clone())
    })
}

#[must_use]
pub fn mention(user: u64) -> String {
    format!("<@{user}>")
}

#[must_use]
pub fn profile_url(user: u64) -> String {
    format!("<https://discord.com/users/{user}>")
}

#[must_use]
pub fn profile_colors(primary: u32, accent: u32) -> String {
    format!(
        "Primary-color #{:06x}, Secondary-Color #{:06x}",
        primary & 0x00ff_ffff,
        accent & 0x00ff_ffff
    )
}

#[must_use]
pub fn is_web_link(url: &str) -> bool {
    ["https://", "http://"].iter().any(|scheme| {
        url.get(..scheme.len())
            .is_some_and(|start| start.eq_ignore_ascii_case(scheme))
    }) && !url.chars().any(|c| c.is_control() || c.is_whitespace())
}
