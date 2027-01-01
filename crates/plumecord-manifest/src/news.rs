use semver::Version;
use serde::{Deserialize, Serialize};

use crate::index::Index;
use crate::model::Status;

pub const NEWS_FILE: &str = "news.json";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct News {
    pub version: String,
    pub points: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct About<'a> {
    pub module: &'a str,
    pub toggle: &'a str,
    pub title: &'a str,
    pub text: &'a str,
}

impl News {
    #[must_use]
    pub fn parse(json: &[u8]) -> Option<Self> {
        serde_json::from_slice(json)
            .ok()
            .filter(|news: &Self| !news.points.is_empty())
    }

    #[must_use]
    pub fn json(&self) -> Vec<u8> {
        serde_json::to_vec_pretty(self).unwrap_or_default()
    }

    #[must_use]
    pub fn sorted<'a>(&'a self, index: &'a Index) -> (Vec<About<'a>>, Vec<&'a str>) {
        let mut about: Vec<About<'a>> = Vec::new();
        let mut others = Vec::new();
        for point in &self.points {
            match feature_of(point, index) {
                Some(found) if !about.iter().any(|had| had.toggle == found.toggle) => {
                    about.push(found);
                }
                _ => others.push(point.as_str()),
            }
        }
        (about, others)
    }
}

fn feature_of<'a>(point: &'a str, index: &'a Index) -> Option<About<'a>> {
    index
        .modules
        .iter()
        .flat_map(|module| module.toggles.iter().map(move |toggle| (module, toggle)))
        .filter(|(_, toggle)| toggle.status == Status::Shipped)
        .find_map(|(module, toggle)| {
            let title = toggle.title.as_str();
            let text = point
                .split_at_checked(title.len())
                .filter(|(start, _)| start.eq_ignore_ascii_case(title))?
                .1
                .strip_prefix('.')?
                .trim();
            (!text.is_empty()).then_some(About {
                module: module.id.as_str(),
                toggle: toggle.id.as_str(),
                title,
                text,
            })
        })
}

#[must_use]
pub fn is_newer(version: &str, told: &str) -> bool {
    match (Version::parse(version), Version::parse(told.trim())) {
        (Ok(version), Ok(told)) => version > told,
        (Ok(_), Err(_)) => true,
        (Err(_), _) => false,
    }
}
