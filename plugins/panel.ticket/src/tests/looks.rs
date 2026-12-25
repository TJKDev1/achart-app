//! Where the parts stand, and how they look in each state.

use achart_plugin_account_view::pen::{Measured, Pen, Style};
use achart_sdk::draw::input::{Button, KeyState, Modifiers, NamedKey, PointerAction};
use achart_sdk::draw::theme::{ColorToken, LengthToken, Lengths, WeightToken};
use achart_sdk::draw::{Command, DashPattern, Length, Paint, Point, Rect, Weight};
use achart_sdk::panel::View;
use std::cell::RefCell;

use super::half_em::HalfEm;
use super::made::{LIVE, data};
use super::screen::{Drawn, PAPER, REAL, Screen, VIEW};
use super::{TERMS, paper};
use crate::order::News;
use crate::places::{Places, Shape, options};
use crate::ticket::{EXIT, HAS_STOP, HAS_TARGET, KIND, NEW_ORDER, SEND, SIDE, UNIT, key_of};
use crate::{Field, Side};

pub(super) fn near(one: f32, other: f32) -> bool {
    (one - other).abs() < 0.02
}

pub(super) fn is_at(rect: Rect, [x, y, width, height]: [f32; 4]) -> bool {
    let all = [
        (rect.x, x),
        (rect.y, y),
        (rect.width, width),
        (rect.height, height),
    ];
    all.into_iter().all(|(one, other)| near(one, other))
}

/// The grounds, edges and lines in `color`, each as the rectangle around it.
#[expect(
    clippy::wildcard_enum_match_arm,
    reason = "a command the ticket never draws has no shape to check"
)]
pub(super) fn shapes(commands: &[Command], color: ColorToken) -> Vec<Rect> {
    let is_it = |paint: &Paint| *paint == color.into();
    let around = |points: &[Point]| {
        let xs = || points.iter().map(|point| point.x);
        let ys = || points.iter().map(|point| point.y);
        let (left, top) = (xs().fold(f32::MAX, f32::min), ys().fold(f32::MAX, f32::min));
        Rect {
            x: left,
            y: top,
            width: xs().fold(f32::MIN, f32::max) - left,
            height: ys().fold(f32::MIN, f32::max) - top,
        }
    };
    let mut found = Vec::new();
    for command in commands {
        match command {
            Command::FillRects { color, rects } if is_it(color) => found.extend(rects),
            Command::FillTriangles { color, triangles } if is_it(color) => {
                found.push(around(&triangles.concat()));
            }
            Command::Polyline { stroke, points } if is_it(&stroke.color) => {
                found.push(around(points));
            }
            Command::Clip {
                offset,
                commands,
                rect: clip,
            } => found.extend(shapes(commands, color).into_iter().map(|rect| {
                let [left, top] = [rect.x.max(clip.x), rect.y.max(clip.y)];
                let right = (rect.x + rect.width).min(clip.x + clip.width);
                let foot = (rect.y + rect.height).min(clip.y + clip.height);
                Rect {
                    x: left + offset.x,
                    y: top + offset.y,
                    width: right - left,
                    height: foot - top,
                }
            })),
            _ => {}
        }
    }
    found
}

fn has_shape(screen: &Screen, color: ColorToken, place: Rect) -> bool {
    let place = [place.x, place.y, place.width, place.height];
    let found = shapes(&screen.viewed.commands, color);
    found.into_iter().any(|rect| is_at(rect, place))
}

fn grown(place: Rect, by: f32) -> Rect {
    Rect {
        x: place.x - by,
        y: place.y - by,
        width: place.width + 2.0 * by,
        height: place.height + 2.0 * by,
    }
}

/// How wide `text` is in letters of half `size` each.
fn wide(text: &str, size: LengthToken) -> f32 {
    let letters = u16::try_from(text.chars().count()).unwrap();
    f32::from(letters) * Lengths::base().length(size) / 2.0
}

#[test]
fn the_parts_stand_as_in_the_design() {
    let mut screen = Screen::with_buy();
    screen.press(EXIT.child(1));
    let field = |field| screen.place(key_of(field));
    assert!(is_at(field(Field::Price), [84.0, 112.0, 192.0, 28.0]));
    assert!(is_at(field(Field::Amount), [84.0, 165.0, 192.0, 28.0]));
    assert!(is_at(field(Field::Stop), [84.0, 254.0, 192.0, 28.0]));
    assert!(is_at(screen.place(SEND), [12.0, 402.6, 264.0, 34.0]));
    // The options share the width, 2 px from the edge and from each other.
    let both = [0, 1].map(|index| screen.place(SIDE.child(index)));
    assert!(is_at(both[0], [14.0, 42.0, 129.0, 24.0]), "{both:?}");
    assert!(is_at(both[1], [145.0, 42.0, 129.0, 24.0]), "{both:?}");
    let kind = [0, 1, 2].map(|index| screen.place(KIND.child(index)));
    assert!(near(kind[2].x + kind[2].width, 274.0), "{kind:?}");
    assert!(near(kind[1].x - kind[0].x - kind[0].width, 2.0));
    // The units end 3 px before the field does, each at least as wide as high.
    let units = [0, 1, 2].map(|index| screen.place(UNIT.child(index)));
    assert!(is_at(units[2], [253.0, 169.0, 20.0, 20.0]), "{units:?}");
    assert!(is_at(units[1], [232.0, 169.0, 20.0, 20.0]), "{units:?}");
    let name = wide("BTC", LengthToken::TextXs) + 12.0;
    assert!(near(units[0].width, name), "{units:?}");

    let price = screen.find("95,400.0");
    let end = price.at.x + wide(&price.text, LengthToken::TextMd);
    assert!(near(end, 84.0 + 192.0 - 6.0), "{end}");
    let size = screen.find("0.0500");
    let end = size.at.x + wide(&size.text, LengthToken::TextMd);
    assert!(near(end, units[0].x - 6.0), "{end} {units:?}");
    assert!(near(screen.find("Price").at.x, 12.0));
    let there = screen.find("Free $31,540.21");
    let end = there.at.x + wide(&there.text, LengthToken::TextSm);
    assert!(near(end, 288.0 - 28.0 - 8.0), "the shell's × is beside it");
    let under = screen.find("$4,770.00 \u{b7} 15.2%");
    let end = under.at.x + wide(&under.text, LengthToken::TextXs);
    assert!(near(end, 274.0), "{end}");
    let cost = screen.find("$4,781.93");
    assert!(near(
        cost.at.x + wide(&cost.text, LengthToken::TextSm),
        276.0
    ));
    assert_eq!(cost.weight, Weight::Token(WeightToken::Strong));
    let fee = screen.find("$11.93");
    assert_eq!(fee.weight, Weight::Token(WeightToken::Text));
    let rule = shapes(&screen.viewed.commands, ColorToken::Divider);
    let above = fee.at.y - 8.0;
    assert!(
        rule.iter()
            .any(|rule| near(rule.height, 1.0) && rule.y < above)
    );
}

