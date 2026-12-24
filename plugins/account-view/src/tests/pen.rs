//! What the trading panels measure and draw with.

use std::cell::{Cell, RefCell};

use achart_sdk::draw::text::{Measure, Metrics, Run};
use achart_sdk::draw::theme::{ColorToken, LengthToken, Lengths, WeightToken};
use achart_sdk::draw::{Command, Length, Point, Rect};

use super::half_em::HalfEm;
use crate::pen::{
    Measured, Pen, Size, Style, chosen_ground, fill, fill_round, focus_ring, inset, outline,
};

const SMALL: Style = Style {
    size: LengthToken::TextSm,
    weight: WeightToken::Text,
};
const STRONG: Style = Style {
    size: LengthToken::TextSm,
    weight: WeightToken::Strong,
};
const PLACE: Rect = Rect {
    x: 10.0,
    y: 20.0,
    width: 100.0,
    height: 40.0,
};

/// Counts the texts it measures, for a font that can change.
#[derive(Debug, Default)]
struct Counting {
    count: Cell<usize>,
    generation: Cell<u64>,
}

impl Measure for Counting {
    fn measure(&self, run: &Run<'_>) -> Metrics {
        self.count.set(self.count.get() + 1);
        HalfEm.measure(run)
    }

    fn generation(&self) -> u64 {
        self.generation.get()
    }
}

#[test]
fn a_text_is_measured_once_until_a_view_goes_without_it() {
    let measure = Counting::default();
    let mut lengths = Lengths::base();
    let measured = RefCell::new(Measured::default());
    let view = |lengths: &Lengths, texts: &[(&str, Style)]| {
        measured.borrow_mut().begin(lengths, &measure);
        let pen = Pen {
            lengths,
            measure: &measure,
            measured: &measured,
        };
        measure.count.set(0);
        for (text, style) in texts {
            assert!(pen.advance(text, *style) > 0.0);
        }
        measured.borrow_mut().end();
        (measure.count.get(), measured.borrow().count())
    };
    assert_eq!(view(&lengths, &[("a", SMALL), ("a", SMALL)]), (1, 1));
    assert_eq!(view(&lengths, &[("a", SMALL), ("a", STRONG)]), (1, 2));
    assert_eq!(view(&lengths, &[("a", STRONG), ("b", SMALL)]), (1, 2));
    assert_eq!(view(&lengths, &[("a", SMALL)]), (1, 1), "it was forgotten");
    assert_eq!(view(&lengths, &[("a", SMALL)]), (0, 1));
    // Another font or another size of a text makes them all wrong.
    measure.generation.set(1);
    assert_eq!(view(&lengths, &[("a", SMALL)]), (1, 1));
    lengths.set_length(LengthToken::TextMd, 40.0);
    assert_eq!(view(&lengths, &[("a", SMALL)]), (1, 1));
    lengths.set_length(LengthToken::MediumSpace, 40.0);
    assert_eq!(view(&lengths, &[("a", SMALL)]), (0, 1));
}

