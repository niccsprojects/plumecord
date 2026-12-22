pub const ROWS: usize = 8;
const STATUS_ROWS: usize = 4;
const STATUS_AT: usize = 2;
const LABEL_MAX: usize = 32;
const SESSION_MAX: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Row {
    Mention,
    ProfileLink,
    Status(usize),
    Colors,
    ServerColors,
}

impl Row {
    #[must_use]
    pub const fn at(index: usize) -> Option<Self> {
        Some(match index {
            0 => Self::Mention,
            1 => Self::ProfileLink,
            STATUS_AT..6 => Self::Status(index - STATUS_AT),
            6 => Self::Colors,
            7 => Self::ServerColors,
            _ => return None,
        })
    }
}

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
        .take(STATUS_ROWS)
        .collect()
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Person {
    pub mention: bool,
    pub buttons: Vec<StatusButton>,
    pub colors: bool,
    pub server_colors: bool,
}

impl Person {
    #[must_use]
    pub const fn has_rows(&self) -> bool {
        self.mention || !self.buttons.is_empty() || self.colors || self.server_colors
    }

    #[must_use]
    pub fn labels(&self) -> [String; ROWS] {
        let shown = |on: bool, label: &str| if on { label } else { "" }.to_owned();
        std::array::from_fn(|index| match Row::at(index) {
            Some(Row::Mention) => shown(self.mention, "Copy mention"),
            Some(Row::ProfileLink) => shown(self.has_rows(), "Copy profile link"),
            Some(Row::Status(button)) => self
                .buttons
                .get(button)
                .map_or_default(|button| format!("Copy link: {}", button.label)),
            Some(Row::Colors) => shown(self.colors, "Copy profile colors"),
            Some(Row::ServerColors) => shown(self.server_colors, "Copy server profile colors"),
            None => String::new(),
        })
    }
}

#[must_use]
pub fn mention(user: u64) -> String {
    format!("<@{user}>")
}

#[must_use]
pub fn profile_link(user: u64) -> String {
    format!("https://discord.com/users/{user}")
}

#[must_use]
pub fn profile_colors(primary: u32, accent: u32) -> String {
    format!(
        "#{:06x}, #{:06x}",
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
