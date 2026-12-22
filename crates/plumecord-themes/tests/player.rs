use std::time::{Duration, Instant};

use plumecord_themes::player::{
    Bar, CLEAR_FOR, Change, Command, Guard, Pause, RELEASE_AFTER, RESTARTS, Rect, Report,
    START_WITHIN, STEADY_AFTER, Show, Step, target, visible,
};
use plumecord_themes::video::VideoError;

const SECOND: Duration = Duration::from_secs(1);

fn playing(now: Instant) -> Show {
    let mut show = Show::default();
    assert_eq!(show.tick(now, None), Some(Step::Start));
    assert!(!show.shown());
    assert_eq!(show.ready(now), Some(Step::Tell(Command::Play)));
    assert!(show.shown());
    show
}

#[test]
fn a_video_pauses_at_once_and_goes_on() {
    let now = Instant::now();
    let mut show = playing(now);
    assert_eq!(show.tick(now, None), None);
    for why in [
        Pause::Minimized,
        Pause::Hidden,
        Pause::Covered,
        Pause::FullScreen,
        Pause::Battery,
        Pause::Animations,
        Pause::Settings,
    ] {
        assert_eq!(
            show.tick(now, Some(why)),
            Some(Step::Tell(Command::Pause)),
            "{why}"
        );
        assert_eq!(show.tick(now + SECOND, Some(why)), None);
        assert!(show.shown());
        assert_eq!(
            show.tick(now + SECOND, None),
            Some(Step::Tell(Command::Play))
        );
    }
}

#[test]
fn a_long_pause_frees_the_decoder_once_and_keeps_the_last_frame() {
    let now = Instant::now();
    let mut show = playing(now);
    show.tick(now, Some(Pause::Minimized));
    let late = now + RELEASE_AFTER;
    assert_eq!(show.tick(now + 29 * SECOND, Some(Pause::Covered)), None);
    assert_eq!(
        show.tick(late, Some(Pause::Covered)),
        Some(Step::Tell(Command::Release))
    );
    assert!(show.shown());
    assert_eq!(show.tick(late + SECOND, Some(Pause::Covered)), None);
    assert_eq!(
        show.tick(late + SECOND, None),
        Some(Step::Tell(Command::Play))
    );
}

#[test]
fn nothing_starts_while_paused_except_behind_settings() {
    let now = Instant::now();
    let mut show = Show::default();
    assert_eq!(show.tick(now, Some(Pause::Battery)), None);
    assert_eq!(show.tick(now, Some(Pause::Settings)), Some(Step::Start));
}

#[test]
fn a_crashing_player_is_restarted_a_few_times_with_longer_waits() {
    let mut now = Instant::now();
    let mut show = playing(now);
    for attempt in 0..RESTARTS {
        assert_eq!(show.failed(now, VideoError::Failed), Step::Stop);
        assert!(!show.shown());
        let wait = SECOND * 2 * (1 << attempt);
        assert_eq!(show.tick(now + wait / 2, None), None);
        now += wait;
        assert_eq!(show.tick(now, None), Some(Step::Start));
        show.ready(now);
    }
    assert_eq!(
        show.failed(now, VideoError::Failed),
        Step::GiveUp(VideoError::Failed)
    );
    assert!(show.over() && !show.shown());
    assert_eq!(show.tick(now + STEADY_AFTER, None), None);
}

#[test]
fn a_minute_of_play_forgives_earlier_crashes() {
    let mut now = Instant::now();
    let mut show = playing(now);
    for _ in 0..3 * RESTARTS {
        assert_eq!(show.failed(now, VideoError::Failed), Step::Stop);
        now += 20 * SECOND;
        assert_eq!(show.tick(now, None), Some(Step::Start));
        show.ready(now);
        now += STEADY_AFTER;
        show.tick(now, None);
    }
}

#[test]
fn a_file_that_can_not_play_is_not_tried_again() {
    let now = Instant::now();
    for error in [
        VideoError::Missing,
        VideoError::Codec,
        VideoError::Type,
        VideoError::TooWide,
        VideoError::TooLarge,
    ] {
        let mut show = Show::default();
        show.tick(now, None);
        assert_eq!(show.failed(now, error), Step::GiveUp(error));
    }
}

#[test]
fn a_player_that_never_shows_a_frame_is_stopped() {
    let now = Instant::now();
    let mut show = Show::default();
    show.tick(now, None);
    assert_eq!(show.tick(now + START_WITHIN / 2, None), None);
    assert_eq!(show.tick(now + START_WITHIN, None), Some(Step::Stop));
    assert_eq!(show.ready(now + START_WITHIN), None);
}

