//! Where the ticket puts everything, in numbers worked out by hand from the design's rules.
//!
//! The theme's sizes are all odd and unlike each other, on a screen with a scale of 1.25. So a wrong
//! sign or a wrong size anywhere gives another number.

use achart_plugin_account_view::pen::{Measured, Pen};
use achart_sdk::draw::input::{Button, NamedKey, PointerAction};
use achart_sdk::draw::theme::{ColorToken, LengthToken, Lengths};
use achart_sdk::draw::{Command, Point, Rect};
use std::cell::RefCell;

use super::half_em::HalfEm;
use super::looks::{is_at, near, shapes};
use super::made::{LIVE, data};
use super::screen::{PAPER, Screen, texts};
use super::{TERMS, paper};
use crate::draw::{ButtonLook, Does, Over};
use crate::places::{Places, Shape};
use crate::ticket::{EXIT, HAS_STOP, HAS_TARGET, KIND, SEND, SIDE, UNIT, key_of};
use crate::words::{ButtonWords, Ink, Line};
use crate::{Field, draw};

const SCALE: f32 = 1.25;

/// The spaces are 3.75 and 8.75 then, a control is 33.75 high, and a letter is 5.625, 6.875 or 8.125
/// wide.
fn odd_sizes() -> Lengths {
    let mut lengths = Lengths::base();
    for (token, size) in [
        (LengthToken::ThinLineWidth, 1.0),
        (LengthToken::FocusWidth, 2.0),
        (LengthToken::SmallSpace, 3.0),
        (LengthToken::SmallRadius, 5.0),
        (LengthToken::MediumSpace, 7.0),
        (LengthToken::TextXs, 9.0),
        (LengthToken::TextSm, 11.0),
        (LengthToken::TextMd, 13.0),
        (LengthToken::LargeSpace, 19.0),
        (LengthToken::PaletteRowHeight, 23.0),
        (LengthToken::ControlHeight, 27.0),
    ] {
        lengths.set_length(token, size * SCALE);
    }
    lengths
}

/// Draws `screen` in a panel so wide and so high, where a line of `underline` marks what is chosen, or
/// a ground if that is 0.
fn resize(screen: &mut Screen, (width, height): (f32, f32), underline: f32) {
    screen.size.width = width;
    screen.size.height = height;
    screen.lengths = odd_sizes();
    let token = LengthToken::SelectedOptionUnderlineWidth;
    screen.lengths.set_length(token, underline * SCALE);
    screen.look();
}

/// Checks that these are all the texts there are, and where each starts.
#[track_caller]
fn writes(commands: &[Command], expected: &[(&str, f32, f32)]) {
    let mut drawn = texts(commands);
    for &(text, x, y) in expected {
        let is_it =
            |one: &super::screen::Drawn| one.text == text && near(one.at.x, x) && near(one.at.y, y);
        let at = drawn.iter().position(is_it);
        drawn.remove(at.unwrap_or_else(|| panic!("{text} is not at {x}, {y}: {drawn:#?}")));
    }
    assert!(drawn.is_empty(), "{drawn:?}");
}

/// Checks that these are all the shapes in `color`, from the first drawn to the last.
#[track_caller]
fn has(commands: &[Command], color: ColorToken, expected: &[[f32; 4]]) {
    let found = shapes(commands, color);
    let is_same = found.len() == expected.len()
        && found
            .iter()
            .zip(expected)
            .all(|(one, other)| is_at(*one, *other));
    assert!(is_same, "{color:?}: {found:#?}");
}

/// Where the texts of the fields show, on the panel.
fn windows(commands: &[Command]) -> Vec<Rect> {
    let clips = commands.iter().filter_map(|command| {
        let Command::Clip { offset, rect, .. } = command else {
            return None;
        };
        Some(Rect {
            x: rect.x + offset.x,
            y: rect.y + offset.y,
            ..*rect
        })
    });
    clips.collect()
}

/// The design's buy in a panel 20 px lower than it wants to be, so 4.6625 are left between the rows.
fn usual() -> Screen {
    let mut screen = Screen::with_buy();
    screen.press(EXIT.child(1));
    screen.fill(Field::Stop, "94700.0");
    screen.press(SIDE.child(0));
    resize(&mut screen, (380.0, 500.0), 0.0);
    screen
}

