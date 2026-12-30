use std::time::{Duration, Instant};

const TRUST: Duration = Duration::from_secs(3);
const JUST_BEGUN: Duration = Duration::from_secs(2);
const LIVE: Duration = Duration::from_hours(24);

#[derive(Clone, Copy, Debug)]
pub struct Report {
    pub position: Duration,
    pub length: Duration,
    pub stamp: i64,
    pub age: Option<Duration>,
    pub playing: bool,
    pub rate: f64,
}

impl Report {
    fn at(&self, now: Instant) -> Instant {
        self.age.and_then(|age| now.checked_sub(age)).unwrap_or(now)
    }

    fn length(&self) -> Duration {
        if self.age.is_some() && self.length < LIVE {
            self.length
        } else {
            Duration::ZERO
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Clock {
    anchor: Duration,
    since: Instant,
    rate: f64,
    told: bool,
    runs: bool,
    stamp: i64,
    pressed: Option<Instant>,
    waits: bool,
    length: Duration,
}

impl Clock {
    #[must_use]
    pub fn start(report: &Report, now: Instant) -> Self {
        Self {
            anchor: report.position,
            since: report.at(now),
            rate: report.rate,
            told: report.playing,
            runs: report.playing,
            stamp: report.stamp,
            pressed: None,
            waits: false,
            length: report.length(),
        }
    }

    #[must_use]
    pub fn heard(self, report: &Report, now: Instant) -> Self {
        if let Some(pressed) = self.trusted(now) {
            let contrary = report.playing != self.told;
            let older = report.stamp != self.stamp && report.at(now) < pressed;
            if contrary || older {
                return self;
            }
        }
        if report.stamp == self.stamp {
            let settled = self.settled();
            if report.playing == self.told {
                return settled;
            }
            return Self {
                anchor: self.position(now),
                since: now,
                rate: report.rate,
                told: report.playing,
                runs: report.playing,
                ..settled
            };
        }
        Self::start(report, now)
    }

    #[must_use]
    pub fn next_song(self, report: &Report, now: Instant) -> Self {
        if report.stamp != self.stamp || report.position < JUST_BEGUN {
            return Self::start(report, now);
        }
        Self {
            anchor: Duration::ZERO,
            since: now,
            pressed: None,
            waits: true,
            length: Duration::ZERO,
            ..Self::start(report, now)
        }
    }

    #[must_use]
    pub fn toggled(self, now: Instant) -> Self {
        Self {
            anchor: self.position(now),
            since: now,
            told: !self.runs,
            runs: !self.runs,
            pressed: Some(now),
            ..self
        }
    }

    #[must_use]
    pub fn slept(self, gap: Duration) -> Self {
        Self {
            since: self.since + gap,
            ..self
        }
    }

    #[must_use]
    pub const fn sought(self, to: Duration, now: Instant) -> Self {
        Self {
            anchor: to,
            since: now,
            pressed: Some(now),
            ..self
        }
    }

    #[must_use]
    pub const fn settled(self) -> Self {
        Self {
            pressed: None,
            ..self
        }
    }

    #[must_use]
    pub fn doubt(&self, now: Instant) -> Option<Duration> {
        self.pressed
            .map(|pressed| (pressed + TRUST).saturating_duration_since(now))
    }

    #[must_use]
    pub fn position(&self, now: Instant) -> Duration {
        let passed = if self.runs {
            now.saturating_duration_since(self.since).mul_f64(self.rate)
        } else {
            Duration::ZERO
        };
        let at = self.anchor.saturating_add(passed);
        if self.length.is_zero() {
            at
        } else {
            at.min(self.length)
        }
    }

    #[must_use]
    pub const fn runs(&self) -> bool {
        self.runs
    }

    #[must_use]
    pub const fn waits(&self) -> bool {
        self.waits
    }

    #[must_use]
    pub fn length(&self) -> Option<Duration> {
        (!self.length.is_zero()).then_some(self.length)
    }

    #[must_use]
    pub const fn rate(&self) -> f64 {
        self.rate
    }

    fn trusted(&self, now: Instant) -> Option<Instant> {
        self.pressed
            .filter(|pressed| now.saturating_duration_since(*pressed) < TRUST)
    }
}
