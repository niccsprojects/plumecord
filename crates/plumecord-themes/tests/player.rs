use std::time::{Duration, Instant};

use plumecord_themes::player::{AGAIN_AFTER, Command, Pause, RESTARTS, STEADY_AFTER, Show, Step};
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
    assert!(!show.over() && !show.shown());
    assert_eq!(show.tick(now + STEADY_AFTER, None), None);
    now += AGAIN_AFTER;
    assert_eq!(show.tick(now, Some(Pause::Minimized)), None);
    assert_eq!(show.tick(now, None), Some(Step::Start));
    assert_eq!(
        show.failed(now, VideoError::Failed),
        Step::GiveUp(VideoError::Failed)
    );
    assert_eq!(show.tick(now + AGAIN_AFTER, None), None);
    assert_eq!(show.tick(now + 2 * AGAIN_AFTER, None), Some(Step::Start));
}
