//! Where the header and the chart's menu put everything, in numbers worked out by hand.
//!
//! The theme's sizes are all odd and unlike each other, on a screen with a scale of 1.25. So a wrong
//! sign or a wrong size anywhere gives another number.

use achart_sdk::commands::MenuContext;
use achart_sdk::draw::theme::{LengthToken, Lengths};
use achart_sdk::view::{ChangeDirection, ChangeSince, ReadoutChange};

use super::details::{installed_command, rect, text_origins};
use super::*;
use crate::context::{self, ContextMenu, MenuView};
use crate::readout::{HeaderRoom, readout_item};
use crate::surface::Env;

const SCALE: f32 = 1.25;

fn odd_sizes() -> Lengths {
    let mut lengths = Lengths::base();
    for (token, size) in [
        (LengthToken::ThinLineWidth, 1.0),
        (LengthToken::SmallSpace, 3.0),
        (LengthToken::SmallRadius, 5.0),
        (LengthToken::MediumSpace, 7.0),
        (LengthToken::LargeRadius, 9.0),
        (LengthToken::TextSm, 11.0),
        (LengthToken::TextMd, 13.0),
        (LengthToken::TextLg, 17.0),
        (LengthToken::LargeSpace, 19.0),
    ] {
        lengths.set_length(token, size * SCALE);
    }
    lengths.set_plugin_length(READOUT_SIZE_TOKEN, 31.0 * SCALE);
    lengths
}

#[track_caller]
fn is_at(point: Point, x: f32, y: f32) {
    let is_near = near(point.x, x) && near(point.y, y);
    assert!(is_near, "{point:?} is not at {x}, {y}");
}

/// Checks each text and where it starts.
#[track_caller]
fn writes(commands: &[Command], expected: &[(&str, f32, f32)]) {
    let texts = text_origins(commands);
    assert_eq!(texts.len(), expected.len(), "{texts:?}");
    for (&(text, at), &(content, x, y)) in texts.iter().zip(expected) {
        assert_eq!(text, content);
        is_at(at, x, y);
    }
}

/// A chart of Kraken's with a price and its change, or without both.
fn chart(has_price: bool) -> WindowChart {
    let readout = has_price.then(|| Readout {
        value: "100.0".into(),
        change: Some(ReadoutChange {
            amount: "+1.5".into(),
            percent: Some("+1.52%".into()),
            direction: ChangeDirection::Up,
            since: ChangeSince::Day,
        }),
    });
    WindowChart {
        source: Some(source_named("Kraken")),
        readout,
        ..sample_chart(1, "BTCUSDT", "1h", None)
    }
}

#[test]
fn the_header_puts_each_text_after_the_one_before() {
    let metrics = Metrics::of(&odd_sizes(), &FixedMeasure, RAIL);
    let area = rect(17.0, 23.0, 900.0, 600.0);
    let drawn = |has_price| {
        let chart = chart(has_price);
        let readout = readout_item(&chart, area, &metrics, &FixedMeasure).expect("a header");
        let Item::Drawing { commands, .. } = readout.item else {
            panic!("a drawing");
        };
        let room = HeaderRoom::after(None, &chart, &metrics, readout.width);
        (commands, readout.legend, readout.width, room.width())
    };
    // The first line has a height of 21.25 and starts 8.75 under the area's top.
    let first = [("BTCUSDT", 40.75, 48.75), ("Kraken · 1h", 131.3125, 48.75)];
    let second = [
        ("100.0", 40.75, 87.75),
        ("+1.5 +1.52%", 156.0625, 87.75),
        ("1 day", 263.125, 87.75),
    ];

    let (commands, legend, width, room) = drawn(true);
    writes(&commands, &[&first[..], &second].concat());
    is_at(legend, 23.75, 76.25);
    assert!(
        near(width, 260.1875),
        "to the end of the second line: {width}"
    );
    assert!(near(room, 261.25), "eleven times the large space: {room}");

    let (commands, legend, width, room) = drawn(false);
    writes(&commands, &first);
    is_at(legend, 23.75, 33.75);
    assert!(near(width, 173.75), "to the end of the first line: {width}");
    assert!(near(room, 190.0), "eight times the large space: {room}");
}

/// The settings preview draws a chart 260 or 300 wide. The header keeps its size there, so the room it
/// asks for can be more than the chart has.
#[test]
fn a_narrow_chart_has_the_same_header_until_it_is_too_small_for_one() {
    let metrics = Metrics::of(&odd_sizes(), &FixedMeasure, RAIL);
    let room = |has_price, width, height| {
        let chart = chart(has_price);
        let area = rect(17.0, 23.0, width, height);
        let readout = readout_item(&chart, area, &metrics, &FixedMeasure)?;
        Some(HeaderRoom::after(None, &chart, &metrics, readout.width).width())
    };
    for width in [300.0, 260.0, 95.0] {
        assert!(near(room(true, width, 300.0).unwrap(), 261.25), "{width}");
        assert!(near(room(false, width, 300.0).unwrap(), 190.0), "{width}");
    }
    // Four times the large space is the least width, and three times the least height.
    assert_eq!(room(true, 94.9, 300.0), None);
    assert!(room(true, 300.0, 71.25).is_some());
    assert_eq!(room(true, 300.0, 71.2), None);
}

/// The points of a filled round shape around its middle, and that middle.
#[track_caller]
fn round_shape(command: &Command) -> (Vec<Point>, Point) {
    let Command::FillTriangles { triangles, .. } = command else {
        panic!("a round shape: {command:?}");
    };
    let middle = triangles[0][0];
    assert!(triangles.iter().all(|corners| corners[0] == middle));
    (triangles.iter().map(|corners| corners[1]).collect(), middle)
}

