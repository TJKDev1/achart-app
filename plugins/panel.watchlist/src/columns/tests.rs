use std::cell::RefCell;

use achart_sdk::draw::theme::{ColorToken, LengthToken, Lengths};

use super::{Columns, Text, change_color, price_color};
use crate::quote::{Quote, Trend};
use crate::tests::HalfEm;

fn quote(price: &str, change: &str) -> Quote {
    Quote {
        price: price.into(),
        change: change.into(),
        trend: Trend::Up,
        due: None,
    }
}

#[test]
fn the_columns_take_the_widest_text_and_the_symbol_the_rest() {
    let lengths = Lengths::base();
    let measured = RefCell::default();
    let text = Text {
        lengths: &lengths,
        measure: &HalfEm,
        measured: &measured,
    };
    let half = lengths.length(LengthToken::TextMd) / 2.0;
    let pad = lengths.length(LengthToken::MediumSpace);
    let (long, short) = (quote("1,000.5", "+1.00%"), quote("9", "+10.00%"));
    let quotes = [Some(&long), None, Some(&short)];
    let symbols = ["AB", "ABCD"];
    // 4 characters of symbol, 7 of price and 7 of change, with a gap at each side of each.
    let exact = 18.0 * half + 4.0 * pad;
    let fit = |width| Columns::fit(width, symbols.into_iter(), &quotes, text);
    assert_eq!(
        fit(exact),
        Columns {
            symbol: 4.0 * half,
            price: 7.0 * half,
            change: Some(7.0 * half),
        }
    );
    let short_of_it = fit(exact - 1.0);
    assert_eq!(short_of_it.change, None, "no room for the change");
    let same = |a: f32, b: f32| (a - b).abs() < 0.001;
    assert!(
        same(short_of_it.symbol, 11.0 * half + pad - 1.0),
        "so more for the symbol: {short_of_it:?}"
    );
    assert!(same(fit(0.0).symbol, 0.0), "never less than nothing");
}

#[test]
fn a_symbol_wider_than_its_column_ends_in_an_ellipsis() {
    let lengths = Lengths::base();
    let measured = RefCell::default();
    let text = Text {
        lengths: &lengths,
        measure: &HalfEm,
        measured: &measured,
    };
    let half = lengths.length(LengthToken::TextMd) / 2.0;
    assert_eq!(text.fitted("ABCD", 4.0 * half), "ABCD");
    assert_eq!(text.fitted("ABCD", 4.0 * half - 1.0), "AB\u{2026}");
    assert_eq!(text.fitted("ABCD", half), "\u{2026}");
    assert_eq!(text.fitted("ABCD", 0.0), "");
}

#[test]
fn a_change_takes_the_colour_of_its_way_and_its_ground() {
    for (trend, plain, marked) in [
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
        assert_eq!(change_color(trend, false, false), plain, "{trend:?}");
        assert_eq!(
            change_color(trend, true, false),
            marked,
            "{trend:?} on the marked row"
        );
    }
    assert_eq!(
        change_color(Trend::Up, false, true),
        ColorToken::TextMuted,
        "an old price's change tells no way"
    );
    assert_eq!(
        change_color(Trend::Down, true, true),
        ColorToken::SelectedRowText
    );
    assert_eq!(price_color(true, false), ColorToken::Text);
    assert_eq!(price_color(false, false), ColorToken::TextMuted);
    assert_eq!(price_color(true, true), ColorToken::SelectedRowText);
    assert_eq!(price_color(false, true), ColorToken::SelectedRowText);
}
