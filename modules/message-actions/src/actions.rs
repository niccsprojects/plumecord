#[must_use]
pub fn mention(user: u64) -> String {
    format!("<@{user}>")
}
