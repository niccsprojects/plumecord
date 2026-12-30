use std::collections::HashMap;

use crate::same::{Wanted, fold};
use crate::{File, Lyrics, Timing, rushed};

const VOTES: u32 = 3_500;
const ALIKE: u32 = 200;
const LEAST: usize = 6;
const THIRD: usize = 3;
const EIGHTH: usize = 8;
const LOOSE: u32 = 350;
const MOST: i32 = 2_500;
const SMALL: u32 = 150;
const ALONE: u32 = 400;
const CROWD: usize = 3;
const HASTY: usize = 12;

pub struct Version {
    pub direct: bool,
    pub timing: Timing,
    file: File,
    length: u32,
    rushed: usize,
    lines: Vec<((String, usize), u32)>,
}

fn lines(lyrics: &Lyrics) -> Vec<((String, usize), u32)> {
    let mut seen: HashMap<String, usize> = HashMap::new();
    lyrics
        .lines
        .iter()
        .map(|line| (fold(&line.text()), line.start))
        .filter(|(text, _)| !text.is_empty())
        .map(|(text, start)| {
            let count = seen.entry(text.clone()).or_default();
            *count += 1;
            ((text, *count), start)
        })
        .collect()
}

fn middle(numbers: &mut [i32]) -> i32 {
    numbers.sort_unstable();
    numbers[numbers.len() / 2]
}

impl Version {
    pub fn new(file: File, length: u32) -> Option<Self> {
        let lyrics = file.read()?;
        let timed = lyrics.timing != Timing::None;
        Some(Self {
            direct: false,
            timing: lyrics.timing,
            lines: if timed { lines(&lyrics) } else { Vec::new() },
            rushed: rushed(lyrics.lines.iter().map(|line| line.units.as_slice())),
            file,
            length,
        })
    }

    fn later(&self, than: &Self, part: usize) -> Option<i32> {
        let theirs = than
            .lines
            .iter()
            .map(|(line, start)| (line, *start))
            .collect::<HashMap<_, _>>();
        let mut apart = self
            .lines
            .iter()
            .filter_map(|(line, start)| {
                let start = i64::from(*start) - i64::from(*theirs.get(line)?);
                i32::try_from(start).ok()
            })
            .collect::<Vec<_>>();
        if apart.len() < LEAST || apart.len() * part < self.lines.len().min(than.lines.len()) {
            return None;
        }
        let by = middle(&mut apart);
        let mut loose = apart
            .iter()
            .map(|one| one.saturating_sub(by).saturating_abs())
            .collect::<Vec<_>>();
        (middle(&mut loose).unsigned_abs() <= LOOSE).then_some(by)
    }

    fn copies(&self, other: &Self) -> bool {
        self.lines.len() == other.lines.len()
            && self
                .lines
                .iter()
                .zip(&other.lines)
                .all(|((_, ours), (_, theirs))| ours.abs_diff(*theirs) <= 20)
    }
}

fn agreed(votes: &[i32]) -> Option<i32> {
    let around = |vote: i32| {
        votes
            .iter()
            .copied()
            .filter(|other| other.abs_diff(vote) <= ALIKE)
            .collect::<Vec<_>>()
    };
    let most = votes.iter().map(|vote| around(*vote).len()).max()?;
    let first = around(0);
    if most < 2 || first.len() == most {
        return Some(first)
            .filter(|first| first.len() > 1)
            .map(|mut first| middle(&mut first));
    }
    let mut best = votes
        .iter()
        .map(|vote| around(*vote))
        .find(|around| around.len() == most)?;
    Some(middle(&mut best))
}

fn many(votes: &[i32], right: i32) -> bool {
    let near = votes
        .iter()
        .filter(|vote| vote.abs_diff(right) <= LOOSE.min(vote.unsigned_abs()));
    near.count() >= CROWD
}

fn votes(versions: &[Version], later: &[Option<i32>], wanted: &Wanted) -> Vec<i32> {
    let mut votes: Vec<usize> = Vec::new();
    for at in 0..versions.len() {
        let new = !votes
            .iter()
            .any(|vote| versions[*vote].copies(&versions[at]));
        if new && later[at].is_some() && wanted.far(versions[at].length) <= VOTES {
            votes.push(at);
        }
    }
    votes.iter().filter_map(|at| later[*at]).collect()
}