/// Checks where each corner's arc starts, clockwise from the left end of the top left one. An arc has
/// five points.
#[track_caller]
fn has_arcs(outline: &[Point], starts: [(f32, f32); 4]) {
    for (index, (x, y)) in starts.into_iter().enumerate() {
        is_at(outline[5 * index], x, y);
    }
}

/// What the menu draws in a window of 941 by 653, and the place it takes: its corner and its size.
fn drawn(menu: &ContextMenu, lengths: &Lengths) -> (Vec<Command>, [Point; 2]) {
    let ctx = MenuView {
        installed: &Installed::default(),
        view: &two_chart_view(),
        bounds: rect(13.0, 29.0, 941.0, 653.0),
        metrics: &Metrics::of(lengths, &FixedMeasure, RAIL),
        env: Env {
            lengths,
            measure: &FixedMeasure,
        },
    };
    let Item::Drawing {
        commands, regions, ..
    } = context::item(menu, &ctx)
    else {
        panic!("a drawing");
    };
    let whole = &regions[0];
    let place = [
        Point::new(whole.x, whole.y),
        Point::new(whole.width, whole.height),
    ];
    (commands, place)
}

#[test]
fn the_charts_menu_lies_on_whole_pixels_with_its_edge_inside() {
    let mut menu = ContextMenu::open(ChartId(1), Point::new(211.6, 137.6));
    menu.hovered = Some(1);
    let (commands, [corner, size]) = drawn(&menu, &odd_sizes());
    // Three rows, each 23.75 high, with 3.75 around them, and as wide as the least a menu is.
    is_at(corner, 211.6, 137.6);
    is_at(size, 155.0, 78.75);

    let Command::Shadow { rect: under, .. } = &commands[0] else {
        panic!("its shadow first: {:?}", commands[0]);
    };
    assert_eq!(*under, rect(212.0, 138.0, 155.0, 78.0));
    let (ground, middle) = round_shape(&commands[1]);
    is_at(middle, 289.5, 177.0);
    has_arcs(
        &ground,
        [
            (212.0, 149.25),
            (355.75, 138.0),
            (367.0, 204.75),
            (223.25, 216.0),
        ],
    );
    // Half a line's width inside the ground, and round about the same points.
    let Command::Polyline { points, .. } = &commands[2] else {
        panic!("its edge: {:?}", commands[2]);
    };
    has_arcs(
        points,
        [
            (212.625, 149.25),
            (355.75, 138.625),
            (366.375, 204.75),
            (223.25, 215.375),
        ],
    );
    let (row, middle) = round_shape(&commands[3]);
    is_at(middle, 289.0, 177.0);
    has_arcs(
        &row,
        [
            (215.0, 171.25),
            (356.75, 165.0),
            (363.0, 182.75),
            (221.25, 189.0),
        ],
    );
    writes(
        &commands,
        &[
            ("Split right", 224.1, 158.1),
            ("Split below", 224.1, 181.85),
            ("Close chart", 224.1, 205.6),
        ],
    );
}

#[test]
fn the_charts_menu_is_as_wide_as_its_longest_row_and_no_wider_than_the_window() {
    let metrics = Metrics::of(&odd_sizes(), &FixedMeasure, RAIL);
    let long = InstalledCommand {
        menus: vec![MenuContext::Chart],
        ..installed_command(None, "Twenty letters or so", None)
    };
    let installed = Installed {
        commands: vec![long],
        ..Installed::default()
    };
    let rows = context::entries(&installed, &two_chart_view(), ChartId(1));
    let menu = ContextMenu::open(ChartId(1), Point::new(13.0, 29.0));
    let width = |bounds| {
        let placed = context::layout(&menu, &rows, bounds, &metrics, &FixedMeasure);
        (placed.bounds.width, placed.rows[0].width)
    };
    // The text is 178.75 wide, with 12.5 at each side. A row lies 3.75 inside the menu.
    let (menu_width, row) = width(rect(13.0, 29.0, 941.0, 653.0));
    assert!(
        near(menu_width, 203.75) && near(row, 196.25),
        "{menu_width}, {row}"
    );
    let (menu_width, row) = width(rect(13.0, 29.0, 100.0, 653.0));
    assert!(
        near(menu_width, 100.0) && near(row, 92.5),
        "{menu_width}, {row}"
    );
    assert_eq!(width(rect(13.0, 29.0, 0.0, 653.0)), (0.0, 0.0));
}

#[test]
fn a_theme_without_round_corners_or_spaces_still_has_a_menu_and_a_header() {
    let mut lengths = odd_sizes();
    lengths.set_length(LengthToken::LargeRadius, 0.0);
    lengths.set_length(LengthToken::LargeSpace, 0.0);
    let menu = ContextMenu::open(ChartId(1), Point::new(212.0, 138.0));
    let (commands, _) = drawn(&menu, &lengths);
    let Command::Polyline { points, .. } = &commands[2] else {
        panic!("its edge: {:?}", commands[2]);
    };
    is_at(points[0], 212.625, 138.625);
    is_at(points[4], 212.625, 138.625);

    // The room grows by whole pixels then.
    let metrics = Metrics::of(&lengths, &FixedMeasure, RAIL);
    for (width, expected) in [(0.0, 0.0), (10.4, 11.0), (12.0, 12.0)] {
        let room = HeaderRoom::after(None, &chart(true), &metrics, width);
        assert!(near(room.width(), expected), "{width}");
    }
}