/// What stands where on `screen`: the parts, and the names and sums beside them.
fn whole(screen: &Screen) -> Vec<(String, Point)> {
    let names = ["Order", "Buy", "Limit", "Price", "Size", "Fee"];
    let names = names.map(|name| (name.to_owned(), screen.find(name).at));
    let parts = [SIDE.child(0), KIND.child(0), key_of(Field::Amount), SEND];
    let parts = parts.map(|key| {
        let place = screen.place(key);
        (format!("{key:?}"), Point::new(place.x, place.y))
    });
    names.into_iter().chain(parts).collect()
}

#[test]
fn nothing_that_is_chosen_or_said_moves_the_rest() {
    let mut screen = Screen::with_buy();
    let before = whole(&screen);
    let check = |screen: &mut Screen| {
        let mut after = whole(screen);
        let is_sale = screen.ticket.draft.side == Side::Sell;
        for ((name, one), (_, other)) in before.iter().zip(&mut after) {
            // A sale has one more sum, so the first is a line higher.
            if !(is_sale && name == "Fee") {
                assert!(near(one.x, other.x) && near(one.y, other.y), "{name}");
            }
        }
    };
    for exit in 0..3 {
        screen.press(EXIT.child(exit));
        check(&mut screen);
    }
    for kind in 0..3 {
        screen.press(KIND.child(kind));
        check(&mut screen);
    }
    screen.fill(Field::Amount, "900");
    check(&mut screen);
    screen.press(SIDE.child(1));
    check(&mut screen);
    let mut screen = Screen::with_buy();
    screen.press(SEND);
    check(&mut screen);
    screen.hear(News::NotSent("late".to_owned()));
    // The note takes room from the sums' space and not from the button.
    let button = before.last().unwrap().1;
    assert!(near(screen.place(SEND).y, button.y));
    assert!(screen.find("Fee").at.y < before[5].1.y);
}

/// The shapes the ticket can have in a panel so high.
fn all_shapes(height: f32) -> Vec<Shape> {
    let none = [false, false];
    let one = [[true, false], [false, true]];
    let mut orders = vec![(true, 0, none), (true, 1, none), (true, 2, none)];
    orders.extend([(false, 0, none), (false, 1, none), (false, 2, none)]);
    orders.extend(one.map(|exits| (false, 1, exits)));
    orders.extend(one.map(|exits| (false, 2, exits)));
    orders.push((false, 2, [true, true]));
    let mut shapes = Vec::new();
    for (is_sale, most_exits, exits) in orders {
        for note_lines in 0..3 {
            shapes.extend([true, false].map(|has_button| Shape {
                width: 288.0,
                height,
                is_sale,
                has_exits: !is_sale && (most_exits > 0 || exits != none),
                most_exits,
                exits,
                note_lines,
                has_button,
            }));
        }
    }
    shapes
}

/// Everything in `places` from the top down.
fn column(places: &Places, shape: &Shape) -> Vec<Rect> {
    let mut all = vec![places.heading, places.side, places.kind];
    let mut rows = places.rows.iter();
    let whole = |row: &crate::places::Row| Rect {
        height: row.caption.y + row.caption.height - row.place.y,
        ..row.place
    };
    all.extend(rows.by_ref().take(2).map(whole));
    all.extend(places.exit.map(|[_, place]| place));
    all.extend(rows.map(whole));
    if shape.is_sale {
        all.push(places.changes);
    }
    all.extend(&places.sums);
    if shape.note_lines > 0 {
        all.push(places.note);
    }
    all.extend(places.button);
    all
}

#[test]
fn no_part_covers_another_and_all_are_in_the_panel() {
    for height in [443.0, 457.0, 510.0, 560.0, 900.0] {
        for shape in all_shapes(height) {
            let places = Places::of(shape, &Lengths::base());
            let all = column(&places, &shape);
            for pair in all.windows(2) {
                let foot = pair[0].y + pair[0].height;
                assert!(foot <= pair[1].y + 0.01, "{shape:?} {pair:?}");
            }
            let last = all.last().unwrap();
            assert!(last.y + last.height <= height - 11.9, "{shape:?}");
            assert!(
                all.iter()
                    .all(|place| place.x >= 12.0 && place.x + place.width <= 276.1)
            );
            // The sums always have room, but for two exits with a note in the dock.
            let is_tight = shape.exits == [true, true] && shape.note_lines > 0;
            let count = if shape.is_sale { 3 } else { 2 };
            let may_lack = height < 500.0 && is_tight && places.sums.is_empty();
            assert!(may_lack || places.sums.len() == count, "{shape:?}");
            // The design's space is there as long as a single exit and no note show.
            let gap = places.kind.y - places.side.y - places.side.height;
            let is_usual = shape.exits != [true, true] && shape.note_lines == 0;
            assert!((2.0..8.01).contains(&gap), "{gap} {shape:?}");
            assert!(!is_usual || near(gap, 8.0), "{gap} {shape:?}");
        }
    }
}

