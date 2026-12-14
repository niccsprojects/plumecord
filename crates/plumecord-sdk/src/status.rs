use std::fmt::Write;

pub const STATUS_KEY: &str = "plumecord:status";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Status {
    pub unavailable: Vec<(&'static str, String)>,
}

impl Status {
    #[must_use]
    pub fn to_json(&self) -> String {
        let mut out = String::from("{");
        for (index, (id, reason)) in self.unavailable.iter().enumerate() {
            if index > 0 {
                out.push(',');
            }
            quote(&mut out, id);
            out.push(':');
            quote(&mut out, reason);
        }
        out.push('}');
        out
    }
}

fn quote(out: &mut String, text: &str) {
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c < ' ' => {
                let _ = write!(out, "\\u{:04x}", u32::from(c));
            }
            c => out.push(c),
        }
    }
    out.push('"');
}