#[test]
fn the_texts_of_the_usual_ticket_stand_where_the_design_says() {
    writes(
        &usual().viewed.commands,
        &[
            ("Order", 13.125, 24.0625),
            ("Free $31,540.21", 235.625, 24.0625),
            ("Buy", 89.844, 65.9375),
            ("Sell", 261.719, 65.9375),
            ("Market", 48.333, 104.35),
            ("Limit", 169.688, 104.35),
            ("Stop", 291.042, 104.35),
            ("Price", 13.125, 142.7625),
            ("95,400.0", 295.3125, 142.7625),
            ("\u{2212}1.27% from last", 275.0, 168.075),
            ("Size", 13.125, 199.6125),
            ("0.0500", 227.5, 199.6125),
            ("$4,770.00 \u{b7} 15.2%", 269.375, 224.925),
            ("BTC", 288.75, 198.3625),
            ("$", 322.5, 198.3625),
            ("%", 348.75, 198.3625),
            ("Exit", 13.125, 256.4625),
            ("None", 122.083, 256.4625),
            ("Stop", 213.125, 256.4625),
            ("Target", 296.042, 256.4625),
            ("Stop", 13.125, 294.875),
            ("94,700.0", 295.3125, 294.875),
            ("\u{2212}$65.86 \u{b7} \u{2212}0.73%", 275.0, 320.1875),
            ("Fee", 13.125, 402.6875),
            ("$11.93", 325.625, 402.6875),
            ("Cost", 13.125, 423.8125),
            ("$4,781.93", 305.0, 423.8125),
            ("Paper buy 0.0500 BTC", 108.75, 471.25),
        ],
    );
}

#[test]
fn the_grounds_and_edges_of_the_usual_ticket_are_where_the_design_says() {
    let screen = usual();
    let commands = &screen.viewed.commands;
    let chosen = [
        [15.0, 46.875, 174.0625, 30.0],
        [132.2917, 85.2875, 115.4167, 30.0],
        [184.7917, 237.4, 89.1667, 30.0],
    ];
    has(commands, ColorToken::SelectedOption, &chosen);
    has(commands, ColorToken::SelectedOptionEdge, &chosen);
    let unit = [282.8125, 183.05, 28.75, 25.0];
    has(
        commands,
        ColorToken::Track,
        &[
            [13.125, 45.0, 353.75, 33.75],
            [13.125, 83.4125, 353.75, 33.75],
            [91.875, 235.525, 275.0, 33.75],
            unit,
        ],
    );
    let fields = [121.825, 178.675, 273.9375].map(|y| [91.875, y, 275.0, 33.75]);
    has(commands, ColorToken::Background, &fields);
    has(
        commands,
        ColorToken::Border,
        &[fields[0], fields[1], fields[2], unit],
    );
    has(
        commands,
        ColorToken::Divider,
        &[[13.125, 380.875, 353.75, 1.25]],
    );
    // The middle of the dashed line is half a line inside the button.
    has(
        commands,
        ColorToken::TextMuted,
        &[[13.75, 448.125, 352.5, 38.125]],
    );
}

#[test]
fn the_parts_of_the_usual_ticket_are_where_the_design_says() {
    let screen = usual();
    // A text shows up to half of the space beside it.
    let windows = windows(&screen.viewed.commands);
    let expected = [
        [95.1563, 121.825, 268.4375, 33.75],
        [95.1563, 178.675, 184.375, 33.75],
        [95.1563, 273.9375, 268.4375, 33.75],
    ];
    let mut all = windows.iter().zip(expected);
    assert!(all.all(|(one, other)| is_at(*one, other)), "{windows:?}");
    assert_eq!(windows.len(), expected.len());

    let parts = [
        (SIDE.child(1), [190.9375, 46.875, 174.0625, 30.0]),
        (KIND.child(0), [15.0, 85.2875, 115.4167, 30.0]),
        (KIND.child(2), [249.5833, 85.2875, 115.4167, 30.0]),
        (UNIT.child(1), [312.8125, 183.05, 25.0, 25.0]),
        (UNIT.child(2), [339.0625, 183.05, 25.0, 25.0]),
        (SEND, [13.125, 447.5, 353.75, 39.375]),
    ];
    for (key, place) in parts {
        assert!(is_at(screen.place(key), place), "{:?}", screen.place(key));
    }
    // The widgets are as wide as the fields, but the library has none below twelve letters' heights.
    let parts = &screen.ticket.seen.parts;
    let wide = |field| parts.widget(key_of(field)).unwrap().rect.width;
    assert!(near(wide(Field::Price), 275.0) && near(wide(Field::Amount), 195.0));
}