#[test]
fn a_low_panel_moves_the_rows_closer_and_a_high_one_no_further() {
    let of = |height: f32, most_exits: usize| {
        let shape = Shape {
            width: 288.0,
            height,
            is_sale: false,
            has_exits: most_exits > 0,
            most_exits,
            exits: [most_exits > 0, most_exits > 1],
            note_lines: 0,
            has_button: true,
        };
        let places = Places::of(shape, &Lengths::base());
        (places.kind.y - places.side.y - 28.0, places)
    };
    let (gap, places) = of(900.0, 1);
    assert!(near(gap, 8.0), "{gap}");
    let button = places.button.unwrap();
    assert!(button.y + button.height < 520.0, "it stays near the rest");
    let gaps = [900.0, 480.0, 457.0, 430.0].map(|height| of(height, 1).0);
    assert!(gaps.windows(2).all(|pair| pair[0] >= pair[1]), "{gaps:?}");
    assert!(near(of(200.0, 2).0, 2.0), "they never touch");
    let (_, low) = of(300.0, 1);
    assert_eq!(low.sums, Vec::<Rect>::new());
    // Without exits the rest has their room.
    assert!(of(400.0, 0).0 > of(400.0, 1).0);
}

#[test]
fn options_share_their_place() {
    let place = Rect {
        x: 10.0,
        y: 20.0,
        width: 100.0,
        height: 28.0,
    };
    let places = options(place, 4, 4.0);
    assert!(is_at(places[0], [14.0, 24.0, 20.0, 20.0]), "{places:?}");
    assert!(is_at(places[3], [86.0, 24.0, 20.0, 20.0]), "{places:?}");
    assert_eq!(options(place, 0, 4.0), []);
}

#[test]
fn the_chosen_options_have_their_ground_and_colour() {
    let mut screen = Screen::with_buy();
    let mut sides = |index: u64| {
        screen.press(SIDE.child(index));
        screen.pointer(PointerAction::Moved, Point::new(4.0, 300.0));
        let place = screen.place(SIDE.child(index));
        assert!(has_shape(&screen, ColorToken::SelectedOption, place));
        assert!(has_shape(&screen, ColorToken::SelectedOptionEdge, place));
        ["Buy", "Sell"].map(|name| screen.find(name))
    };
    let [buy, sell] = sides(0);
    assert_eq!(buy.color, ColorToken::UpText.into());
    assert_eq!(buy.weight, Weight::Token(WeightToken::Selected));
    assert_eq!(sell.color, ColorToken::TextMuted.into());
    assert_eq!(sell.weight, Weight::Token(WeightToken::Text));
    let [buy, sell] = sides(1);
    assert_eq!(buy.color, ColorToken::TextMuted.into());
    assert_eq!(sell.color, ColorToken::DownText.into());
    let limit = screen.find("Limit");
    assert_eq!(limit.color, ColorToken::SelectedOptionText.into());
    // The choice stands on its own ground.
    let track = Rect {
        x: 12.0,
        y: 40.0,
        width: 264.0,
        height: 28.0,
    };
    assert!(has_shape(&screen, ColorToken::Track, track));
    // A unit is chosen in the field, which has another.
    let unit = screen.place(UNIT.child(0));
    assert!(has_shape(&screen, ColorToken::Track, unit));
    assert!(has_shape(&screen, ColorToken::Border, unit));
    assert_eq!(screen.find("BTC").color, ColorToken::Text.into());
    assert_eq!(screen.find("$").color, ColorToken::TextMuted.into());
}

#[test]
fn a_theme_with_lines_underlines_what_is_chosen() {
    let mut screen = Screen::with_buy();
    let line = LengthToken::SelectedOptionUnderlineWidth;
    screen.lengths.set_length(line, 2.0);
    screen.look();
    let commands = &screen.viewed.commands;
    let lines = shapes(commands, ColorToken::SelectedOptionUnderline);
    // The side, the type, the unit and the exit.
    assert_eq!(lines.len(), 4, "{lines:?}");
    assert!(is_at(lines[0], [12.0, 66.0, 132.0, 2.0]), "{lines:?}");
    assert_eq!(shapes(commands, ColorToken::Track), []);
    assert_eq!(shapes(commands, ColorToken::SelectedOption), []);
    let foot = shapes(commands, ColorToken::Divider)[0];
    assert!(is_at(foot, [12.0, 67.0, 264.0, 1.0]), "{foot:?}");
}

#[test]
fn what_is_under_the_pointer_lights_up() {
    let mut screen = Screen::with_buy();
    for (key, name) in [
        (SIDE.child(1), "Sell"),
        (KIND.child(2), "Stop"),
        (UNIT.child(1), "$"),
    ] {
        let point = screen.middle(key);
        screen.pointer(PointerAction::Moved, point);
        assert!(has_shape(&screen, ColorToken::Hover, screen.place(key)));
        assert_eq!(screen.find(name).color, ColorToken::Text.into());
        assert_eq!(shapes(&screen.viewed.commands, ColorToken::Hover).len(), 1);
    }
    // What is chosen already doesn't.
    for key in [SIDE.child(0), UNIT.child(0)] {
        let point = screen.middle(key);
        screen.pointer(PointerAction::Moved, point);
        assert_eq!(shapes(&screen.viewed.commands, ColorToken::Hover), []);
    }
    assert_eq!(screen.find("BTC").color, ColorToken::Text.into());
}

/// The dashed line of `screen`'s button, with its colour.
fn dashes(screen: &Screen) -> Option<Paint> {
    screen.viewed.commands.iter().find_map(|command| {
        let Command::Polyline { stroke, points } = command else {
            return None;
        };
        assert_eq!(stroke.dash, DashPattern::new(&[3.0]).unwrap().into());
        assert_eq!(points.first(), points.last(), "it goes all around");
        Some(stroke.color)
    })
}

