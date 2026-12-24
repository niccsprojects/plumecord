use std::collections::{HashMap, HashSet};

use super::binary::{Binary, Features, Posting};

const RARE: u32 = 64;
const FANOUT: usize = 64;
const WINDOW: i64 = 6;
const REACH: i64 = 2048;
const SHORTLIST: usize = 40;
const STRING_WEIGHT: f64 = 3.0;

fn propagate(old: &Binary, new: &Binary, map: &mut HashMap<u32, u32>) {
    let mut used = map.values().copied().collect::<HashSet<_>>();
    for _ in 0..4 {
        let mut found = Vec::new();
        for (&from, &to) in map.iter() {
            for (left, right) in [
                (old.calls.get(from), new.calls.get(to)),
                (old.callers.get(from), new.callers.get(to)),
            ] {
                let mut free_old = left.iter().filter(|func| !map.contains_key(func));
                let mut free_new = right.iter().filter(|func| !used.contains(func));
                if let (Some(&one), None, Some(&other), None) = (
                    free_old.next(),
                    free_old.next(),
                    free_new.next(),
                    free_new.next(),
                ) {
                    found.push((one, other));
                }
            }
        }
        let before = map.len();
        for (from, to) in found {
            if !map.contains_key(&from) && used.insert(to) {
                map.insert(from, to);
            }
        }
        if map.len() == before {
            break;
        }
    }
}

pub struct Anchors {
    map: HashMap<u32, u32>,
    sorted: Vec<(u32, u32)>,
    pub from_checks: usize,
    pub from_strings: usize,
}

impl Anchors {
    pub fn new(old: &Binary, new: &Binary, checked: &[(u32, u32)]) -> Self {
        let mut votes = HashMap::<u32, HashSet<u32>>::new();
        for &(from, to) in checked {
            votes.entry(from).or_default().insert(to);
        }
        let from_checks = votes.len();
        for (left, right) in [(&old.strings, &new.strings), (&old.consts, &new.consts)] {
            for (key, posting) in left {
                if posting.count == 1
                    && let Some(other) = right.get(key)
                    && other.count == 1
                {
                    votes
                        .entry(posting.funcs[0])
                        .or_default()
                        .insert(other.funcs[0]);
                }
            }
        }
        let from_strings = votes.len() - from_checks;
        let mut taken = HashMap::<u32, usize>::new();
        let single = votes
            .into_iter()
            .filter_map(|(from, to)| {
                (to.len() == 1).then(|| to.into_iter().next().map(|to| (from, to)))?
            })
            .collect::<Vec<_>>();
        for &(_, to) in &single {
            *taken.entry(to).or_default() += 1;
        }
        let mut map = single
            .into_iter()
            .filter(|(_, to)| taken[to] == 1)
            .collect::<HashMap<_, _>>();
        propagate(old, new, &mut map);
        let mut sorted = map
            .iter()
            .map(|(&from, &to)| (from, to))
            .collect::<Vec<_>>();
        sorted.sort_unstable();
        Self {
            map,
            sorted,
            from_checks,
            from_strings,
        }
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.map.len()
    }

    fn expected(&self, func: u32) -> Option<(i64, i64)> {
        let at = self.sorted.partition_point(|&(from, _)| from < func);
        let below = self.sorted[..at]
            .iter()
            .rev()
            .find(|&&(from, _)| from != func)
            .copied();
        let above = self.sorted[at..]
            .iter()
            .find(|&&(from, _)| from != func)
            .copied();
        let func = i64::from(func);
        let near = |(from, to): (u32, u32)| (i64::from(from), i64::from(to));
        match (below.map(near), above.map(near)) {
            (Some((old_low, new_low)), Some((old_high, new_high)))
                if new_high > new_low && old_high > old_low =>
            {
                let gap = (func - old_low).min(old_high - func);
                let span = old_high - old_low;
                let expected = new_low + (func - old_low) * (new_high - new_low) / span;
                Some((expected, gap))
            }
            (Some((old_low, new_low)), _) => Some((new_low + func - old_low, func - old_low)),
            (_, Some((old_high, new_high))) => {
                Some((new_high - (old_high - func), old_high - func))
            }
            (None, None) => None,
        }
    }
}

#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct Signals {
    pub tokens: Option<f64>,
    pub graph: Option<f64>,
    pub position: Option<f64>,
    pub shape: f64,
    pub size: f64,
}

impl Signals {
    fn mean(&self, full: bool) -> f64 {
        let mut parts = vec![
            (self.tokens, 0.35),
            (self.graph, 0.3),
            (self.position, 0.15),
        ];
        if full {
            parts.push((Some(self.shape), 0.15));
            parts.push((Some(self.size), 0.05));
        }
        let (sum, weight) = parts
            .into_iter()
            .filter_map(|(value, weight)| value.map(|value| (value * weight, weight)))
            .fold((0.0, 0.0), |(sum, total), (value, weight)| {
                (sum + value, total + weight)
            });
        if weight == 0.0 { 0.0 } else { sum / weight }
    }
}

