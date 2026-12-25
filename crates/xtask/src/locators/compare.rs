use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

use clap::Args;
use serde::Serialize;

use super::binary::{Binary, parallel};
use super::body::{Body, Step, align, likeness};
use super::rank::{self, Anchors};
use super::{Row, join, load, parse_rows};
use crate::XtaskError;
use crate::sunbird::{io_err, root};

const ALIKE: f64 = 0.75;
const TWIN: f64 = 0.6;
const HALF: f64 = 0.45;
const LEAD: f64 = 0.15;
const REWRITTEN: f64 = 0.35;
const SMALL: usize = 8;
const AROUND: usize = 8;
const CANDIDATES: usize = 12;
const SCANNED: usize = 8;
const TELLING: u64 = 0x10;
const FIRST_CODE: u64 = 0x40_0000;

#[derive(Debug, Args)]
pub struct CompareArgs {
    #[arg(long, help = "A Discord.exe the locators and hooks are known to fit")]
    pub from: PathBuf,
    #[arg(long, help = "The new Discord.exe")]
    pub to: PathBuf,
    #[arg(
        long,
        value_delimiter = ',',
        help = "Only these locators, by their check name"
    )]
    pub only: Vec<String>,
    #[arg(
        long,
        help = "An already built sigscan, instead of building one from the patched tree"
    )]
    pub sigscan: Option<PathBuf>,
    #[arg(long, help = "Saved `sigscan check` output of the old exe")]
    pub from_check: Option<PathBuf>,
    #[arg(long, help = "Saved `sigscan check` output of the new exe")]
    pub to_check: Option<PathBuf>,
    #[arg(
        long,
        help = "Report directory, defaults to target/discord-compare in the repository root"
    )]
    pub out: Option<PathBuf>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Value {
    Code(u64),
    Number(u64),
    Word(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub path: String,
    pub value: Value,
}

#[derive(Default)]
struct Level {
    path: String,
    group: String,
    groups: usize,
    key: Option<String>,
    index: usize,
    valued: bool,
}

impl Level {
    fn joined(&self, name: &str) -> String {
        if self.path.is_empty() {
            name.to_owned()
        } else {
            format!("{}.{name}", self.path)
        }
    }

    fn next(&mut self) -> String {
        let name = self.key.take().unwrap_or_else(|| {
            self.index += 1;
            let dot = if self.group.is_empty() { "" } else { "." };
            format!("{}{dot}#{}", self.group, self.index)
        });
        self.joined(&name)
    }

    fn current(&self) -> String {
        self.key
            .as_ref()
            .map_or_else(|| self.path.clone(), |key| self.joined(key))
    }

    fn open(&mut self) -> Self {
        let valued = self.key.is_some();
        let group = if valued {
            String::new()
        } else {
            self.groups += 1;
            format!("{}({})", self.group, self.groups)
        };
        Self {
            group,
            path: if valued {
                self.next()
            } else {
                self.path.clone()
            },
            valued: valued || self.valued,
            ..Self::default()
        }
    }
}

fn number(word: &str, keyed: bool) -> Option<u64> {
    if let Some(digits) = word.strip_prefix("0x") {
        return u64::from_str_radix(digits, 16).ok();
    }
    let hexadecimal = word
        .bytes()
        .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte));
    (hexadecimal && (keyed || word.as_bytes()[0].is_ascii_digit()))
        .then(|| u64::from_str_radix(word, 16).ok())
        .flatten()
}

#[must_use]
pub fn entries(detail: &str) -> Vec<Entry> {
    let mut out = Vec::<Entry>::new();
    let mut levels = vec![Level::default()];
    let mut rest = detail;
    while let Some(first) = rest.chars().next() {
        let word = rest
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .unwrap_or(rest.len());
        if word == 0 {
            rest = &rest[first.len_utf8()..];
            match first {
                '{' | '[' | '(' => {
                    let inner = levels.last_mut().map_or_default(Level::open);
                    levels.push(inner);
                }
                '}' | ']' | ')' if levels.len() > 1 => {
                    levels.pop();
                }
                _ => {}
            }
            continue;
        }
        let (text, after) = rest.split_at(word);
        rest = after;
        let Some(level) = levels.last_mut() else {
            break;
        };
        if let Some(after) = rest.strip_prefix(':')
            && !after.starts_with(':')
        {
            rest = after;
            level.key = Some(text.to_owned());
            continue;
        }
        if text == "moved" && rest.starts_with(')') || text == "args" || text == "bytes" {
            let relocated = text != "args";
            if let Some(last) = out.last_mut()
                && matches!(last.value, Value::Number(_))
            {
                if relocated {
                    out.pop();
                } else {
                    "args".clone_into(&mut last.path);
                }
            }
            continue;
        }
        let keyed = level.key.is_some() || level.valued;
        let value = match number(text, keyed) {
            Some(value) if value >= FIRST_CODE => Value::Code(value),
            Some(value) => Value::Number(value),
            None if keyed || text.starts_with(|c: char| c.is_ascii_uppercase()) => {
                Value::Word(text.to_owned())
            }
            None => continue,
        };
        let path = if matches!(value, Value::Word(_)) && rest.trim_start().starts_with(['{', '(']) {
            level.current()
        } else {
            level.next()
        };
        out.push(Entry { path, value });
    }
    out
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    Missing,
    SomethingElse,
    ChangedShape,
    StillMissing,
    MovedOnly,
    Same,
}

