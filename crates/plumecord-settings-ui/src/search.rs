fn fold(text: &str) -> String {
    text.to_lowercase().replace(['-', '_'], " ")
}

#[must_use]
pub fn matches(query: &str, fields: &[&str]) -> bool {
    let folded: Vec<String> = fields.iter().map(|field| fold(field)).collect();
    let text = folded.join(" ");
    let compact = folded
        .iter()
        .map(|field| field.replace(' ', ""))
        .collect::<Vec<_>>()
        .join(" ");
    fold(query)
        .split_whitespace()
        .all(|word| text.contains(word) || compact.contains(word))
}
