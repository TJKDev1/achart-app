//! How wide a column is, how its cells are sorted and which day a time is of.

use achart_sdk::core::Rng;

use super::*;

const SECOND: i64 = 1_000_000_000;
/// 9 December 2025, 23:30 UTC.
const LATE: i64 = 1_765_323_000 * SECOND;

fn zone(offset: i32) -> Rc<ZoneOffsets> {
    Rc::new(ZoneOffsets::new(offset, Vec::new()).unwrap())
}

fn cell(words: Words) -> Cell {
    Cell {
        words,
        ..Cell::default()
    }
}

fn time(at: i64, has_year: bool) -> Cell {
    let zone = zone(0);
    let at = Timestamp(at);
    cell(Words::Time(Time {
        at,
        date: date_in(&zone, at),
        zone,
        has_year,
    }))
}

fn share(value: f64) -> Cell {
    signed(Some(value), Unit::Percent)
}

/// How many letters each shape of `cells` has, the longest first.
fn lengths(cells: &[Cell]) -> Vec<usize> {
    let shapes = shapes(cells.iter());
    let letters = |shape: &Shape| shape.text.chars().count() + shape.follows.chars().count();
    let mut lengths: Vec<usize> = shapes.iter().map(letters).collect();
    lengths.sort_unstable_by(|one, other| other.cmp(one));
    lengths
}

#[test]
fn a_time_is_of_its_day_in_the_users_zone() {
    let day = |offset, at| {
        let date = date_in(&zone(offset), Timestamp(at));
        (date.year, date.month, date.day)
    };
    assert_eq!(day(0, LATE), (2025, 12, 9));
    assert_eq!(day(1_799, LATE), (2025, 12, 9));
    assert_eq!(day(1_800, LATE), (2025, 12, 10));
    assert_eq!(day(-84_599, LATE), (2025, 12, 9));
    assert_eq!(day(-84_601, LATE), (2025, 12, 8));
    assert_eq!(day(0, -1), (1969, 12, 31));
    assert_eq!(day(1, -SECOND), (1970, 1, 1));
    // The ends of what a time can be.
    assert_eq!(day(3_600, i64::MAX), (2262, 4, 12));
    assert_eq!(day(-3_600, i64::MIN), (1677, 9, 20));
}

#[test]
fn a_column_has_the_shape_of_the_greatest_of_its_like_numbers() {
    let plain = |value| Cell::number(Some(Number::plain(value, 2)));
    let shape = |cells: &[Cell]| {
        let shapes = shapes(cells.iter());
        let texts = shapes.iter().map(|shape| shape.text.clone());
        texts.collect::<Vec<_>>()
    };
    let cells = [plain(9.994), plain(1_234.5), plain(12.0)];
    assert_eq!(shape(&cells), ["0,000.00"]);
    // The narrower minus can still be the widest: only the size says.
    let cells = [plain(9.0), plain(-1_000.0), plain(-20.0)];
    assert_eq!(shape(&cells), ["0.00", "\u{2212}0,000.00"]);
    let cells = [plain(9.0), Cell::number(Some(Number::plain(1.0, 3)))];
    assert_eq!(shape(&cells), ["0.00", "0.000"]);
    let cells = [share(0.001), share(-12.0), share(7.0)];
    assert_eq!(shape(&cells), ["+0.00%", "0.00%", "\u{2212}00.00%"]);
    let both = |stop, limit| {
        let both = [stop, limit].map(|price| Number::plain(price, 1));
        cell(Words::Both(both))
    };
    let cells = [both(9.0, 1_000.0), both(100.0, 1.0)];
    assert_eq!(shape(&cells), ["000.0 \u{2192} 0,000.0"]);
    let day = 86_400 * SECOND;
    let cells = [
        time(LATE, false),
        time(LATE - 2 * day, false),
        time(LATE + day, false),
        time(LATE, true),
        // The same day of May, whose name has another width.
        time(LATE - 214 * day, false),
    ];
    let shapes = [
        "0 Dec 0000 00:00",
        "0 Dec 00:00",
        "0 May 00:00",
        "00 Dec 00:00",
    ];
    assert_eq!(shape(&cells), shapes);
}

#[test]
fn what_follows_a_text_counts_for_its_columns_width() {
    let result = |reason, asked, message: &str| Cell {
        reason,
        asked: Some(Number::plain(asked, 0)),
        message: message.to_owned(),
        ..Cell::text("Filled")
    };
    let filled = [
        result("Cut", 5.0, "abc"),
        result("Cut", 1_000.0, "abc"),
        result("Cut", 5.0, "a b"),
        result("", 5.0, "abc"),
    ];
    // "Filled · Cut, of 1,000 · abc" and so on.
    assert_eq!(lengths(&filled), [28, 24, 19]);
    let barred = |value, bar| Cell {
        bar,
        ..Cell::number(Some(Number::plain(value, 0)))
    };
    let cells = [
        barred(10.0, None),
        barred(1.0, Some(0.5)),
        barred(100.0, Some(0.1)),
    ];
    let shapes = shapes(cells.iter());
    let shapes = shapes
        .iter()
        .map(|shape| (shape.text.as_str(), shape.has_bar));
    assert_eq!(shapes.collect::<Vec<_>>(), [("00", false), ("000", true)]);
}

