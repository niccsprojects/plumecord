use std::cell::OnceCell;
use std::rc::Rc;

use crate::json::{items, text};
use crate::sunbird::plugin::json::Value as Json;
use crate::sunbird::plugin::log::{Level, write};
use crate::sunbird::plugin::regex::{Pattern, PatternFlags};

const LIST: &str = include_str!("clearurls/data.min.json");
const EVERY_SITE: &str = ".*";
const START: &str = r"^https?:\/\/";
const SUBDOMAINS: &str = r"(?:[a-z0-9-]+\.)*?";
const LONGEST_LINK: usize = 2_048;
const LONGEST_KEY: usize = 128;

thread_local! {
    static SITES: OnceCell<Vec<Rc<Site>>> = const { OnceCell::new() };
}

struct Site {
    hint: String,
    everywhere: bool,
    link: Rule,
    spares: Rule,
    params: Rule,
}

struct Rule {
    source: String,
    pattern: OnceCell<Option<Pattern>>,
}

impl Rule {
    const fn new(source: String) -> Self {
        Self {
            source,
            pattern: OnceCell::new(),
        }
    }

    fn any(sources: &[String]) -> Self {
        Self::new(
            sources
                .iter()
                .map(|source| format!("(?:{source})"))
                .collect::<Vec<_>>()
                .join("|"),
        )
    }

    fn fits(&self, text: &str) -> bool {
        if self.source.is_empty() {
            return false;
        }
        self.pattern
            .get_or_init(|| {
                Pattern::parse(&self.source, PatternFlags::IGNORE_CASE)
                    .inspect_err(|err| {
                        write(
                            Level::Warn,
                            &format!("clean links: a rule of the list is not read ({err})"),
                        );
                    })
                    .ok()
            })
            .as_ref()
            .is_some_and(|pattern| !pattern.find(text).is_empty())
    }
}

fn hint(link: &str) -> String {
    let link = link.replace("^https?://", START);
    let Some(rest) = link.strip_prefix(START) else {
        return String::new();
    };
    rest.strip_prefix(SUBDOMAINS)
        .unwrap_or(rest)
        .chars()
        .take_while(|letter| letter.is_ascii_lowercase() || letter.is_ascii_digit())
        .collect()
}

fn site(rules: &Json) -> Option<Site> {
    let list = |key: &str| {
        items(rules, key)
            .iter()
            .filter_map(Json::text)
            .collect::<Vec<_>>()
    };
    let link = text(rules, "urlPattern")?;
    let params = list("rules");
    if params.is_empty() {
        return None;
    }
    Some(Site {
        hint: hint(&link),
        everywhere: link == EVERY_SITE,
        link: Rule::new(link),
        spares: Rule::any(&list("exceptions")),
        params: Rule::new(format!("^(?:{})$", Rule::any(&params).source)),
    })
}

fn load() -> Vec<Rc<Site>> {
    Json::parse(LIST)
        .and_then(|list| list.get("providers"))
        .map_or_default(|sites| sites.entries())
        .iter()
        .filter_map(|(_, rules)| site(rules).map(Rc::new))
        .collect()
}

#[derive(Default)]
pub struct Fitting {
    sites: Vec<Rc<Site>>,
    spared: bool,
}

impl Fitting {
    pub fn track(&self, key: &str) -> bool {
        key.len() <= LONGEST_KEY && self.sites.iter().any(|site| site.params.fits(key))
    }

    pub const fn spared(&self) -> bool {
        self.spared
    }
}

pub fn fitting(link: &str) -> Fitting {
    let mut fitting = Fitting::default();
    if link.len() > LONGEST_LINK {
        return fitting;
    }
    let lower = link.to_ascii_lowercase();
    SITES.with(|sites| {
        for site in sites.get_or_init(load) {
            if !lower.contains(&site.hint) || !(site.everywhere || site.link.fits(link)) {
                continue;
            }
            if site.spares.fits(link) {
                fitting.spared |= site.everywhere;
            } else {
                fitting.sites.push(Rc::clone(site));
            }
        }
    });
    fitting
}
