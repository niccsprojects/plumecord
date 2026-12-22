pub const TEXT_CAP: usize = 1 << 20;
pub const TOO_LARGE: &str = "This file is larger than 1 MB";
pub const NOT_TEXT: &str = "This file is not text";

const TEXT_TYPES: [&str; 5] = [
    "application/json",
    "application/xml",
    "application/toml",
    "application/yaml",
    "application/javascript",
];
const TEXT_EXTENSIONS: [&str; 53] = [
    "asm",
    "bat",
    "c",
    "cfg",
    "clj",
    "cmd",
    "conf",
    "cpp",
    "cs",
    "css",
    "csv",
    "dart",
    "diff",
    "env",
    "ex",
    "go",
    "gradle",
    "h",
    "hpp",
    "hs",
    "html",
    "ini",
    "java",
    "js",
    "json",
    "jsx",
    "kt",
    "log",
    "lua",
    "md",
    "patch",
    "php",
    "pl",
    "properties",
    "ps1",
    "py",
    "r",
    "rb",
    "rs",
    "scss",
    "sh",
    "sql",
    "srt",
    "svelte",
    "swift",
    "toml",
    "ts",
    "tsx",
    "txt",
    "vue",
    "xml",
    "yaml",
    "yml",
];

#[must_use]
pub fn is_text(name: &str, content_type: Option<&str>) -> bool {
    let kind = content_type
        .and_then(|kind| kind.split(';').next())
        .map_or_default(str::trim);
    kind.starts_with("text/")
        || TEXT_TYPES.contains(&kind)
        || name.rsplit_once('.').is_some_and(|(_, extension)| {
            TEXT_EXTENSIONS
                .iter()
                .any(|known| extension.eq_ignore_ascii_case(known))
        })
}

#[must_use]
pub fn is_discords(url: &str) -> bool {
    [
        "https://cdn.discordapp.com/",
        "https://media.discordapp.net/",
    ]
    .iter()
    .any(|host| url.starts_with(host))
}

pub fn text_of(bytes: Vec<u8>) -> Result<String, &'static str> {
    if bytes.len() > TEXT_CAP {
        return Err(TOO_LARGE);
    }
    let text = String::from_utf8(bytes).map_err(|_| NOT_TEXT)?;
    if text.contains('\0') {
        return Err(NOT_TEXT);
    }
    Ok(text
        .strip_prefix('\u{feff}')
        .map(str::to_owned)
        .unwrap_or(text))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Contact {
    pub kind: u64,
    pub username: String,
    pub discriminator: Option<String>,
}

impl Contact {
    fn shown(&self) -> String {
        match self.discriminator.as_deref() {
            None | Some("0") => self.username.clone(),
            Some(tag) => format!("{}#{tag}", self.username),
        }
    }
}

fn quoted(text: &str) -> String {
    let mut out = String::from("\"");
    for letter in text.chars() {
        match letter {
            '"' | '\\' => out.extend(['\\', letter]),
            letter if letter.is_control() => out.push(' '),
            letter => out.push(letter),
        }
    }
    out.push('"');
    out
}

#[must_use]
pub fn contact_list(contacts: &[Contact]) -> String {
    let groups = [
        ("friendsAdded", 1),
        ("blockedUsers", 2),
        ("incomingFriendRequests", 3),
        ("outgoingFriendRequests", 4),
    ]
    .map(|(name, kind)| {
        let names = contacts
            .iter()
            .filter(|contact| contact.kind == kind)
            .map(|contact| quoted(&contact.shown()))
            .collect::<Vec<_>>();
        format!("\"{name}\":[{}]", names.join(","))
    });
    format!("{{{}}}", groups.join(","))
}