/// A locked buy with a stop and a target in a narrow panel, where 1.8542 are left between the rows, in
/// a theme with a line under what is chosen.
fn shut() -> Screen {
    let mut account = paper();
    account.terms = data(TERMS, &["1 0.004 0.0025 - 0.0001 - 0.00000001 0.1 2"]);
    let market = ["symbol|1000CAT/USD|1000CAT|USD", LIVE[1]];
    let mut screen = Screen::of(&account, &market, &PAPER);
    screen.press(KIND.child(1));
    screen.press(HAS_STOP);
    screen.press(HAS_TARGET);
    let typed = [
        (Field::Price, "95400.0"),
        (Field::Amount, "0.0500"),
        (Field::Stop, "94700.0"),
        (Field::Target, "96800.0"),
    ];
    for (field, text) in typed {
        screen.fill(field, text);
    }
    screen.press(SIDE.child(0));
    screen.tell_account(&["account|paper", "paper", "locked"]);
    resize(&mut screen, (288.0, 540.0), 4.0);
    screen
}

#[test]
fn the_texts_of_a_shut_ticket_stand_where_the_design_says() {
    // A pale side is drawn over itself.
    let faint_side = ("Buy", 66.375, 65.9375);
    writes(
        &shut().viewed.commands,
        &[
            ("Order", 13.125, 24.0625),
            ("Free $31,540.21", 143.625, 24.0625),
            faint_side,
            faint_side,
            faint_side,
            ("Sell", 193.1875, 65.9375),
            ("Market", 32.375, 101.5417),
            ("Limit", 123.6875, 101.5417),
            ("Stop", 215.0, 101.5417),
            ("Price", 13.125, 137.1458),
            ("95,400.0", 203.3125, 137.1458),
            ("\u{2212}1.27% from last", 183.0, 162.4583),
            ("Size", 13.125, 191.1875),
            ("0.0500", 118.625, 191.1875),
            ("$4,770.00 \u{b7} 15.2%", 177.375, 216.5),
            ("1000C\u{2026}", 179.875, 189.9375),
            ("$", 230.5, 189.9375),
            ("%", 256.75, 189.9375),
            ("Exit", 13.125, 245.2292),
            ("Stop", 120.4375, 245.2292),
            ("Target", 205.6875, 245.2292),
            ("Stop", 13.125, 280.8333),
            ("94,700.0", 203.3125, 280.8333),
            ("\u{2212}$65.86 \u{b7} \u{2212}0.73%", 183.0, 306.1458),
            ("Target", 13.125, 334.875),
            ("96,800.0", 203.3125, 334.875),
            ("+$45.98 \u{b7} +1.47%", 183.0, 360.1875),
            ("Fee", 13.125, 453.3125),
            ("$11.93", 233.625, 453.3125),
            ("Cost", 13.125, 474.4375),
            ("$4,781.93", 213.0, 474.4375),
            ("Locked", 24.6875, 511.5625),
        ],
    );
}

#[test]
fn the_lines_of_a_shut_ticket_are_where_the_design_says() {
    let screen = shut();
    let commands = &screen.viewed.commands;
    // One under each that is chosen, and the edge of the note.
    has(
        commands,
        ColorToken::Border,
        &[
            [13.125, 73.75, 130.875, 5.0],
            [100.375, 109.3542, 87.25, 5.0],
            [91.875, 253.0417, 89.625, 5.0],
            [185.25, 253.0417, 89.625, 5.0],
            [173.9375, 194.625, 45.625, 5.0],
            [13.125, 489.375, 2.8125, 37.5],
        ],
    );
    let field = |y| [91.875, y, 183.0, 33.75];
    has(
        commands,
        ColorToken::Divider,
        &[
            [13.125, 77.5, 261.75, 1.25],
            [13.125, 113.1042, 261.75, 1.25],
            [91.875, 256.7917, 183.0, 1.25],
            [13.125, 431.5, 261.75, 1.25],
        ],
    );
    has(
        commands,
        ColorToken::NeutralFill,
        &[
            field(116.2083),
            field(170.25),
            field(259.8958),
            field(313.9375),
        ],
    );
    has(
        commands,
        ColorToken::Track,
        &[[13.125, 489.375, 261.75, 37.5]],
    );
}

fn shape(height: f32, most_exits: usize, is_sale: bool) -> Shape {
    Shape {
        width: 288.0,
        height,
        is_sale,
        has_exits: !is_sale && most_exits > 0,
        most_exits,
        exits: [false; 2],
        note_lines: 0,
        has_button: true,
    }
}