#[test]
fn only_the_longest_messages_count_for_a_columns_width() {
    // Messages of 1 to 10 letters. The one with 2 has as many bytes as the one with 6.
    let cells: Vec<Cell> = (1..=10)
        .map(|letters| Cell {
            reason: "Cut",
            asked: Some(Number::plain(if letters == 2 { 12.0 } else { 5.0 }, 0)),
            message: if letters == 2 { "\u{20ac}" } else { "a" }.repeat(letters),
            ..Cell::text("Filled")
        })
        .collect();
    let shapes = shapes(cells.iter());
    let follows: Vec<_> = shapes.iter().map(|shape| shape.follows.clone()).collect();
    // Without their messages the first two are alike, and the one with 12 is the wider.
    let mut wanted = vec![" \u{b7} Cut, of 12".to_owned()];
    wanted.extend(
        (3..=10).map(|letters| format!(" \u{b7} Cut, of 5 \u{b7} {}", "a".repeat(letters))),
    );
    wanted.sort();
    assert_eq!(follows, wanted);
}

/// A cell of any kind.
fn some_cell(rng: &mut Rng) -> Cell {
    let mut below = |end: u64| rng.next_u64() % end;
    let size = [1e-5, 1e-3, 0.1, 1.0, 10.0, 1e4, 1e8][usize::try_from(below(7)).unwrap()];
    let sign = if below(2) == 0 { 1.0 } else { -1.0 };
    let value = sign * size * f64::from(u32::try_from(below(1_000)).unwrap()) / 100.0;
    let decimals = u8::try_from(below(4)).unwrap();
    let at = i64::try_from(below(1_800_000_000)).unwrap() * SECOND;
    let mut some = match below(6) {
        0 => share(value),
        1 => signed(Some(value), Unit::Money("USD".into())),
        2 => cell(Words::Both(
            [value, -value].map(|one| Number::plain(one, 2)),
        )),
        3 => time(at, below(2) == 0),
        4 => Cell::text(["Buy", "Sell", "Partly filled"][usize::try_from(below(3)).unwrap()]),
        _ => Cell::number(Some(Number::plain(value, decimals))),
    };
    if below(3) == 0 {
        some.asked = Some(Number::plain(value.abs(), decimals));
        some.reason = ["", "Cut to cash"][usize::try_from(below(2)).unwrap()];
        some.message = ["", "a b", "no \n funds"][usize::try_from(below(3)).unwrap()].to_owned();
    }
    some
}

#[test]
fn a_column_is_as_wide_as_the_widest_of_its_cells() {
    let mut rng = Rng::new(7);
    for round in 0..500 {
        let cells: Vec<Cell> = (0..20).map(|_| some_cell(&mut rng)).collect();
        let widest = cells.iter().map(|cell| {
            let written = cell.written();
            written.text.chars().count() + written.follows.chars().count()
        });
        assert_eq!(lengths(&cells).first(), widest.max().as_ref(), "{round}");
    }
}

#[test]
fn results_sort_by_their_words_then_the_size_and_the_exchanges_words() {
    let result = |text, reason, asked: Option<f64>, message: &str| Cell {
        reason,
        asked: asked.map(|asked| Number::plain(asked, 0)),
        message: message.to_owned(),
        ..Cell::text(text)
    };
    let sorted = [
        result("Filled", "", None, ""),
        result("Partly filled", "", Some(9.0), "b"),
        result("Partly filled", "", Some(10.0), "a"),
        result("Partly filled", "", Some(10.0), "b"),
        result("Partly filled", "Cut to cash", Some(1.0), ""),
        result("Refused", "", None, ""),
    ];
    for (place, one) in sorted.iter().enumerate() {
        for (other_place, other) in sorted.iter().enumerate() {
            let order = place.cmp(&other_place);
            assert_eq!(one.compare(other, false), order, "{one:?} {other:?}");
            assert_eq!(one.compare(other, true), order.reverse());
        }
        for nothing in ["", NONE] {
            let nothing = Cell::text(nothing);
            assert_eq!(one.compare(&nothing, true), Ordering::Less);
            assert_eq!(nothing.compare(one, false), Ordering::Greater);
        }
    }
}

#[test]
fn a_texts_number_is_its_own() {
    let both = "ab";
    let first = both.strip_suffix('b').unwrap();
    assert_ne!(place(both), place(first), "they start at the same place");
    assert_eq!(place(both), place(both));
    let texts = [
        "",
        "a",
        "b",
        "ab",
        "abcdefgh",
        "abcdefgha",
        "abcdefgi",
        "\0",
        "\0\0\0\0\0\0\0\0",
    ];
    let all: BTreeSet<u64> = texts.iter().map(|text| letters(text)).collect();
    assert_eq!(all.len(), texts.len());
}
