use std::collections::VecDeque;

pub const KEPT: usize = 200;
pub const WHAT_MAX: usize = 120;
pub const FLUSH_MS: u64 = 30_000;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Analytics,
    Metrics,
    LinkSent,
    LinkReceived,
    FileName,
}

impl Kind {
    pub const ALL: [Self; 5] = [
        Self::Analytics,
        Self::Metrics,
        Self::LinkSent,
        Self::LinkReceived,
        Self::FileName,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Analytics => "Analytics event",
            Self::Metrics => "Performance report",
            Self::LinkSent => "Tracker in a link you sent",
            Self::LinkReceived => "Tracker in a link you received",
            Self::FileName => "Renamed upload",
        }
    }

    const fn key(self) -> &'static str {
        match self {
            Self::Analytics => "analytics",
            Self::Metrics => "metrics",
            Self::LinkSent => "linkSent",
            Self::LinkReceived => "linkReceived",
            Self::FileName => "fileName",
        }
    }
}

pub struct Entry {
    pub at: u64,
    pub kind: Kind,
    pub what: String,
}

pub struct BlockLog {
    ring: VecDeque<Entry>,
    totals: [u64; Kind::ALL.len()],
    dirty: bool,
    flushed: Option<u64>,
}

impl BlockLog {
    pub const fn new() -> Self {
        Self {
            ring: VecDeque::new(),
            totals: [0; Kind::ALL.len()],
            dirty: false,
            flushed: None,
        }
    }

    pub fn with_totals(json: &str) -> Self {
        let mut log = Self::new();
        for kind in Kind::ALL {
            let field = format!("\"{}\":", kind.key());
            log.totals[kind as usize] = json
                .find(&field)
                .map(|at| json[at + field.len()..].trim_start())
                .and_then(|rest| {
                    let end = rest
                        .find(|c: char| !c.is_ascii_digit())
                        .unwrap_or(rest.len());
                    rest[..end].parse().ok()
                })
                .unwrap_or(0);
        }
        log
    }

    pub fn record(&mut self, at: u64, kind: Kind, what: &str) {
        if self.ring.len() == KEPT {
            self.ring.pop_back();
        }
        self.ring.push_front(Entry {
            at,
            kind,
            what: what.chars().take(WHAT_MAX).collect(),
        });
        self.totals[kind as usize] = self.totals[kind as usize].saturating_add(1);
        self.dirty = true;
    }

    pub fn entries(&self) -> impl Iterator<Item = &Entry> {
        self.ring.iter()
    }

    pub const fn total(&self, kind: Kind) -> u64 {
        self.totals[kind as usize]
    }

    pub fn totals_json(&self) -> String {
        let fields = Kind::ALL
            .iter()
            .map(|kind| format!("\"{}\":{}", kind.key(), self.total(*kind)))
            .collect::<Vec<_>>();
        format!("{{{}}}", fields.join(","))
    }

    pub fn clear(&mut self) {
        self.ring.clear();
        self.totals = [0; Kind::ALL.len()];
        self.dirty = false;
    }

    pub fn flush_due(&mut self, now: u64) -> bool {
        let due = self.dirty
            && self
                .flushed
                .is_none_or(|at| now >= at.saturating_add(FLUSH_MS));
        if due {
            self.dirty = false;
            self.flushed = Some(now);
        }
        due
    }
}

pub fn link_note(host: &str, removed: &[&str]) -> String {
    let mut names: Vec<&str> = Vec::with_capacity(removed.len());
    for name in removed {
        if !names.contains(name) {
            names.push(name);
        }
    }
    if names.is_empty() {
        host.to_owned()
    } else {
        format!("{host}: {}", names.join(", "))
    }
}
