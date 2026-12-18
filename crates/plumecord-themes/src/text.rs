const MAX_SHOWN: usize = 64;
const MAX_FAMILY: usize = 64;

#[must_use]
pub fn shown(text: &str) -> String {
    capped(text, MAX_SHOWN)
}

#[must_use]
pub fn capped(text: &str, max: usize) -> String {
    text.chars()
        .filter(|&c| !c.is_control() && !invisible(c))
        .collect::<String>()
        .trim()
        .chars()
        .take(max)
        .collect::<String>()
        .trim_end()
        .to_owned()
}

#[must_use]
pub fn plain(family: &str) -> Option<String> {
    let family = family.trim();
    let fits = !family.is_empty()
        && family.len() <= MAX_FAMILY
        && family
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b' ' | b'_' | b'-'));
    fits.then(|| family.to_owned())
}

const fn invisible(c: char) -> bool {
    matches!(
        c,
        '\u{ad}'
            | '\u{61c}'
            | '\u{180e}'
            | '\u{200b}'..='\u{200f}'
            | '\u{202a}'..='\u{202e}'
            | '\u{2060}'..='\u{206f}'
            | '\u{feff}'
            | '\u{fff9}'..='\u{fffb}'
    )
}