fn strays(versions: &[Version], best: usize, wanted: &Wanted) -> Vec<(u32, i32)> {
    let own = &versions[best];
    let mut others: Vec<&Version> = Vec::new();
    let mut starts = Vec::new();
    for version in versions {
        let known = version.copies(own) || others.iter().any(|other| other.copies(version));
        if known || wanted.far(version.length) > VOTES {
            continue;
        }
        if let Some(by) = version.later(own, THIRD) {
            others.push(version);
            starts.push(
                version
                    .lines
                    .iter()
                    .map(|(line, start)| (line, i64::from(*start) - i64::from(by)))
                    .collect::<HashMap<_, _>>(),
            );
        }
    }
    let moves = |(line, start): &((String, usize), u32)| {
        let mut apart = starts
            .iter()
            .filter_map(|starts| i32::try_from(starts.get(line)? - i64::from(*start)).ok())
            .collect::<Vec<_>>();
        if apart.len() < CROWD {
            return None;
        }
        let by = middle(&mut apart);
        let near = apart.iter().filter(|one| one.abs_diff(by) <= ALIKE).count();
        let agreed = near >= CROWD && near * 3 >= apart.len() * 2;
        let far = (ALONE..=MOST.unsigned_abs()).contains(&by.unsigned_abs());
        (agreed && far).then_some((*start, by))
    };
    own.lines.iter().filter_map(moves).collect()
}

pub fn set_right(file: &mut File, versions: &[Version], wanted: &Wanted) {
    let Some(own) = Version::new(file.clone(), 0) else {
        return;
    };
    let later = versions
        .iter()
        .map(|version| version.later(&own, EIGHTH))
        .collect::<Vec<_>>();
    let mut votes = votes(versions, &later, wanted);
    votes.insert(0, 0);
    file.shift = agreed(&votes)
        .filter(|right| (ALONE..=MOST.unsigned_abs()).contains(&right.unsigned_abs()))
        .filter(|right| many(&votes, *right))
        .unwrap_or_default();
}

pub fn pick(mut versions: Vec<Version>, wanted: &Wanted) -> Option<File> {
    let timing = versions
        .iter()
        .filter(|version| wanted.close(version.length))
        .map(|version| version.timing)
        .max()?;
    let mut fits = (0..versions.len())
        .filter(|at| versions[*at].timing == timing && wanted.close(versions[*at].length))
        .collect::<Vec<_>>();
    fits.sort_by_key(|at| {
        let Version { direct, length, .. } = versions[*at];
        (!wanted.same(length), !direct, wanted.far(length))
    });
    let first = &versions[*fits.first()?];
    let later = versions
        .iter()
        .map(|version| version.later(first, THIRD))
        .collect::<Vec<_>>();
    let votes = votes(&versions, &later, wanted);
    let right = agreed(&votes)
        .filter(|right| right.abs() <= MOST)
        .filter(|right| right.unsigned_abs() <= ALIKE || many(&votes, *right));
    let off = |at: usize| right.zip(later[at]).map(|(right, later)| right - later);
    let step = |at: usize| off(at).map(|off| off.unsigned_abs() / SMALL);
    let nearest = fits
        .iter()
        .copied()
        .min_by_key(|at| step(*at).unwrap_or(u32::MAX))?;
    let hasty = versions[nearest].rushed;
    let best = fits
        .iter()
        .copied()
        .filter(|at| step(*at).is_some() && step(*at) == step(nearest))
        .min_by_key(|at| versions[*at].rushed)
        .filter(|at| hasty >= HASTY && versions[*at].rushed * 5 <= hasty * 3)
        .unwrap_or(nearest);
    let shift = off(best).filter(|off| off.unsigned_abs() >= SMALL);
    let moved = strays(&versions, best, wanted);
    let mut file = versions.swap_remove(best).file;
    file.moved = moved;
    file.shift = shift.unwrap_or_default();
    Some(file)
}
