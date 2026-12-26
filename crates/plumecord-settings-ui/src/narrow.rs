use serde::{Deserialize, Serialize};

pub const SEARCH_FILE: &str = "feature-search.json";

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Search {
    pub on: Vec<String>,
    suspects: Vec<String>,
    off: Vec<String>,
    asked: usize,
    #[serde(default)]
    pub from_off: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    Ask,
    Found(String),
    Nothing,
}

fn half(suspects: &[String]) -> Vec<String> {
    suspects[..suspects.len().div_ceil(2)].to_vec()
}

fn most(suspects: usize) -> usize {
    match suspects {
        0 | 1 => suspects,
        _ => {
            let off = suspects.div_ceil(2);
            let when_gone = if off == 1 { 0 } else { most(off) };
            1 + when_gone.max(most(suspects - off))
        }
    }
}

impl Search {
    #[must_use]
    pub fn start(on: Vec<String>) -> Option<Self> {
        (!on.is_empty()).then(|| Self {
            off: half(&on),
            suspects: on.clone(),
            on,
            asked: 0,
            from_off: false,
        })
    }

    #[must_use]
    pub fn parse(json: &[u8]) -> Option<Self> {
        serde_json::from_slice(json).ok()
    }

    #[must_use]
    pub fn json(&self) -> Vec<u8> {
        serde_json::to_vec_pretty(self).unwrap_or_default()
    }

    #[must_use]
    pub fn is_off(&self, feature: &str) -> bool {
        self.off.iter().any(|off| off == feature)
    }

    #[must_use]
    pub const fn question(&self) -> usize {
        self.asked + 1
    }

    #[must_use]
    pub fn questions(&self) -> usize {
        self.asked + most(self.suspects.len())
    }

    pub fn answer(&mut self, gone: bool) -> Step {
        self.asked += 1;
        let off = std::mem::take(&mut self.off);
        if gone {
            self.suspects = off;
        } else {
            self.suspects.retain(|suspect| !off.contains(suspect));
        }
        match self.suspects.as_slice() {
            [] => Step::Nothing,
            [found] if gone => Step::Found(found.clone()),
            suspects => {
                self.off = half(suspects);
                Step::Ask
            }
        }
    }
}