#[test]
fn the_rows_share_the_room_that_a_ticket_has() {
    // How much is between two rows in the lowest panel that has room for them all, 4 px higher, and in
    // one with room to spare.
    let least = [429.375, 476.6875, 528.875];
    for (most_exits, (least, gaps)) in least.into_iter().zip([4.0, 5.0, 6.0]).enumerate() {
        let gap = |height| {
            let places = Places::of(shape(height, most_exits, true), &odd_sizes());
            places.kind.y - places.side.y - places.side.height
        };
        let gaps = [gap(least), gap(least + 4.0), gap(700.0)].map(|gap| gap * gaps);
        assert!(near(gaps[0], 0.0) && near(gaps[1], 4.0), "{gaps:?}");
        let button = |height| {
            let places = Places::of(shape(height, most_exits, true), &odd_sizes());
            places.button.unwrap().y
        };
        // It never goes further down than all rows need.
        let foot = [464.375, 520.4375, 581.375][most_exits];
        assert!(near(button(700.0), foot - 52.5), "{}", button(700.0));
        assert!(near(gap(700.0), 8.75));
    }
}

#[test]
fn a_sale_loses_its_sums_only_where_they_have_no_room() {
    let sums = |height| Places::of(shape(height, 0, true), &odd_sizes()).sums;
    // Three lines and the space above their rule start just under what the sale changes.
    let all = sums(374.75);
    assert_eq!(all.len(), 3);
    assert!(is_at(all[0], [13.125, 243.25, 261.75, 19.25]), "{all:?}");
    assert!(is_at(all[2], [13.125, 285.5, 261.75, 19.25]), "{all:?}");
    assert_eq!(sums(374.625).len(), 3, "not even a hair between them");
    assert_eq!(sums(374.5), []);
    // A buy with a stop in the lowest panel that has room for its rows.
    let buy = Shape {
        exits: [true, false],
        ..shape(476.6875, 1, false)
    };
    let sums = Places::of(buy, &odd_sizes()).sums;
    assert_eq!(sums.len(), 2);
    assert!(
        is_at(sums[0], [13.125, 366.3125, 261.75, 19.25]),
        "{sums:?}"
    );
}

#[test]
fn a_text_stands_around_the_caret() {
    let mut screen = usual();
    let caret = |screen: &Screen| shapes(&screen.viewed.commands, ColorToken::Text)[0].x;
    screen.fill(Field::Price, "");
    // At the end of an empty field.
    assert!(near(caret(&screen), 360.3125), "{}", caret(&screen));
    // Of forty digits the first ones show around a caret after the third.
    let long = "1234567890".repeat(4);
    screen.fill(Field::Amount, &long);
    screen.key(NamedKey::Home);
    for _ in 0..3 {
        screen.key(NamedKey::ArrowRight);
    }
    assert!(near(screen.find(&long).at.x, 98.4375));
    assert!(near(caret(&screen), 122.8125), "{}", caret(&screen));
    // At its end the last ones do.
    screen.key(NamedKey::End);
    assert!(near(caret(&screen), 276.25), "{}", caret(&screen));
}

#[test]
fn a_units_name_leaves_a_size_its_room() {
    let name = |width: f32| {
        let market = ["symbol|1000CAT/USD|1000CAT|USD", LIVE[1]];
        let mut screen = Screen::of(&paper(), &market, &PAPER);
        resize(&mut screen, (width, 540.0), 0.0);
        let drawn = screen.drawn_on(UNIT.child(0)).unwrap();
        (drawn.concat(), screen.place(UNIT.child(0)).x)
    };
    // The size keeps 78.125 pixels for eight digits and the space beside them.
    let cases = [
        (285.2, "1000\u{2026}", 176.7625),
        (285.5, "1000C\u{2026}", 171.4375),
        (290.8, "1000C\u{2026}", 176.7375),
        (291.0, "1000CAT", 171.3125),
    ];
    for (width, text, x) in cases {
        let (drawn, at) = name(width);
        assert_eq!(drawn, text, "{width}");
        assert!(near(at, x), "{width}: {at}");
    }
}

#[test]
fn a_ticket_without_a_market_has_all_of_the_field_for_the_size() {
    let mut screen = Screen::with_buy();
    screen.fill(Field::Amount, "0.0500");
    screen.press(SIDE.child(0));
    screen.tell_market(&[]);
    resize(&mut screen, (380.0, 500.0), 0.0);
    let size = screen.find("0.0500");
    assert!(near(size.at.x, 311.5625), "{size:?}");
}

