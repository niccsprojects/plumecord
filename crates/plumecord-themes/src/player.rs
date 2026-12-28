use std::fmt;
use std::time::{Duration, Instant};

use crate::video::VideoError;

pub const PLAYER_ARG: &str = "--video-player";
pub const SCENE_ARG: &str = "--scene-player";
pub const SCENE_STILL_ARG: &str = "--scene-still";
pub const SCENE_CLOSE_ARG: &str = "--scene-close";
pub const MAX_LINES: u32 = 1440;
pub const MOST_BLUR: u32 = 50_000;
const LEAST: u32 = 16;
const MOST: u32 = 16_384;
const MOST_PARTS: usize = 512;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    Play,
    Pause,
    Release,
    Size((u32, u32)),
    Blur(u32),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Late {
    pub late: u32,
    pub frames: u32,
    pub worst: Duration,
}

impl fmt::Display for Late {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self {
            late,
            frames,
            worst,
        } = self;
        write!(
            f,
            "{late} of {frames} frames came late, worst {} ms",
            worst.as_millis()
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Report {
    Ready((u32, u32)),
    Late(Late),
    Sharp,
}

fn sides(width: &str, height: &str) -> Option<(u32, u32)> {
    let side = |text: &str| {
        text.parse::<u32>()
            .ok()
            .filter(|side| (1..=MOST).contains(side))
    };
    Some((side(width)?, side(height)?))
}

impl Command {
    #[must_use]
    pub fn parse(line: &str) -> Option<Self> {
        match line.split_ascii_whitespace().collect::<Vec<_>>()[..] {
            ["play"] => Some(Self::Play),
            ["pause"] => Some(Self::Pause),
            ["release"] => Some(Self::Release),
            ["size", width, height] => sides(width, height).map(Self::Size),
            ["blur", soft] => soft
                .parse()
                .ok()
                .filter(|soft| *soft <= MOST_BLUR)
                .map(Self::Blur),
            _ => None,
        }
    }
}

impl fmt::Display for Command {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Play => f.write_str("play"),
            Self::Pause => f.write_str("pause"),
            Self::Release => f.write_str("release"),
            Self::Size((width, height)) => write!(f, "size {width} {height}"),
            Self::Blur(soft) => write!(f, "blur {soft}"),
        }
    }
}

impl Report {
    #[must_use]
    pub fn parse(line: &str) -> Option<Self> {
        match line.split_ascii_whitespace().collect::<Vec<_>>()[..] {
            ["ready", width, height] => sides(width, height).map(Self::Ready),
            ["sharp"] => Some(Self::Sharp),
            ["late", late, frames, worst] => {
                let (late, frames) = (late.parse().ok()?, frames.parse().ok()?);
                (1..=frames).contains(&late).then_some(Self::Late(Late {
                    late,
                    frames,
                    worst: Duration::from_millis(worst.parse::<u32>().ok()?.into()),
                }))
            }
            _ => None,
        }
    }
}

impl fmt::Display for Report {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Ready((width, height)) => write!(f, "ready {width} {height}"),
            Self::Sharp => f.write_str("sharp"),
            Self::Late(Late {
                late,
                frames,
                worst,
            }) => write!(f, "late {late} {frames} {}", worst.as_millis()),
        }
    }
}

pub const COUNT_FOR: Duration = Duration::from_secs(60);
const HEARD_AFTER: Duration = Duration::from_secs(55);

#[derive(Clone, Copy, Debug, Default)]
pub struct Tally {
    since: Option<Instant>,
    last: Option<(Instant, Duration)>,
    count: Late,
}

impl Tally {
    pub const fn rest(&mut self) {
        self.last = None;
    }