#[test]
fn an_order_on_paper_has_a_dashed_button_and_a_real_one_a_filled_one() {
    let mut screen = Screen::with_buy();
    let place = screen.place(SEND);
    let text = "Paper buy 0.0500 BTC";
    assert_eq!(dashes(&screen), Some(ColorToken::TextMuted.into()));
    assert_eq!(shapes(&screen.viewed.commands, ColorToken::Accent), []);
    let point = screen.middle(SEND);
    screen.pointer(PointerAction::Moved, point);
    assert_eq!(dashes(&screen), Some(ColorToken::Text.into()));
    assert!(has_shape(&screen, ColorToken::Hover, place));
    assert_eq!(screen.find(text).color, ColorToken::Text.into());
    screen.pointer(PointerAction::Pressed(Button::Primary), point);
    assert!(has_shape(&screen, ColorToken::Track, place));
    // A press that moved off it doesn't look held.
    screen.pointer(PointerAction::Moved, Point::new(4.0, 300.0));
    assert!(!has_shape(&screen, ColorToken::Track, place));

    let mut screen = Screen::of(&paper(), &LIVE, &REAL);
    screen.fill(Field::Price, "95400");
    screen.fill(Field::Amount, "0.05");
    assert!(has_shape(&screen, ColorToken::Accent, place));
    assert_eq!(dashes(&screen), None);
    let words = screen.find("Review live buy\u{2026}");
    assert_eq!(words.color, ColorToken::OnAccent.into());
    screen.pointer(PointerAction::Moved, point);
    assert!(has_shape(&screen, ColorToken::AccentHover, place));
}

#[test]
fn a_button_for_a_new_order_has_a_plain_edge() {
    let mut screen = Screen::with_buy();
    let place = screen.place(SEND);
    screen.press(SEND);
    screen.hear(News::Unknown((5, 7)));
    let may = [PAPER[0], PAPER[1], PAPER[2], "new-order|5|7"];
    screen.tell_account(&may);
    screen.pointer(PointerAction::Moved, Point::new(4.0, 300.0));
    assert_eq!(screen.place(NEW_ORDER), place, "where the other was");
    assert_eq!(dashes(&screen), None);
    assert_eq!(screen.find("New order").color, ColorToken::Text.into());
    assert!(has_shape(&screen, ColorToken::Border, place));
    let point = screen.middle(NEW_ORDER);
    assert!(!has_shape(&screen, ColorToken::Hover, place));
    screen.pointer(PointerAction::Moved, point);
    assert!(has_shape(&screen, ColorToken::Hover, place));
    screen.pointer(PointerAction::Pressed(Button::Primary), point);
    assert!(has_shape(&screen, ColorToken::Track, place));
}

#[test]
fn a_button_that_sends_nothing_looks_shut() {
    let is_shut = |screen: &Screen, text: &str| {
        let place = screen.place(SEND);
        assert!(has_shape(screen, ColorToken::Divider, place), "{text}");
        assert!(has_shape(screen, ColorToken::Track, place), "{text}");
        assert_eq!(screen.find(text).color, ColorToken::TextFaint.into());
        assert_eq!(dashes(screen), None);
    };
    is_shut(&Screen::on_paper(), "Paper buy");
    let mut screen = Screen::with_buy();
    screen.press(SEND);
    is_shut(&screen, "Sending\u{2026}");
    let closed = ["account|k", "live", "closed|Opens 06:00 UTC"];
    is_shut(
        &Screen::of(&paper(), &LIVE, &closed),
        "Review live buy\u{2026}",
    );
}

#[test]
fn a_field_shows_whether_it_is_open_wrong_or_focused() {
    let mut screen = Screen::with_buy();
    let price = screen.place(key_of(Field::Price));
    let size = screen.place(key_of(Field::Amount));
    assert!(has_shape(&screen, ColorToken::Background, price));
    assert!(has_shape(&screen, ColorToken::Border, price));
    // The ring goes around the edge, which stays.
    assert!(has_shape(&screen, ColorToken::Focus, grown(size, 3.0)));
    assert!(!has_shape(&screen, ColorToken::Focus, grown(price, 3.0)));
    assert!(has_shape(&screen, ColorToken::Border, size));
    screen.fill(Field::Amount, "9");
    assert!(has_shape(&screen, ColorToken::Danger, size));
    assert!(!has_shape(&screen, ColorToken::Border, size));
    // The price of the market can't be typed.
    screen.press(KIND.child(0));
    assert!(!has_shape(&screen, ColorToken::Background, price));
    assert!(has_shape(&screen, ColorToken::Divider, price));
    assert_eq!(screen.find("96,631.9").color, ColorToken::TextMuted.into());
    // An empty size shows a faint 0, which isn't one.
    screen.fill(Field::Amount, "");
    assert_eq!(screen.find("0").color, ColorToken::TextFaint.into());
}

/// The design's buy with a stop above its price, in an account that is locked.
fn locked() -> Screen {
    let mut screen = Screen::with_buy();
    screen.press(EXIT.child(1));
    screen.fill(Field::Stop, "96000");
    let locked = ["account|paper", "paper", "locked"];
    screen.tell_account(&locked);
    screen.look();
    screen
}

#[test]
fn a_locked_form_keeps_its_side_and_its_sums() {
    let mut screen = locked();
    let is_pale = |screen: &Screen, side: &str, color: ColorToken| {
        let drawn = super::screen::texts(&screen.viewed.commands);
        let inks: Vec<_> = drawn.into_iter().filter(|one| one.text == side).collect();
        assert_eq!(inks.len(), 3, "{side}");
        assert!(inks.iter().all(|one| one.color == color.into()), "{side}");
    };
    is_pale(&screen, "Buy", ColorToken::UpFill);
    let sums = [
        ("Fee", ColorToken::TextMuted),
        ("$11.93", ColorToken::Text),
        ("Cost", ColorToken::Text),
        ("$4,781.93", ColorToken::Text),
    ];
    for (text, color) in sums {
        assert_eq!(screen.find(text).color, color.into(), "{text}");
    }
    // What is chosen keeps its edge.
    let [side, unit] = [SIDE.child(0), UNIT.child(0)].map(|key| screen.place(key));
    assert!(has_shape(&screen, ColorToken::SelectedOption, side));
    assert!(has_shape(&screen, ColorToken::NeutralFill, side));
    assert!(has_shape(&screen, ColorToken::NeutralFill, unit));
    screen.ticket.draft.side = Side::Sell;
    screen.look();
    is_pale(&screen, "Sell", ColorToken::DownFill);
}

