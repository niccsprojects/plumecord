#![forbid(unsafe_code)]

mod agree;
mod cache;
mod fill;
mod find;
mod lrc;
mod lyricsfile;
mod page;
mod same;
mod ttml;

use serde::{Deserialize, Serialize};

pub use cache::{Cache, Kept};
pub use fill::{Cell, Piece, Swell, cells};
pub use find::{Asked, File, Found, LIST, Origin, Shape, Trouble, find};
pub use page::{Page, Row};

pub const LONGEST_FILE: usize = 1 << 20;
const MOST_LINES: usize = 2_000;
const MOST_UNITS: usize = 300;
const LONGEST_TEXT: usize = 500;
const LONGEST_LINE: usize = 500;
const LASTS: u32 = 5_000;
const SLOWEST: u32 = 250;
const LEAST_LAST: u32 = 1_000;
const LONGEST_SONG: u32 = 24 * 60 * 60 * 1_000;
const FASTEST: u32 = 80;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Timing {
    #[default]
    None,
    Lines,
    Units,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Voice {
    #[default]
    First,
    Second,
    All,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Unit {
    pub text: String,
    pub start: u32,
    pub end: u32,
    pub end_known: bool,
    pub joined: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Line {
    pub start: u32,
    pub end: u32,
    pub voice: Voice,
    pub units: Vec<Unit>,
    pub back: Vec<Unit>,
    pub latin: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Lyrics {
    pub timing: Timing,
    pub lines: Vec<Line>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Credit {
    pub name: String,
    pub link: String,
}

fn joined(units: &[Unit]) -> String {
    let mut text = String::new();
    for unit in units {
        text.push_str(&unit.text);
        if !unit.joined {
            text.push(' ');
        }
    }
    text.trim_end().to_owned()
}

impl Line {
    #[must_use]
    pub fn text(&self) -> String {
        joined(&self.units)
    }

    #[must_use]
    pub fn back_text(&self) -> String {
        joined(&self.back)
    }

    fn shift(&mut self, by: i32) {
        self.start = self.start.saturating_add_signed(by);
        self.end = self.end.saturating_add_signed(by);
        for unit in self.units.iter_mut().chain(&mut self.back) {
            unit.start = unit.start.saturating_add_signed(by);
            unit.end = unit.end.saturating_add_signed(by);
        }
    }

    fn ends_by(&mut self, end: u32) {
        self.end = self.end.min(end).max(self.start);
        for unit in &mut self.units {
            unit.end = unit.end.min(end).max(unit.start);
        }
    }
}

fn rushed<'a>(lines: impl Iterator<Item = &'a [Unit]>) -> usize {
    let (mut all, mut fast) = (0, 0);
    for pair in lines.flat_map(|units| units.windows(2)) {
        if !pair[0].joined {
            all += 1;
            fast += usize::from(pair[1].start.saturating_sub(pair[0].start) < FASTEST);
        }
    }
    100 * fast / all.max(1)
}

fn clean(text: &str) -> String {
    text.chars()
        .filter(|letter| {
            !matches!(letter, '\u{200B}' | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{2069}' | '\u{FEFF}')
        })
        .map(|letter| if letter.is_control() { ' ' } else { letter })
        .take(LONGEST_TEXT)
        .collect()
}

impl Lyrics {
    fn whole(text: &str) -> Self {
        let lines = text
            .lines()
            .take(MOST_LINES)
            .map(|line| Line {
                units: vec![Unit {
                    text: clean(line).trim().to_owned(),
                    ..Unit::default()
                }],
                ..Line::default()
            })
            .collect();
        Self {
            timing: Timing::None,
            lines,
        }
    }

    fn settled(mut self) -> Option<Self> {
        for line in &mut self.lines {
            for units in [&mut line.units, &mut line.back] {
                units.retain(|unit| !unit.text.trim().is_empty());
                units.sort_by_key(|unit| unit.start);
                for at in 1..units.len() {
                    let next = units[at].start;
                    let before = &mut units[at - 1];
                    before.end = before.end.clamp(before.start, next.max(before.start));
                }
            }
            let last = line.units.iter().map(|unit| unit.end).max();
            line.end = line.end.max(last.unwrap_or_default()).max(line.start);
        }
        self.lines.sort_by_key(|line| line.start);
        let starts = self.lines.iter().map(|line| line.start).collect::<Vec<_>>();
        for line in &mut self.lines {
            let from = line.units.last().map_or(line.start, |unit| unit.start);
            if line.end <= from {
                let next = starts[starts.partition_point(|start| *start <= from)..].first();
                line.end = next.copied().unwrap_or_else(|| from.saturating_add(LASTS));
            }
            let last = line.units.last_mut();
            if let Some(last) = last.filter(|last| last.end <= last.start) {
                let letters = u32::try_from(last.text.chars().count()).unwrap_or(u32::MAX);
                let most = letters.saturating_mul(SLOWEST).max(LEAST_LAST);
                last.end = line.end.min(last.start.saturating_add(most));
            }
        }
        self.lines.retain(|line| {
            let units = line.units.iter().chain(&line.back);
            let letters = units.map(|unit| unit.text.chars().count()).sum::<usize>();
            !line.units.is_empty() && letters <= LONGEST_LINE
        });
        let ends = self.lines.iter().map(|line| line.end).max()?;
        (ends <= LONGEST_SONG).then_some(self)
    }

    fn shifted(mut self, by: i32) -> Self {
        if by != 0 {
            for line in &mut self.lines {
                line.shift(by);
            }
        }
        self
    }

    fn moved(mut self, moved: &[(u32, i32)]) -> Self {
        for (from, by) in moved {
            let Some(at) = self.lines.iter().position(|line| line.start == *from) else {
                continue;
            };
            let to = from.saturating_add_signed(*by);
            let next = self.lines.get(at + 1).map(|line| line.start);
            let before = at.checked_sub(1).map(|at| self.lines[at].start);
            if next.is_some_and(|next| next <= to.max(*from)) || before.is_some_and(|it| it >= to) {
                continue;
            }
            let ended = self.lines[at].end;
            self.lines[at].shift(*by);
            if let Some(next) = next.filter(|next| ended <= *next) {
                self.lines[at].ends_by(next);
            }
            if at > 0 && self.lines[at - 1].end <= *from {
                self.lines[at - 1].ends_by(to);
            }
        }
        self
    }

    #[must_use]
    pub fn end(&self) -> u32 {
        self.lines
            .iter()
            .map(|line| line.end)
            .max()
            .unwrap_or_default()
    }
}