#[derive(Debug, Clone)]
pub struct Ranked {
    pub func: u32,
    pub score: f64,
    pub signals: Signals,
    pub evidence: Vec<String>,
}

struct Target<'a> {
    old: &'a Binary,
    new: &'a Binary,
    anchors: &'a Anchors,
    func: u32,
    features: Features,
    total: f64,
}

fn idf(total: f64, posting: Option<&Posting>) -> f64 {
    let count = posting.map_or(0, |posting| posting.count);
    (total / (1.0 + f64::from(count))).ln_1p()
}

pub(super) fn jaccard(left: &[u64], right: &[u64]) -> Option<f64> {
    if left.is_empty() && right.is_empty() {
        return None;
    }
    let right = right.iter().collect::<HashSet<_>>();
    let shared = left.iter().filter(|value| right.contains(value)).count();
    let union = left.len() + right.len() - shared;
    Some(share(shared, union))
}

fn share(part: usize, whole: usize) -> f64 {
    let part = u32::try_from(part).unwrap_or(u32::MAX);
    let whole = u32::try_from(whole.max(1)).unwrap_or(u32::MAX);
    f64::from(part) / f64::from(whole)
}

fn ratio(left: u64, right: u64) -> f64 {
    let low = u32::try_from(left.min(right)).unwrap_or(u32::MAX);
    let high = u32::try_from(left.max(right).max(1)).unwrap_or(u32::MAX);
    f64::from(low) / f64::from(high)
}