#[test]
fn a_locked_form_is_faint() {
    let mut screen = locked();
    // What the order is stays readable, and what could be changed fades more.
    let texts = [
        (
            ColorToken::TextFaint,
            ["Limit", "95,400.0", "0.0500", "BTC"],
        ),
        (ColorToken::Border, ["Sell", "Market", "$", "None"]),
        (ColorToken::Border, ["Price", "Size", "Exit", "Above entry"]),
    ];
    for (color, texts) in texts {
        for text in texts {
            assert_eq!(screen.find(text).color, color.into(), "{text}");
        }
    }
    assert_eq!(screen.find("Order").color, ColorToken::Text.into());
    // Nothing is marked, and nothing lights up.
    assert_eq!(shapes(&screen.viewed.commands, ColorToken::Danger), []);
    let point = screen.middle(SIDE.child(1));
    screen.pointer(PointerAction::Moved, point);
    assert_eq!(shapes(&screen.viewed.commands, ColorToken::Hover), []);
    // The note stands where the button was, with an edge at its left.
    let note = Rect {
        x: 12.0,
        y: 404.6,
        width: 264.0,
        height: 32.0,
    };
    assert!(has_shape(&screen, ColorToken::Track, note));
    let edge = Rect { width: 3.0, ..note };
    assert!(has_shape(&screen, ColorToken::Border, edge));
    let head = screen.find("Locked");
    assert!(near(head.at.x, 12.0 + 3.0 + 8.0), "{head:?}");
    assert_eq!(head.weight, Weight::Token(WeightToken::Strong));
}

#[test]
fn a_note_says_how_bad_it_is_by_its_edge() {
    let mut screen = Screen::with_buy();
    screen.press(SEND);
    screen.hear(News::NotSent("late".to_owned()));
    let edge = shapes(&screen.viewed.commands, ColorToken::Danger)[0];
    assert!(near(edge.width, 3.0) && near(edge.x, 12.0));
    let button = screen.place(SEND);
    assert!(near(edge.y + edge.height, button.y - 8.0));
    let [head, more] = ["Not sent", "Too late"].map(|text| screen.find(text));
    assert!(head.at.y < more.at.y && more.at.y < button.y - 12.0);
    assert_eq!(more.color, ColorToken::TextMuted.into());
    screen.tell_market(&LIVE[..1]);
    screen.fill(Field::Amount, "0.04");
    assert_eq!(shapes(&screen.viewed.commands, ColorToken::Danger), []);
    let edge = shapes(&screen.viewed.commands, ColorToken::Warning)[0];
    assert!(near(edge.width, 3.0) && near(edge.height, 32.0), "{edge:?}");
}

#[test]
fn a_long_note_ends_after_a_whole_word() {
    let mut screen = Screen::with_buy();
    let long = "last|Last 0:42 ago and then a good many more words than there is room for";
    screen.tell_market(&LIVE[..1]);
    screen.tell_account(&["account|paper", "paper", long]);
    screen.look();
    let shown = screen.shown();
    let line = &shown[shown.len() - 2];
    assert!(line.starts_with("Last 0:42 ago") && line.ends_with('\u{2026}'));
    let words = line.trim_end_matches('\u{2026}');
    assert!(long.contains(&format!("{words} ")), "{line}");
    let room = 264.0 - 3.0 - 16.0;
    assert!(wide(line, LengthToken::TextSm) <= room);
    let next = long
        .strip_prefix("last|")
        .unwrap()
        .strip_prefix(words)
        .unwrap()
        .split(' ')
        .nth(1);
    let more = format!("{words} {}\u{2026}", next.unwrap());
    assert!(wide(&more, LengthToken::TextSm) > room, "{more}");
}

#[test]
fn the_keyboards_ring_is_on_the_chosen_option_and_on_the_button() {
    let mut screen = Screen::with_buy();
    let ring = |screen: &Screen| shapes(&screen.viewed.commands, ColorToken::Focus);
    screen.press(SIDE.child(0));
    assert_eq!(ring(&screen), [], "a click shows none");
    screen.key(NamedKey::Tab);
    assert!(has_shape(
        &screen,
        ColorToken::Focus,
        screen.place(KIND.child(1))
    ));
    assert_eq!(ring(&screen).len(), 1);
    for _ in 0..5 {
        screen.key(NamedKey::Tab);
    }
    assert!(has_shape(
        &screen,
        ColorToken::Focus,
        grown(screen.place(SEND), 3.0)
    ));

    let mut two = paper();
    two.terms = data(TERMS, &["1 0.004 0.0025 - 0.0001 - 0.00000001 0.1 2"]);
    let mut screen = Screen::of(&two, &LIVE, &PAPER);
    screen.press(HAS_STOP);
    let stop = screen.place(HAS_STOP);
    assert!(has_shape(&screen, ColorToken::SelectedOption, stop));
    assert_eq!(ring(&screen), []);
    let shift = Modifiers {
        shift: true,
        ..Modifiers::NONE
    };
    screen.key(NamedKey::Tab);
    screen.key_with(NamedKey::Tab, KeyState::Pressed, shift);
    assert!(has_shape(&screen, ColorToken::Focus, stop));
    let point = screen.middle(HAS_STOP);
    screen.pointer(PointerAction::Moved, point);
    let target = screen.place(HAS_TARGET);
    assert!(!has_shape(&screen, ColorToken::SelectedOption, target));
}

