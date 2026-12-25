use plumecord_settings_ui::narrow::{Search, Step};

fn features(count: usize) -> Vec<String> {
    (0..count).map(|at| format!("F{at}")).collect()
}

fn run(count: usize, problem: impl Fn(&Search) -> bool) -> (Step, usize) {
    let mut search = Search::start(features(count)).unwrap();
    let most = search.questions();
    loop {
        assert!(search.question() <= search.questions());
        let gone = !problem(&search);
        let step = search.answer(gone);
        if step != Step::Ask {
            let asked = search.question() - 1;
            assert!(asked <= most, "{asked} questions, at most {most} promised");
            return (step, asked);
        }
    }
}

#[test]
fn every_single_culprit_is_found() {
    for count in 1..=70 {
        for culprit in features(count) {
            let (step, _) = run(count, |search| !search.is_off(&culprit));
            assert_eq!(step, Step::Found(culprit), "of {count}");
        }
    }
}

#[test]
fn a_problem_that_never_goes_away_blames_nobody() {
    for count in 1..=70 {
        assert_eq!(run(count, |_| true).0, Step::Nothing);
    }
}

#[test]
fn two_culprits_never_blame_an_innocent_feature() {
    for count in 2..=20 {
        for one in 0..count {
            for other in 0..one {
                let pair = [format!("F{one}"), format!("F{other}")];
                let (step, _) = run(count, |search| pair.iter().any(|id| !search.is_off(id)));
                match step {
                    Step::Found(found) => assert!(pair.contains(&found)),
                    Step::Nothing => {}
                    Step::Ask => unreachable!(),
                }
            }
        }
    }
}

#[test]
fn it_says_how_many_questions_are_left() {
    let count = |features: usize| Search::start(self::features(features)).unwrap().questions();
    assert_eq!([1, 2, 34, 64, 134].map(count), [1, 2, 7, 7, 9]);
    assert_eq!(Search::start(Vec::new()), None);
}

#[test]
fn what_was_on_survives_a_restart() {
    let mut search = Search::start(features(5)).unwrap();
    search.answer(true);
    let read = Search::parse(&search.json()).unwrap();
    assert_eq!(read, search);
    assert_eq!(read.on, features(5));
    assert_eq!(Search::parse(b"[]"), None);
}
