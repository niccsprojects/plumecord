#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Role {
    pub color: Option<u32>,
    pub icon: Option<String>,
}

impl Role {
    #[must_use]
    pub const fn is_plain(&self) -> bool {
        self.color.is_none() && self.icon.is_none()
    }
}

#[must_use]
pub fn hex(color: u32) -> String {
    format!("#{color:06x}")
}

#[must_use]
pub fn icon_url(role: u64, hash: &str, format: &str) -> String {
    let format = match format {
        "webp" | "jpg" => format,
        _ => "png",
    };
    format!("https://cdn.discordapp.com/role-icons/{role}/{hash}.{format}?size=512")
}
