use xtask::bench::{
    BUDGETS, Budgets, Profile, Report, Sample, confirm_injected, median, parse_perf_run,
    parse_process, records_perf, report,
};

const MB: u64 = 1024 * 1024;
const MB_F: f64 = 1024.0 * 1024.0;

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-6
}

fn sample(window_ms: f64, private_bytes: u64, cpu_percent: f64, jank: Option<f64>) -> Sample {
    Sample {
        window_ms,
        private_bytes,
        working_set: private_bytes * 3,
        cpu_percent,
        jank_per_1000: jank,
        longest_frame_ms: jank.map(|_| 40.0),
    }
}

fn row<'a>(report: &'a Report, name: &str) -> &'a xtask::bench::Row {
    report
        .rows
        .iter()
        .find(|row| row.name == name)
        .unwrap_or_else(|| panic!("no {name} row in {:?}", report.rows))
}

#[test]
fn wallpaper_profile_has_its_memory_budget() {
    let wallpaper = Profile::Wallpaper.budgets();
    assert_eq!(wallpaper.idle_memory_bytes, 41 * MB);
    assert_eq!(
        Budgets {
            idle_memory_bytes: BUDGETS.idle_memory_bytes,
            ..wallpaper
        },
        BUDGETS
    );
    assert_eq!(Profile::Layout.budgets(), BUDGETS);
    assert_eq!(Profile::Default.budgets(), BUDGETS);
    let clean = [sample(1000.0, 200 * MB, 0.0, Some(0.0))];
    let injected = [sample(1010.0, 240 * MB, 0.1, Some(0.5))];
    assert!(report(&clean, &injected, &[], &wallpaper).pass);
    assert!(!report(&clean, &injected, &[], &BUDGETS).pass);
    assert_eq!(
        serde_json::to_value(Profile::Wallpaper).unwrap(),
        "wallpaper"
    );
    assert_eq!(Profile::Wallpaper.name(), "wallpaper");
    assert!(Profile::Default.setup().is_none());
}

#[test]
fn median_of_odd_and_even() {
    assert!((median(&mut [3.0, 1.0, 2.0]) - 2.0).abs() < f64::EPSILON);
    assert!((median(&mut [4.0, 1.0, 3.0, 2.0]) - 2.5).abs() < f64::EPSILON);
}

#[test]
fn passes_inside_all_budgets() {
    let clean = [
        sample(1000.0, 200 * MB, 0.1, Some(0.5)),
        sample(1010.0, 202 * MB, 0.1, Some(0.5)),
    ];
    let injected = [
        sample(1030.0, 210 * MB, 0.2, Some(0.5)),
        sample(1040.0, 212 * MB, 0.2, Some(0.5)),
    ];
    let report = report(&clean, &injected, &[30.0, 30.0], &BUDGETS);
    assert!(report.pass, "{:?}", report.rows);
    assert!((row(&report, "cold start").added - 30.0).abs() < 1e-9);
    assert!(near(row(&report, "idle memory").added, 10.0 * MB_F));
    assert!((row(&report, "idle cpu").added - 0.1).abs() < 1e-9);
    assert!(row(&report, "jank").added.abs() < 1e-9);
    assert!(report.rows.iter().all(|row| row.pass));
}

#[test]
fn reads_discords_perf_run_record() {
    let json = include_str!("fixtures/perf-run.json");
    let (per_1000, longest) = parse_perf_run(json).unwrap();
    assert!(near(per_1000, 3.0 / 5457.0 * 1000.0));
    assert!((per_1000 - 0.55).abs() < 0.01);
    assert!((longest - 42.3).abs() < 1e-9);
    assert_eq!(
        parse_perf_run(
            r#"{"jank":{"total_frame_count":0,"jank_frame_count":0,"longest_frame_ms":0.0}}"#
        ),
        None
    );
    assert_eq!(parse_perf_run("{}"), None);
}

#[test]
fn reads_get_process_json() {
    let one = r#"{"PrivateMemorySize64":104857600,"WorkingSet64":314572800,"CPU":12.5}"#;
    assert_eq!(parse_process(one), Some((104_857_600, 314_572_800, 12.5)));
    let two = r#"[{"PrivateMemorySize64":100,"WorkingSet64":300,"CPU":1.5},{"PrivateMemorySize64":20,"WorkingSet64":30,"CPU":0.25}]"#;
    assert_eq!(parse_process(two), Some((120, 330, 1.75)));
    assert_eq!(parse_process(""), None);
    assert_eq!(parse_process("[]"), None);
    assert_eq!(
        parse_process(r#"{"PrivateMemorySize64":1,"WorkingSet64":1,"CPU":null}"#),
        None
    );
}

#[test]
fn missing_scroll_data_skips_the_jank_row() {
    let clean = [sample(1000.0, 100 * MB, 0.0, None)];
    let injected = [sample(1010.0, 101 * MB, 0.0, Some(9.0))];
    let report = report(&clean, &injected, &[10.0], &BUDGETS);
    assert!(report.rows.iter().all(|row| row.name != "jank"));
    assert!(report.pass, "{:?}", report.rows);
}

#[test]
fn a_budget_must_be_undercut() {
    let clean = [sample(1000.0, 100 * MB, 0.0, None)];
    let injected = [sample(1050.0, 100 * MB, 0.0, None)];
    let report = report(&clean, &injected, &[], &BUDGETS);
    assert!(!row(&report, "cold start").pass);
    assert!(!report.pass);
}

fn perf(started: &str, safe_mode: &str) -> String {
    format!(
        r#"{{"hook_ms":61.5,"start_ms":900.0,"locators_reused":70,"locators_found":0,"plugins":0,{started}{safe_mode}"js":false}}"#
    )
}

#[test]
fn an_injected_start_needs_a_started_record_outside_safe_mode() {
    let missing = confirm_injected(None).unwrap_err();
    assert!(missing.contains("0.1.0-alpha.16"), "{missing}");
    assert!(confirm_injected(Some("not json")).is_err());

    let default_off =
        confirm_injected(Some(&perf(r#""started":true,"#, r#""safe_mode":false,"#))).unwrap();
    assert_eq!(default_off["plugins"].as_u64(), Some(0));
    assert_eq!(default_off["hook_ms"].as_f64(), Some(61.5));

    let safe =
        confirm_injected(Some(&perf(r#""started":true,"#, r#""safe_mode":true,"#))).unwrap_err();
    assert!(safe.contains("safe mode"), "{safe}");
    assert!(confirm_injected(Some(&perf(r#""started":true,"#, ""))).is_err());
    assert!(confirm_injected(Some(&perf("", r#""safe_mode":false,"#))).is_err());
    let failed =
        confirm_injected(Some(&perf(r#""started":false,"#, r#""safe_mode":false,"#))).unwrap_err();
    assert!(failed.contains("did not start"), "{failed}");
}
