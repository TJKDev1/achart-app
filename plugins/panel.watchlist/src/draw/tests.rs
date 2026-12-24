use std::cell::RefCell;

use achart_sdk::draw::theme::{ColorToken, LengthToken, Lengths};
use achart_sdk::draw::{Command, Point, Rect, shadow};

use super::{
    CHANGE_WIDTH, LEAST_BESIDE_CHANGE, Measured, ROW_HEIGHT_TOKEN, Text, change_color,
    change_width, focus_ring, left_edge, price_color, row_height,
};
use crate::rows::{Row, Trend};
use crate::tests::HalfEm;

fn row(price: &str, change: &str) -> Row {
    Row {
        symbol: "A".into(),
        price: price.into(),
        change: change.into(),
        trend: Trend::Up,
        is_over_a_day: true,
        is_active: false,
        lost: String::new(),
    }
}

/// `row` as the charted symbol's.
fn active(row: Row) -> Row {
    Row {
        is_active: true,
        ..row
    }
}

/// Calls `check` with a text measured by [`HalfEm`], and half the size of the rows' text, which is
/// how wide each character is.
fn with_text(check: impl Fn(Text<'_>, f32)) {
    let lengths = Lengths::base();
    let measured = RefCell::<Measured>::default();
    let text = Text {
        lengths: &lengths,
        measure: &HalfEm,
        measured: &measured,
    };
    check(text, lengths.length(LengthToken::TextSm) / 2.0);
}

#[test]
fn a_row_is_a_little_taller_than_a_control_unless_the_theme_says() {
    let mut lengths = Lengths::base();
    lengths.set_length(LengthToken::ControlHeight, 26.0);
    lengths.set_length(LengthToken::SmallSpace, 6.0);
    assert!((row_height(&lengths) - 29.0).abs() < 0.001);
    lengths.set_plugin_length(ROW_HEIGHT_TOKEN, 22.0);
    assert!((row_height(&lengths) - 22.0).abs() < 0.001);
    lengths.set_plugin_length(ROW_HEIGHT_TOKEN, 0.0);
    assert!((row_height(&lengths) - 1.0).abs() < 0.001, "never nothing");
}

#[test]
fn the_changes_column_narrows_before_a_price_is_cut_and_then_goes() {
    with_text(|text, half| {
        let size = 2.0 * half;
        let gap = text.lengths.length(LengthToken::MediumSpace);
        let wide = CHANGE_WIDTH * size;
        let is = |found: Option<f32>, wanted: f32| {
            found.is_some_and(|found| (found - wanted).abs() < 0.001)
        };
        // One character of symbol and twelve of price beside the column.
        let rows = [row("1,000,000.50", "+1.00%"), row("9", "")];
        let exact = 13.0 * half + 2.0 * gap + wide;
        assert!(is(change_width(&rows, exact + 0.1, text), wide));
        let narrower = change_width(&rows, exact - 0.1, text);
        assert!(is(narrower, 6.0 * half), "the widest change: {narrower:?}");
        let least = LEAST_BESIDE_CHANGE * size + gap + 6.0 * half;
        let long = [row("1,000,000,000.5", "+1.00%")];
        assert!(is(change_width(&long, least + 0.1, text), 6.0 * half));
        assert_eq!(change_width(&long, least - 0.1, text), None, "no room");

        let huge = [row("1", "+123456789.00%")];
        assert!(is(change_width(&huge, 1_000.0, text), 14.0 * half));
        let none = [row("1", "")];
        assert!(is(change_width(&none, 1_000.0, text), wide), "it stays");
        assert_eq!(change_width(&none, wide + gap, text), None);
    });
}

#[test]
fn a_symbol_wider_than_its_room_ends_in_an_ellipsis() {
    with_text(|text, half| {
        assert_eq!(text.fitted("ABCD", 4.0 * half), "ABCD");
        assert_eq!(text.fitted("ABCD", 4.0 * half - 1.0), "AB\u{2026}");
        assert_eq!(text.fitted("AB CD", 4.0 * half), "AB\u{2026}", "no space");
        assert_eq!(text.fitted("ÄÖÜß", 3.0 * half), "ÄÖ\u{2026}");
        assert_eq!(text.fitted("ABCD", half), "\u{2026}");
        assert_eq!(text.fitted("ABCD", half - 1.0), "");
    });
}

#[test]
fn a_change_takes_the_colour_of_its_way_and_its_ground() {
    for (trend, plain, charted) in [
        (Trend::Up, ColorToken::UpText, ColorToken::SelectedRowUp),
        (
            Trend::Down,
            ColorToken::DownText,
            ColorToken::SelectedRowDown,
        ),
        (
            Trend::Flat,
            ColorToken::TextMuted,
            ColorToken::SelectedRowText,
        ),
    ] {
        let row = Row {
            trend,
            ..row("1", "+1.00%")
        };
        assert_eq!(change_color(&row), plain, "{trend:?}");
        assert_eq!(change_color(&active(row)), charted, "{trend:?}, charted");
    }
    let old = Row {
        lost: "Offline".into(),
        ..row("1", "+1.00%")
    };
    assert_eq!(change_color(&old), ColorToken::TextMuted);
    assert_eq!(price_color(&old), ColorToken::TextMuted);
    assert_eq!(price_color(&row("1", "")), ColorToken::Text);
    assert_eq!(price_color(&row("", "")), ColorToken::TextMuted);
    let old = active(old);
    assert_eq!(change_color(&old), ColorToken::SelectedRowText);
    assert_eq!(price_color(&old), ColorToken::SelectedRowText);
}

#[test]
fn the_mark_follows_the_round_corners_of_the_left_edge() {
    let rect = Rect {
        x: 10.0,
        y: 20.0,
        width: 100.0,
        height: 30.0,
    };
    let outline = shadow::rounded_outline(rect, 4.0);
    let band = left_edge(&outline, 60.0, 2.0);
    let points: Vec<Point> = band.into_iter().flatten().collect();
    let right = points.iter().map(|point| point.x).fold(0.0, f32::max);
    let left = points.iter().map(|point| point.x).fold(f32::MAX, f32::min);
    assert!((left - 10.0).abs() < 0.001 && (right - 16.0).abs() < 0.001);
    let middle = |point: &&Point| (25.0..45.0).contains(&point.y);
    assert!(
        points.iter().filter(middle).all(|point| point.x <= 12.001),
        "two pixels wide between the corners"
    );
    let (top, foot) = points.iter().fold((f32::MAX, 0.0_f32), |(top, foot), at| {
        (top.min(at.y), foot.max(at.y))
    });
    assert!((top - 20.0).abs() < 0.001 && (foot - 50.0).abs() < 0.001);
}

/// Twice the area of the triangle.
fn double_area([a, b, c]: [Point; 3]) -> f32 {
    ((b.x - a.x) * (c.y - a.y) - (c.x - a.x) * (b.y - a.y)).abs()
}

#[test]
fn the_focus_ring_lies_inside_the_row_and_follows_its_corners() {
    let mut lengths = Lengths::base();
    lengths.set_length(LengthToken::FocusWidth, 3.0);
    lengths.set_length(LengthToken::MediumRadius, 8.0);
    let ground = Rect {
        x: 10.0,
        y: 20.0,
        width: 100.0,
        height: 30.0,
    };
    let Command::FillTriangles { color, triangles } = focus_ring(ground, &lengths) else {
        panic!("one fill");
    };
    assert_eq!(color, ColorToken::Focus.into());
    let area = |rect: Rect, radius: f32| -> f32 {
        let outline = shadow::rounded_outline(rect, radius);
        let centre = Point::new(rect.x + rect.width / 2.0, rect.y + rect.height / 2.0);
        shadow::fan(centre, &outline)
            .into_iter()
            .map(double_area)
            .sum()
    };
    let inside = Rect {
        x: 13.0,
        y: 23.0,
        width: 94.0,
        height: 24.0,
    };
    let ring: f32 = triangles.iter().copied().map(double_area).sum();
    let wanted = area(ground, 8.0) - area(inside, 5.0);
    assert!((ring - wanted).abs() < 0.1, "{ring} and not {wanted}");
    let is_in_the_band = |point: &Point| {
        let inner = (13.01..106.99).contains(&point.x) && (23.01..46.99).contains(&point.y);
        let outer = (9.99..110.01).contains(&point.x) && (19.99..50.01).contains(&point.y);
        // A corner's inner arc cuts across the inner rectangle's corner.
        let corner = (point.x < 18.01 || point.x > 101.99) && (point.y < 28.01 || point.y > 41.99);
        outer && (!inner || corner)
    };
    assert!(triangles.iter().flatten().all(is_in_the_band));
}
