use std::cell::RefCell;

use achart_sdk::draw::theme::{ColorToken, LengthToken, Lengths};
use achart_sdk::draw::{Color, Command, Paint, Point, Rect, shadow};

use super::{
    CHANGE_WIDTH, Columns, Measured, ROW_HEIGHT_TOKEN, Text, change_color, focus_ring, left_edge,
    price_color, row_height,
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
        old_ink: None,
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
fn a_narrow_list_gives_up_the_quote_currency_and_then_the_changes() {
    with_text(|text, half| {
        let gap = text.lengths.length(LengthToken::MediumSpace);
        let wide = CHANGE_WIDTH * 2.0 * half;
        let long = Row {
            symbol: "DOGE/USD".into(),
            ..row("0.0501174", "+1.00%")
        };
        let rows = [row("9", ""), long];
        // In characters: the symbol is 8, or 6 as `DOGE/\u{2026}`, the price 9 and the change 6.
        let beside = |symbol: f32| (symbol + 9.0) * half + gap;
        let changes = 6.0 * half;
        let stages = [
            (beside(8.0) + gap + wide, Some(wide), false),
            (beside(8.0) + gap + changes, Some(changes), false),
            (beside(6.0) + gap + changes, Some(changes), true),
            (beside(8.0), None, false),
            (0.0, None, true),
        ];
        let is = |width: f32, change: Option<f32>, short_symbols: bool| {
            let found = Columns::of(&rows, width, text);
            let same = match (found.change, change) {
                (Some(found), Some(wanted)) => (found - wanted).abs() < 0.001,
                (found, wanted) => found == wanted,
            };
            assert!(
                same && found.short_symbols == short_symbols,
                "{found:?} at {width}, not {change:?} and {short_symbols}"
            );
        };
        for (least, change, short_symbols) in stages {
            is(least + 0.01, change, short_symbols);
        }
        for ((least, ..), (_, change, short_symbols)) in stages.iter().zip(&stages[1..]) {
            is(least - 0.01, *change, *short_symbols);
        }
    });
}

#[test]
fn the_changes_column_holds_the_widest_change_and_stays_without_one() {
    with_text(|text, half| {
        let width = |rows: &[Row], width| Columns::of(rows, width, text).change;
        let is = |found: Option<f32>, wanted: f32| {
            found.is_some_and(|found| (found - wanted).abs() < 0.001)
        };
        let huge = [row("1", "+123456789.00%"), row("1", "")];
        assert!(is(width(&huge, 1_000.0), 14.0 * half));
        let none = [row("1", "")];
        let wide = CHANGE_WIDTH * 2.0 * half;
        assert!(is(width(&none, 1_000.0), wide), "it stays");
        assert_eq!(width(&none, wide), None, "and gives way to the price");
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
        assert_eq!(change_color(&row), plain.into(), "{trend:?}");
        assert_eq!(
            change_color(&active(row)),
            charted.into(),
            "{trend:?}, charted"
        );
    }
    let old = Row {
        lost: "Offline".into(),
        ..row("1", "+1.00%")
    };
    assert_eq!(change_color(&old), ColorToken::TextMuted.into());
    assert_eq!(price_color(&old), ColorToken::TextMuted.into());
    assert_eq!(price_color(&row("1", "")), ColorToken::Text.into());
    assert_eq!(price_color(&row("", "")), ColorToken::TextMuted.into());

    let ink = Color::rgb(0x4a, 0x55, 0x57);
    let charted = |row: Row| {
        active(Row {
            old_ink: Some(ink),
            ..row
        })
    };
    let old = charted(old);
    assert_eq!(
        price_color(&old),
        Paint::Color(ink),
        "muted as the app says"
    );
    assert_eq!(change_color(&old), Paint::Color(ink), "and its word");
    let live = price_color(&charted(row("1", "+1.00%")));
    assert_eq!(live, ColorToken::SelectedRowText.into());
    let untold = Row {
        old_ink: None,
        ..old
    };
    assert_eq!(price_color(&untold), ColorToken::SelectedRowText.into());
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
