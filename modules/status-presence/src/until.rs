use crate::sunbird::plugin::host::local_offset;
use crate::times::{TimeStyle, shown_ms};

const DAY: i64 = 86_400;
const HOUR: u32 = 60;
const DAY_MINUTES: u32 = 24 * HOUR;
const LONGEST: u32 = 30 * DAY_MINUTES;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Clear {
    #[default]
    Never,
    Today,
    After(u32),
    At(u32),
}

fn offset(at: i64) -> i64 {
    u64::try_from(at)
        .ok()
        .and_then(|at| local_offset(at * 1000))
        .map_or(0, i64::from)
}

fn count(number: u32, one: &str) -> Option<String> {
    match number {
        0 => None,
        1 => Some(format!("1 {one}")),
        number => Some(format!("{number} {one}s")),
    }
}

pub fn length(minutes: u32) -> String {
    [
        count(minutes / DAY_MINUTES, "day"),
        count(minutes % DAY_MINUTES / HOUR, "hour"),
        count(minutes % HOUR, "minute"),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>()
    .join(" ")
}

impl Clear {
    pub fn ends(self, now: u64) -> Option<u64> {
        let seconds = i64::try_from(now / 1000).ok()?;
        let here = seconds + offset(seconds);
        let midnight = here.div_euclid(DAY) * DAY;
        let there = match self {
            Self::Never => return None,
            Self::After(minutes) => return Some(now + u64::from(minutes) * 60_000),
            Self::Today => midnight + DAY,
            Self::At(minute) => {
                let today = midnight + i64::from(minute) * 60;
                if today > here { today } else { today + DAY }
            }
        };
        let near = there - offset(seconds);
        u64::try_from(there - offset(near)).ok().map(|at| at * 1000)
    }

    pub fn between(from: u64, until: u64) -> Self {
        let minutes = until.saturating_sub(from).div_ceil(60_000);
        match u32::try_from(minutes) {
            _ if Self::Today.ends(from).is_some_and(|end| end == until) => Self::Today,
            Ok(minutes @ 1..=LONGEST) => Self::After(minutes),
            _ => Self::Never,
        }
    }

    pub fn told(self, now: u64) -> String {
        match self {
            Self::Never => "Stays until you clear it".to_owned(),
            Self::Today => "Until midnight".to_owned(),
            Self::After(minutes) => format!("For {}", length(minutes)),
            Self::At(_) => self
                .ends(now)
                .map_or_default(|end| format!("Until {}", shown_ms(end, TimeStyle::Clock))),
        }
    }

    pub fn kept(self) -> String {
        match self {
            Self::Never => "never".to_owned(),
            Self::Today => "today".to_owned(),
            Self::After(minutes) => format!("after {minutes}"),
            Self::At(minute) => format!("at {minute}"),
        }
    }

    pub fn read(kept: &str) -> Option<Self> {
        match kept.split_once(' ') {
            None if kept == "never" => Some(Self::Never),
            None if kept == "today" => Some(Self::Today),
            Some(("after", minutes)) => Some(Self::After(minutes.parse().ok()?)),
            Some(("at", minute)) => minute
                .parse()
                .ok()
                .filter(|minute| *minute < DAY_MINUTES)
                .map(Self::At),
            _ => None,
        }
    }

    pub fn typed(self) -> String {
        match self {
            Self::After(minutes) => length(minutes),
            Self::At(minute) => format!("{}:{:02}", minute / HOUR, minute % HOUR),
            Self::Never | Self::Today => String::new(),
        }
    }

    pub fn parse(typed: &str) -> Option<Self> {
        let typed = typed.trim().to_lowercase();
        let typed = ["until ", "till ", "for ", "at "]
            .iter()
            .find_map(|start| typed.strip_prefix(start))
            .unwrap_or(&typed)
            .trim();
        clock(typed)
            .map(Self::At)
            .or_else(|| span(typed).map(Self::After))
    }
}

fn clock(typed: &str) -> Option<u32> {
    let (digits, half) = match (typed.strip_suffix("am"), typed.strip_suffix("pm")) {
        (Some(rest), _) => (rest.trim(), Some(0)),
        (_, Some(rest)) => (rest.trim(), Some(12)),
        _ => (typed, None),
    };
    let (hour, minute) = match digits.split_once(':') {
        Some((hour, minute)) if minute.len() == 2 => (hour.parse().ok()?, minute.parse().ok()?),
        None if half.is_some() => (digits.parse().ok()?, 0),
        _ => return None,
    };
    let hour: u32 = match half {
        Some(half) if (1..=12).contains(&hour) => hour % 12 + half,
        None if hour < 24 => hour,
        _ => return None,
    };
    (minute < HOUR).then_some(hour * HOUR + minute)
}

fn span(typed: &str) -> Option<u32> {
    let mut rest = typed;
    let mut minutes = 0.0;
    while !rest.is_empty() {
        let end = rest
            .find(|letter: char| !(letter.is_ascii_digit() || letter == '.' || letter == ','))
            .unwrap_or(rest.len());
        let number = rest[..end].replace(',', ".").parse::<f64>().ok()?;
        rest = rest[end..].trim_start();
        let end = rest
            .find(|letter: char| !letter.is_ascii_alphabetic())
            .unwrap_or(rest.len());
        let unit = match &rest[..end] {
            "" | "m" | "min" | "mins" | "minute" | "minutes" => 1,
            "h" | "hr" | "hrs" | "hour" | "hours" => HOUR,
            "d" | "day" | "days" => DAY_MINUTES,
            "w" | "week" | "weeks" => 7 * DAY_MINUTES,
            _ => return None,
        };
        minutes = number.mul_add(f64::from(unit), minutes);
        rest = rest[end..].trim_start();
        rest = rest.strip_prefix("and ").unwrap_or(rest).trim_start();
    }
    let minutes = minutes.round();
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "checked against the range first"
    )]
    (1.0..=f64::from(LONGEST))
        .contains(&minutes)
        .then_some(minutes as u32)
}
