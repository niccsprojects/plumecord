use crate::{Line, Unit};

const HELD: u32 = 1_000;
const MOST_HELD: usize = 7;
const LONGEST_CELL: usize = 24;
const SETTLES: u32 = 1_500;
const CALM: u32 = 200;
const RISES: u32 = 700;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Piece {
    pub text: String,
    pub start: u32,
    pub end: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cell {
    pub pieces: Vec<Piece>,
    pub space: bool,
    pub held: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Swell {
    pub grows: f32,
    pub lifts: f32,
    pub parts: f32,
}

const fn is_sign(letter: char) -> bool {
    matches!(letter, '\u{2E80}'..='\u{9FFF}' | '\u{F900}'..='\u{FAFF}' | '\u{FF00}'..='\u{FFEF}' | '\u{20000}'..='\u{3FFFF}')
}

const fn is_joined(letter: char) -> bool {
    matches!(letter, '\u{0590}'..='\u{0DFF}' | '\u{0E00}'..='\u{0FFF}' | '\u{1000}'..='\u{109F}' | '\u{1780}'..='\u{18AF}' | '\u{FB1D}'..='\u{FDFF}' | '\u{FE70}'..='\u{FEFC}')
}

const fn is_backwards(letter: char) -> bool {
    matches!(letter, '\u{0590}'..='\u{08FF}' | '\u{FB1D}'..='\u{FDFF}' | '\u{FE70}'..='\u{FEFC}')
}

const fn follows(letter: char) -> bool {
    matches!(letter,
        '\u{0300}'..='\u{036F}' | '\u{200D}' | '\u{20D0}'..='\u{20FF}' | '\u{FE00}'..='\u{FE0F}' | '\u{3099}' | '\u{309A}'
        | '\u{1F3FB}'..='\u{1F3FF}'
        | '、' | '。' | '，' | '．' | '！' | '？' | '」' | '』' | '）' | '】' | '〉' | '》' | '〕' | '］' | '｝' | '～' | '〜' | '…' | '・' | '：' | '；'
        | 'ー' | 'ゝ' | 'ゞ' | 'ヽ' | 'ヾ' | '々'
        | 'ぁ' | 'ぃ' | 'ぅ' | 'ぇ' | 'ぉ' | 'っ' | 'ゃ' | 'ゅ' | 'ょ' | 'ゎ'
        | 'ァ' | 'ィ' | 'ゥ' | 'ェ' | 'ォ' | 'ッ' | 'ャ' | 'ュ' | 'ョ' | 'ヮ' | 'ヵ' | 'ヶ')
}

const fn opens(letter: char) -> bool {
    matches!(
        letter,
        '「' | '『' | '（' | '【' | '〈' | '《' | '〔' | '［' | '｛'
    )
}

fn parts(text: &str) -> Vec<String> {
    let mut parts: Vec<String> = Vec::new();
    let mut signs = false;
    for letter in text.chars() {
        let sign = is_sign(letter);
        let stays = parts.last().is_some_and(|part| {
            let opened = part.chars().all(opens);
            let long = part.chars().count() >= LONGEST_CELL;
            follows(letter) || opened || !sign && !signs && !long
        });
        signs = sign;
        match parts.last_mut().filter(|_| stays) {
            Some(part) => part.push(letter),
            None => parts.push(letter.to_string()),
        }
    }
    parts
}

fn share_out(texts: &[String], start: u32, end: u32) -> Vec<Piece> {
    let count = |text: &String| u32::try_from(text.chars().count()).unwrap_or(u32::MAX);
    let all = u64::from(texts.iter().map(count).sum::<u32>().max(1));
    let lasts = u64::from(end.saturating_sub(start));
    let mut before = 0_u64;
    let at = |letters: u64| start + u32::try_from(lasts * letters / all).unwrap_or_default();
    texts
        .iter()
        .map(|text| {
            let from = at(before);
            before += u64::from(count(text));
            Piece {
                text: text.clone(),
                start: from,
                end: at(before),
            }
        })
        .collect()
}

#[must_use]
pub fn cells(units: &[Unit], back: bool) -> Vec<Cell> {
    let mut cells: Vec<Cell> = Vec::new();
    let mut from = 0;
    for at in 0..units.len() {
        if units[at].joined && at + 1 < units.len() {
            continue;
        }
        let run = &units[from..=at];
        from = at + 1;
        let first = cells.len();
        if run.iter().any(|unit| unit.text.chars().any(is_joined)) {
            let text = run
                .iter()
                .map(|unit| unit.text.as_str())
                .collect::<String>();
            let words = text
                .split_whitespace()
                .map(str::to_owned)
                .collect::<Vec<_>>();
            let (start, end) = (run[0].start, units[at].end);
            cells.extend(share_out(&words, start, end).into_iter().map(|piece| Cell {
                pieces: vec![piece],
                space: true,
                held: false,
            }));
            continue;
        }
        let mut open = false;
        for unit in run {
            let words = unit.text.split_whitespace().map(parts).collect::<Vec<_>>();
            let texts = words.iter().flatten().cloned().collect::<Vec<_>>();
            let mut pieces = share_out(&texts, unit.start, unit.end).into_iter();
            for (word, parts) in words.iter().enumerate() {
                if word > 0 {
                    open = false;
                    if let Some(last) = cells.last_mut() {
                        last.space = true;
                    }
                }
                for piece in pieces.by_ref().take(parts.len()) {
                    let sign = piece.text.chars().any(is_sign);
                    let lasts = piece.end.saturating_sub(piece.start);
                    let held = sign && !back && unit.end_known && lasts >= HELD;
                    match cells
                        .last_mut()
                        .filter(|_| open && !sign && parts.len() == 1)
                    {
                        Some(cell) => cell.pieces.push(piece),
                        None => cells.push(Cell {
                            pieces: vec![piece],
                            space: false,
                            held,
                        }),
                    }
                    open = !sign && parts.len() == 1;
                }
            }
        }
        if let Some(last) = cells.last_mut() {
            last.space = true;
        }
        if let [cell] = &mut cells[first..] {
            cell.held = !back
                && run.iter().all(|unit| unit.end_known)
                && cell.end().saturating_sub(cell.start()) >= HELD
                && (1..=MOST_HELD).contains(&cell.letters());
        }
    }
    if let Some(last) = cells.last_mut() {
        last.space = false;
    }
    cells
}

fn part(at: u32, start: f32, lasts: f32) -> f32 {
    #[expect(clippy::cast_precision_loss, reason = "milliseconds of a song")]
    let at = at as f32;
    ((at - start) / lasts.max(1.0)).clamp(0.0, 1.0)
}

fn sprung(after: f32, lasts: f32) -> f32 {
    let turned = std::f32::consts::TAU * after.max(0.0) / lasts;
    (1.0 + turned).mul_add(-(-turned).exp(), 1.0)
}

impl Swell {
    pub const MOST: f32 = 0.14;
}

impl Piece {
    #[must_use]
    #[expect(clippy::cast_precision_loss, reason = "milliseconds of a song")]
    pub fn sung(&self, at: u32) -> f32 {
        if at >= self.end {
            return 1.0;
        }
        let lasts = self.end.saturating_sub(self.start) as f32;
        part(at, self.start as f32, lasts)
    }
}

impl Cell {
    #[must_use]
    pub fn is_backwards(&self) -> Option<bool> {
        self.pieces
            .iter()
            .flat_map(|piece| piece.text.chars())
            .find(|letter| letter.is_alphabetic())
            .map(is_backwards)
    }

    #[must_use]
    #[expect(clippy::cast_precision_loss, reason = "milliseconds of a song")]
    pub fn lift(&self, at: u32) -> f32 {
        let lasts = self.end().saturating_sub(self.start()) as f32;
        let left = 1.0 - part(at, self.start() as f32, lasts.max(1_000.0));
        0.05 * (left * left).mul_add(-left, 1.0)
    }

    #[must_use]
    pub fn start(&self) -> u32 {
        self.pieces.first().map_or(0, |piece| piece.start)
    }

    #[must_use]
    pub fn end(&self) -> u32 {
        self.pieces.last().map_or(0, |piece| piece.end)
    }

    #[must_use]
    pub fn letters(&self) -> usize {
        self.pieces
            .iter()
            .flat_map(|piece| piece.text.chars())
            .filter(|letter| !follows(*letter))
            .count()
    }

    #[must_use]
    #[expect(clippy::cast_precision_loss, reason = "a few letters")]
    pub fn glyphs(&self, at: u32) -> Vec<(String, f32)> {
        let mut all: Vec<(String, f32)> = Vec::new();
        for piece in &self.pieces {
            let mut glyphs: Vec<String> = Vec::new();
            for letter in piece.text.chars() {
                match glyphs.last_mut().filter(|_| follows(letter)) {
                    Some(glyph) => glyph.push(letter),
                    None => glyphs.push(letter.to_string()),
                }
            }
            let (count, sung) = (glyphs.len() as f32, piece.sung(at));
            all.extend(glyphs.into_iter().enumerate().map(|(place, glyph)| {
                let share = sung.mul_add(count, -(place as f32)).clamp(0.0, 1.0);
                (glyph, share)
            }));
        }
        all
    }

    #[must_use]
    #[expect(clippy::cast_precision_loss, reason = "milliseconds and a few letters")]
    pub fn swell(&self, letter: usize, at: u32) -> Swell {
        if !self.held {
            return Swell::default();
        }
        let lasts = self.end().saturating_sub(self.start()) as f32 / 1_000.0;
        let passed = at.saturating_sub(self.start()) as f32 / 1_000.0;
        let count = self.letters().max(1) as f32;
        let each = lasts / count;
        let spring = lasts.min(3.0);
        let after = (letter as f32 + 1.0).mul_add(-(0.4 * each).min(0.4), passed);
        let comes = sprung(after, spring);
        let wave = comes * (1.0 - sprung(2.0f32.mul_add(-each.min(lasts / 4.0), after), spring));
        let grows = Swell::MOST * (lasts - 1.0).clamp(0.35, 1.0) * wave;
        let middle = letter as f32 - (count - 1.0) / 2.0;
        Swell {
            grows,
            lifts: 0.05f32.mul_add(comes, 0.35 * grows),
            parts: 0.55 * middle * grows,
        }
    }
}

impl Line {
    #[must_use]
    pub fn is_backwards(&self) -> bool {
        self.text()
            .chars()
            .find(|letter| letter.is_alphabetic())
            .is_some_and(is_backwards)
    }

    #[must_use]
    pub fn stirs(&self, at: u32, moves: bool, step: u32) -> Option<u32> {
        let moving = |cells: &[Cell]| {
            let next = |cell: &Cell| {
                let end = cell.end() + if cell.held { SETTLES } else { 0 };
                let done = end.max(cell.start() + RISES);
                let step = if at < end { step } else { 3 * step };
                (at < done).then(|| cell.start().max(at + step))
            };
            cells.iter().filter_map(next).min()
        };
        let calm = |units: &[Unit]| {
            let still = units.iter().find(|unit| at < unit.end)?;
            let starts = units.iter().map(|unit| unit.start.saturating_add(1));
            let next = starts.filter(|start| *start > at).min();
            let soon = (still.start < at).then(|| at.saturating_add(CALM));
            next.into_iter().chain(soon).min()
        };
        let next = if moves {
            [
                moving(&cells(&self.units, false)),
                moving(&cells(&self.back, true)),
            ]
        } else {
            [calm(&self.units), calm(&self.back)]
        };
        next.into_iter().flatten().min()
    }
}
