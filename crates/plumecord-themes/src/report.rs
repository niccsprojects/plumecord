use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Report {
    pub colors: usize,
    pub derived: Vec<String>,
    pub base: Option<String>,
    pub base_colors: usize,
    pub roundness: bool,
    pub font: Option<String>,
    pub code_font: Option<String>,
    pub web_rules: usize,
    pub layout: usize,
    pub animations: usize,
    pub images: usize,
    pub gradients: usize,
    pub unread: usize,
    pub web_fonts: Vec<String>,
    pub missing_fonts: Vec<String>,
    pub downloaded: Vec<String>,
    pub unreachable: Vec<String>,
    pub over_limit: usize,
}

fn count(n: usize, one: &str, many: &str) -> String {
    if n == 1 {
        format!("1 {one}")
    } else {
        format!("{n} {many}")
    }
}

fn counted(n: usize, one: &str, many: &str) -> Option<String> {
    (n > 0).then(|| count(n, one, many))
}

impl Report {
    #[must_use]
    pub fn carried(&self) -> String {
        let mut items: Vec<String> = counted(self.colors, "color", "colors")
            .into_iter()
            .collect();
        items.extend(counted(
            self.derived.len(),
            "color read from rules for Discord's web app",
            "colors read from rules for Discord's web app",
        ));
        items.extend(
            self.base
                .iter()
                .map(|base| format!("Discord's {base} theme underneath")),
        );
        if self.roundness {
            items.push("corner roundness".to_owned());
        }
        items.extend(self.font.iter().map(|font| format!("font {font}")));
        items.extend(
            self.code_font
                .iter()
                .map(|font| format!("code font {font}")),
        );
        if items.is_empty() {
            items.push(count(0, "color", "colors"));
        }
        format!("Carried over: {}", items.join(", "))
    }

    #[must_use]
    pub fn left_out(&self) -> Option<String> {
        let items: Vec<String> = [
            counted(
                self.web_rules,
                "rule for Discord's web app",
                "rules for Discord's web app",
            ),
            counted(self.layout, "layout tweak", "layout tweaks"),
            counted(self.animations, "animation", "animations"),
            counted(self.images, "background image", "background images"),
            counted(self.gradients, "gradient", "gradients"),
            counted(
                self.unread,
                "theme option Plumecord could not read",
                "theme options Plumecord could not read",
            ),
        ]
        .into_iter()
        .flatten()
        .chain(self.web_fonts.iter().map(|font| format!("web font {font}")))
        .chain(
            self.missing_fonts
                .iter()
                .map(|font| format!("font {font}, not installed")),
        )
        .chain(
            self.unreachable
                .iter()
                .map(|host| format!("files from {host}, unreachable")),
        )
        .chain(counted(
            self.over_limit,
            "file past the limit",
            "files past the limit",
        ))
        .collect();
        (!items.is_empty()).then(|| format!("Left out: {}", items.join(", ")))
    }

    #[must_use]
    pub fn downloaded_line(&self) -> Option<String> {
        (!self.downloaded.is_empty())
            .then(|| format!("Downloaded from {}", self.downloaded.join(", ")))
    }
}