/// What `draw` makes with these sizes.
fn drawn<T>(draw: impl FnOnce(Pen<'_>) -> T) -> T {
    let (lengths, measured) = (odd_sizes(), RefCell::new(Measured::default()));
    draw(Pen {
        lengths: &lengths,
        measure: &HalfEm,
        measured: &measured,
    })
}

#[test]
fn a_sum_loses_its_name_before_its_number() {
    let sums = |width: f32| {
        let place = Rect {
            x: 10.0,
            y: 50.0,
            width,
            height: 20.0,
        };
        let line = Line {
            label: "Fee",
            value: "$1,234.00".to_owned(),
            ink: Ink::Text,
            is_strong: false,
        };
        let commands = drawn(|pen| draw::sums(&[place], &[line], pen));
        has(
            &commands,
            ColorToken::Divider,
            &[[10.0, 41.25, width, 1.25]],
        );
        texts(&commands).len()
    };
    // Three letters, a space of 8.75 and nine letters are 91.25 wide.
    assert_eq!((sums(91.3), sums(91.2)), (2, 1));
}

#[test]
fn a_button_on_paper_has_a_round_dashed_edge() {
    let mut screen = Screen::with_buy();
    resize(&mut screen, (380.0, 500.0), 0.0);
    let line = screen.viewed.commands.iter().find_map(|command| {
        let Command::Polyline { points, .. } = command else {
            return None;
        };
        Some(points.clone())
    });
    let line = line.unwrap();
    // The corner is as round as the button's, half a line further in.
    let top: Vec<Point> = line
        .iter()
        .copied()
        .filter(|point| near(point.y, 448.125))
        .collect();
    assert!(top.iter().any(|point| near(point.x, 19.375)), "{top:?}");
    assert!(top.iter().all(|point| point.x > 19.3 && point.x < 360.7));
    assert_eq!(line.first(), line.last());
}

#[test]
fn a_text_of_any_size_stands_in_the_middle_of_its_line() {
    let place = Rect {
        x: 10.0,
        y: 50.0,
        width: 200.0,
        height: 40.0,
    };
    let look = ButtonLook {
        does: Does::Nothing,
        over: Over::Elsewhere,
        is_ringed: false,
    };
    let words = ButtonWords::new("Sending\u{2026}");
    let button = drawn(|pen| draw::button(place, &words, look, pen));
    writes(&button, &[("Sending\u{2026}", 77.5, 74.0625)]);
    // Twelve letters in 40 pixels are 6.6667 high.
    let narrow = Rect {
        width: 40.0,
        height: 21.0,
        ..place
    };
    let number = drawn(|pen| draw::in_field("123456789.12", narrow, ColorToken::Text, pen));
    writes(&[number], &[("123456789.1\u{2026}", 10.0, 62.1667)]);
}

#[test]
fn a_click_anywhere_in_the_size_gives_it_the_keyboard() {
    // The field ends at 366.875 and stands from 178.675 to 212.425. "%" is from 339.0625 to 364.0625
    // and from 183.05 to 208.05 in it.
    let points = [
        ("at the edge", 366.85, 195.0),
        ("one pixel inside it", 365.875, 195.0),
        ("above %", 351.5, 180.0),
        ("below %", 351.5, 211.0),
        ("left of the text", 93.0, 195.0),
    ];
    // Twenty digits are 162.5 wide, of 177.8125 that they have.
    for text in ["12.12345678", "123.12345678", "123456789.1234567890"] {
        for (place, x, y) in points {
            let mut screen = usual();
            screen.fill(Field::Amount, text);
            screen.press(key_of(Field::Price));
            // Leaving the field may write it out.
            let before = screen.text(Field::Amount).to_owned();
            for action in [
                PointerAction::Pressed(Button::Primary),
                PointerAction::Released(Button::Primary),
            ] {
                screen.pointer(action, Point::new(x, y));
            }
            let focus = screen.ticket.ui.focus();
            assert_eq!(focus, Some(key_of(Field::Amount)), "{place} of {text}");
            screen.write("7");
            let expected = if x < 100.0 {
                format!("7{before}")
            } else {
                format!("{before}7")
            };
            assert_eq!(screen.text(Field::Amount), expected, "{place}");
        }
    }
}
