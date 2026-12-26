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
fn what_was_on_survives_a_restart() {
    let mut search = Search::start(features(5)).unwrap();
    search.answer(true);
    let read = Search::parse(&search.json()).unwrap();
    assert_eq!(read, search);
    assert_eq!(read.on, features(5));
    assert_eq!(Search::parse(b"[]"), None);
}