impl Target<'_> {
    fn weights(&self, features: &Features) -> Vec<(u64, f64)> {
        features
            .strings
            .iter()
            .map(|(key, _)| {
                (
                    *key,
                    STRING_WEIGHT * idf(self.total, self.new.strings.get(key)),
                )
            })
            .chain(
                features
                    .consts
                    .iter()
                    .map(|key| (*key, idf(self.total, self.new.consts.get(key)))),
            )
            .collect()
    }

    fn token_pool(&self, pool: &mut HashSet<u32>) {
        for (key, _) in &self.features.strings {
            if let Some(posting) = self.new.strings.get(key)
                && posting.count <= RARE
            {
                pool.extend(posting.listed());
            }
        }
        for key in &self.features.consts {
            if let Some(posting) = self.new.consts.get(key)
                && posting.count <= RARE
            {
                pool.extend(posting.listed());
            }
        }
    }

    fn neighbours(&self) -> (Vec<u32>, Vec<u32>) {
        let images = |list: &[u32], fan: fn(&Binary, u32) -> usize| {
            list.iter()
                .filter_map(|func| self.anchors.map.get(func).copied())
                .filter(|&image| fan(self.new, image) <= FANOUT)
                .collect::<Vec<_>>()
        };
        (
            images(self.old.calls.get(self.func), |new, image| {
                new.callers.get(image).len()
            }),
            images(self.old.callers.get(self.func), |new, image| {
                new.calls.get(image).len()
            }),
        )
    }

    fn graph(&self, outgoing: &[u32], incoming: &[u32], own: Option<u32>) -> HashMap<u32, usize> {
        let mut graph = HashMap::<u32, usize>::new();
        let near = outgoing
            .iter()
            .flat_map(|&image| self.new.callers.get(image))
            .chain(incoming.iter().flat_map(|&image| self.new.calls.get(image)))
            .chain(own.as_ref());
        for &func in near {
            *graph.entry(func).or_default() += 1;
        }
        graph
    }

    fn rank(&self, most: usize) -> Vec<Ranked> {
        let mut pool = HashSet::new();
        self.token_pool(&mut pool);
        let (outgoing, incoming) = self.neighbours();
        let own_anchor = self.anchors.map.get(&self.func).copied();
        let graph = self.graph(&outgoing, &incoming, own_anchor);
        pool.extend(graph.keys());
        let expected = self
            .anchors
            .expected(self.func)
            .filter(|&(_, gap)| gap <= REACH);
        if let Some((slot, gap)) = expected {
            let last = i64::try_from(self.new.funcs.len()).unwrap_or(i64::MAX) - 1;
            let window = WINDOW + gap / 16;
            pool.extend(
                (slot - window..=slot + window)
                    .filter(|at| (0..=last).contains(at))
                    .filter_map(|at| u32::try_from(at).ok()),
            );
        }
        let own = self.weights(&self.features);
        let own_norm = own.iter().map(|(_, w)| w * w).sum::<f64>().sqrt();
        let own_keys = own.iter().copied().collect::<HashMap<_, _>>();
        let anchored = outgoing.len() + incoming.len() + usize::from(own_anchor.is_some());
        let mut scored = pool
            .into_iter()
            .map(|candidate| {
                let features = self.new.features(candidate);
                let theirs = self.weights(&features);
                let norm = theirs.iter().map(|(_, w)| w * w).sum::<f64>().sqrt();
                let dot = theirs
                    .iter()
                    .filter(|(key, _)| own_keys.contains_key(key))
                    .map(|(_, w)| w * w)
                    .sum::<f64>();
                let signals = Signals {
                    tokens: (own_norm > 0.0)
                        .then(|| dot / (own_norm * norm).max(f64::MIN_POSITIVE)),
                    graph: (anchored > 0).then(|| {
                        share(graph.get(&candidate).copied().unwrap_or(0), anchored).min(1.0)
                    }),
                    position: expected.map(|(slot, gap)| {
                        let distance = (i64::from(candidate) - slot).unsigned_abs();
                        let scale = 3 + gap.unsigned_abs() / 32;
                        (-f64::from(u32::try_from(distance).unwrap_or(u32::MAX))
                            / f64::from(u32::try_from(scale).unwrap_or(u32::MAX)))
                        .exp()
                    }),
                    shape: 0.0,
                    size: 0.0,
                };
                let prior = signals.mean(false);
                (candidate, features, signals, prior)
            })
            .collect::<Vec<_>>();
        scored
            .sort_unstable_by(|left, right| right.3.total_cmp(&left.3).then(left.0.cmp(&right.0)));
        scored.truncate(SHORTLIST);
        let mut ranked = scored
            .into_iter()
            .map(|(candidate, features, mut signals, _)| {
                let grams = jaccard(&self.features.grams, &features.grams).unwrap_or(0.0);
                let offsets = jaccard(&self.features.offsets, &features.offsets);
                signals.shape =
                    offsets.map_or(grams, |offsets| 0.6f64.mul_add(grams, 0.4 * offsets));
                let arity = if self.features.arity == features.arity {
                    1.0
                } else {
                    0.5
                };
                signals.size =
                    0.7f64.mul_add(ratio(self.features.size, features.size), 0.3 * arity);
                let score = signals.mean(true);
                Ranked {
                    evidence: self.evidence(candidate, &features, &signals, &outgoing, &incoming),
                    func: candidate,
                    score,
                    signals,
                }
            })
            .collect::<Vec<_>>();
        ranked.sort_unstable_by(|left, right| {
            right
                .score
                .total_cmp(&left.score)
                .then(left.func.cmp(&right.func))
        });
        ranked.truncate(most);
        ranked
    }

    fn evidence(
        &self,
        candidate: u32,
        features: &Features,
        signals: &Signals,
        outgoing: &[u32],
        incoming: &[u32],
    ) -> Vec<String> {
        let mut out = Vec::new();
        let theirs = features
            .strings
            .iter()
            .map(|(key, _)| key)
            .collect::<HashSet<_>>();
        let shared = self
            .features
            .strings
            .iter()
            .filter(|(key, _)| theirs.contains(key))
            .map(|(_, text)| format!("{text:?}"))
            .collect::<Vec<_>>();
        if !self.features.strings.is_empty() {
            let sample = shared
                .iter()
                .take(3)
                .cloned()
                .collect::<Vec<_>>()
                .join(", ");
            out.push(format!(
                "strings {} of {} shared{}",
                shared.len(),
                self.features.strings.len(),
                if sample.is_empty() {
                    String::new()
                } else {
                    format!(" ({sample})")
                }
            ));
        }
        if !self.features.consts.is_empty() {
            let theirs = features.consts.iter().collect::<HashSet<_>>();
            let count = self
                .features
                .consts
                .iter()
                .filter(|key| theirs.contains(key))
                .count();
            out.push(format!(
                "constants {count} of {} shared",
                self.features.consts.len()
            ));
        }
        if !outgoing.is_empty() || !incoming.is_empty() {
            let down = outgoing
                .iter()
                .filter(|&&image| self.new.calls.get(candidate).contains(&image))
                .count();
            let up = incoming
                .iter()
                .filter(|&&image| self.new.callers.get(candidate).contains(&image))
                .count();
            out.push(format!(
                "anchored callees {down} of {}, anchored callers {up} of {}",
                outgoing.len(),
                incoming.len()
            ));
        }
        if let Some(position) = signals.position {
            out.push(format!("position {position:.2} near anchored neighbours"));
        }
        out.push(format!("shape {:.2}", signals.shape));
        let arity = if self.features.arity == features.arity {
            format!("{} argument words on both", features.arity)
        } else {
            format!(
                "{} argument words, was {}, the arity guard sees a change",
                features.arity, self.features.arity
            )
        };
        out.push(format!(
            "size {:#x}, was {:#x}, {arity}",
            features.size, self.features.size
        ));
        out
    }
}

pub fn rank(old: &Binary, new: &Binary, anchors: &Anchors, func: u32, most: usize) -> Vec<Ranked> {
    let total = f64::from(u32::try_from(new.funcs.len()).unwrap_or(u32::MAX));
    Target {
        old,
        new,
        anchors,
        func,
        features: old.features(func),
        total,
    }
    .rank(most)
}

#[must_use]
pub fn confidence(ranked: &[Ranked]) -> &'static str {
    let first = ranked.first().map_or(0.0, |ranked| ranked.score);
    let margin = first - ranked.get(1).map_or(0.0, |ranked| ranked.score);
    if first >= 0.65 && margin >= 0.15 {
        "high"
    } else if first >= 0.45 && margin >= 0.05 {
        "medium"
    } else {
        "low"
    }
}