    pub fn shown(&mut self, now: Instant, at: Duration) -> Option<Late> {
        let since = *self.since.get_or_insert(now);
        self.count.frames += 1;
        if let Some((before, from)) = self.last.replace((now, at)) {
            let length = at.saturating_sub(from);
            let over = now.duration_since(before).saturating_sub(length);
            if over > length / 2 {
                self.count.late += 1;
                self.count.worst = self.count.worst.max(over);
            }
        }
        if now.duration_since(since) < COUNT_FOR {
            return None;
        }
        self.since = Some(now);
        let count = std::mem::take(&mut self.count);
        (count.late > 0).then_some(count)
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Intake {
    ready: bool,
    sharp: bool,
    late: Option<Instant>,
}

impl Intake {
    pub fn lets(&mut self, now: Instant, report: Report) -> bool {
        match report {
            Report::Ready(_) => !std::mem::replace(&mut self.ready, true),
            Report::Sharp => !std::mem::replace(&mut self.sharp, true),
            Report::Late(_) => {
                let due = self
                    .late
                    .is_none_or(|last| now.duration_since(last) >= HEARD_AFTER);
                if due {
                    self.late = Some(now);
                }
                due
            }
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Pace(Duration);

impl Pace {
    pub fn takes(&mut self, at: Duration) -> bool {
        if at + PACE_SLACK < self.0 {
            return false;
        }
        self.0 = (self.0 + PACE).max(at);
        true
    }
}

#[must_use]
pub fn target(source: (u32, u32), shown: (u32, u32)) -> (u32, u32) {
    let (width, height) = (u64::from(source.0.max(1)), u64::from(source.1.max(1)));
    let lines = u64::from(shown.1)
        .max((u64::from(shown.0) * height).div_ceil(width))
        .min(height)
        .clamp(u64::from(LEAST), u64::from(MAX_LINES));
    let even = |side: u64| u32::try_from(side.next_multiple_of(2)).unwrap_or(MOST);
    (
        even((width * lines).div_ceil(height).max(u64::from(LEAST))),
        even(lines),
    )
}

pub const RELEASE_AFTER: Duration = Duration::from_secs(30);
pub const REST_AFTER: Duration = Duration::from_secs(300);
pub const START_WITHIN: Duration = Duration::from_secs(8);
pub const SCENE_WITHIN: Duration = Duration::from_secs(25);
pub const STEADY_AFTER: Duration = Duration::from_secs(60);
pub const RESTARTS: u32 = 3;
pub const AGAIN_AFTER: Duration = Duration::from_secs(300);
const LONGEST_WAIT: u32 = 12;
pub const CLEAR_FOR: Duration = Duration::from_secs(3);
const RESTART_AFTER: Duration = Duration::from_secs(2);
const BUSY_FOR: Duration = Duration::from_secs(10);
const BUSY_SHARE: f64 = 0.25;
const PACE: Duration = Duration::from_micros(15_625);
const PACE_SLACK: Duration = Duration::from_millis(2);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pause {
    Away,
    Remote,
    Minimized,
    Hidden,
    Covered,
    FullScreen,
    Battery,
    Animations,
    Settings,
}

impl Pause {
    #[must_use]
    pub const fn unseen(self) -> bool {
        matches!(
            self,
            Self::Away | Self::Minimized | Self::Hidden | Self::Covered
        )
    }
}

impl fmt::Display for Pause {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Away => "the screen is off or locked",
            Self::Remote => "Discord is used over remote desktop",
            Self::Minimized => "Discord is minimized",
            Self::Hidden => "Discord is not visible",
            Self::Covered => "other windows cover Discord",
            Self::FullScreen => "a full-screen app is in front",
            Self::Battery => "the PC runs on battery",
            Self::Animations => "Windows animations are off",
            Self::Settings => "Settings cover the wallpaper",
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bar {
    Hdr,
    Unknown,
    Plain,
}

impl Bar {
    #[must_use]
    pub const fn card(self) -> &'static str {
        match self {
            Self::Hdr => "HDR is on for Discord's monitor, so the still is shown",
            Self::Unknown => {
                "Plumecord can't tell if HDR is on for this monitor, so the still is shown"
            }
            Self::Plain => {
                "Videos can't play with Discord's graphics settings on this PC, so the still is shown"
            }
        }
    }
}

impl fmt::Display for Bar {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Hdr => "HDR is on for Discord's monitor",
            Self::Unknown => "the monitor's color space can't be read",
            Self::Plain => "Discord's window draws without DirectComposition",
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    Barred(Bar),
    Open,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Guard {
    bar: Option<Bar>,
    clear: Option<Instant>,
}

impl Guard {
    #[must_use]
    pub const fn barred(&self) -> bool {
        self.bar.is_some()
    }

    pub fn tick(&mut self, now: Instant, seen: Option<Bar>) -> Option<Change> {
        if let Some(bar) = seen {
            self.clear = None;
            return (self.bar.replace(bar) != Some(bar)).then_some(Change::Barred(bar));
        }
        self.bar?;
        let since = *self.clear.get_or_insert(now);
        if now.duration_since(since) < CLEAR_FOR {
            return None;
        }
        *self = Self::default();
        Some(Change::Open)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Start,
    Tell(Command),
    Stop,
    Rest,
    GiveUp(VideoError),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Phase {
    #[default]
    Idle,
    Starting(Instant),
    Playing(Instant),
    Paused(Instant),
    Released(Instant),
    Waiting(Instant),
    Over,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Show {
    phase: Phase,
    failures: u32,
    proven: bool,
    measured: Option<(Instant, Duration)>,
    scene: bool,
}

impl Show {
    #[must_use]
    pub fn new(scene: bool) -> Self {
        Self {
            scene,
            ..Self::default()
        }
    }

    #[must_use]
    pub const fn shown(&self) -> bool {
        matches!(
            self.phase,
            Phase::Playing(_) | Phase::Paused(_) | Phase::Released(_)
        )
    }

    #[must_use]
    pub const fn over(&self) -> bool {
        matches!(self.phase, Phase::Over)
    }

    pub fn tick(&mut self, now: Instant, pause: Option<Pause>) -> Option<Step> {
        let startable = pause.is_none_or(|why| why == Pause::Settings);
        let within = if self.scene {
            SCENE_WITHIN
        } else {
            START_WITHIN
        };
        match self.phase {
            Phase::Idle if startable => Some(self.start(now)),
            Phase::Waiting(until) if startable && now >= until => Some(self.start(now)),
            Phase::Starting(since) if now.duration_since(since) >= within => {
                Some(self.failed(now, VideoError::Timeout))
            }
            Phase::Playing(since) => {
                if now.duration_since(since) >= STEADY_AFTER {
                    self.failures = 0;
                }
                pause.map(|_| {
                    self.phase = Phase::Paused(now);
                    self.measured = None;
                    Step::Tell(Command::Pause)
                })
            }
            Phase::Paused(_) | Phase::Released(_) if pause.is_none() => {
                self.phase = Phase::Playing(now);
                Some(Step::Tell(Command::Play))
            }
            Phase::Paused(since) if now.duration_since(since) >= RELEASE_AFTER => {
                self.phase = Phase::Released(now);
                Some(Step::Tell(Command::Release))
            }
            Phase::Released(since)
                if now.duration_since(since) >= REST_AFTER
                    && pause.is_some_and(|why| {
                        why.unseen() || self.scene && why != Pause::Settings
                    }) =>
            {
                self.phase = Phase::Idle;
                Some(Step::Rest)
            }
            _ => None,
        }
    }

    const fn start(&mut self, now: Instant) -> Step {
        self.phase = Phase::Starting(now);
        self.measured = None;
        Step::Start
    }

    pub const fn ready(&mut self, now: Instant) -> Option<Step> {
        if !matches!(self.phase, Phase::Starting(_)) {
            return None;
        }
        self.phase = Phase::Playing(now);
        self.proven = true;
        Some(Step::Tell(Command::Play))
    }

    pub fn failed(&mut self, now: Instant, error: VideoError) -> Step {
        let hopeless = match error {
            VideoError::Type
            | VideoError::TooLarge
            | VideoError::TooWide
            | VideoError::NoMedia
            | VideoError::Program
            | VideoError::Heavy => true,
            VideoError::Codec | VideoError::Hevc | VideoError::Av1 => !self.proven,
            VideoError::Missing
            | VideoError::InCloud
            | VideoError::Asleep
            | VideoError::Absent
            | VideoError::Timeout
            | VideoError::Failed => false,
        };
        let absent = matches!(
            error,
            VideoError::Missing | VideoError::InCloud | VideoError::Asleep | VideoError::Absent
        );
        self.failures = if self.scene && absent {
            0
        } else {
            self.failures.saturating_add(1)
        };
        self.measured = None;
        let given_up = self.failures.saturating_sub(RESTARTS);
        if hopeless || self.scene && given_up > 0 {
            self.phase = Phase::Over;
            return Step::GiveUp(error);
        }
        if given_up > 0 || absent {
            self.phase = Phase::Waiting(now + AGAIN_AFTER * given_up.clamp(1, LONGEST_WAIT));
            return Step::GiveUp(error);
        }
        self.phase = Phase::Waiting(now + RESTART_AFTER * (1 << (self.failures - 1)));
        Step::Stop
    }

    pub fn used(&mut self, now: Instant, busy: Duration) -> Option<Step> {
        if !matches!(self.phase, Phase::Playing(_)) {
            return None;
        }
        let Some((since, before)) = self.measured else {
            self.measured = Some((now, busy));
            return None;
        };
        let passed = now.duration_since(since);
        if passed < BUSY_FOR {
            return None;
        }
        self.measured = Some((now, busy));
        let share = busy.saturating_sub(before).as_secs_f64() / passed.as_secs_f64();
        (share > BUSY_SHARE).then(|| {
            self.phase = Phase::Over;
            Step::GiveUp(VideoError::Heavy)
        })
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Rect {
    #[must_use]
    pub const fn empty(self) -> bool {
        self.right <= self.left || self.bottom <= self.top
    }

    #[must_use]
    pub fn shared(self, other: Self) -> Self {
        Self {
            left: self.left.max(other.left),
            top: self.top.max(other.top),
            right: self.right.min(other.right),
            bottom: self.bottom.min(other.bottom),
        }
    }

    #[must_use]
    pub const fn holds(self, other: Self) -> bool {
        self.left <= other.left
            && self.top <= other.top
            && self.right >= other.right
            && self.bottom >= other.bottom
    }

    fn without(self, other: Self) -> impl Iterator<Item = Self> {
        let hole = self.shared(other);
        let parts = if hole.empty() {
            [self, Self::default(), Self::default(), Self::default()]
        } else {
            [
                Self {
                    bottom: hole.top,
                    ..self
                },
                Self {
                    top: hole.bottom,
                    ..self
                },
                Self {
                    top: hole.top,
                    bottom: hole.bottom,
                    right: hole.left,
                    ..self
                },
                Self {
                    top: hole.top,
                    bottom: hole.bottom,
                    left: hole.right,
                    ..self
                },
            ]
        };
        parts.into_iter().filter(|part| !part.empty())
    }
}

#[must_use]
pub fn visible(window: Rect, screens: &[Rect], above: &[Rect]) -> bool {
    let mut left: Vec<Rect> = screens
        .iter()
        .map(|screen| window.shared(*screen))
        .filter(|part| !part.empty())
        .collect();
    for cover in above {
        left = left
            .into_iter()
            .flat_map(|part| part.without(*cover))
            .collect();
        if left.is_empty() || left.len() > MOST_PARTS {
            break;
        }
    }
    !left.is_empty()
}
