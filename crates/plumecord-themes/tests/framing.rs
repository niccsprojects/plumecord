use plumecord_themes::framing::Framing;
use plumecord_themes::theme::Fit;
use plumecord_themes::theme::ZOOM;

const IMAGE: (f32, f32) = (1600.0, 900.0);
const AREAS: [(f32, f32); 6] = [
    (1920.0, 1080.0),
    (2560.0, 1440.0),
    (1280.0, 1400.0),
    (800.0, 600.0),
    (3440.0, 1440.0),
    (640.0, 2000.0),
];

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.75
}

#[test]
fn the_focal_point_stays_put_when_the_window_resizes() {
    for zoom in [1.0, 1.35, 2.0, 4.0] {
        for focus in [(0.5, 0.5), (0.0, 1.0), (0.2, 0.8), (1.0, 0.0)] {
            let framing = Framing { zoom, focus };
            for area in AREAS {
                let placed = framing.place(IMAGE, area);
                assert!(close(
                    focus.0.mul_add(placed.size.0, placed.origin.0),
                    focus.0 * area.0
                ));
                assert!(close(
                    focus.1.mul_add(placed.size.1, placed.origin.1),
                    focus.1 * area.1
                ));
                assert!(close(placed.size.0 / placed.size.1, IMAGE.0 / IMAGE.1));
                let cover = (area.0 / IMAGE.0).max(area.1 / IMAGE.1);
                assert!(close(placed.size.0, IMAGE.0 * cover * zoom));
            }
        }
    }
}

#[test]
fn the_picture_covers_the_area_unless_zoomed_below_cover() {
    for area in AREAS {
        for zoom in [1.0, 1.01, 2.5, 4.0, 9.0] {
            for focus in [
                (0.0, 0.0),
                (1.0, 1.0),
                (0.37, 0.91),
                (-3.0, 7.0),
                (f32::NAN, 0.5),
            ] {
                let placed = Framing { zoom, focus }.place(IMAGE, area);
                assert!(
                    placed.origin.0 <= 0.5 && placed.origin.1 <= 0.5,
                    "{placed:?}"
                );
                assert!(
                    placed.origin.0 + placed.size.0 >= area.0 - 0.5,
                    "{placed:?}"
                );
                assert!(
                    placed.origin.1 + placed.size.1 >= area.1 - 0.5,
                    "{placed:?}"
                );
            }
        }
        let small = Framing {
            zoom: 0.5,
            focus: (1.0, 0.0),
        }
        .place(IMAGE, area);
        let along = |origin: f32, size: f32, area: f32| {
            let covers = origin <= 0.5 && origin + size >= area - 0.5;
            let inside = origin >= -0.5 && origin + size <= area + 0.5;
            covers || inside
        };
        assert!(along(small.origin.0, small.size.0, area.0), "{small:?}");
        assert!(along(small.origin.1, small.size.1, area.1), "{small:?}");
        assert!(small.size.0 < area.0 || small.size.1 < area.1);
    }
    let wild = Framing {
        zoom: f32::NAN,
        focus: (f32::INFINITY, f32::NEG_INFINITY),
    }
    .settled();
    assert_eq!((wild.zoom, wild.focus), (1.0, (1.0, 0.0)));
    assert_eq!(Framing { zoom: 0.01, ..wild }.settled().zoom, ZOOM.0);
    assert_eq!(Framing { zoom: 99.0, ..wild }.settled().zoom, ZOOM.1);
    let fine = Framing {
        zoom: 1.234_567,
        focus: (0.123_456, 0.999_99),
    }
    .settled();
    assert_eq!((fine.zoom, fine.focus), (1.23, (0.1235, 1.0)));
    assert_eq!(fine.settled(), fine);
}

#[test]
fn dragging_moves_the_picture_and_stops_at_its_edges() {
    let area = (1920.0, 1080.0);
    let start = Framing {
        zoom: 2.0,
        focus: (0.5, 0.5),
    };
    let before = start.place(IMAGE, area);
    let moved = start.moved(IMAGE, area, (300.0, -120.0));
    let after = moved.place(IMAGE, area);
    assert!(close(after.origin.0 - before.origin.0, 300.0));
    assert!(close(after.origin.1 - before.origin.1, -120.0));
    assert_eq!(moved.zoom, 2.0);
    let far = start.moved(IMAGE, area, (90_000.0, 90_000.0));
    assert_eq!(far.focus, (0.0, 0.0));
    let back = far.moved(IMAGE, area, (-90_000.0, -90_000.0));
    assert_eq!(back.focus, (1.0, 1.0));
    let tight = Framing::default().moved(IMAGE, area, (400.0, 400.0));
    assert_eq!(tight, Framing::default());
    let tall = Framing::default().moved(IMAGE, (800.0, 1000.0), (-100.0, 50.0));
    assert!(tall.focus.0 > 0.5);
    assert!((tall.focus.1 - 0.5).abs() < f32::EPSILON);
}

#[test]
fn zooming_keeps_the_point_under_the_pointer() {
    let area = (1920.0, 1080.0);
    let start = Framing {
        zoom: 1.5,
        focus: (0.3, 0.6),
    };
    let at = (700.0, 420.0);
    let before = start.place(IMAGE, area);
    let under = (
        (at.0 - before.origin.0) / before.size.0,
        (at.1 - before.origin.1) / before.size.1,
    );
    let zoomed = start.zoomed(IMAGE, area, 2.2, at);
    assert_eq!(zoomed.zoom, 2.2);
    let after = zoomed.place(IMAGE, area);
    assert!((under.0.mul_add(after.size.0, after.origin.0) - at.0).abs() < 2.0);
    assert!((under.1.mul_add(after.size.1, after.origin.1) - at.1).abs() < 2.0);
    let out = zoomed.zoomed(IMAGE, area, 0.1, (0.0, 0.0));
    assert_eq!(out.zoom, ZOOM.0);
    let corner = Framing {
        zoom: 1.0,
        focus: (0.0, 0.0),
    }
    .zoomed(IMAGE, area, 4.0, (0.0, 0.0));
    assert_eq!((corner.zoom, corner.focus), (4.0, (0.0, 0.0)));
}

#[test]
fn a_video_is_laid_like_its_still() {
    let lay = |fit, host| {
        plumecord_themes::framing::laid(
            fit,
            Framing {
                zoom: 2.0,
                focus: (0.0, 1.0),
            },
            (3840.0, 2160.0),
            (2560.0, 1440.0),
            host,
        )
    };
    let host = (2560.0, 1405.0);
    let cover = lay(Fit::Cover, host);
    assert_eq!((cover.size, cover.origin), ((2560.0, 1440.0), (0.0, -18.0)));
    let custom = lay(Fit::Custom, host);
    assert_eq!(
        (custom.size, custom.origin),
        ((5120.0, 2880.0), (0.0, -1475.0))
    );
    let center = lay(Fit::Center, host);
    assert_eq!(
        (center.size, center.origin),
        ((3840.0, 2160.0), (-640.0, -378.0))
    );
    let tall = lay(Fit::Contain, (2560.0, 1440.0));
    assert_eq!((tall.size, tall.origin), ((2560.0, 1440.0), (0.0, 0.0)));
}