/// Lets `ask` ask a pen whose letters are `size` / 2 wide.
fn with_pen<T>(size: f32, ask: impl FnOnce(Pen<'_>) -> T) -> T {
    let mut lengths = Lengths::base();
    lengths.set_length(LengthToken::TextSm, size);
    let measured = RefCell::new(Measured::default());
    ask(Pen {
        lengths: &lengths,
        measure: &HalfEm,
        measured: &measured,
    })
}

#[test]
fn a_text_too_long_ends_with_an_ellipsis() {
    let fitted = |text: &str, width: f32| {
        with_pen(20.0, |pen| {
            assert_eq!(
                pen.fits(text, SMALL, width),
                pen.fitted(text, SMALL, width) == text
            );
            pen.fitted(text, SMALL, width)
        })
    };
    assert_eq!(fitted("Locked", 60.0), "Locked");
    // What adding up rounds away is no reason to cut it.
    assert_eq!(fitted("Locked", 59.995), "Locked");
    assert_eq!(fitted("Locked", 59.0), "Lock\u{2026}");
    assert_eq!(fitted("Locked", 50.0), "Lock\u{2026}");
    assert_eq!(fitted("No key", 40.0), "No\u{2026}", "not after a space");
    assert_eq!(fitted("Locked", 19.0), "");
    assert_eq!(fitted("\u{e9}\u{e9}\u{e9}", 20.0), "\u{e9}\u{2026}");
    let size = with_pen(20.0, |pen| pen.size("abc", SMALL));
    let whole = Size {
        advance: 30.0,
        ascent: 15.0,
        height: 20.0,
    };
    assert_eq!(size, whole);
    let debug = with_pen(20.0, |pen| format!("{pen:?}"));
    assert_eq!(debug, "Pen { .. }");
}

#[test]
fn a_text_stands_in_the_middle_of_its_line() {
    with_pen(20.0, |pen| {
        let ink = (STRONG, ColorToken::Danger);
        let origin = |command: &Command| {
            let Command::Text { origin, .. } = command else {
                panic!("{command:?}");
            };
            *origin
        };
        // The line is 20 high in 40, and its letters stand 15 below its top.
        let written = pen.write("abc", 7.0, PLACE, ink);
        assert_eq!(origin(&written), Point::new(7.0, 45.0));
        let centred = pen.write_centred("abc", PLACE, ink);
        assert_eq!(origin(&centred), Point::new(45.0, 45.0));
        let right = pen.write_right("abc", PLACE, ink);
        assert_eq!(origin(&right), Point::new(80.0, 45.0));
        let Command::Text {
            content,
            size,
            color,
            weight,
            ..
        } = written
        else {
            panic!("no text");
        };
        assert_eq!(content, "abc");
        assert_eq!(size, Length::Token(LengthToken::TextSm));
        assert_eq!(color, ColorToken::Danger.into());
        assert_eq!(weight, WeightToken::Strong.into());
    });
}

/// The corners of what `command` fills, and its colour.
fn filled(command: &Command) -> (Vec<Point>, ColorToken) {
    let Command::FillTriangles { color, triangles } = command else {
        panic!("{command:?}");
    };
    let tokens = [
        ColorToken::Track,
        ColorToken::Focus,
        ColorToken::Border,
        ColorToken::SelectedOption,
        ColorToken::SelectedOptionEdge,
    ];
    let token = tokens.into_iter().find(|&token| *color == token.into());
    (triangles.concat(), token.unwrap())
}

/// The area that `command` fills, if no triangle lies over another.
fn area(command: &Command) -> f32 {
    let (corners, _) = filled(command);
    let of = |corners: &[Point]| {
        let [a, b, c] = [corners[0], corners[1], corners[2]];
        ((b.x - a.x) * (c.y - a.y) - (c.x - a.x) * (b.y - a.y)).abs() / 2.0
    };
    corners.chunks(3).map(of).sum()
}

fn has(corners: &[Point], x: f32, y: f32) -> bool {
    let mut corners = corners.iter();
    corners.any(|corner| (corner.x - x).abs() < 0.01 && (corner.y - y).abs() < 0.01)
}

#[test]
fn a_controls_ground_and_edge_have_round_corners() {
    let mut lengths = Lengths::base();
    lengths.set_length(LengthToken::SmallRadius, 4.0);
    lengths.set_length(LengthToken::ThinLineWidth, 1.0);
    lengths.set_length(LengthToken::FocusWidth, 3.0);
    let ground = fill_round(PLACE, ColorToken::Track, &lengths);
    let (corners, color) = filled(&ground);
    assert_eq!(color, ColorToken::Track);
    assert!(has(&corners, 14.0, 20.0) && has(&corners, 110.0, 56.0));
    assert!(!has(&corners, 10.0, 20.0), "the corner is round");
    // Less what the four round corners lack, which is about 0.86 of the radius' square.
    let whole = 4000.0 - 0.86 * 16.0;
    assert!((area(&ground) - whole).abs() < 1.5, "{}", area(&ground));

    let edge = outline(PLACE, ColorToken::Border, &lengths);
    let (corners, color) = filled(&edge);
    assert_eq!(color, ColorToken::Border);
    // Inside its place, with an inner side as round as is left.
    assert!(has(&corners, 14.0, 20.0) && has(&corners, 14.0, 21.0));
    let inner = 98.0 * 38.0 - 0.86 * 9.0;
    assert!(
        (area(&edge) - (whole - inner)).abs() < 1.5,
        "{}",
        area(&edge)
    );

    let ring = focus_ring(PLACE, &lengths);
    let (corners, color) = filled(&ring);
    assert_eq!(color, ColorToken::Focus);
    assert!(has(&corners, 14.0, 20.0) && has(&corners, 14.0, 23.0));
    let inner = 94.0 * 34.0 - 0.86;
    assert!(
        (area(&ring) - (whole - inner)).abs() < 1.5,
        "{}",
        area(&ring)
    );
    // A line thicker than the corner is round has a sharp inside.
    lengths.set_length(LengthToken::SmallRadius, 2.0);
    let (corners, _) = filled(&focus_ring(PLACE, &lengths));
    assert!(has(&corners, 13.0, 23.0));
}

#[test]
fn a_place_shrinks_and_grows_on_every_side() {
    let place = |x, y, width, height| Rect {
        x,
        y,
        width,
        height,
    };
    assert_eq!(inset(PLACE, 3.0), place(13.0, 23.0, 94.0, 34.0));
    assert_eq!(inset(PLACE, -2.0), place(8.0, 18.0, 104.0, 44.0));
    assert_eq!(inset(PLACE, 30.0), place(40.0, 50.0, 40.0, 0.0));
    assert_eq!(inset(PLACE, 60.0), place(70.0, 80.0, 0.0, 0.0));
    let filled = Command::FillRects {
        color: ColorToken::Divider.into(),
        rects: vec![PLACE],
    };
    assert_eq!(fill(PLACE, ColorToken::Divider), filled);
}

#[test]
fn a_chosen_option_has_a_ground_or_a_line() {
    let mut lengths = Lengths::base();
    lengths.set_length(LengthToken::SelectedOptionUnderlineWidth, 0.0);
    let ground = chosen_ground(PLACE, &lengths);
    let colors: Vec<_> = ground.iter().map(|command| filled(command).1).collect();
    let both = [ColorToken::SelectedOption, ColorToken::SelectedOptionEdge];
    assert_eq!(colors, both);
    lengths.set_length(LengthToken::SelectedOptionUnderlineWidth, 3.0);
    let foot = Rect {
        y: 57.0,
        height: 3.0,
        ..PLACE
    };
    let line = fill(foot, ColorToken::SelectedOptionUnderline);
    assert_eq!(chosen_ground(PLACE, &lengths), [line]);
}
