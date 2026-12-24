use achart_sdk::draw::Color;
use achart_sdk::panel::AppData;

use super::{ROWS, Row, Trend, read};

fn data(name: &str, text: &str) -> AppData {
    AppData {
        name: name.into(),
        data: text.as_bytes().to_vec(),
    }
}

#[test]
fn each_line_is_a_row() {
    let text = "auh\tBTC/USD\t96,631.9\t+1.92%\t\nd\tETH/USD\t3,412.55\t\u{2212}2.10%\tReconnecting\n\tAAPL\t\t\t\n";
    let rows = read(&data(ROWS, text)).unwrap().unwrap();
    let row = |symbol: &str, price: &str, change: &str| Row {
        symbol: symbol.into(),
        price: price.into(),
        change: change.into(),
        trend: Trend::Flat,
        is_over_a_day: false,
        is_active: false,
        lost: String::new(),
        old_ink: None,
    };
    assert_eq!(
        rows,
        [
            Row {
                trend: Trend::Up,
                is_over_a_day: true,
                is_active: true,
                ..row("BTC/USD", "96,631.9", "+1.92%")
            },
            Row {
                trend: Trend::Down,
                lost: "Reconnecting".into(),
                ..row("ETH/USD", "3,412.55", "\u{2212}2.10%")
            },
            row("AAPL", "", ""),
        ]
    );
}

#[test]
fn an_old_prices_colour_is_the_apps_or_none() {
    let ink = |field: &str| {
        let line = format!("a\tA\t1\t\tOffline{field}\n");
        read(&data(ROWS, &line)).unwrap().unwrap().remove(0).old_ink
    };
    assert_eq!(ink("\t#4a5557"), Some(Color::rgb(0x4a, 0x55, 0x57)));
    for none in ["", "\t", "\tgrey"] {
        assert_eq!(ink(none), None, "{none:?}");
    }
}

#[test]
fn what_a_later_app_adds_is_skipped() {
    let rows = read(&data(ROWS, "zu\tA\t1\t+1.00%\t\t\tmore\ntoo\tshort\t1\n"))
        .unwrap()
        .unwrap();
    assert_eq!(rows.len(), 1, "a line without its fields is no row");
    assert_eq!((rows[0].symbol.as_str(), rows[0].trend), ("A", Trend::Up));
    assert_eq!(
        read(&data("news.1", "u\tA\t1\t2\t")),
        Ok(None),
        "other data"
    );
    assert_eq!(read(&data(ROWS, "")), Ok(Some(Vec::new())), "an empty list");
    let not_text = AppData {
        name: ROWS.into(),
        data: vec![0xff],
    };
    assert!(read(&not_text).is_err());
}
