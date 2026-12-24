use achart_core::{Licence, LicenceRule, NodeError, Timestamp};
use achart_desktop::{Host, QuotesStatus};
use achart_host::quotes::{Quote, QuoteChange, QuoteSince};

use super::{ROWS, change_of, data, lost_connection};
use crate::test_support::{CATALOG_ID, empty_folder, host_with_catalog};
use crate::watchlist::tests::entry;
use crate::watchlist::{ListedSymbol, add, symbols};

/// A host that lists `list` and quoted it, stepped once.
fn quoted(list: &[&str]) -> Host {
    let mut host = host_with_catalog(&empty_folder("watchlist-rows"));
    for symbol in list {
        let plugin = if *symbol == "GONE" {
            "test.gone"
        } else {
            CATALOG_ID
        };
        add(&mut host, plugin, &entry(symbol)).unwrap();
    }
    let list = symbols(&host);
    host.set_quoted_entries(list.iter().map(ListedSymbol::quoted_as));
    host.step(Timestamp(0)).unwrap();
    host
}

fn rows(host: &Host, active: &str) -> (Vec<String>, Licence) {
    let (data, licence) = data(host, &symbols(host), active);
    assert_eq!(data.name, ROWS);
    let text = String::from_utf8(data.data).unwrap();
    (text.lines().map(str::to_owned).collect(), licence)
}

#[test]
fn each_row_holds_its_price_and_change_or_nothing() {
    let host = quoted(&["SYM012", "SYM001", "SYM007", "SYM008", "GONE"]);
    let (rows, licence) = rows(&host, "SYM001");
    assert_eq!(
        rows,
        [
            "uh\tSYM012\t112.5\t+1.35%\t",
            "adh\tSYM001\t101.5\t\u{2212}1.46%\t",
            "\tSYM007\t\t\t",
            "\tSYM008\t\t\t",
            "\tGONE\t\t\t",
        ],
        "one unknown, one without an answer and one without its plugin"
    );
    assert_eq!(licence.redistribute, LicenceRule::Forbidden, "the feed's");
    let none = quoted(&["GONE"]);
    assert_eq!(self::rows(&none, "").1, Licence::default(), "no price");
}

#[test]
fn old_prices_say_what_became_of_the_connection() {
    let host = quoted(&["SYM012", "SYM009"]);
    let (rows, _) = rows(&host, "");
    assert_eq!(rows[0], "uh\tSYM012\t112.5\t+1.35%\tReconnecting");
}

#[test]
fn a_source_without_a_connection_to_report_has_prices_of_now() {
    assert_eq!(lost_connection(&QuotesStatus::Running(None)), "");
    let failed = QuotesStatus::Failed {
        error: NodeError {
            message: "it trapped".into(),
        },
        retry_at: Timestamp(0),
    };
    for (status, word) in [
        (QuotesStatus::Unsupported, "Offline"),
        (QuotesStatus::Idle, "Offline"),
        (failed, "Failed"),
    ] {
        assert_eq!(lost_connection(&status), word, "{status:?}");
    }
}

#[test]
fn a_change_has_the_letters_of_its_way_and_its_period() {
    let change = |amount: Option<f64>, since| {
        let quote = Quote {
            price: 100.0,
            decimals: 2,
            change: amount.map(|amount| QuoteChange { amount, since }),
            traded_at: None,
        };
        let mut letters = String::new();
        (change_of(&quote, &mut letters), letters)
    };
    let day = QuoteSince::DayBefore;
    for (amount, since, text, letters) in [
        (Some(20.0), day, "+25.00%", "uh"),
        (Some(-25.0), day, "\u{2212}20.00%", "dh"),
        (Some(0.0), day, "0.00%", "h"),
        (Some(20.0), QuoteSince::PreviousClose, "+25.00%", "u"),
        (None, day, "", ""),
        (Some(100.0), day, "", ""),
    ] {
        let wanted = (text.to_owned(), letters.to_owned());
        assert_eq!(change(amount, since), wanted, "{amount:?} {since:?}");
    }
}