/// How wide the text `drawn` is, with letters of half its size each.
fn width_of(drawn: &Drawn) -> f32 {
    let letters = u16::try_from(drawn.text.chars().count()).unwrap();
    f32::from(letters) * size_of(drawn) / 2.0
}

fn size_of(drawn: &Drawn) -> f32 {
    match drawn.size {
        Length::Pixels(pixels) => pixels,
        Length::Token(token) => Lengths::base().length(token),
    }
}

#[test]
fn a_long_number_is_smaller_and_never_cut_before_its_point() {
    let mut screen = Screen::with_buy();
    let place = screen.place(key_of(Field::Amount));
    let units = screen.place(UNIT.child(0));
    let (left, right) = (place.x + 6.0, units.x - 6.0);
    // While the user is in a field, it shows what is around the caret.
    screen.key(NamedKey::Tab);
    let mut drawn = |text: &str| {
        // What stands there can't always be typed, so it is put there.
        screen.ticket.draft.texts.amount = text.into();
        screen.look();
        let y = place.y + place.height / 2.0;
        let shown = super::screen::texts(&screen.viewed.commands);
        let mut row = shown.into_iter().filter(|one| {
            (one.at.y - y).abs() < 10.0 && one.at.x >= left - 0.1 && one.at.x < right
        });
        let found = row.next().unwrap();
        assert!(row.next().is_none());
        assert!(near(found.at.x + width_of(&found), right), "{found:?}");
        found
    };
    screen_leaves(&mut drawn);
}

/// Checks what a field shows of long texts, where `drawn` gives that of each.
fn screen_leaves(drawn: &mut dyn FnMut(&str) -> Drawn) {
    let tiny = Lengths::base().length(LengthToken::TextXs);
    let whole = drawn("1,234,567.12345678");
    assert_eq!(whole.text, "1,234,567.12345678");
    assert!(size_of(&whole) >= tiny);
    // Its last decimals go, and it says so.
    let cut = drawn("123,456,789.123456789012345");
    assert!(cut.text.starts_with("123,456,789.1") && cut.text.ends_with('\u{2026}'));
    assert!(near(size_of(&cut), tiny), "{cut:?}");
    // Rather smaller than without a digit before the point.
    let small = drawn("123,456,789,012,345,678.123");
    assert_eq!(small.text, "123,456,789,012,345,678.1\u{2026}");
    assert!(size_of(&small) < tiny, "{small:?}");
    let digits = "123456789012345678901234567890";
    let small = drawn(digits);
    assert_eq!(small.text, digits);
    assert!(size_of(&small) < tiny, "{small:?}");
    assert_eq!(drawn("1.234.567.890.123.456.789,5").text.len(), 27);
    // Of a text that is no number any end can go.
    let cut = drawn("one two three four five six seven");
    assert!(cut.text.ends_with('\u{2026}') && near(size_of(&cut), tiny));
}

#[test]
fn a_long_number_shows_where_the_caret_is() {
    let mut screen = Screen::with_buy();
    let long = "123456789012345678901234567890";
    screen.fill(Field::Price, long);
    let place = screen.place(key_of(Field::Price));
    let (left, right) = (place.x + 6.0, place.x + place.width - 6.0);
    let caret = |screen: &Screen| screen.viewed.text_area.unwrap().caret.x;
    let start = |screen: &Screen| screen.find(long).at.x;
    let width = wide(long, LengthToken::TextMd);
    assert!(near(caret(&screen), right), "{} {right}", caret(&screen));
    assert!(near(start(&screen) + width, right));
    screen.key(NamedKey::Home);
    assert!(near(caret(&screen), left) && near(start(&screen), left));
    // The same in the size, whose field the units make narrower than the widget can be.
    screen.fill(Field::Amount, long);
    let units = screen.place(UNIT.child(0));
    assert!(near(caret(&screen), units.x - 6.0), "{}", caret(&screen));
    screen.key(NamedKey::Home);
    let left = screen.place(key_of(Field::Amount)).x + 6.0;
    assert!(near(caret(&screen), left));
}

#[test]
fn an_empty_field_has_its_caret_at_the_end() {
    let mut screen = Screen::with_buy();
    screen.fill(Field::Price, "");
    let caret = screen.viewed.text_area.unwrap().caret;
    assert!(near(caret.x, 276.0 - 6.0), "{caret:?}");
    assert!(caret.y > 112.0 && caret.y + caret.height < 140.0);
}

#[test]
fn a_narrow_ticket_says_less_and_keeps_paper_and_the_side() {
    let mut screen = Screen::with_buy();
    let mut at = |width: f32| {
        screen.size = View { width, ..VIEW };
        screen.look();
        screen.shown()
    };
    let shown = at(288.0);
    assert_eq!(shown.last().unwrap(), "Paper buy 0.0500 BTC");
    let shown = at(150.0);
    assert_eq!(shown.last().unwrap(), "Paper buy 0.0500");
    assert_eq!(shown[0], "Order | $31,540.21");
    let shown = at(110.0);
    assert_eq!(shown[shown.len() - 2..], ["Paper buy", "0.0500 BTC"]);
    assert_eq!(shown[0], "Order");
}

