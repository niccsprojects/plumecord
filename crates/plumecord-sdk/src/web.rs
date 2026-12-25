const FILE_HOSTS: [&str; 2] = [
    "https://cdn.discordapp.com/",
    "https://media.discordapp.net/",
];

#[must_use]
pub fn is_discords(url: &str) -> bool {
    FILE_HOSTS.iter().any(|host| url.starts_with(host))
}

#[must_use]
pub fn default_avatar(user: u64) -> String {
    format!(
        "https://cdn.discordapp.com/embed/avatars/{}.png",
        (user >> 22) % 6
    )
}

#[must_use]
pub fn avatar(user: u64, hash: Option<&str>, size: u32) -> String {
    hash.map_or_else(
        || default_avatar(user),
        |hash| format!("https://cdn.discordapp.com/avatars/{user}/{hash}.webp?size={size}"),
    )
}

#[must_use]
pub fn message_link(guild: Option<u64>, channel: u64, message: u64) -> String {
    let guild = guild.map_or_else(|| "@me".to_owned(), |guild| guild.to_string());
    format!("https://discord.com/channels/{guild}/{channel}/{message}")
}

#[must_use]
pub fn percent_decoded(text: &str) -> Option<String> {
    let mut out = Vec::with_capacity(text.len());
    let mut bytes = text.bytes();
    while let Some(byte) = bytes.next() {
        out.push(if byte == b'%' {
            let digit = |byte: Option<u8>| char::from(byte?).to_digit(16);
            let (high, low) = (digit(bytes.next())?, digit(bytes.next())?);
            u8::try_from(high * 16 + low).ok()?
        } else {
            byte
        });
    }
    String::from_utf8(out).ok()
}
