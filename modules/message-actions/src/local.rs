use std::collections::{HashMap, VecDeque};

pub const MAX_HIDDEN: usize = 5_000;
pub const MAX_LINKS: usize = 10;
const LABEL_MAX: usize = 60;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Spot {
    pub id: u64,
    pub channel: u64,
    pub guild: Option<u64>,
}

impl Spot {
    #[must_use]
    pub fn head(&self) -> String {
        let guild = self
            .guild
            .map_or_else(String::new, |guild| format!(",\"guild_id\":\"{guild}\""));
        format!(
            "\"id\":\"{}\",\"channel_id\":\"{}\"{guild}",
            self.id, self.channel
        )
    }

    #[must_use]
    pub fn link(&self) -> String {
        let guild = self
            .guild
            .map_or_else(|| "@me".to_owned(), |guild| guild.to_string());
        format!(
            "https://discord.com/channels/{guild}/{}/{}",
            self.channel, self.id
        )
    }
}

#[derive(Debug)]
pub struct Hidden {
    most: usize,
    order: VecDeque<u64>,
    spots: HashMap<u64, Spot>,
}

impl Hidden {
    #[must_use]
    pub fn new(most: usize) -> Self {
        Self {
            most,
            order: VecDeque::new(),
            spots: HashMap::new(),
        }
    }

    pub fn hide(&mut self, spot: Spot) -> Option<Spot> {
        if self.spots.insert(spot.id, spot).is_some() {
            return None;
        }
        self.order.push_back(spot.id);
        if self.order.len() <= self.most {
            return None;
        }
        self.order
            .pop_front()
            .and_then(|oldest| self.spots.remove(&oldest))
    }

    pub fn show(&mut self, id: u64) -> Option<Spot> {
        let spot = self.spots.remove(&id)?;
        self.order.retain(|&held| held != id);
        Some(spot)
    }

    pub fn show_all(&mut self) -> Vec<Spot> {
        let all = self.spots().collect();
        self.order.clear();
        self.spots.clear();
        all
    }

    #[must_use]
    pub fn contains(&self, id: u64) -> bool {
        self.spots.contains_key(&id)
    }

    #[must_use]
    pub fn get(&self, id: u64) -> Option<Spot> {
        self.spots.get(&id).copied()
    }

    pub fn spots(&self) -> impl Iterator<Item = Spot> {
        self.order.iter().filter_map(|id| self.get(*id))
    }

    #[must_use]
    pub fn save(&self) -> String {
        self.spots()
            .map(|spot| {
                format!(
                    "{}:{}:{}",
                    spot.id,
                    spot.channel,
                    spot.guild.unwrap_or_default()
                )
            })
            .collect::<Vec<_>>()
            .join(",")
    }

    #[must_use]
    pub fn load(most: usize, saved: &str) -> Self {
        let mut hidden = Self::new(most);
        for row in saved.split(',') {
            let mut parts = row.split(':').map(str::parse::<u64>);
            if let (Some(Ok(id)), Some(Ok(channel)), Some(Ok(guild)), None) =
                (parts.next(), parts.next(), parts.next(), parts.next())
            {
                hidden.hide(Spot {
                    id,
                    channel,
                    guild: (guild != 0).then_some(guild),
                });
            }
        }
        hidden
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Seen {
    pub id: u64,
    pub channel: u64,
    pub author: u64,
    pub reply_to: Option<u64>,
    pub replied: Option<u64>,
    pub mentions: Vec<u64>,
}

#[must_use]
pub fn mentioned(content: &str) -> Vec<u64> {
    content
        .split("<@")
        .skip(1)
        .filter_map(|rest| rest.trim_start_matches('!').split_once('>')?.0.parse().ok())
        .collect()
}

#[must_use]
pub fn replies_to<'a>(
    target: Spot,
    author: u64,
    seen: impl IntoIterator<Item = &'a Seen>,
    pings: bool,
    author_replies: bool,
) -> Vec<u64> {
    let mut found = seen
        .into_iter()
        .filter(|other| other.id > target.id && other.channel == target.channel)
        .filter(|other| {
            other.reply_to == Some(target.id)
                || (pings && other.mentions.contains(&author))
                || (author_replies && other.reply_to.is_some() && other.replied == Some(author))
        })
        .map(|other| other.id)
        .collect::<Vec<_>>();
    found.sort_unstable();
    found
}

fn links(content: &str) -> Vec<&str> {
    let mut found = Vec::new();
    for text in content.split('`').step_by(2) {
        let mut rest = text;
        while let Some(at) = rest.find("http") {
            let link = &rest[at..];
            let end = link
                .find(|c: char| c.is_whitespace() || c.is_control() || "<>\"|\\".contains(c))
                .unwrap_or(link.len());
            rest = &link[end.max(4)..];
            let mut link =
                link[..end].trim_end_matches(['.', ',', ':', ';', '!', '?', '\'', '*', '_']);
            while link.ends_with(')') && link.matches(')').count() > link.matches('(').count() {
                link = &link[..link.len() - 1];
            }
            if link
                .strip_prefix("https://")
                .or_else(|| link.strip_prefix("http://"))
                .is_some_and(|host| host.contains('.'))
                && !found.contains(&link)
            {
                found.push(link);
            }
        }
    }
    found
}

fn page(url: &str) -> String {
    let bare = url
        .split_once("://")
        .map_or(url, |(_, rest)| rest)
        .split('#')
        .next()
        .unwrap_or_default();
    let (host, path) = bare.split_at(bare.find(['/', '?']).unwrap_or(bare.len()));
    let host = host.to_ascii_lowercase();
    let host = host
        .strip_prefix("www.")
        .or_else(|| host.strip_prefix("m."))
        .unwrap_or(&host);
    let video = match host {
        "youtu.be" => path.strip_prefix('/'),
        "youtube.com" => ["/embed/", "/v/", "/shorts/"]
            .into_iter()
            .find_map(|start| path.strip_prefix(start))
            .or_else(|| {
                path.strip_prefix("/watch?")?
                    .split('&')
                    .find_map(|pair| pair.strip_prefix("v="))
            }),
        _ => None,
    };
    if let Some(id) = video.and_then(|video| video.get(..11)) {
        return format!("youtube:{id}");
    }
    let host = if host == "x.com" { "twitter.com" } else { host };
    let path = if host.ends_with("tiktok.com") {
        path.split('?').next().unwrap_or_default()
    } else {
        path
    };
    format!("{host}{}", path.trim_end_matches('/'))
}

#[must_use]
pub fn bare_links(content: &str, shown: &[String]) -> Vec<String> {
    let shown = shown.iter().map(|url| page(url)).collect::<Vec<_>>();
    links(content)
        .into_iter()
        .filter(|link| !shown.contains(&page(link)))
        .take(MAX_LINKS)
        .map(str::to_owned)
        .collect()
}

#[must_use]
pub fn same_page(one: &str, other: &str) -> bool {
    page(one) == page(other)
}

#[must_use]
pub fn place_in(content: &str, url: &str) -> Option<usize> {
    let wanted = page(url);
    links(content).iter().position(|link| page(link) == wanted)
}

#[must_use]
pub fn label(link: &str) -> String {
    let bare = link.split_once("://").map_or(link, |(_, rest)| rest);
    if bare.chars().count() <= LABEL_MAX {
        return bare.to_owned();
    }
    let mut cut = bare.chars().take(LABEL_MAX - 1).collect::<String>();
    cut.push('…');
    cut
}
