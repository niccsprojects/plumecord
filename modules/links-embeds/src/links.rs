pub const DISCORD_HOSTS: [&str; 4] = [
    "discord.com",
    "ptb.discord.com",
    "canary.discord.com",
    "discordapp.com",
];

#[must_use]
pub fn is_discord_host(host: &str) -> bool {
    DISCORD_HOSTS
        .iter()
        .any(|known| known.eq_ignore_ascii_case(host))
}
