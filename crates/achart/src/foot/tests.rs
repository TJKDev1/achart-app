use achart_draw::theme::{ColorToken, Layer, LengthToken, Mode, Theme, Value, WeightToken};
use achart_draw::{Command, Rect};

use super::{Foot, height};
use crate::test_support::HalfEm;

fn foot(theme: &Theme, width: f32) -> Foot<'_> {
    Foot {
        theme,
        area: Rect {
            x: 0.0,
            y: 0.0,
            width,
            height: 600.0,
        },
        avoid: &[],
        measure: &HalfEm,
    }
}

/// A theme whose lengths are all odd and different: a toast is 43 high, 17 above the foot, and 7.5
/// from what it avoids.
fn odd() -> Theme {
    let mut layer = Layer::new("odd");
    for (token, length) in [
        (LengthToken::ControlHeight, "28"),
        (LengthToken::SmallSpace, "5"),
        (LengthToken::LargeSpace, "17"),
    ] {
        layer.set(token, Value::parse(length).unwrap());
    }
    Theme::from_layers(Mode::Dark, vec![layer])
}

/// The corner of a panel 121 wide at the foot of an area from 51.25 to 652.5 and from 40 to 443.6 that
/// avoids `busy`.
fn corner(busy: &[[f32; 4]]) -> (f32, f32) {
    let theme = odd();
    let avoid: Vec<Rect> = busy.iter().copied().map(rect).collect();
    let foot = Foot {
        theme: &theme,
        area: rect([51.25, 40.0, 601.25, 403.6]),
        avoid: &avoid,
        measure: &HalfEm,
    };
    let place = foot.place(121.0);
    assert_eq!((place.width, place.height), (121.0, 43.0));
    (place.x, place.y)
}

fn rect([x, y, width, height]: [f32; 4]) -> Rect {
    Rect {
        x,
        y,
        width,
        height,
    }
}

/// What a line of `text` says in `room`. A character of the base theme's text is 6 wide.
fn said(text: &str, room: f32) -> String {
    let theme = Theme::new(Mode::Dark);
    let line = foot(&theme, 800.0).line(text, WeightToken::Text, room);
    let row = Rect {
        x: 0.0,
        y: 0.0,
        width: room,
        height: 40.0,
    };
    let Command::Text { content, .. } = line.draw(0.0, row, ColorToken::Text) else {
        panic!("a line draws its text");
    };
    content
}

#[test]
fn a_line_that_fits_is_whole_and_a_longer_one_ends_in_an_ellipsis() {
    assert_eq!(said("Undone", 36.0), "Undone", "to the pixel");
    assert_eq!(said("Undone", 35.0), "Undo\u{2026}");
    assert_eq!(said("Red up on", 30.0), "Red\u{2026}", "no space before it");
}

#[test]
fn a_cut_never_ends_in_two_ellipses_or_splits_a_character() {
    assert_eq!(said("Wait\u{2026} more", 40.0), "Wait\u{2026}");
    assert_eq!(said("Zoe\u{308}s chart", 24.0), "Zoe\u{308}\u{2026}");
    assert_eq!(said("Zoe\u{308}s chart", 18.0), "Zo\u{2026}");
}

#[test]
fn no_room_leaves_the_ellipsis_alone() {
    for room in [5.0, 0.0, -20.0] {
        assert_eq!(said("Undone", room), "\u{2026}");
    }
    assert_eq!(said("", 0.0), "");
}

#[test]
fn a_panel_stays_inside_its_area_and_the_designs_width() {
    let theme = Theme::new(Mode::Dark);
    for (area, widest) in [(800.0, 640.0), (672.0, 640.0), (300.0, 268.0), (20.0, 0.0)] {
        let got = foot(&theme, area).widest();
        assert!((got - widest).abs() < 0.01, "{area}: {got}");
    }
    assert!((height(&theme) - 40.0).abs() < 0.01);
}

#[test]
fn a_panel_stands_in_the_middle_of_its_areas_foot() {
    // 51.25 and half of 601.25 less 121, and 443.6 less 43 and 17, to the nearest pixel.
    let foot = (291.0, 384.0);
    assert_eq!(corner(&[]), foot);
    for beside in [
        [419.5, 300.0, 50.0, 200.0],
        [200.0, 300.0, 83.5, 200.0],
        [300.0, 434.5, 50.0, 50.0],
        [300.0, 500.0, 50.0, 50.0],
        [300.0, 300.0, 50.0, 76.5],
    ] {
        assert_eq!(corner(&[beside]), foot, "7.5 from {beside:?}");
    }
}

#[test]
fn a_panel_goes_left_or_up_to_the_lowest_free_place() {
    let middle = [300.0, 390.0, 50.0, 20.0];
    let left = [60.0, 380.0, 50.0, 20.0];
    // 390 less 7.5 and 43, to the pixel above.
    assert_eq!(corner(&[middle]), (68.0, 384.0), "at the left");
    assert_eq!(
        corner(&[middle, left]),
        (291.0, 339.0),
        "over the middle one"
    );
    // 380 less the same.
    let higher = [300.0, 340.0, 50.0, 20.0];
    assert_eq!(
        corner(&[middle, left, higher]),
        (68.0, 329.0),
        "over the left one"
    );
    for nearer in [
        [419.0, 390.0, 50.0, 20.0],
        [250.0, 390.0, 34.0, 20.0],
        [300.0, 434.0, 50.0, 20.0],
        [300.0, 300.0, 50.0, 77.0],
    ] {
        assert_eq!(corner(&[nearer]), (68.0, 384.0), "too near: {nearer:?}");
    }
}

#[test]
fn a_panel_without_a_free_place_stays_at_the_foot() {
    let foot = (291.0, 384.0);
    assert_eq!(corner(&[[51.0, 40.0, 601.0, 404.0]]), foot);
    // Free only from 39 on, which is over the area.
    assert_eq!(corner(&[[51.0, 90.4, 601.0, 354.0]]), foot);
    assert_eq!(corner(&[[51.0, 90.5, 601.0, 354.0]]), (291.0, 40.0));
}

#[test]
fn rows_of_toasts_are_whole_pixels_apart_and_stay_in_the_area() {
    let theme = odd();
    let foot = |height: f32| Foot {
        theme: &theme,
        area: rect([51.25, 40.0, 601.25, height]),
        avoid: &[],
        measure: &HalfEm,
    };
    // 43 and 7.5, to the pixel above.
    let places = [0, 1, 2].map(|row| foot(403.6).raised(row).place(121.0));
    let at = |y: f32| rect([291.0, y, 121.0, 43.0]);
    assert_eq!(places, [at(384.0), at(333.0), at(282.0)]);
    // One row needs 60, and each further one 51.
    let rows = [30.0, 60.0, 110.0, 111.0, 162.0, 403.6].map(|height| foot(height).rows());
    assert_eq!(rows, [1, 1, 1, 2, 3, 7]);
}