#[test]
fn the_button_always_has_the_whole_size() {
    let mut screen = Screen::with_buy();
    let place = screen.place(SEND);
    let mut on_button = |size: &str| {
        screen.ticket.draft.texts.amount = size.into();
        screen.look();
        let drawn = super::screen::texts(&screen.viewed.commands);
        let is_on = |one: &Drawn| (place.y..place.y + place.height).contains(&one.at.y);
        let on: Vec<Drawn> = drawn.into_iter().filter(is_on).collect();
        for one in &on {
            let room = place.width - 16.0;
            assert!(width_of(one) <= room + 0.02, "{one:?}");
            let middle = one.at.x + width_of(one) / 2.0;
            assert!(near(middle, place.x + place.width / 2.0), "{one:?}");
            assert_eq!(one.weight, Weight::Token(WeightToken::Strong));
        }
        on
    };
    let sizes = Lengths::base();
    let [body, small] = [LengthToken::TextMd, LengthToken::TextSm].map(|size| sizes.length(size));
    let check = |on: &[Drawn], text: &str, size: f32| {
        assert_eq!(on.len(), 1, "{on:?}");
        assert_eq!(on[0].text, text);
        assert!(near(size_of(&on[0]), size), "{on:?}");
    };
    check(&on_button("0.05"), "Paper buy 0.0500 BTC", body);
    let long = "123456789.12345678";
    check(&on_button(long), "Paper buy 123,456,789.12345678 BTC", body);
    let longer = on_button("123456789012.12345");
    assert_eq!(longer.len(), 1);
    assert!(longer[0].text.starts_with("Paper buy 123,456,789,012.1234"));
    screen.size.width = 200.0;
    screen.look();
    let shown = screen.shown();
    assert_eq!(shown[shown.len() - 2], "Paper buy", "{shown:?} {small}");
    assert!(shown.last().unwrap().starts_with("123,456,789,012.1234"));
    // In hardly any room it is small and still whole.
    screen.size.width = 60.0;
    screen.look();
    let shown = screen.shown();
    assert!(shown.last().unwrap().starts_with("123,456,789,012.1234"));
}

#[test]
fn a_view_measures_only_what_the_last_one_didnt() {
    let mut screen = Screen::with_buy();
    let count = |screen: &Screen| screen.ticket.measured.borrow().count();
    let before = count(&screen);
    assert!(before > 0);
    for size in ["1", "2", "3"] {
        screen.fill(Field::Amount, size);
    }
    screen.fill(Field::Amount, "0.05");
    assert_eq!(count(&screen), before, "the old texts are forgotten");
}

#[test]
fn the_ticket_is_called_order() {
    let screen = Screen::with_buy();
    assert_eq!(screen.viewed.title, "Order");
    let measured = RefCell::new(Measured::default());
    let lengths = Lengths::base();
    let pen = Pen {
        lengths: &lengths,
        measure: &HalfEm,
        measured: &measured,
    };
    let strong = Style {
        size: LengthToken::TextSm,
        weight: WeightToken::Strong,
    };
    let name = screen.find("Order");
    let place = Rect {
        x: 12.0,
        y: 4.0,
        width: 0.0,
        height: 28.0,
    };
    let written = pen.write("Order", 12.0, place, (strong, ColorToken::Text));
    let Command::Text { origin, .. } = written else {
        panic!("{written:?}");
    };
    assert_eq!(name.at, origin);
}

#[test]
fn a_long_name_leaves_the_number_its_room() {
    let digits = wide("00000000", LengthToken::TextMd);
    let widths = |base: &str, quote: &str| {
        let symbol = format!("symbol|{base}/{quote}|{base}|{quote}");
        let mut screen = Screen::of(&paper(), &[&symbol, "connected"], &PAPER);
        screen.press(SIDE.child(0));
        screen.fill(Field::Amount, "12345678");
        let size = screen.place(key_of(Field::Amount));
        let units = [0, 1, 2].map(|index| screen.place(UNIT.child(index)));
        assert!(
            units[0].x - size.x >= digits + 12.0 - 0.02,
            "{base} {quote}"
        );
        assert!(screen.shows("12345678"), "{:?}", screen.shown());
        screen
    };
    let screen = widths("BTC", "USD");
    assert!(screen.shows("12345678 | BTC | $ | %") || screen.shows("BTC"));
    let is_short = |screen: &Screen, name: &str| {
        let texts = super::screen::texts(&screen.viewed.commands);
        texts.iter().any(|one| {
            let start = one.text.strip_suffix('\u{2026}');
            start.is_some_and(|start| !start.is_empty() && name.starts_with(start))
        })
    };
    let long = "WRAPPEDSTAKEDTOKEN";
    assert!(is_short(&widths(long, "USD"), long));
    let other = "ANOTHERVERYLONGNAME";
    let both = widths(long, other);
    assert!(is_short(&both, long) || is_short(&both, other));
}

#[test]
fn the_button_says_what_it_does_in_any_market() {
    let long = "symbol|WRAPPEDSTAKEDTOKENWITHALONGNAME/USD|WRAPPEDSTAKEDTOKENWITHALONGNAME|USD";
    let on = |app: &[&str]| {
        let mut screen = Screen::of(&paper(), &[long, "connected"], app);
        screen.press(KIND.child(1));
        screen.fill(Field::Price, "95400");
        screen.fill(Field::Amount, "0.05");
        screen.size.width = 200.0;
        screen.look();
        let shown = screen.shown();
        shown[shown.len() - 2..].join(" ")
    };
    // The rest of the name has no room.
    let words = on(&PAPER);
    assert!(
        words.ends_with("Paper buy 0.0500 WRAPPEDS\u{2026}"),
        "{words}"
    );
    assert!(on(&REAL).ends_with("Review live buy\u{2026}"));
}

#[test]
fn a_screen_reader_hears_what_the_colours_say() {
    let mut screen = Screen::with_buy();
    let node = |screen: &Screen, key| screen.ticket.seen.parts.widget(key).unwrap().clone();
    let size = key_of(Field::Amount);
    assert!(!node(&screen, SEND).states.disabled);
    assert_eq!(node(&screen, size).name, "Size");
    screen.fill(Field::Amount, "9");
    assert!(node(&screen, SEND).states.disabled);
    assert_eq!(node(&screen, size).name, "Size: Over free $31,540.21");
    assert_eq!(node(&screen, key_of(Field::Price)).name, "Price");
    // An empty one is no mistake before the user tried to send it.
    screen.fill(Field::Amount, "");
    assert!(node(&screen, SEND).states.disabled);
    assert_eq!(node(&screen, size).name, "Size");
    screen.press(SEND);
    assert_eq!(node(&screen, size).name, "Size: Enter size");
    let locked = ["account|paper", "paper", "locked"];
    screen.tell_account(&locked);
    screen.look();
    assert_eq!(node(&screen, size).name, "Size");
}

