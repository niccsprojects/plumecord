use crate::{LONGEST_FILE, Line, Lyrics, MOST_LINES, MOST_UNITS, Timing, Unit, clean};

const UNIT: usize = size_of::<Unit>();

fn time(text: &str) -> Option<u32> {
    let (minutes, rest) = text.split_once(':')?;
    let (seconds, part) = rest.split_once(['.', ':']).unwrap_or((rest, ""));
    let number = |text: &str| -> Option<u32> {
        (text.len() <= 3 && text.bytes().all(|byte| byte.is_ascii_digit()))
            .then(|| text.parse().ok())
            .flatten()
    };
    let part_ms = if part.is_empty() {
        0
    } else {
        number(part)? * 10_u32.pow(3 - u32::try_from(part.len()).ok()?)
    };
    let seconds = number(seconds).filter(|seconds| *seconds < 60)?;
    Some((number(minutes)? * 60 + seconds) * 1_000 + part_ms)
}

fn marks(mut line: &str) -> (Vec<u32>, &str) {
    let mut times = Vec::new();
    while let Some((mark, rest)) = line
        .trim_start()
        .strip_prefix('[')
        .and_then(|line| line.split_once(']'))
    {
        let Some(at) = time(mark) else {
            break;
        };
        times.push(at);
        line = rest;
    }
    (times, line)
}

fn units(text: &str, start: u32) -> Vec<Unit> {
    let mut units: Vec<Unit> = Vec::new();
    let mut at = start;
    let mut rest = text;
    while units.len() < MOST_UNITS {
        let (words, next) = match rest.split_once('<') {
            Some((words, after)) => match after.split_once('>') {
                Some((mark, after)) if time(mark).is_some() => (words, Some((time(mark), after))),
                _ => (rest, None),
            },
            None => (rest, None),
        };
        if words.starts_with(char::is_whitespace)
            && let Some(last) = units.last_mut()
        {
            last.joined = false;
        }
        if !words.trim().is_empty() {
            units.push(Unit {
                text: clean(words).trim().to_owned(),
                start: at,
                end: at,
                end_known: false,
                joined: !words.ends_with(' '),
            });
        }
        let Some((Some(next), after)) = next else {
            return units;
        };
        if let Some(last) = units.last_mut().filter(|last| last.end == last.start) {
            last.end = next.max(last.start);
        }
        (at, rest) = (next, after);
    }
    units
}

pub fn read(text: &str) -> Option<Lyrics> {
    let mut lines = Vec::new();
    let mut timed = false;
    let mut room = LONGEST_FILE;
    for line in text.lines().take(MOST_LINES) {
        let (starts, words) = marks(line);
        for start in starts {
            if lines.len() >= MOST_LINES {
                break;
            }
            let mut units = units(words, start);
            if let Some(last) = units.last_mut() {
                last.joined = false;
            }
            let size = units.iter().map(|unit| unit.text.len() + UNIT).sum();
            room = room.checked_sub(size)?;
            timed |= units.len() > 1;
            lines.push(Line {
                start,
                end: start,
                units,
                ..Line::default()
            });
        }
    }
    Lyrics {
        timing: if timed { Timing::Units } else { Timing::Lines },
        lines,
    }
    .settled()
}