impl Verdict {
    const ALL: [Self; 6] = [
        Self::Missing,
        Self::SomethingElse,
        Self::ChangedShape,
        Self::StillMissing,
        Self::MovedOnly,
        Self::Same,
    ];

    #[must_use]
    pub const fn title(self) -> &'static str {
        match self {
            Self::Missing => "Missing",
            Self::SomethingElse => "Found, but probably something else",
            Self::ChangedShape => "Changed shape",
            Self::StillMissing => "Missing on both builds",
            Self::MovedOnly => "Moved only",
            Self::Same => "Same",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub struct Finding {
    pub verdict: Verdict,
    pub text: String,
}

fn finding(verdict: Verdict, text: impl Into<String>) -> Finding {
    Finding {
        verdict,
        text: text.into(),
    }
}

#[derive(Debug, Serialize)]
pub struct Compared {
    pub name: String,
    pub verdict: Verdict,
    pub findings: Vec<Finding>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub unseen: Vec<String>,
    pub from: String,
    pub to: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fixed {
    pub locator: String,
    pub name: String,
    pub at: i64,
}

#[must_use]
pub fn parse_fixed(text: &str) -> Vec<Fixed> {
    text.lines()
        .filter_map(|line| {
            let mut parts = line.split('\t');
            let (locator, name, at) = (parts.next()?, parts.next()?, parts.next()?);
            Some(Fixed {
                locator: locator.to_owned(),
                name: name.to_owned(),
                at: i64::from_str_radix(at.trim_start_matches("0x"), 16).ok()?,
            })
        })
        .collect()
}

type Moved = BTreeMap<(i64, i64), usize>;

struct Pair {
    old: Body,
    new: Body,
    aligned: Vec<(usize, usize)>,
    alike: f64,
}

impl Pair {
    fn read(old: &Binary, new: &Binary, from: u64, to: u64) -> Option<Self> {
        let old = Body::read(old, from)?;
        let new = Body::read(new, to)?;
        let aligned = align(&old.steps, &new.steps);
        let alike = likeness(aligned.len(), old.steps.len(), new.steps.len());
        Some(Self {
            old,
            new,
            aligned,
            alike,
        })
    }

    fn moved(&self, out: &mut Moved) {
        for &(left, right) in &self.aligned {
            let (left, right) = (&self.old.steps[left], &self.new.steps[right]);
            if let (Some(from), Some(to)) = (left.offset, right.offset) {
                *out.entry((from, to)).or_default() += 1;
            }
            if let (Some(from), Some(to)) = (left.number, right.number) {
                *out.entry((from.cast_signed(), to.cast_signed()))
                    .or_default() += 1;
            }
        }
    }

    fn unchanged(&self) -> bool {
        self.old.steps.len() == self.new.steps.len()
            && self.aligned.len() == self.old.steps.len()
            && self.aligned.iter().all(|&(left, right)| {
                let (left, right) = (&self.old.steps[left], &self.new.steps[right]);
                left.offset == right.offset && left.number == right.number
            })
    }

    fn place(&self, from: u64) -> Place {
        let at = self
            .old
            .steps
            .partition_point(|step| step.ip <= from)
            .saturating_sub(1);
        let mapped = |at: usize| {
            self.aligned
                .binary_search_by_key(&at, |pair| pair.0)
                .ok()
                .map(|found| self.aligned[found].1)
        };
        if let Some(new) = mapped(at) {
            return Place::At(self.new.steps[new].ip);
        }
        let below = (0..at).rev().find_map(mapped);
        let above = (at + 1..self.old.steps.len()).find_map(mapped);
        Place::Between(
            below.map_or(self.new.start, |at| self.new.steps[at].ip),
            above.map_or(u64::MAX, |at| self.new.steps[at].ip),
        )
    }
}

enum Place {
    At(u64),
    Between(u64, u64),
}

fn percent(value: f64) -> String {
    format!("{:.0} %", value * 100.0)
}

type Pairs = HashMap<(u64, u64), Pair>;
type Twins = HashMap<u64, (u64, f64)>;

fn site(path: &str, pair: &Pair, from: u64, to: u64, out: &mut Vec<Finding>) {
    let expected = match pair.place(from) {
        Place::At(at) => {
            let steps = &pair.new.steps;
            let found = steps
                .partition_point(|step| step.ip <= to)
                .saturating_sub(1);
            if steps.get(found).is_some_and(|step| step.ip == at) {
                return;
            }
            format!("{at:#x}")
        }
        Place::Between(below, above) => {
            if (below..=above).contains(&to) {
                return;
            }
            format!("between {below:#x} and {above:#x}")
        }
    };
    let around = |steps: &[Step], at: u64| {
        let at = steps.partition_point(|step| step.ip <= at);
        steps[at.saturating_sub(AROUND)..(at + AROUND).min(steps.len())].to_vec()
    };
    let (left, right) = (around(&pair.old.steps, from), around(&pair.new.steps, to));
    let alike = likeness(align(&left, &right).len(), left.len(), right.len());
    if alike >= ALIKE {
        return;
    }
    out.push(finding(
        Verdict::SomethingElse,
        format!(
            "{path}: the place {to:#x} is not where {from:#x} went, which is {expected}. Around it only {} is the same",
            percent(alike)
        ),
    ));
}

fn values(
    old: &BTreeMap<String, Value>,
    new: &BTreeMap<String, Value>,
    moved: &Moved,
    out: &mut Vec<Finding>,
) {
    let (before, after) = (places(old), places(new));
    let listed = before.keys().chain(after.keys()).collect::<BTreeSet<_>>();
    for path in listed {
        let count = |places: &BTreeMap<&str, usize>| places.get(path).copied().unwrap_or_default();
        let (count, now) = (count(&before), count(&after));
        if now != count {
            let name = if path.is_empty() { "result" } else { *path };
            out.push(finding(
                Verdict::ChangedShape,
                format!("{name}: {now} places instead of {count}"),
            ));
        }
    }
    let paths = old.keys().chain(new.keys()).collect::<BTreeSet<_>>();
    for path in paths {
        let name = if path.is_empty() { "result" } else { path };
        let shape = |text: String| finding(Verdict::ChangedShape, format!("{name}: {text}"));
        match (old.get(path), new.get(path)) {
            (Some(Value::Number(from)), Some(Value::Number(to))) if from != to => {
                out.push(number_changed(path, *from, *to, moved));
            }
            (Some(Value::Word(from)), Some(Value::Word(to))) if from != to => {
                out.push(shape(format!("{to} instead of {from}")));
            }
            (Some(from), Some(to)) if kind(from) != kind(to) => {
                out.push(shape(format!("{} instead of {}", show(to), show(from))));
            }
            (Some(Value::Word(word)), None) if word != "Some" && word != "None" => {
                out.push(shape(format!("{word} is gone")));
            }
            (None, Some(Value::Word(word))) if word != "Some" && word != "None" => {
                out.push(shape(format!("{word} is new")));
            }
            _ => {}
        }
    }
}

struct Compare<'a> {
    old: &'a Binary,
    new: &'a Binary,
    pairs: &'a Pairs,
    twins: &'a Twins,
    fixed: &'a [Fixed],
}

fn start(binary: &Binary, at: u64) -> u64 {
    binary.ranges_at(at).first().map_or(at, |&(start, _)| start)
}

fn code(old: &Binary, new: &Binary, row: &Row, other: &Row) -> Vec<(u64, u64)> {
    let right = by_path(&other.detail);
    by_path(&row.detail)
        .iter()
        .filter_map(|(path, value)| match (value, right.get(path)) {
            (Value::Code(from), Some(Value::Code(to)))
                if old.is_code(*from) && new.is_code(*to) =>
            {
                Some((start(old, *from), start(new, *to)))
            }
            _ => None,
        })
        .collect()
}

fn by_path(detail: &str) -> BTreeMap<String, Value> {
    entries(detail)
        .into_iter()
        .map(|entry| (entry.path, entry.value))
        .collect()
}

fn scanned(old: &Binary, new: &Binary, wanted: &[u32]) -> HashMap<u32, Vec<u32>> {
    let targets = wanted
        .iter()
        .map(|&func| (func, old.funcs[func as usize].size, old.grams(func)))
        .collect::<Vec<_>>();
    let near = |left: u64, right: u64| left * 5 >= right * 2 && right * 5 >= left * 2;
    let all = (0..u32::try_from(new.funcs.len()).unwrap_or(u32::MAX))
        .filter(|&func| {
            let size = new.funcs[func as usize].size;
            targets.iter().any(|(_, target, _)| near(*target, size))
        })
        .collect::<Vec<_>>();
    let mut found = HashMap::<u32, Vec<(f64, u32)>>::new();
    let scores = parallel(&all, |&func| {
        let size = new.funcs[func as usize].size;
        let grams = new.grams(func);
        targets
            .iter()
            .filter(|(_, target, _)| near(*target, size))
            .filter_map(|(target, _, wanted)| {
                let score = rank::jaccard(wanted, &grams)?;
                (score >= 0.3).then_some((*target, score, func))
            })
            .collect::<Vec<_>>()
    });
    for (target, score, func) in scores.into_iter().flatten() {
        let best = found.entry(target).or_default();
        let at = best.partition_point(|&(known, _)| known >= score);
        best.insert(at, (score, func));
        best.truncate(SCANNED);
    }
    found
        .into_iter()
        .map(|(target, best)| (target, best.into_iter().map(|(_, func)| func).collect()))
        .collect()
}

fn twins(old: &Binary, new: &Binary, wanted: &[u32]) -> Twins {
    let anchors = Anchors::new(old, new, &[]);
    let scanned = scanned(old, new, wanted);
    parallel(wanted, |&func| {
        let from = old.funcs[func as usize].start;
        let body = Body::read(old, from)?;
        rank::rank(old, new, &anchors, func, CANDIDATES)
            .into_iter()
            .map(|ranked| ranked.func)
            .chain(scanned.get(&func).into_iter().flatten().copied())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .filter_map(|candidate| {
                let to = new.funcs[candidate as usize].start;
                let other = Body::read(new, to)?;
                let pairs = align(&body.steps, &other.steps).len();
                Some((to, likeness(pairs, body.steps.len(), other.steps.len())))
            })
            .max_by(|left, right| left.1.total_cmp(&right.1))
            .map(|twin| (from, twin))
    })
    .into_iter()
    .flatten()
    .collect()
}

impl Compare<'_> {
    fn function(&self, path: &str, pair: &Pair, entered: bool, out: &mut Vec<Finding>) {
        let (old, new) = (&pair.old, &pair.new);
        let shown = |at: u64| format!("{at:#x}");
        if pair.alike < ALIKE && old.steps.len() >= SMALL {
            let twin = self.twins.get(&old.start).copied().filter(|&(at, alike)| {
                at != new.start && alike >= TWIN && alike >= pair.alike + LEAD
            });
            if let Some((at, alike)) = twin {
                let wrapped = new.calls(at);
                let related = wrapped || pair.alike >= HALF;
                out.push(finding(
                    if related {
                        Verdict::ChangedShape
                    } else {
                        Verdict::SomethingElse
                    },
                    if wrapped {
                        format!(
                            "{path}: {} now runs before the old function, which is at {} ({} alike)",
                            shown(new.start),
                            shown(at),
                            percent(alike)
                        )
                    } else {
                        format!(
                            "{path}: {} is only {} like the old function {}, {} is {} like it",
                            shown(new.start),
                            percent(pair.alike),
                            shown(old.start),
                            shown(at),
                            percent(alike)
                        )
                    },
                ));
                if !related {
                    return;
                }
            } else if pair.alike < REWRITTEN {
                out.push(finding(
                    Verdict::ChangedShape,
                    format!(
                        "{path}: {} is only {} like {}, {} bytes instead of {}, and nothing else is closer",
                        shown(new.start),
                        percent(pair.alike),
                        shown(old.start),
                        new.size,
                        old.size
                    ),
                ));
            }
        }
        if entered && old.arguments != new.arguments {
            out.push(finding(
                Verdict::ChangedShape,
                format!(
                    "{path}: {} reads other arguments, {} instead of {}",
                    shown(new.start),
                    new.arguments.describe(),
                    old.arguments.describe()
                ),
            ));
        }
    }

    fn row(&self, row: &Row, other: Option<&Row>) -> Compared {
        let mut findings = Vec::new();
        let mut unseen = Vec::new();
        match other {
            Some(other) if row.ok && other.ok => {
                unseen = self.found(row, other, &mut findings);
            }
            Some(other) if !row.ok && other.ok => {
                findings.push(finding(Verdict::MovedOnly, "missed the old build"));
            }
            other => {
                let why =
                    other.map_or_else(|| "not reported".to_owned(), |other| other.detail.clone());
                if row.ok {
                    findings.push(finding(Verdict::Missing, why));
                    self.suggestions(row, &mut findings);
                } else {
                    findings.push(finding(Verdict::StillMissing, why));
                }
            }
        }
        findings.sort_by_key(|finding| finding.verdict);
        findings.dedup();
        Compared {
            name: row.name.clone(),
            verdict: findings
                .first()
                .map_or(Verdict::Same, |finding| finding.verdict),
            findings,
            unseen,
            from: row.detail.clone(),
            to: other.map_or_else(String::new, |other| other.detail.clone()),
        }
    }

    fn suggestions(&self, row: &Row, out: &mut Vec<Finding>) {
        let mut seen = BTreeSet::new();
        for entry in entries(&row.detail) {
            let Value::Code(at) = entry.value else {
                continue;
            };
            if !self.old.is_code(at) || !seen.insert(self.old.func_at(at)) {
                continue;
            }
            if let Some(&(to, alike)) = self.twins.get(&start(self.old, at)) {
                out.push(finding(
                    Verdict::Missing,
                    format!(
                        "{}: the function around {at:#x} looks like {to:#x} now ({} alike)",
                        entry.path,
                        percent(alike)
                    ),
                ));
            }
        }
    }

    fn found(&self, row: &Row, other: &Row, out: &mut Vec<Finding>) -> Vec<String> {
        let (left, right) = (by_path(&row.detail), by_path(&other.detail));
        let mut moved = Moved::new();
        let mut seen = HashSet::new();
        let mut same = true;
        for (path, value) in &left {
            let (Value::Code(from), Some(Value::Code(to))) = (value, right.get(path)) else {
                continue;
            };
            let (from, to) = (*from, *to);
            if !self.old.is_code(from) || !self.new.is_code(to) {
                continue;
            }
            let key = (start(self.old, from), start(self.new, to));
            let Some(pair) = self.pairs.get(&key) else {
                continue;
            };
            let entered = (from, to) == key;
            if seen.insert((key, entered)) {
                pair.moved(&mut moved);
                same &= pair.unchanged();
                self.function(path, pair, entered, out);
            }
            if !entered {
                site(path, pair, from, to, out);
            }
        }
        values(&left, &right, &moved, out);
        let unseen = self.fixed(&row.name, &moved, out);
        if !same {
            let shifts = moved
                .iter()
                .filter(|((from, to), _)| from != to)
                .map(|((from, to), count)| (*count, *from, *to))
                .collect::<BTreeSet<_>>();
            out.push(finding(
                Verdict::MovedOnly,
                if shifts.is_empty() {
                    "the code is arranged differently".to_owned()
                } else {
                    format!(
                        "offsets and sizes that moved: {}",
                        shifts
                            .iter()
                            .rev()
                            .take(10)
                            .map(|(_, from, to)| format!("{from:#x} to {to:#x}"))
                            .collect::<Vec<_>>()
                            .join(", ")
                    )
                },
            ));
        }
        unseen
    }

    fn fixed(&self, name: &str, moved: &Moved, out: &mut Vec<Finding>) -> Vec<String> {
        let mut unseen = Vec::new();
        for fixed in self.fixed.iter().filter(|fixed| fixed.locator == name) {
            let stays = moved.get(&(fixed.at, fixed.at)).copied().unwrap_or(0);
            let goes = moved
                .iter()
                .filter(|((from, to), _)| *from == fixed.at && from != to)
                .max_by_key(|(_, count)| **count);
            if stays > 0 {
                continue;
            }
            if let Some(((_, to), count)) = goes {
                out.push(finding(
                    Verdict::ChangedShape,
                    format!(
                        "the hook reads {} at the fixed offset {:#x}, the code has it at {to:#x} now ({count} times)",
                        fixed.name, fixed.at
                    ),
                ));
            } else {
                unseen.push(format!("{} {:#x}", fixed.name, fixed.at));
            }
        }
        unseen
    }
}

fn places(values: &BTreeMap<String, Value>) -> BTreeMap<&str, usize> {
    let mut out = BTreeMap::new();
    for (path, value) in values {
        let (parent, last) = path.rsplit_once('.').unwrap_or(("", path));
        if last.starts_with('#') && matches!(value, Value::Code(_)) {
            *out.entry(parent).or_default() += 1;
        }
    }
    out
}

const fn kind(value: &Value) -> u8 {
    match value {
        Value::Code(_) => 0,
        Value::Number(_) => 1,
        Value::Word(_) => 2,
    }
}

fn show(value: &Value) -> String {
    match value {
        Value::Code(at) | Value::Number(at) => format!("{at:#x}"),
        Value::Word(word) => word.clone(),
    }
}

fn number_changed(path: &str, from: u64, to: u64, moved: &Moved) -> Finding {
    let seen = |to: u64| {
        moved
            .get(&(from.cast_signed(), to.cast_signed()))
            .copied()
            .unwrap_or(0)
    };
    let counted = |field: &str| field.ends_with("args") || matches!(field, "shipped" | "patched");
    if path.split('.').any(counted) {
        finding(
            Verdict::ChangedShape,
            format!("{path}: {to:#x} instead of {from:#x}"),
        )
    } else if seen(to) > 0 {
        finding(
            Verdict::MovedOnly,
            format!("{path}: {from:#x} moved to {to:#x}, the code agrees"),
        )
    } else if from >= TELLING && seen(from) > 0 {
        finding(
            Verdict::SomethingElse,
            format!(
                "{path}: read as {to:#x} instead of {from:#x}, but the code still uses {from:#x} ({} times)",
                seen(from)
            ),
        )
    } else {
        finding(
            Verdict::MovedOnly,
            format!("{path}: {from:#x} moved to {to:#x}, not seen in the compared code"),
        )
    }
}

#[derive(Debug, Serialize)]
pub struct Report {
    pub from: String,
    pub to: String,
    pub counts: BTreeMap<String, usize>,
    pub locators: Vec<Compared>,
    pub critical: Vec<String>,
    pub seconds: f64,
}

impl Report {
    #[must_use]
    pub fn fits(&self) -> bool {
        self.critical.is_empty() && self.work().next().is_none()
    }

