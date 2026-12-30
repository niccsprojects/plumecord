use crate::{Lyrics, Timing};

const BREAK: u32 = 7_000;
const EARLY: u32 = 400;
const LINE_EARLY: u32 = 250;
const LEAVES: u32 = 750;
const STAYS: u32 = 250;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Row {
    Line(usize),
    Break { dots: [u32; 3] },
}

#[derive(Clone, Copy, Debug)]
struct Span {
    row: Row,
    comes: u32,
    start: u32,
    end: u32,
}

#[derive(Clone, Debug, Default)]
pub struct Page {
    spans: Vec<Span>,
    early: u32,
}

impl Page {
    #[must_use]
    pub fn new(lyrics: &Lyrics) -> Self {
        let early = if lyrics.timing == Timing::Units {
            EARLY
        } else {
            LINE_EARLY
        };
        let mut spans: Vec<Span> = Vec::new();
        let mut sung = 0;
        for (at, line) in lyrics.lines.iter().enumerate() {
            let gap = line.start.saturating_sub(sung);
            if gap >= BREAK {
                let third = (gap - LEAVES) / 3;
                spans.push(Span {
                    row: Row::Break {
                        dots: [0, 1, 2].map(|dot| sung + dot * third),
                    },
                    comes: sung,
                    start: sung,
                    end: line.start - early,
                });
            }
            let behind = line.back.last().map_or(0, |unit| unit.end);
            let end = line.end.max(behind);
            spans.push(Span {
                row: Row::Line(at),
                comes: line.start.saturating_sub(early),
                start: line.start,
                end,
            });
            sung = sung.max(end);
        }
        Self { spans, early }
    }

    pub fn rows(&self) -> impl ExactSizeIterator<Item = Row> + '_ {
        self.spans.iter().map(|span| span.row)
    }

    #[must_use]
    pub fn is_lit(&self, row: usize, at: u32) -> bool {
        self.spans
            .get(row)
            .is_some_and(|span| (span.start..span.end).contains(&at))
    }

    #[must_use]
    pub fn is_sung(&self, row: usize, at: u32) -> bool {
        self.spans.get(row).is_some_and(|span| span.end <= at)
    }

    #[must_use]
    pub fn start(&self, row: usize) -> Option<u32> {
        self.spans.get(row).map(|span| span.start)
    }

    #[must_use]
    pub fn has_come(&self, row: usize, at: u32) -> bool {
        self.spans.get(row).is_some_and(|span| span.comes <= at)
    }

    #[must_use]
    pub fn stands(&self, at: u32) -> usize {
        let come = self.spans.iter().rposition(|span| span.comes <= at);
        let newest = come.unwrap_or_default();
        (0..newest)
            .find(|row| self.is_lit(*row, at.saturating_add(self.early)))
            .unwrap_or(newest)
    }

    #[must_use]
    pub fn stays(&self, row: usize, at: u32) -> bool {
        self.spans
            .get(row)
            .is_some_and(|span| (span.start..span.end.saturating_add(STAYS)).contains(&at))
    }

    #[must_use]
    pub fn changes(&self, at: u32) -> Option<u32> {
        self.spans
            .iter()
            .flat_map(|span| {
                let dots = match span.row {
                    Row::Break { dots } => dots,
                    Row::Line(_) => [span.start; 3],
                };
                [
                    span.comes,
                    span.start,
                    span.end.saturating_sub(self.early),
                    span.end,
                    span.end.saturating_add(STAYS),
                ]
                .into_iter()
                .chain(dots)
            })
            .filter(|change| *change > at)
            .min()
    }
}