#[test]
fn a_player_decoding_on_the_processor_gives_way_to_the_still() {
    let now = Instant::now();
    let mut show = playing(now);
    assert_eq!(show.used(now, Duration::ZERO), None);
    assert_eq!(show.used(now + 10 * SECOND, SECOND), None);
    assert_eq!(show.used(now + 15 * SECOND, 9 * SECOND), None);
    assert_eq!(
        show.used(now + 20 * SECOND, 4 * SECOND),
        Some(Step::GiveUp(VideoError::Codec))
    );
    assert!(show.over());
}

#[test]
fn lines_survive_the_pipe_and_odd_ones_are_refused() {
    for command in [
        Command::Play,
        Command::Pause,
        Command::Release,
        Command::Size((2560, 1440)),
    ] {
        assert_eq!(Command::parse(&command.to_string()), Some(command));
    }
    let report = Report::Ready((3840, 2160));
    assert_eq!(Report::parse(&report.to_string()), Some(report));
    for bad in [
        "",
        "ready",
        "ready 0 5",
        "ready 1 99999",
        "ready 1 2 3",
        "ready -1 2",
        "x",
    ] {
        assert_eq!(Report::parse(bad), None, "{bad}");
        assert_eq!(Command::parse(bad), None, "{bad}");
    }
}

#[test]
fn frames_are_scaled_to_the_window_and_1440_lines() {
    let source = (3840, 2160);
    assert_eq!(target(source, (2560, 1440)), (2560, 1440));
    assert_eq!(target(source, (1280, 720)), (1280, 720));
    assert_eq!(target(source, (5120, 2880)), (2560, 1440));
    assert_eq!(target(source, (1281, 100)), (1282, 722));
    assert_eq!(target((1280, 720), (2560, 1440)), (1280, 720));
    assert_eq!(target((2160, 3840), (2160, 3840)), (810, 1440));
    assert_eq!(target((1, 1), (0, 0)), (16, 16));
}

const fn rect(left: i32, top: i32, right: i32, bottom: i32) -> Rect {
    Rect {
        left,
        top,
        right,
        bottom,
    }
}

#[test]
fn a_window_is_hidden_only_when_nothing_of_it_is_left() {
    let screens = [rect(0, 0, 2560, 1440), rect(2560, 0, 5120, 1440)];
    let window = rect(100, 100, 1100, 900);
    assert!(visible(window, &screens, &[]));
    assert!(!visible(window, &screens, &[rect(0, 0, 2560, 1440)]));
    let halves = [rect(0, 0, 600, 1440), rect(600, 0, 2560, 1440)];
    assert!(!visible(window, &screens, &halves));
    assert!(visible(window, &screens, &halves[..1]));
    assert!(visible(window, &screens, &[rect(100, 100, 1100, 899)]));
    assert!(!visible(rect(-900, -900, -100, -100), &screens, &[]));
    let across = rect(2000, 100, 3000, 900);
    assert!(visible(across, &screens, &[screens[0]]));
    assert!(!visible(across, &screens, &screens));
}

#[test]
fn hdr_stops_a_video_at_once_and_only_a_quiet_spell_brings_it_back() {
    let now = Instant::now();
    let mut guard = Guard::default();
    assert_eq!(guard.tick(now, None), None);
    assert!(!guard.barred());
    assert_eq!(
        guard.tick(now, Some(Bar::Hdr)),
        Some(Change::Barred(Bar::Hdr))
    );
    assert_eq!(guard.tick(now + SECOND, Some(Bar::Hdr)), None);
    assert!(guard.barred());
    assert_eq!(guard.tick(now + 2 * SECOND, None), None);
    assert_eq!(guard.tick(now + 4 * SECOND, Some(Bar::Hdr)), None);
    let clear = now + 5 * SECOND;
    assert_eq!(guard.tick(clear, None), None);
    assert_eq!(guard.tick(clear + CLEAR_FOR / 2, None), None);
    assert!(guard.barred());
    assert_eq!(guard.tick(clear + CLEAR_FOR, None), Some(Change::Open));
    assert!(!guard.barred());
    assert_eq!(guard.tick(clear + CLEAR_FOR, None), None);
}

#[test]
fn a_monitor_that_can_not_be_read_counts_as_hdr() {
    let now = Instant::now();
    for bar in [Bar::Unknown, Bar::Plain] {
        let mut guard = Guard::default();
        assert_eq!(guard.tick(now, Some(bar)), Some(Change::Barred(bar)));
        assert!(guard.barred());
        assert!(bar.card().ends_with("so the still is shown"));
        assert_eq!(
            guard.tick(now, Some(Bar::Hdr)),
            Some(Change::Barred(Bar::Hdr))
        );
    }
}