    pub fn work(&self) -> impl Iterator<Item = &Compared> {
        self.locators
            .iter()
            .filter(|locator| locator.verdict <= Verdict::ChangedShape)
    }

    fn broken(&self) -> usize {
        self.locators
            .iter()
            .filter(|locator| locator.verdict <= Verdict::SomethingElse)
            .count()
    }
}

#[must_use]
pub fn compare(
    old: &Binary,
    new: &Binary,
    old_rows: &[Row],
    new_rows: &[Row],
    fixed: &[Fixed],
) -> Vec<Compared> {
    let by_name = new_rows
        .iter()
        .map(|row| (row.name.as_str(), row))
        .collect::<HashMap<_, _>>();
    let mut keys = old_rows
        .iter()
        .filter(|row| row.ok)
        .filter_map(|row| Some((row, *by_name.get(row.name.as_str())?)))
        .filter(|(_, other)| other.ok)
        .flat_map(|(row, other)| code(old, new, row, other))
        .collect::<Vec<_>>();
    keys.sort_unstable();
    keys.dedup();
    let pairs = keys
        .iter()
        .zip(parallel(&keys, |&(from, to)| {
            Pair::read(old, new, from, to)
        }))
        .filter_map(|(&key, pair)| Some((key, pair?)))
        .collect::<Pairs>();
    let missing = old_rows
        .iter()
        .filter(|row| row.ok && by_name.get(row.name.as_str()).is_none_or(|other| !other.ok))
        .flat_map(|row| row.fields.iter().map(|&(_, at)| at));
    let mut wanted = pairs
        .values()
        .filter(|pair| pair.alike < ALIKE)
        .map(|pair| pair.old.start)
        .chain(missing)
        .filter_map(|at| old.func_at(at))
        .collect::<Vec<_>>();
    wanted.sort_unstable();
    wanted.dedup();
    let compare = Compare {
        old,
        new,
        pairs: &pairs,
        twins: &twins(old, new, &wanted),
        fixed,
    };
    let mut out = parallel(old_rows, |row| {
        compare.row(row, by_name.get(row.name.as_str()).copied())
    });
    out.sort_by(|left, right| (left.verdict, &left.name).cmp(&(right.verdict, &right.name)));
    out
}

#[must_use]
pub fn markdown(report: &Report) -> String {
    let mut out = format!(
        "# Discord build comparison\n\n- from `{}`\n- to `{}`\n",
        report.from, report.to
    );
    for verdict in Verdict::ALL {
        let _ = writeln!(
            out,
            "- {}: {}",
            verdict.title(),
            report.counts.get(verdict.title()).copied().unwrap_or(0)
        );
    }
    if !report.critical.is_empty() {
        let _ = writeln!(
            out,
            "\nDiscord starts without Plumecord on the new build, these are critical and miss: {}",
            report.critical.join(", ")
        );
    }
    for verdict in Verdict::ALL {
        let of = report
            .locators
            .iter()
            .filter(|locator| locator.verdict == verdict)
            .collect::<Vec<_>>();
        if of.is_empty() {
            continue;
        }
        let _ = writeln!(out, "\n## {}\n", verdict.title());
        if verdict > Verdict::ChangedShape {
            let names = of
                .iter()
                .map(|locator| locator.name.as_str())
                .collect::<Vec<_>>();
            let _ = writeln!(out, "{}", names.join(", "));
            continue;
        }
        for locator in of {
            let _ = writeln!(out, "### {}\n", locator.name);
            for finding in locator
                .findings
                .iter()
                .filter(|finding| finding.verdict <= Verdict::ChangedShape)
            {
                let _ = writeln!(out, "- {}", finding.text);
            }
            out.push('\n');
        }
    }
    let unseen = report
        .locators
        .iter()
        .filter(|locator| !locator.unseen.is_empty())
        .map(|locator| format!("- {}: {}", locator.name, locator.unseen.join(", ")))
        .collect::<Vec<_>>();
    if !unseen.is_empty() {
        let _ = writeln!(
            out,
            "\n## Fixed offsets the compared code does not show\n\n{}",
            unseen.join("\n")
        );
    }
    out
}

fn saved(path: &Path) -> Result<Vec<Row>, XtaskError> {
    let text = fs::read_to_string(path).map_err(io_err(path.display().to_string()))?;
    let rows = parse_rows(&text);
    if rows.is_empty() {
        return Err(XtaskError::Discord(format!(
            "{} holds no `sigscan check` output",
            path.display()
        )));
    }
    Ok(rows)
}

fn told(sigscan: &Path, what: &str) -> Result<String, XtaskError> {
    let output = Command::new(sigscan)
        .arg(what)
        .output()
        .map_err(io_err(format!("running {}", sigscan.display())))?;
    if !output.status.success() || output.stdout.is_empty() {
        return Err(XtaskError::Discord(format!(
            "{} does not know `{what}`, it is older than this comparison",
            sigscan.display()
        )));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

pub struct Scanner {
    exe: PathBuf,
    critical: Vec<String>,
    fixed: Vec<Fixed>,
}

impl Scanner {
    pub fn new(built: Option<&Path>) -> Result<Self, XtaskError> {
        let exe = match built {
            Some(exe) => exe.to_path_buf(),
            None => super::sigscan()?.0,
        };
        Ok(Self {
            critical: told(&exe, "critical")?.lines().map(str::to_owned).collect(),
            fixed: parse_fixed(&told(&exe, "fixed")?),
            exe,
        })
    }
}

pub fn measure(args: &CompareArgs, scanner: &Scanner) -> Result<Report, XtaskError> {
    let clock = Instant::now();
    let rows = |exe: &Path, check: Option<&Path>| {
        check.map_or_else(|| super::check(&scanner.exe, exe), saved)
    };
    let (old_rows, new_rows, old, new) = std::thread::scope(|scope| {
        let old_rows = scope.spawn(|| rows(&args.from, args.from_check.as_deref()));
        let new_rows = scope.spawn(|| rows(&args.to, args.to_check.as_deref()));
        let old = scope.spawn(|| load(&args.from));
        let new = load(&args.to);
        (join(old_rows), join(new_rows), join(old), new)
    });
    let (mut old_rows, new_rows, old, new) = (old_rows?, new_rows?, old?, new?);
    if let Some(unknown) = args
        .only
        .iter()
        .find(|only| old_rows.iter().all(|row| &row.name != *only))
    {
        return Err(XtaskError::Discord(format!(
            "sigscan reports no locator named {unknown}"
        )));
    }
    old_rows.retain(|row| args.only.is_empty() || args.only.contains(&row.name));
    let locators = compare(&old, &new, &old_rows, &new_rows, &scanner.fixed);
    let mut counts = BTreeMap::<String, usize>::new();
    for locator in &locators {
        *counts
            .entry(locator.verdict.title().to_owned())
            .or_default() += 1;
    }
    Ok(Report {
        from: args.from.display().to_string(),
        to: args.to.display().to_string(),
        counts,
        critical: scanner
            .critical
            .iter()
            .filter(|name| !new_rows.iter().any(|row| row.ok && row.name == **name))
            .cloned()
            .collect(),
        locators,
        seconds: (clock.elapsed().as_secs_f64() * 10.0).round() / 10.0,
    })
}

pub fn write(report: &Report, out: &Path) -> Result<String, XtaskError> {
    fs::create_dir_all(out).map_err(io_err(out.display().to_string()))?;
    let text = markdown(report);
    let json = serde_json::to_string_pretty(report)?;
    for (name, body) in [("compare.md", &text), ("compare.json", &json)] {
        let path = out.join(name);
        fs::write(&path, body).map_err(io_err(path.display().to_string()))?;
    }
    Ok(text)
}

pub fn run(args: &CompareArgs) -> Result<(), XtaskError> {
    let report = measure(args, &Scanner::new(args.sigscan.as_deref())?)?;
    let out = args
        .out
        .clone()
        .unwrap_or_else(|| root().join("target/discord-compare"));
    println!("{}", write(&report, &out)?);
    println!("wrote {} in {} s", out.display(), report.seconds);
    match report.broken() {
        0 => Ok(()),
        broken => Err(XtaskError::WorkToDo(format!(
            "{broken} locators miss or probably hit something else"
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::pe;
    use super::*;

    const STEPS: u32 = 12;

    fn put(out: &mut Vec<u8>, opcode: [u8; 3], offset: u32) {
        out.extend(opcode);
        out.extend(offset.to_le_bytes());
    }

    fn copies(stack: u8, from: u32) -> Vec<u8> {
        let mut out = Vec::new();
        for word in 0..stack {
            out.extend([0x48, 0x8b, 0x44, 0x24, 0x28 + 8 * word]);
        }
        for index in 0..STEPS / 2 {
            put(&mut out, [0x48, 0x8b, 0x81], from + 8 * index);
            put(&mut out, [0x48, 0x89, 0x82], 0x210 + 8 * index);
        }
        out.push(0xc3);
        out
    }

    fn checks() -> Vec<u8> {
        let mut out = Vec::new();
        for index in 0..u8::try_from(STEPS).unwrap() {
            out.extend([0x83, 0x79, 8 * index, index + 1]);
        }
        out.push(0xc3);
        out
    }

    fn binary(code: &[(u32, Vec<u8>)]) -> Binary {
        Binary::parse(pe(code, code.len(), (0x2020, b"text"))).unwrap()
    }

    fn row(name: &str, detail: &str) -> Vec<Row> {
        parse_rows(&format!("ok    {name:<20} {detail}\n"))
    }

    fn compared(old: (&Binary, &str), new: (&Binary, &str), fixed: &[Fixed]) -> (Verdict, String) {
        let found = compare(
            old.0,
            new.0,
            &row("member row", old.1),
            &row("member row", new.1),
            fixed,
        );
        let texts = found[0]
            .findings
            .iter()
            .map(|finding| finding.text.as_str())
            .collect::<Vec<_>>();
        (found[0].verdict, texts.join("; "))
    }

    fn value<'a>(entries: &'a [Entry], path: &str) -> &'a Value {
        &entries
            .iter()
            .find(|entry| entry.path == path)
            .unwrap_or_else(|| panic!("no {path} in {entries:?}"))
            .value
    }

    #[test]
    fn a_result_is_read_by_its_field_names() {
        let found = entries(
            "0x14b116fd0 (18 bytes moved), size 0xc0, Layout { pre_filter: 20, shared: Some(a8), hand: None }, sites [148ef6068, 148d53b3d]",
        );
        assert_eq!(value(&found, "#1"), &Value::Code(0x1_4b11_6fd0));
        assert_eq!(value(&found, "pre_filter"), &Value::Number(0x20));
        assert_eq!(value(&found, "shared"), &Value::Word("Some".to_owned()));
        assert_eq!(value(&found, "hand"), &Value::Word("None".to_owned()));
        assert!(found.iter().all(|entry| entry.value != Value::Number(0x18)));
        assert_eq!(value(&found, "shared.#1"), &Value::Number(0xa8));
        let nested = entries(
            "Menus { user: Ok(Menu { build: 141264bc0, items: None }), guild: Ok(Menu { build: 1522f4807, items: Some(Items { size: 4b0 }) }) }",
        );
        assert_eq!(value(&nested, "user.build"), &Value::Code(0x1_4126_4bc0));
        assert_eq!(
            value(&nested, "user.items"),
            &Value::Word("None".to_owned())
        );
        assert_eq!(value(&nested, "guild.items.size"), &Value::Number(0x4b0));
    }

    #[test]
    fn values_in_brackets_do_not_replace_the_address_before_them() {
        let found = entries("0x1489d0000 (5 slots, ok 0x1489d1000), sites [1489d2000]");
        assert_eq!(value(&found, "#1"), &Value::Code(0x1_489d_0000));
        assert_eq!(value(&found, "(1).#2"), &Value::Code(0x1_489d_1000));
        assert_eq!(value(&found, "(2).#1"), &Value::Code(0x1_489d_2000));
        let paths = found.iter().map(|entry| &entry.path);
        assert_eq!(paths.collect::<BTreeSet<_>>().len(), found.len());
    }

    #[test]
    fn a_list_that_became_empty_is_named() {
        let only = binary(&[(0x1000, checks())]);
        let (full, empty) = ("sites: [140001000]", "sites: []");
        let (verdict, text) = compared((&only, full), (&only, empty), &[]);
        assert_eq!(
            (verdict, text.as_str()),
            (Verdict::ChangedShape, "sites: 0 places instead of 1")
        );
        let (verdict, _) = compared((&only, empty), (&only, full), &[]);
        assert_eq!(verdict, Verdict::ChangedShape);
    }

    #[test]
    fn a_function_that_only_moved_is_the_same() {
        let old = binary(&[(0x1000, copies(0, 0x110))]);
        let new = binary(&[(0x1000, checks()), (0x1080, copies(0, 0x110))]);
        let (verdict, text) = compared((&old, "0x140001000"), (&new, "0x140001080"), &[]);
        assert_eq!(verdict, Verdict::Same, "{text}");
    }

    #[test]
    fn a_moved_offset_is_named() {
        let old = binary(&[(0x1000, copies(0, 0x110))]);
        let new = binary(&[(0x1000, copies(0, 0x118))]);
        let (verdict, text) = compared(
            (&old, "Row { build: 140001000, name: 110 }"),
            (&new, "Row { build: 140001000, name: 118 }"),
            &[],
        );
        assert_eq!(verdict, Verdict::MovedOnly, "{text}");
        assert!(
            text.contains("0x110 moved to 0x118, the code agrees"),
            "{text}"
        );
    }

    #[test]
    fn a_hit_on_another_function_names_the_real_one() {
        let old = binary(&[(0x1000, copies(0, 0x110))]);
        let new = binary(&[(0x1000, checks()), (0x1080, copies(0, 0x118))]);
        let (verdict, text) = compared((&old, "0x140001000"), (&new, "0x140001000"), &[]);
        assert_eq!(verdict, Verdict::SomethingElse, "{text}");
        assert!(text.contains("0x140001080 is 100 % like it"), "{text}");
    }

    #[test]
    fn a_new_argument_changes_the_shape() {
        let old = binary(&[(0x1000, copies(1, 0x110))]);
        let new = binary(&[(0x1000, copies(2, 0x110))]);
        let (verdict, text) = compared((&old, "0x140001000"), (&new, "0x140001000"), &[]);
        assert_eq!(verdict, Verdict::ChangedShape, "{text}");
        assert!(
            text.contains("2 on the stack instead of first, second, 1 on the stack"),
            "{text}"
        );
    }

    #[test]
    fn a_large_frame_keeps_its_arguments() {
        let old = binary(&[(0x1000, copies(0, 0x110))]);
        let mut probed = vec![
            0xb8, 0x00, 0x10, 0x00, 0x00, 0xe8, 0x00, 0x00, 0x00, 0x00, 0x48, 0x2b, 0xe0,
        ];
        probed.extend(copies(0, 0x110));
        let new = binary(&[(0x1000, probed)]);
        let (_, text) = compared((&old, "0x140001000"), (&new, "0x140001000"), &[]);
        assert!(!text.contains("reads other arguments"), "{text}");
    }

    #[test]
    fn another_form_or_a_new_field_changes_the_shape() {
        let old = binary(&[(0x1000, copies(0, 0x110))]);
        let at = |detail: &'static str| (&old, detail);
        let (verdict, text) = compared(at("Message(140001000)"), at("Entry(140001000)"), &[]);
        assert_eq!(verdict, Verdict::ChangedShape, "{text}");
        assert!(text.contains("Entry instead of Message"), "{text}");
        let (verdict, text) = compared(
            at("Theme { set: 140001000, shared: None }"),
            at("Theme { set: 140001000, shared: Some(a8) }"),
            &[],
        );
        assert_eq!(verdict, Verdict::ChangedShape, "{text}");
        assert!(text.contains("shared: Some instead of None"), "{text}");
        let (verdict, text) = compared(
            at("Icons { draws: [140001000, 140001000] }"),
            at("Icons { draws: [140001000] }"),
            &[],
        );
        assert_eq!(verdict, Verdict::ChangedShape, "{text}");
        assert!(text.contains("draws: 1 places instead of 2"), "{text}");
    }

    #[test]
    fn an_offset_read_differently_while_the_code_kept_it_is_wrong() {
        let old = binary(&[(0x1000, copies(0, 0x110))]);
        let (verdict, text) = compared(
            (&old, "Gradient { set: 140001000, at: 118 }"),
            (&old, "Gradient { set: 140001000, at: 110 }"),
            &[],
        );
        assert_eq!(verdict, Verdict::SomethingElse, "{text}");
        assert!(text.contains("the code still uses 0x118"), "{text}");
    }

    #[test]
    fn a_fixed_offset_that_moved_is_told_and_an_unseen_one_listed() {
        let old = binary(&[(0x1000, copies(0, 0x110))]);
        let new = binary(&[(0x1000, copies(0, 0x140))]);
        let fixed = parse_fixed("member row\tNAME\t0x110\nmember row\tICON\t0x7f0\n");
        let (verdict, text) = compared((&old, "0x140001000"), (&new, "0x140001000"), &fixed);
        assert_eq!(verdict, Verdict::ChangedShape, "{text}");
        assert!(text.contains("NAME at the fixed offset 0x110"), "{text}");
        let found = compare(
            &old,
            &new,
            &row("member row", "0x140001000"),
            &row("member row", "0x140001000"),
            &fixed,
        );
        assert_eq!(found[0].unseen, ["ICON 0x7f0"]);
    }

    #[test]
    fn a_miss_says_where_the_function_went() {
        let old = binary(&[(0x1000, copies(0, 0x110))]);
        let new = binary(&[(0x1000, checks()), (0x1080, copies(0, 0x110))]);
        let missed = parse_rows("MISS  member row           matched 0 times\n");
        let found = compare(&old, &new, &row("member row", "0x140001000"), &missed, &[]);
        assert_eq!(found[0].verdict, Verdict::Missing);
        assert!(
            found[0]
                .findings
                .iter()
                .any(|finding| finding.text.contains("looks like 0x140001080 now")),
            "{:?}",
            found[0].findings
        );
        let found = compare(&old, &new, &missed, &missed, &[]);
        assert_eq!(found[0].verdict, Verdict::StillMissing);
    }
}