#[test]
fn two_exits_have_a_line_each() {
    let mut two = paper();
    two.terms = data(TERMS, &["1 0.004 0.0025 - 0.0001 - 0.00000001 0.1 2"]);
    let mut screen = Screen::of(&two, &LIVE, &PAPER);
    let apart = |screen: &Screen| {
        let [stop, target] = [HAS_STOP, HAS_TARGET].map(|key| screen.place(key));
        assert!(near(stop.width, target.width));
        target.x - (stop.x + stop.width)
    };
    assert!(near(apart(&screen), 2.0), "the space of the track");
    let line = LengthToken::SelectedOptionUnderlineWidth;
    screen.lengths.set_length(line, 2.0);
    screen.look();
    let gap = apart(&screen);
    assert!(near(gap, 4.0), "{gap}");
    let exit = screen.place(key_of(Field::Price));
    let [stop, target] = [HAS_STOP, HAS_TARGET].map(|key| screen.place(key));
    assert!(near(stop.x, exit.x), "both ends stand where the fields do");
    assert!(near(target.x + target.width, exit.x + exit.width));
    // The three that are one choice have none.
    let mut screen = Screen::with_buy();
    screen.lengths.set_length(line, 2.0);
    screen.look();
    let [first, second] = [0, 1].map(|index| screen.place(EXIT.child(index)));
    assert!(near(first.x + first.width, second.x));
}

#[test]
fn a_coins_name_on_the_button_is_cut_before_the_size_is() {
    let on = |width: f32, sizes: [f32; 3]| {
        let base = "WRAPPEDTOKEN";
        let symbol = format!("symbol|{base}/USD|{base}|USD");
        let mut screen = Screen::of(&paper(), &[&symbol, "connected"], &PAPER);
        screen.press(KIND.child(1));
        screen.fill(Field::Price, "95400");
        screen.fill(Field::Amount, "0.05");
        screen.size.width = width;
        let tokens = [
            LengthToken::TextMd,
            LengthToken::TextSm,
            LengthToken::MediumSpace,
        ];
        for (token, size) in tokens.into_iter().zip(sizes) {
            screen.lengths.set_length(token, size);
        }
        screen.look();
        let drawn = super::screen::texts(&screen.viewed.commands);
        drawn.last().unwrap().text.clone()
    };
    // A letter is 7.1 pixels wide in the first, and the button has 14.6 at its sides.
    let odd = [14.2, 11.4, 7.3];
    let widths = [
        (244.0, "Paper buy 0.0500 WRAPPEDTOKEN"),
        (240.0, "Paper buy 0.0500 WRAPPEDTOK\u{2026}"),
        (188.0, "Paper buy 0.0500 WRA\u{2026}"),
        (180.0, "Paper buy 0.0500"),
    ];
    for (width, words) in widths {
        assert_eq!(on(width, odd), words, "{width}");
    }
}

#[test]
fn a_button_that_is_held_differs_from_one_under_the_pointer_in_every_theme() {
    let mut screen = Screen::with_buy();
    let point = screen.middle(SEND);
    let place = screen.place(SEND);
    let grounds = |screen: &Screen| -> Vec<ColorToken> {
        let on_button = |color: &ColorToken| has_shape(screen, *color, place);
        let all = [ColorToken::Track, ColorToken::Hover].into_iter();
        all.filter(on_button).collect()
    };
    screen.pointer(PointerAction::Moved, point);
    assert_eq!(grounds(&screen), [ColorToken::Hover]);
    screen.pointer(PointerAction::Pressed(Button::Primary), point);
    assert_eq!(grounds(&screen), [ColorToken::Track, ColorToken::Hover]);
    // Track covers all under it where it isn't see-through, so it comes first.
    let at = |color: ColorToken| {
        let is_it =
            |command: &Command| shapes(std::slice::from_ref(command), color).contains(&place);
        screen.viewed.commands.iter().position(is_it)
    };
    assert!(at(ColorToken::Track) < at(ColorToken::Hover));
}

#[test]
fn selected_text_has_the_colours_of_a_chosen_row() {
    let mut screen = Screen::with_buy();
    let shift = Modifiers {
        shift: true,
        ..Modifiers::NONE
    };
    let field = screen.place(key_of(Field::Amount));
    screen.press(key_of(Field::Amount));
    screen.key(NamedKey::End);
    assert_eq!(shapes(&screen.viewed.commands, ColorToken::SelectedRow), []);
    screen.key_with(NamedKey::ArrowLeft, KeyState::Pressed, shift);
    let grounds = shapes(&screen.viewed.commands, ColorToken::SelectedRow);
    let [ground] = grounds.as_slice() else {
        panic!("{grounds:?}");
    };
    // One digit, half as wide as it is high.
    assert!(near(ground.width, 6.0) && ground.x > field.x, "{ground:?}");
    let drawn = super::screen::texts(&screen.viewed.commands);
    let colors: Vec<_> = drawn.iter().filter(|drawn| drawn.text == "0.05").collect();
    let colors: Vec<_> = colors.iter().map(|drawn| drawn.color).collect();
    let [text, selected] = [ColorToken::Text, ColorToken::SelectedRowText].map(Into::into);
    assert!(
        colors.contains(&text) && colors.contains(&selected),
        "{colors:?}"
    );
}

#[test]
fn only_the_exit_under_the_pointer_is_lit() {
    let mut account = paper();
    account.terms = data(TERMS, &["1 0.004 0.0025 - 0.0001 - 0.00000001 0.1 2"]);
    let mut screen = Screen::of(&account, &LIVE, &PAPER);
    assert_eq!(shapes(&screen.viewed.commands, ColorToken::Hover), []);
    let point = screen.middle(HAS_TARGET);
    screen.pointer(PointerAction::Moved, point);
    let lit = shapes(&screen.viewed.commands, ColorToken::Hover);
    assert_eq!(lit, [screen.place(HAS_TARGET)]);
}
