//! What stands in the tables' cells.

use achart_sdk::core::{Change, Column, ColumnMeta, Dataset, Node as _, Precision};
use achart_sdk::panel::AppData;
use achart_ui::Key;

use super::made::{Account, FILLS, LIVE, ORDERS, STANDING, TERMS, data, market};
use super::{Positions, VIEW, panel, rows_of, view};
use crate::books::{self, Changed};
use crate::market::{self as markets, Broker, MARKET};
use crate::table::{Ink, Line, Sorted, Tab};

/// The one cell of `tab` in `column` of the first row, with its colour.
fn first(tab: Tab, account: &Account, lines: &[&str], column: usize) -> (String, Ink) {
    let mut panel = panel(tab, account, lines);
    view(&mut panel, &VIEW);
    let cell = &panel.table.unwrap().lines[0].cells[column];
    (cell.text.clone(), cell.ink)
}

#[test]
fn a_position_shows_what_it_cost_what_it_is_worth_and_its_exits() {
    let mut account = Account::paper();
    let row = "BTC/USD | 0.2500 | 95,060.0 | 96,631.9 | $24,157.97 | +$392.97 | +1.65% | ";
    let rows = rows_of(Tab::Positions, &account, &LIVE);
    assert_eq!(rows, [format!("{row}94,400.0 | None")]);
    account.orders = data(
        ORDERS,
        &[
            "9/13:02 1 -0.15 0 - 94400 yes -",
            "9/13:03 2 -0.1 0 - 94000 - -",
            "9/13:04 3 -0.1 0 97800 - - 9/13:02",
            "9/13:04 4 0.1 0 91000 - - -",
            "9/13:04 5 0.1 0 - 99000 - -",
        ],
    );
    let rows = rows_of(Tab::Positions, &account, &LIVE);
    assert_eq!(rows, [format!("{row}2 stops | 97,800.0")], "two stops");

    let ink =
        |account: &Account, lines: &[&str], column| first(Tab::Positions, account, lines, column).1;
    assert_eq!(
        [5, 6].map(|column| ink(&account, &LIVE, column)),
        [Ink::Up; 2]
    );
    let old = &LIVE[..1];
    assert_eq!(
        [5, 6].map(|column| ink(&account, old, column)),
        [Ink::Muted; 2]
    );
    assert_eq!(ink(&account, old, 3), Ink::Text);

    account.bars = data("time close volume", &["9/13:00 94000 1"]);
    let rows = rows_of(Tab::Positions, &account, &LIVE);
    assert!(
        rows[0].contains("| \u{2212}$265.00 | \u{2212}1.12% |"),
        "{rows:?}"
    );
    assert_eq!(
        [5, 6].map(|column| ink(&account, &LIVE, column)),
        [Ink::Down; 2]
    );
    account.bars = data("time close volume", &["9/13:00 95060 1"]);
    let rows = rows_of(Tab::Positions, &account, &LIVE);
    assert!(rows[0].contains("| $0.00 | 0.00% |"), "{rows:?}");
    assert_eq!(ink(&account, &LIVE, 5), Ink::Muted);
    // A cent rounds away, so nothing says it is a gain or a loss.
    account.bars = data("time close volume", &["9/13:00 95060.01 1"]);
    assert_eq!(ink(&account, &LIVE, 5), Ink::Muted);
}

#[test]
fn a_short_position_gains_when_the_price_falls_and_its_buys_close_it() {
    let mut account = Account::paper();
    account.positions = data(STANDING, &["9/13:02 -0.25 98000 - 1 1"]);
    account.orders = data(ORDERS, &["9/13:02 1 0.25 0 - 99000 - -"]);
    let rows = rows_of(Tab::Positions, &account, &LIVE);
    let row = "BTC/USD | \u{2212}0.2500 | 98,000.0 | 96,631.9 | \u{2212}$24,157.97 | +$342.03 | ";
    assert!(rows[0].starts_with(row), "{rows:?}");
    assert!(rows[0].ends_with("| +1.40% | 99,000.0 | None"), "{rows:?}");
    let rows = rows_of(Tab::Orders, &account, &LIVE);
    // 250 lost and 0.4 % of what both sides are worth.
    assert!(rows[0].ends_with("| \u{2212}$447.00"), "{rows:?}");
}

#[test]
fn an_order_shows_what_rests_what_filled_and_what_an_exit_brings() {
    let mut account = Account::paper();
    account.orders = data(
        ORDERS,
        &[
            "9/13:02 1 -0.15 0 - 94400 yes -",
            "9/13:03 2 0.03 0.02 95800 - - -",
            "9/13:04 3 -0.1 0 97800 - yes 9/13:02",
            "9/13:05 4 0.05 0 96000 95900 - -",
            "9/13:06 5 -0.1 0 97900 - - -",
            "9/13:07 6 0.02 0 - - - -",
            "9/13:08 7 0.02 0 95700 - - 9/13:02",
        ],
    );
    let rows = rows_of(Tab::Orders, &account, &LIVE);
    assert_eq!(
        rows,
        [
            "BTC/USD | Sell | Stop | 0.1500 | 0.0000 | 94,400.0 | \u{2212}2.31% | $14,160.00 | \u{2212}$212.68",
            "BTC/USD | Buy | Limit | 0.0500 | 0.0200 | 95,800.0 | \u{2212}0.86% | $2,874.00 | ",
            "BTC/USD | Sell | Target | 0.1000 | 0.0000 | 97,800.0 | +1.21% | $9,780.00 | +$196.86",
            "BTC/USD | Buy | Stop limit | 0.0500 | 0.0000 | 95,900.0 → 96,000.0 | \u{2212}0.76% | $4,795.00 | ",
            "BTC/USD | Sell | Limit | 0.1000 | 0.0000 | 97,900.0 | +1.31% | $9,790.00 | +$206.82",
            "BTC/USD | Buy | Market | 0.0200 | 0.0000 | \u{2013} | \u{2013} | \u{2013} | ",
            "BTC/USD | Buy | Limit | 0.0200 | 0.0000 | 95,700.0 | \u{2212}0.96% | $1,914.00 | ",
        ]
    );
    let mut panel = panel(Tab::Orders, &account, &LIVE);
    view(&mut panel, &VIEW);
    let lines = panel.table.unwrap().lines;
    let bars: Vec<_> = lines.iter().map(|line| line.cells[4].bar).collect();
    assert_eq!(bars, [None, Some(0.4), None, None, None, None, None]);
    let inks = [1, 2, 5, 6].map(|column| lines[1].cells[column].ink);
    assert_eq!(inks, [Ink::Up, Ink::Text, Ink::Text, Ink::Text]);
    assert_eq!(lines[0].cells[1].ink, Ink::Down);
    assert_eq!(lines[5].cells[6].ink, Ink::Muted, "a dash");
}

#[test]
fn an_order_nobody_knows_the_outcome_of_comes_first_and_says_so() {
    let account = Account::paper();
    let lines = [
        LIVE[0],
        LIVE[1],
        "unknown|1765285320000000000|9|-0.05||95800",
        "unknown|soon|9|0.05|95800",
        "unknown|1765285320000000000|10|inf|95800",
    ];
    let rows = rows_of(Tab::Orders, &account, &lines);
    assert_eq!(
        rows[0],
        "BTC/USD | Sell | Stop | 0.0500 | ? | 95,800.0 | \u{2212}0.86% | $4,790.00 |  | Unknown"
    );
    assert!(rows[1].ends_with("| \u{2212}$212.68 | "), "{rows:?}");
    assert_eq!(rows.len(), 3, "a damaged line is none");
    let state = first(Tab::Orders, &account, &lines, 9);
    assert_eq!(state, ("Unknown".to_owned(), Ink::Warning));
    let filled = first(Tab::Orders, &account, &lines, 4);
    assert_eq!(filled, ("?".to_owned(), Ink::Muted));
    let mut panel = panel(Tab::Orders, &account, &lines);
    let tabs = super::shown(&mut panel, &VIEW)[0].clone();
    assert_eq!(tabs, "Positions | 1 | Orders | 3 | Balances | History");
}

#[test]
fn the_balances_show_what_orders_hold() {
    let mut account = Account::paper();
    assert_eq!(
        rows_of(Tab::Balances, &account, &LIVE),
        [
            "USD | 36,342.18 | 4,801.97 | 31,540.21 | $36,342.18",
            "BTC | 0.2500 | 0.1500 | 0.1000 | $24,157.97",
        ]
    );
    account.positions = data(STANDING, &["9/13:02 0 - 0 50000 50000"]);
    let swiss = ["symbol|BTC/CHF|BTC|CHF"];
    let rows = rows_of(Tab::Balances, &account, &swiss);
    assert_eq!(rows, ["CHF | 50,000.00 | 0.00 | 50,000.00 | 50,000.00 CHF"]);
    let cash = |quote: &str| {
        let line = format!("symbol|X|X|{quote}");
        let rows = rows_of(Tab::Balances, &account, &[&line]);
        rows[0].rsplit(" | ").next().unwrap().to_owned()
    };
    assert_eq!(cash("EUR"), "\u{20ac}50,000.00");
    assert_eq!(cash("GBP"), "\u{a3}50,000.00");
    assert_eq!(cash("JPY"), "\u{a5}50,000");
    assert_eq!(cash("USDT"), "50,000.00 USDT");
    assert_eq!(cash("BTC"), "50,000.00000000 BTC");
}

#[test]
fn the_history_starts_with_the_newest_and_says_what_became_of_each_order() {
    let mut account = Account::paper();
    account.fills = data(
        FILLS,
        &[
            "8/21:40 8/09:20 7 0.02 0.03 0.05 95800 95800 - - -",
            "9/13:02 8/09:20 7 0 0 0.05 - 95800 - expired -",
        ],
    );
    assert_eq!(
        rows_of(Tab::History, &account, &LIVE),
        [
            "9 Dec 13:02 | BTC/USD | Buy | Limit | 0.2500 | 95,060.0 | $23,765.00 | Filled",
            "9 Dec 13:02 | BTC/USD | Buy | Limit | 0.0300 | 95,800.0 | $2,874.00 | Expired",
            "8 Dec 21:40 | BTC/USD | Buy | Limit | 0.2500 | 93,650.0 | $23,412.50 | Cancelled",
            "8 Dec 21:40 | BTC/USD | Buy | Limit | 0.0200 | 95,800.0 | $1,916.00 | Partly filled |  · of 0.0500",
            "8 Dec 09:15 | BTC/USD | Sell | Market | 0.2500 | 94,512.3 | $23,628.08 | Filled",
            "7 Dec 16:28 | BTC/USD | Buy | Market | 0.2500 | \u{2013} | \u{2013} | Refused |  · Too little cash",
        ]
    );
    let time = first(Tab::History, &account, &LIVE, 0);
    assert_eq!(time.1, Ink::Muted);
}

#[test]
fn the_history_keeps_the_newest_thousand() {
    let rows = (0..1_005).map(|id| {
        let (hour, minute) = (id / 60, id % 60);
        format!("8/{hour:02}:{minute:02} 7 {id} 0.01 0 0.01 95000 - - - -")
    });
    let rows: Vec<String> = rows.collect();
    let mut account = Account::paper();
    account.fills = data(FILLS, &rows.iter().map(String::as_str).collect::<Vec<_>>());
    let mut panel = panel(Tab::History, &account, &LIVE);
    view(&mut panel, &VIEW);
    let lines = panel.table.unwrap().lines;
    assert_eq!(lines.len(), 1_000);
    let texts = |line: usize| lines[line].cells[0].text.clone();
    assert_eq!(texts(0), "9 Dec 13:02");
    // Three of the hand's are newer than the oldest of these.
    assert_eq!(texts(999), "8 Dec 00:08");

    // A row keeps its key when one joins and the oldest goes, so the keyboard stays on it.
    let mut more = account.clone();
    more.hand_fills = data(FILLS, &["9/14:00 9 1 1 0 1 1 - - - -"]);
    let mut panel = super::panel(Tab::History, &more, &LIVE);
    view(&mut panel, &VIEW);
    let after = panel.table.unwrap().lines;
    let of = |lines: &[Line], time: &str| {
        let line = lines.iter().find(|line| line.cells[0].text == time);
        line.unwrap().key
    };
    assert_eq!(of(&after, "8 Dec 12:00"), of(&lines, "8 Dec 12:00"));
}

#[test]
fn times_are_the_users_and_tell_another_year() {
    let account = Account::paper();
    // Two hours from 7 December on, and one before.
    let lines = [LIVE[0], "offset|0|3600", "offset|1765065600|7200"];
    let time = |lines: &[&str]| first(Tab::History, &account, lines, 0).0;
    assert_eq!(time(&lines), "9 Dec 15:02");
    assert_eq!(time(&lines[..2]), "9 Dec 14:02");
    assert_eq!(time(&LIVE), "9 Dec 13:02");

    let mut old = Account::paper();
    old.fills = data(FILLS, &["9/13:02 9 3 0.01 0 0.01 95000 - - - -"]);
    let times = old.fills.columns()[0].values.clone();
    let achart_sdk::core::ColumnValues::Timestamp(mut times) = times else {
        panic!("{times:?}");
    };
    times[0].0 -= 365 * 86_400_000_000_000;
    let mut columns = old.fills.columns().to_vec();
    columns[0].values = achart_sdk::core::ColumnValues::Timestamp(times);
    old.fills = Dataset::new(columns, Some("time")).unwrap();
    let rows = rows_of(Tab::History, &old, &LIVE);
    assert!(rows[4].starts_with("9 Dec 2024 13:02 | "), "{rows:?}");
}

#[test]
fn a_column_a_broker_lacks_shows_as_a_dash() {
    let mut account = Account::paper();
    account.positions = data("time position", &["9/13:02 0.25"]);
    account.orders = data("time id remaining", &["9/13:02 1 -0.15"]);
    account.hand_fills = data(
        "time order id quantity remaining",
        &["7/13:02 7 1 0 0", "9/13:02 9 1 0.25 0"],
    );
    account.terms = data("time taker_fee", &[]);
    account.bars = data("time close volume", &[]);
    let rows = |tab| {
        rows_of(tab, &account, &LIVE)
            .join("\n")
            .replace('\u{2013}', "-")
    };
    assert_eq!(
        rows(Tab::Positions),
        "BTC/USD | 0.2500 | - | - | - | - | - | - | -"
    );
    assert_eq!(
        rows(Tab::Orders),
        "BTC/USD | Sell | - | 0.1500 | - | - | - | - | -"
    );
    assert_eq!(
        rows(Tab::Balances),
        "USD | - | - | - | -\nBTC | 0.2500 | - | - | -"
    );
    assert_eq!(
        rows(Tab::History),
        "9 Dec 13:02 | BTC/USD | Buy | - | 0.2500 | - | - | Filled\n\
         7 Dec 13:02 | BTC/USD | - | - | - | - | - | Ended"
    );
}

#[test]
fn a_value_of_the_wrong_kind_reads_as_none() {
    let mut account = Account::paper();
    let wrong = |dataset: &Dataset, name: &str, as_name: &str| {
        let columns = dataset.columns().iter().cloned().map(|column| {
            if column.name == name {
                let values = dataset.column(as_name).unwrap().values.clone();
                Column::new(name, values)
            } else {
                column
            }
        });
        Dataset::new(columns.collect(), Some("time")).unwrap()
    };
    account.positions = wrong(&account.positions, "average", "time");
    account.orders = wrong(&account.orders, "of", "remaining");
    account.hand_fills = wrong(&account.hand_fills, "reason", "remaining");
    let rows = rows_of(Tab::Positions, &account, &LIVE);
    assert!(
        rows[0].starts_with("BTC/USD | 0.2500 | \u{2013} |"),
        "{rows:?}"
    );
    assert!(rows_of(Tab::Orders, &account, &LIVE)[1].contains("| Limit |"));
    let rows = rows_of(Tab::History, &account, &LIVE);
    assert!(rows[3].ends_with("| Ended"), "{rows:?}");
    account.orders = wrong(&account.orders, "id", "remaining");
    let rows = rows_of(Tab::Orders, &account, &LIVE);
    assert_eq!(rows.len(), 2, "without names, but there");
}

/// What the history says of a row whose reason is `reason`, after what `rested` before it.
fn result(rested: bool, row: &str) -> (String, Ink) {
    let mut account = Account::paper();
    let resting = "7/12:00 7 1 0 0.05 0.05 - 95000 - - -";
    let rows = if rested {
        vec![resting, row]
    } else {
        vec![row]
    };
    account.hand_fills = data(FILLS, &rows);
    let mut panel = panel(Tab::History, &account, &LIVE);
    view(&mut panel, &VIEW);
    let cell = &panel.table.unwrap().lines[0].cells[7];
    (cell.spoken(), cell.ink)
}

#[test]
fn every_reason_has_our_own_words() {
    let end = |reason: &str| format!("8/12:00 7 1 0 0 0.05 - 95000 - {reason} -");
    let said = |rested, reason: &str| result(rested, &end(reason)).0;
    let refusals = [
        ("late", "Too late"),
        ("invalid", "Not valid"),
        ("too-small", "Too small"),
        ("too-large", "Too large"),
        ("no-cash", "Too little cash"),
        ("nothing-free", "Nothing free"),
        ("no-price", "No price"),
        ("too-many", "Too many orders"),
        ("gone", "Order gone"),
        ("already-filled", "Already filled"),
        ("no-account", "No account"),
        ("in-use", "Account in use"),
    ];
    for (reason, why) in refusals {
        assert_eq!(said(false, reason), format!("Refused, {why}"));
        assert_eq!(said(true, reason), format!("Ended, {why}"));
    }
    let ends = [
        ("cancelled", "Cancelled"),
        ("replaced", "Replaced"),
        ("expired", "Expired"),
        ("flat", "Position closed"),
        ("partner-filled", "Other exit filled"),
        ("reset", "Reset"),
    ];
    for (reason, how) in ends {
        assert_eq!([true, false].map(|rested| said(rested, reason)), [how; 2]);
    }
    assert_eq!(said(false, "new-word"), "Refused", "one we don't know");
    assert_eq!(said(true, "new-word"), "Ended");
    assert_eq!(result(false, &end("late")).1, Ink::Down);
    assert_eq!(result(true, &end("late")).1, Ink::Muted);
    assert_eq!(result(true, &end("cancelled")).1, Ink::Muted);

    let filled = |reason: &str| result(false, &format!("8/12:00 7 1 0.04 0 - 1 - - {reason} -"));
    assert_eq!(
        filled("cut-to-cash"),
        ("Filled, Cut to cash".into(), Ink::Text)
    );
    assert_eq!(filled("cut-to-free").0, "Filled, Cut to holdings");
    assert_eq!(filled("cancelled").0, "Filled, Cancelled");
}

#[test]
fn the_exchanges_own_words_are_plain_text_on_one_line() {
    let row = |message: &str| format!("8/12:00 7 1 0 0 0.05 - 95000 - exchange {message}");
    let said = |message: &str| result(false, &row(message)).0;
    assert_eq!(said("EOrder:No_funds"), "Refused, EOrder:No funds");
    assert_eq!(
        said("a\u{7}\u{202e}b__\u{200b}c\u{2066}d\u{feff}\u{61c}\u{ad}\u{e0001}e"),
        "Refused, a b cde"
    );
    let late = "8/12:00 7 1 0 0 0.05 - 95000 - late Try_again";
    assert_eq!(result(false, late).0, "Refused, Too late, Try again");
}

#[test]
fn an_order_that_got_less_says_of_how_much() {
    let said = |row: &str| {
        let mut account = Account::paper();
        account.hand_fills = data(FILLS, &[row]);
        let mut panel = panel(Tab::History, &account, &LIVE);
        view(&mut panel, &VIEW);
        let cells = &panel.table.unwrap().lines[0].cells;
        assert_eq!(cells[4].spoken(), cells[4].text, "the size alone");
        format!("{}: {}", cells[4].text, cells[7].spoken())
    };
    assert_eq!(
        said("8 7 1 -0.042 0 -0.05 1 - - cut-to-free -"),
        "0.0420: Filled, Cut to holdings, of 0.0500"
    );
    assert_eq!(
        said("8 7 1 0.02 0.03 0.05 1 - - - -"),
        "0.0200: Partly filled, of 0.0500"
    );
    assert_eq!(
        said("8 7 1 -0.042 0 - 1 - - cut-to-free -"),
        "0.0420: Filled, Cut to holdings"
    );
    assert_eq!(said("8 7 1 -0.05 0 -0.05 1 - - - -"), "0.0500: Filled");
    let refused = said("8 7 1 0 0 -0.05 - - - cut-to-free -");
    assert_eq!(
        refused, "0.0500: Refused, Cut to holdings",
        "nothing filled"
    );
}

#[test]
fn a_stop_limits_two_prices_are_told_apart_when_spoken() {
    let mut account = Account::paper();
    account.orders = data(ORDERS, &["9/13:05 4 0.05 0 95900 96000 - -"]);
    let mut panel = panel(Tab::Orders, &account, &LIVE);
    view(&mut panel, &VIEW);
    let cell = &panel.table.unwrap().lines[0].cells[5];
    assert_eq!(cell.text, "96,000.0 → 95,900.0");
    assert_eq!(cell.spoken(), "stop 96,000.0, limit 95,900.0");
}

#[test]
fn a_position_has_no_exit_only_where_that_is_sure() {
    let exits = |orders: &[&str], lines: &[&str]| {
        let mut account = Account::paper();
        account.orders = data(ORDERS, orders);
        let row = rows_of(Tab::Positions, &account, lines)[0].clone();
        let exits: Vec<&str> = row.rsplit(" | ").take(2).collect();
        format!("{} {}", exits[1], exits[0]).replace('\u{2013}', "-")
    };
    assert_eq!(exits(&[], &LIVE), "None None");
    let market_order = ["9/13:02 1 -0.1 0 - - - -"];
    assert_eq!(exits(&market_order, &LIVE), "None None", "it has no price");
    let unknown = |rest: &str| format!("unknown|1765285320000000000|9|{rest}");
    let with = |rest: &str, orders: &[&str]| exits(orders, &[LIVE[0], &unknown(rest)]);
    assert_eq!(with("-0.05||94000", &[]), "- None", "it may be the stop");
    assert_eq!(with("-0.05|97000", &[]), "None -");
    assert_eq!(with("0.05|94000", &[]), "None None", "it buys");
    let stop = ["9/13:02 1 -0.1 0 - 94400 - -"];
    assert_eq!(with("-0.05||94000", &stop), "- None", "one of two is sure");
    assert_eq!(with("0.05|94000", &stop), "94,400.0 None", "it buys");
    assert_eq!(with("-0.05|97000", &stop), "94,400.0 -", "the target");
    let target = ["9/13:02 1 -0.1 0 97000 - - -"];
    assert_eq!(with("-0.05|97000", &target), "None -", "one of two is sure");

    let mut account = Account::paper();
    let exits = |account: &Account| {
        let row = rows_of(Tab::Positions, account, &LIVE)[0].clone();
        row.ends_with("| \u{2013} | \u{2013}")
    };
    account.orders = data("time id remaining", &["9/13:02 1 -0.1"]);
    assert!(exits(&account), "it may be either");
    account.orders = data("time id remaining", &["9/13:02 1 0.1"]);
    assert!(!exits(&account), "it buys");
    account.orders = data("time id", &["9/13:02 1"]);
    assert!(exits(&account), "the broker doesn't say what rests");
}

#[test]
fn a_table_sorts_numbers_then_texts_and_dashes_last() {
    let mut account = Account::paper();
    account.positions = data(STANDING, &["9/13:02 0.25 95060 0.1 - -"]);
    let mut panel = panel(Tab::Balances, &account, &LIVE);
    let mut assets = |column, descends| {
        let mut table = panel.table();
        table.sort(Sorted { column, descends });
        let assets = table.lines.iter().map(|line| line.cells[0].text.clone());
        panel.table = None;
        assets.collect::<Vec<_>>().join(" ")
    };
    assert_eq!(assets(0, false), "BTC USD");
    assert_eq!(assets(0, true), "USD BTC");
    assert_eq!(assets(1, false), "BTC USD", "it has no cash");
    assert_eq!(assets(1, true), "BTC USD");
    assert_eq!(assets(99, true), "USD BTC", "no such column");
}

#[test]
fn a_rows_key_stays_with_what_it_is_about() {
    let keys = |account: &Account, tab| {
        let mut panel = panel(tab, account, &LIVE);
        view(&mut panel, &VIEW);
        let lines = panel.table.unwrap().lines;
        lines.iter().map(|line| line.key).collect::<Vec<_>>()
    };
    let mut account = Account::paper();
    let before = keys(&account, Tab::Orders);
    account.orders = data(
        ORDERS,
        &[
            "9/13:01 2 1 0 1 - - -",
            "9/13:02 1 1 0 1 - - -",
            "9/13:02 2 1 0 1 - - -",
        ],
    );
    let after = keys(&account, Tab::Orders);
    assert_eq!(after[1..], before[..]);
    assert!(!before.contains(&after[0]));
    account.orders = data("time id remaining strategy", &["9/13:02 1 1 yes"]);
    assert!(
        !before.contains(&keys(&account, Tab::Orders)[0]),
        "a strategy's"
    );
    account.orders = data(ORDERS, &["9/13:02 0 1 0 1 - - -", "9/13:02 - 1 0 1 - - -"]);
    let unnamed = keys(&account, Tab::Orders);
    assert_ne!(unnamed[0], unnamed[1], "one without an id");
    account.orders = data(ORDERS, &["9/13:02 - 1 0 1 - - -", "9/13:02 - 1 0 1 - - -"]);
    let unnamed = keys(&account, Tab::Orders);
    assert_ne!(unnamed[0], unnamed[1], "nor the other");
    let unknown = "unknown|1765285320000000000|0|0.05|95800";
    let rows = rows_of(Tab::Orders, &account, &[LIVE[0], unknown]);
    assert_eq!(rows.len(), 3, "it could be any");
    let unknown = |id| format!("unknown|1765285320000000000|{id}|0.05|95800");
    let mut panel = panel(Tab::Orders, &account, &[LIVE[0], &unknown(1), &unknown(2)]);
    view(&mut panel, &VIEW);
    let lines = panel.table.unwrap().lines;
    assert_ne!(lines[0].key, lines[1].key);
    let before = keys(&account, Tab::History);
    account.fills = data(
        FILLS,
        &[
            "9/14:00 9/12:58 1 1 2 3 1 - - - -",
            "9/14:00 9/12:58 1 2 0 3 1 - - - -",
        ],
    );
    let after = keys(&account, Tab::History);
    assert_eq!(after[2..], before[..]);
    let mut all = after.clone();
    all.sort_unstable_by_key(|key| key.0);
    all.dedup();
    assert_eq!(all.len(), after.len(), "each has its own");
}

#[test]
fn the_books_say_what_changed() {
    let account = Account::paper();
    let sets = [
        &account.positions,
        &account.orders,
        &account.fills,
        &account.hand_fills,
        &account.terms,
        &account.bars,
    ];
    let reset = |dataset: &Dataset| [Change::Reset(dataset.clone())];
    let changes = sets.map(reset);
    let mut books = books::Books::default();
    let mut read = |changed: usize, starting_over| {
        let inputs = sets.iter().zip(&changes).enumerate();
        let inputs: Vec<_> = inputs
            .map(|(index, (dataset, changes))| achart_sdk::core::Input {
                dataset,
                changes: if index == changed { changes } else { &[] },
            })
            .collect();
        (books.read(&inputs, starting_over), books.news.len())
    };
    // The first bars say how the market writes its prices.
    let seen = [5, 5, 0, 1, 2, 3, 4, 6].map(|input| read(input, false).0);
    let (history, standing) = (Changed::History, Changed::Standing);
    assert_eq!(
        seen,
        [
            history,
            standing,
            standing,
            standing,
            history,
            history,
            standing,
            Changed::Nothing
        ]
    );
    assert_eq!(read(6, true), (history, 4));
    let mut books = books::Books::default();
    assert_eq!(books.read(&[], true), Changed::Nothing);
    let names = Positions::new().inputs().into_iter().map(|schema| {
        let names = schema.columns.iter().map(|column| column.name.clone());
        names.collect::<Vec<_>>().join(" ")
    });
    assert_eq!(
        names.collect::<Vec<_>>(),
        [
            "time position",
            "time id remaining",
            "time order id quantity remaining",
            "time order id quantity remaining",
            "time taker_fee",
            "time close",
        ]
    );
}

#[test]
fn either_input_of_news_is_read_when_it_alone_changed() {
    let mut account = Account::paper();
    let mut panel = panel(Tab::History, &account, &LIVE);
    let row = |time: &str| format!("{time} 9 3 1 0 1 1 - - - -");
    let count = |panel: &mut Positions| {
        view(panel, &VIEW);
        panel.table.as_ref().unwrap().lines.len()
    };
    account.fills = data(FILLS, &[&row("9/14:00")]);
    account.give_only(2, &mut panel);
    assert_eq!(count(&mut panel), 5);
    account.hand_fills = data(FILLS, &[&row("9/15:00")]);
    account.give_only(3, &mut panel);
    assert_eq!(count(&mut panel), 2);
}

#[test]
fn an_order_closes_if_it_says_so_or_is_on_the_other_side() {
    let mut account = Account::paper();
    account.positions = data(STANDING, &["9/13:02 0 - 0 1 1"]);
    account.orders = data(
        ORDERS,
        &[
            "9/13:02 1 -0.1 0 - 94400 yes -",
            "9/13:03 2 -0.1 0 97000 - - -",
            "9/13:04 3 0.1 0 95000 - - -",
        ],
    );
    let rows = rows_of(Tab::Orders, &account, &LIVE);
    let gains: Vec<_> = rows
        .iter()
        .map(|row| row.rsplit(" | ").next().unwrap())
        .collect();
    assert_eq!(gains, ["\u{2013}", "", ""], "nothing is held to close");
}

#[test]
fn coins_that_cost_nothing_have_no_percent() {
    let mut account = Account::paper();
    account.positions = data(STANDING, &["9/13:02 0.25 0 0.1 1 1"]);
    let rows = rows_of(Tab::Positions, &account, &LIVE);
    assert!(rows[0].contains("| +$24,157.97 | \u{2013} |"), "{rows:?}");
}

#[test]
fn numbers_and_times_sort_by_what_they_are() {
    let mut account = Account::paper();
    account.orders = data(
        ORDERS,
        &[
            "9/13:02 1 -0.1 0 100000 - - -",
            "9/13:03 2 0.1 0 9000 - - -",
            "9/13:04 3 -0.1 0 98000 - - -",
        ],
    );
    account.hand_fills = data(
        FILLS,
        &[
            "9/15:00 9 1 1 0 1 1 - - - -",
            "10/09:00 9 2 1 0 1 1 - - - -",
        ],
    );
    let sorted = |tab, column, descends| {
        let mut table = panel(tab, &account, &LIVE).table();
        table.sort(Sorted { column, descends });
        let cells = table
            .lines
            .iter()
            .map(|line| line.cells[column].text.clone());
        cells.collect::<Vec<_>>().join(" ")
    };
    assert_eq!(sorted(Tab::Orders, 5, false), "9,000.0 98,000.0 100,000.0");
    assert_eq!(sorted(Tab::History, 0, false), "9 Dec 15:00 10 Dec 09:00");
    // An order that closes nothing has no profit or loss, and stays last.
    assert_eq!(sorted(Tab::Orders, 8, true), "+$415.98 +$216.78 ");
    assert_eq!(sorted(Tab::Orders, 8, false), "+$216.78 +$415.98 ");
}

#[test]
fn what_says_nothing_sorts_last_either_way() {
    let mut account = Account::paper();
    account.hand_fills = data(
        FILLS,
        &[
            "8/09:00 8 1 0 0 - - - - late -",
            "8/09:00 8 2 1 0 1 1 - - - -",
            "8/09:00 8 3 -1 0 -1 1 - - - -",
        ],
    );
    let unknown = "unknown|1765285320000000000|9|0.05|95800";
    let sorted = |tab, column, descends| {
        let mut table = panel(tab, &account, &[LIVE[0], unknown]).table();
        table.sort(Sorted { column, descends });
        let cells = table
            .lines
            .iter()
            .map(|line| line.cells[column].text.clone());
        cells.collect::<Vec<_>>().join(",")
    };
    assert_eq!(sorted(Tab::History, 2, false), "Buy,Sell,\u{2013}");
    assert_eq!(sorted(Tab::History, 2, true), "Sell,Buy,\u{2013}");
    assert_eq!(sorted(Tab::Orders, 9, false), "Unknown,,");
    assert_eq!(sorted(Tab::Orders, 9, true), "Unknown,,");
}

#[test]
fn the_apps_data_is_read_line_by_line_and_a_damaged_one_is_refused() {
    let read = |data: &AppData| markets::read(data);
    assert_eq!(read(&market(&[])), Ok(Some(Broker::Missing)));
    let Ok(Some(Broker::Ready(plain))) = read(&market(&["news|1", "symbol|A/B|A|B|more"])) else {
        panic!("a broker");
    };
    let names = [plain.symbol, plain.base, plain.quote];
    assert_eq!(
        (names, plain.is_connected),
        (["A/B", "A", "B"].map(str::to_owned), false)
    );
    let damaged = AppData {
        name: MARKET.into(),
        data: vec![0xff],
    };
    assert!(read(&damaged).is_err());
    let back = market(&[LIVE[0], "offset|0|0", "offset|20|0", "offset|10|0"]);
    assert!(read(&back).is_err(), "times that go back");
}

/// `dataset` with `precision` on its column `name`.
fn precise(dataset: &Dataset, name: &str, precision: Precision) -> Dataset {
    let columns = dataset.columns().iter().cloned().map(|column| {
        if column.name == name {
            column.with_meta(ColumnMeta {
                precision,
                ..ColumnMeta::default()
            })
        } else {
            column
        }
    });
    Dataset::new(columns.collect(), Some("time")).unwrap()
}

/// The size, the average and the last price of the position in `account`.
fn numbers(account: &Account) -> [String; 3] {
    let row = rows_of(Tab::Positions, account, &LIVE)[0].clone();
    let mut cells = row.split(" | ").skip(1).map(str::to_owned);
    [(); 3].map(|()| cells.next().unwrap())
}

#[test]
fn decimals_are_those_of_the_brokers_steps_and_never_the_legends() {
    let mut account = Account::paper();
    let steps = |size: &str, price: &str| data(TERMS, &[&format!("1 0.004 {size} {price}")]);
    // What a legend would show of a volume hides most of a size, and here all of it.
    for legend in [0, 1, 4, 8] {
        account.bars = precise(&account.bars, "volume", Precision::Decimals(legend));
        account.terms = steps("0.0001", "0.1");
        assert_eq!(numbers(&account), ["0.2500", "95,060.0", "96,631.9"]);
        account.terms = steps("0.00000001", "0.01");
        assert_eq!(numbers(&account), ["0.2500", "95,060.00", "96,631.90"]);
        account.terms = data("time taker_fee", &["1 0.004"]);
        assert_eq!(numbers(&account), ["0.2500", "95,060.0", "96,631.9"]);
    }
    account.terms = steps("5", "10");
    let whole = ["0.25", "95,060", "96,631.9"];
    assert_eq!(
        numbers(&account),
        whole,
        "a price off its step isn't rounded"
    );
    account.terms = steps("0", "-1");
    assert_eq!(numbers(&account)[0], "0.2500", "no steps");

    // Without steps the broker's own columns say it, the position's before the others'.
    account.fills = precise(&account.fills, "quantity", Precision::Decimals(6));
    account.fills = precise(&account.fills, "price", Precision::Decimals(3));
    assert_eq!(numbers(&account), ["0.2500", "95,060.000", "96,631.900"]);
    account.orders = precise(&account.orders, "remaining", Precision::Decimals(5));
    account.orders = precise(&account.orders, "stop", Precision::Step(0.25));
    assert_eq!(numbers(&account), ["0.2500", "95,060.00", "96,631.90"]);
    account.positions = precise(&account.positions, "position", Precision::Decimals(3));
    account.positions = precise(&account.positions, "average", Precision::Decimals(1));
    assert_eq!(numbers(&account), ["0.250", "95,060.0", "96,631.9"]);
}

#[test]
fn a_number_is_shown_as_it_is() {
    let mut account = Account::paper();
    let mut shown = |position: &str, average: &str, terms: &str| {
        let row = format!("9/13:02 {position} {average} 0 1 1");
        account.positions = data(STANDING, &[&row]);
        account.terms = data(TERMS, &[terms]);
        numbers(&account)[..2].join(" ")
    };
    let steps = "1 0.004 0.0001 0.1";
    assert_eq!(
        shown("0.25004321", "95060.03333333", steps),
        "0.25004321 95,060.0"
    );
    let none = "1 0.004 - -";
    assert_eq!(shown("0.30000000000000004", "2", none), "0.3000 2.0");
    assert_eq!(shown("1200", "0.00001234", none), "1,200.0000 0.00001234");
    assert_eq!(
        shown("0.000000000012", "1", steps),
        "0.00000000001 1.0",
        "never 0"
    );
    assert_eq!(shown("-0.00004", "1", steps), "\u{2212}0.00004 1.0");
}

/// `tab` with sizes of a market whose step is `step`: the cells of `columns` in each row.
fn sizes(tab: Tab, account: &Account, step: &str, columns: &[usize]) -> Vec<String> {
    let mut account = account.clone();
    account.terms = data(TERMS, &[&format!("1 0.004 {step} 0.1")]);
    let mut panel = panel(tab, &account, &LIVE);
    view(&mut panel, &VIEW);
    let lines = panel.table.unwrap().lines;
    let rows = lines.iter().map(|line| {
        let cells = columns.iter().map(|&column| &line.cells[column]);
        let texts = cells.map(|cell| format!("{}{}", cell.text, cell.follows()));
        texts.collect::<Vec<_>>().join(" ")
    });
    rows.collect()
}

#[test]
fn all_sizes_of_a_tab_have_the_decimals_that_the_longest_needs() {
    let mut account = Account::paper();
    let mut orders = |filled: &str, step: &str| {
        let second = format!("9/13:03 2 0.05 {filled} 95800 - - -");
        account.orders = data(ORDERS, &["9/13:02 1 -0.15 0 - 94400 - -", &second]);
        sizes(Tab::Orders, &account, step, &[3, 4])
    };
    let small = "0.00000001";
    assert_eq!(orders("0.02", small), ["0.1500 0.0000", "0.0700 0.0200"]);
    assert_eq!(orders("0.0123", small), ["0.1500 0.0000", "0.0623 0.0123"]);
    let five = ["0.15000 0.00000", "0.06234 0.01234"];
    assert_eq!(orders("0.01234", small), five);
    let eight = ["0.15000000 0.00000000", "0.06234567 0.01234567"];
    assert_eq!(orders("0.01234567", small), eight);
    assert_eq!(
        orders("0.02", "0.01"),
        ["0.15 0.00", "0.07 0.02"],
        "the step's"
    );
    assert_eq!(orders("0.02", "-"), ["0.1500 0.0000", "0.0700 0.0200"]);

    account.orders = data(ORDERS, &["9/13:02 1 -15 5 - 94400 - -"]);
    assert_eq!(sizes(Tab::Orders, &account, "1", &[3, 4]), ["20 5"]);
}

#[test]
fn a_size_far_down_the_history_counts_for_the_decimals_too() {
    let rows = (10..50).map(|minute| format!("8/10:{minute} 8 {minute} 0.1 0 0.1 1 - - - -"));
    let mut rows: Vec<String> = rows.collect();
    let mut account = Account::paper();
    let mut first = |rows: &[String]| {
        let rows: Vec<&str> = rows.iter().map(String::as_str).collect();
        account.hand_fills = data(FILLS, &rows);
        sizes(Tab::History, &account, "0.00000001", &[4, 7])[0].clone()
    };
    assert_eq!(first(&rows), "0.1000 Filled");
    rows.insert(0, "8/09:00 8 1 0.123456 0 0.123456 1 - - - -".to_owned());
    assert_eq!(first(&rows), "0.100000 Filled");
    // What was asked for is a size of the tab as well.
    rows[0] = "8/09:00 8 1 0.1 0.0000001 0.1000001 1 - - - -".to_owned();
    assert_eq!(first(&rows), "0.1000000 Filled");
    rows[0] = "8/09:00 8 1 0.1 0 0.1000001 1 - - - -".to_owned();
    assert_eq!(first(&rows), "0.1000 Filled", "it isn't on show");
}

#[test]
fn each_balance_has_its_own_decimals() {
    let mut account = Account::paper();
    account.positions = data(STANDING, &["9/13:02 0.25 95060 0.123456 36342.18 31540.21"]);
    let columns = [1, 2, 3];
    assert_eq!(
        sizes(Tab::Balances, &account, "0.00000001", &columns),
        ["36,342.18 4,801.97 31,540.21", "0.250000 0.126544 0.123456"]
    );
    account.positions = data(STANDING, &["9/13:02 25 95060 5 36342.18 31540.21"]);
    let whole = sizes(Tab::Balances, &account, "1", &columns);
    assert_eq!(whole[1], "25 20 5");
    let position = sizes(Tab::Positions, &account, "1", &columns[..1]);
    assert_eq!(position, ["25"]);
}

#[test]
fn a_cut_while_an_order_rests_shows_on_what_became_of_it() {
    let mut account = Account::paper();
    let resting = "8/09:00 8 1 0 0.042 0.05 - 95000 - cut-to-cash -";
    let mut results = |rows: &[&str]| {
        let rows: Vec<&str> = [resting].iter().chain(rows).copied().collect();
        account.hand_fills = data(FILLS, &rows);
        let rows = rows_of(Tab::History, &account, &LIVE);
        let results = rows.iter().map(|row| {
            let cells: Vec<&str> = row.split(" | ").collect();
            format!("{} {}", cells[4], cells[7..].concat())
        });
        results.collect::<Vec<_>>()
    };
    let part = "8/10:00 8 1 0.02 0.022 0.05 95000 95000 - - -";
    let rest = "8/11:00 8 1 0.022 0 0.05 95000 95000 - - -";
    let cancelled = "8/12:00 8 1 0 0 0.05 - 95000 - cancelled -";
    assert_eq!(
        results(&[part, rest]),
        [
            "0.0220 Filled · Cut to cash, of 0.0500",
            "0.0200 Partly filled · Cut to cash, of 0.0500",
        ]
    );
    let ended = results(&[cancelled]);
    assert_eq!(ended, ["0.0420 Cancelled · Cut to cash, of 0.0500"]);
    // A row without the size that was asked for has it from the earlier one.
    let bare = "8/11:00 8 1 0.042 0 - 95000 95000 - - -";
    assert_eq!(results(&[bare]), ["0.0420 Filled · Cut to cash, of 0.0500"]);
    let other = "8/11:00 8 2 0.042 0 0.042 95000 95000 - - -";
    assert_eq!(results(&[other]), ["0.0420 Filled"], "another order");
}

/// The size and the result of each row of the history when `rows` are the news, the newest first.
fn history(rows: &[&str]) -> Vec<String> {
    let mut account = Account::paper();
    account.hand_fills = data(FILLS, rows);
    let rows = rows_of(Tab::History, &account, &LIVE);
    let results = rows.iter().map(|row| {
        let cells: Vec<&str> = row.split(" | ").collect();
        format!("{} {}", cells[4], cells[7..].concat())
    });
    results.collect()
}

#[test]
fn a_new_order_whose_time_was_over_expired_and_wasnt_refused() {
    let expired = history(&["8/09:00 8 1 0 0 0.05 - 95000 - expired -"]);
    assert_eq!(expired, ["0.0500 Expired"], "with the size it was to have");
    let rested = history(&[
        "8/09:00 8 1 0 0.02 0.05 - 95000 - - -",
        "8/10:00 8 1 0 0 0.05 - 95000 - expired -",
    ]);
    assert_eq!(rested, ["0.0200 Expired"], "with what was left");
}

#[test]
fn a_size_that_shrank_without_a_reason_wasnt_cut() {
    // A replacement for 3, of which the old order had filled 2 by then.
    let replaced = history(&[
        "8/09:00 8 1 0 1 3 - 95000 - - -",
        "8/09:10 8 1 0.4 0.6 3 95000 95000 - - -",
        "8/09:20 8 1 0.6 0 3 95000 95000 - - -",
    ]);
    let seen = ["0.6000 Filled", "0.4000 Partly filled · of 3.0000"];
    assert_eq!(replaced, seen);
    let cancelled = history(&[
        "8/09:00 8 1 0 1 3 - 95000 - - -",
        "8/09:10 8 1 0 0 3 - 95000 - cancelled -",
    ]);
    assert_eq!(cancelled, ["1.0000 Cancelled"]);
}

#[test]
fn an_exits_size_is_the_newest_since_it_grows_with_its_order() {
    let stop = history(&[
        "8/09:00 8 1 0 -0.1 -0.1 - - 94000 cut-to-free -",
        "8/09:10 8 1 0 -0.3 -0.3 - - 94000 - -",
        "8/09:20 8 1 -0.2 -0.1 - 94000 - 94000 - -",
        "8/09:30 8 1 0 -0.4 -0.6 - - 94000 - -",
        "8/09:40 8 1 -0.3 -0.1 -0.6 94000 - 94000 - -",
    ]);
    assert_eq!(
        stop,
        [
            "0.3000 Partly filled · Cut to holdings, of 0.6000",
            "0.2000 Partly filled · Cut to holdings, of 0.3000",
        ]
    );
}

/// The type of the first order, and the position's stop and target.
fn exits_of(position: &str, columns: &str, orders: &[&str], lines: &[&str]) -> String {
    let mut account = Account::paper();
    account.positions = data(STANDING, &[&format!("9/13:02 {position} 95060 0 1 1")]);
    account.orders = data(columns, orders);
    let order = rows_of(Tab::Orders, &account, lines)[0].clone();
    let position = rows_of(Tab::Positions, &account, lines)[0].clone();
    let kind = order.split(" | ").nth(2).unwrap();
    let exits: Vec<&str> = position.rsplit(" | ").take(2).collect();
    format!("{kind} {} {}", exits[1], exits[0]).replace('\u{2013}', "-")
}

#[test]
fn an_order_that_cant_be_read_leaves_the_exits_open() {
    let exits = |row: &str| exits_of("0.25", ORDERS, &[row], &LIVE);
    assert_eq!(exits("9/13:02 1 -0.25 0 - NaN yes -"), "- - -", "its stop");
    assert_eq!(exits("9/13:02 1 -0.25 0 NaN - yes -"), "- - -", "its limit");
    assert_eq!(exits("9/13:02 1 -0.25 0 - inf yes -"), "- - -");
    // Without its size nobody knows whether it closes, unless it says so.
    assert_eq!(exits("9/13:02 1 NaN 0 - 94400 - -"), "Stop - None");
    assert_eq!(exits("9/13:02 1 - 0 - 94400 no -"), "Stop - None");
    assert_eq!(exits("9/13:02 1 - 0 97000 - - -"), "Limit None -");
    assert_eq!(exits("9/13:02 1 - 0 - 94400 yes -"), "Stop 94,400.0 None");
    assert_eq!(
        exits("9/13:02 1 0.25 0 - NaN - -"),
        "- None None",
        "it buys"
    );
    assert_eq!(exits("9/13:02 1 -0.25 0 - - yes -"), "Market None None");

    let mut account = Account::paper();
    account.orders = data(ORDERS, &["9/13:02 1 - 0 - 94400 - -"]);
    let rows = rows_of(Tab::Orders, &account, &LIVE);
    assert!(
        rows[0].ends_with("| \u{2013}"),
        "no profit or loss: {rows:?}"
    );
}

#[test]
fn one_column_of_the_two_prices_doesnt_tell_an_orders_type() {
    for (column, price) in [
        ("limit", "-"),
        ("limit", "97000"),
        ("stop", "-"),
        ("stop", "94400"),
    ] {
        let columns = format!("time id remaining {column}");
        let row = format!("9/13:02 1 -0.25 {price}");
        let seen = exits_of("0.25", &columns, &[&row], &LIVE);
        assert_eq!(seen, "- - -", "{column} {price}");
    }
}

#[test]
fn a_stop_beside_an_unknown_one_isnt_certain() {
    let stop = "9/13:02 1 -0.25 0 - 94400 - -";
    let with = |line: &str| exits_of("0.25", ORDERS, &[stop], &[LIVE[0], line]);
    let other_stop = with("unknown|1765285320000000000|2|-0.25||94000");
    assert_eq!(other_stop, "Stop - None");
    let buy = with("unknown|1765285320000000000|2|0.1|94000");
    assert_eq!(buy, "Limit 94,400.0 None");
}

#[test]
fn two_fills_that_look_the_same_are_two() {
    let mut account = Account::paper();
    let fill = |price: &str| format!("9/13:02 9 0.1 {price}");
    let mut keys = |prices: &[&str]| {
        let rows: Vec<String> = prices.iter().map(|price| fill(price)).collect();
        let rows: Vec<&str> = rows.iter().map(String::as_str).collect();
        account.hand_fills = data("time order quantity price", &rows);
        let shown = rows_of(Tab::History, &account, &LIVE);
        let mut panel = panel(Tab::History, &account, &LIVE);
        view(&mut panel, &VIEW);
        let lines = panel.table.unwrap().lines;
        let prices = shown
            .iter()
            .map(|row| row.split(" | ").nth(5).unwrap().to_owned());
        let keys: Vec<Key> = lines.iter().map(|line| line.key).collect();
        (prices.collect::<Vec<_>>(), keys)
    };
    let (prices, two) = keys(&["90000", "91000"]);
    assert_eq!(prices, ["91,000.0", "90,000.0"]);
    assert_ne!(two[0], two[1]);
    let (_, same) = keys(&["90000", "91000", "90000", "90000"]);
    let mut different = same.clone();
    different.sort_unstable_by_key(|key| key.0);
    different.dedup();
    assert_eq!(different.len(), 4, "also with one price");
    assert_eq!(same[2..], two[..], "and those that were there keep theirs");
}

#[test]
fn an_unknown_change_of_a_strategys_order_is_that_order() {
    let mut account = Account::paper();
    let orders = |columns: &str, rows: &[&str], account: &mut Account, line: &str| {
        account.orders = data(columns, rows);
        let rows = rows_of(Tab::Orders, account, &[LIVE[0], line]);
        let cells = rows.iter().map(|row| {
            let cells: Vec<&str> = row.split(" | ").collect();
            format!("{} {}", cells[5], cells[9])
        });
        cells.collect::<Vec<_>>()
    };
    let columns = "time id remaining limit stop strategy";
    let both = ["9/13:02 1 -0.15 - 94400 yes", "9/13:02 1 0.05 95800 - no"];
    let line = "unknown|1765285320000000000|1|-0.15||94400";
    let strategys = orders(columns, &both, &mut account, &format!("{line}|strategy"));
    assert_eq!(strategys, ["94,400.0 Unknown", "95,800.0 "]);
    let by_hand = orders(columns, &both, &mut account, line);
    assert_eq!(by_hand, ["95,800.0 Unknown", "94,400.0 "]);
    // A broker that doesn't say which is which still has two orders.
    let columns = "time id remaining limit stop";
    let rows = ["9/13:02 1 -0.15 - 94400", "9/13:02 1 0.05 95800 -"];
    let either = orders(columns, &rows, &mut account, line);
    assert_eq!(either, ["94,400.0 Unknown", "95,800.0 "]);
}

#[test]
fn an_order_the_broker_still_lists_is_one_order_though_its_outcome_is_unknown() {
    let account = Account::paper();
    // The same order as the first of the broker's, 9 December 13:02, at the price it was moved to.
    let lines = [
        LIVE[0],
        "unknown|1765285320000000000|1|-0.15||94300",
        "unknown|1765285320000000000|7|0.01|95000",
    ];
    assert_eq!(
        rows_of(Tab::Orders, &account, &lines),
        [
            "BTC/USD | Sell | Stop | 0.1500 | 0.0000 | 94,400.0 | \u{2212}2.31% | $14,160.00 | \u{2212}$212.68 | Unknown",
            "BTC/USD | Buy | Limit | 0.0100 | ? | 95,000.0 | \u{2212}1.69% | $950.00 |  | Unknown",
            "BTC/USD | Buy | Limit | 0.0500 | 0.0000 | 95,800.0 | \u{2212}0.86% | $4,790.00 |  | ",
        ]
    );
    let mut panel = panel(Tab::Orders, &account, &lines);
    let tabs = super::shown(&mut panel, &VIEW)[0].clone();
    assert!(tabs.contains("Orders | 3 |"), "{tabs}");
    let row = rows_of(Tab::Positions, &account, &lines)[0].clone();
    assert!(row.ends_with("| \u{2013} | None"), "{row}");
}

#[test]
fn an_ended_order_shows_what_was_still_open_however_long_ago_that_was() {
    let mut rows = vec![
        "7/09:00 7 5000 0 0.3 0.3 - 95000 - - -".to_owned(),
        "7/09:01 7 5000 0.2 0.1 0.3 95000 95000 - - -".to_owned(),
    ];
    // Orders that rest and are never news.
    rows.extend((0..2_500).map(|id| {
        let (hour, minute) = (id / 120, id / 2 % 60);
        format!("8/{hour:02}:{minute:02} 7 {id} 0 0.01 0.01 - 95000 - - -")
    }));
    rows.push("9/13:00 7 5000 0 0 0.3 - 95000 - cancelled -".to_owned());
    rows.push("9/13:01 7 6000 0 0 0.3 - 95000 - cancelled -".to_owned());
    let mut account = Account::paper();
    account.hand_fills = data(FILLS, &rows.iter().map(String::as_str).collect::<Vec<_>>());
    let shown = rows_of(Tab::History, &account, &LIVE);
    assert_eq!(
        shown,
        [
            "9 Dec 13:01 | BTC/USD | Buy | Limit | \u{2013} | 95,000.0 | \u{2013} | Cancelled",
            "9 Dec 13:00 | BTC/USD | Buy | Limit | 0.1000 | 95,000.0 | $9,500.00 | Cancelled",
            "7 Dec 09:01 | BTC/USD | Buy | Limit | 0.2000 | 95,000.0 | $19,000.00 | Partly filled |  · of 0.3000",
        ]
    );
}

#[test]
fn rows_that_join_are_read_with_what_came_before() {
    let early = "8/09:00 8 1 0 0.3 0.3 - 95000 - - -";
    let part = "8/10:00 8 1 0.2 0.1 0.3 95000 95000 - - -";
    let end = "8/11:00 8 1 0 0 0.3 - 95000 - cancelled -";
    let mut account = Account::paper();
    account.hand_fills = data(FILLS, &[early, part]);
    let mut panel = panel(Tab::History, &account, &LIVE);
    account.hand_fills = data(FILLS, &[early, part, end]);
    account.join(3, data(FILLS, &[end]), &mut panel);
    let sizes = |panel: &mut Positions| {
        let rows = super::shown(panel, &VIEW).split_off(2);
        let sizes = rows
            .iter()
            .map(|row| row.split(" | ").nth(4).unwrap().to_owned());
        sizes.collect::<Vec<_>>()
    };
    assert_eq!(sizes(&mut panel), ["0.1000", "0.2000"]);
    // A correction isn't a row that joins, so all is read again.
    account.hand_fills = data(FILLS, &[early, end]);
    account.give_only(3, &mut panel);
    assert_eq!(sizes(&mut panel), ["0.3000"]);
}

#[test]
fn what_cant_be_read_is_a_dash_and_never_nothing() {
    let mut account = Account::paper();
    let positions = [
        data(STANDING, &[]),
        data(STANDING, &["9/13:02 - 95060 - 7 7"]),
    ];
    for position in positions {
        account.positions = position;
        let dashes = ["\u{2013}"; 2].join(" | ");
        let row = rows_of(Tab::Positions, &account, &LIVE)[0].clone();
        assert!(
            row.starts_with("BTC/USD | \u{2013} |") && row.ends_with(&dashes),
            "{row}"
        );
        let rows = rows_of(Tab::Balances, &account, &LIVE).join("\n");
        assert!(
            rows.starts_with("USD | ") && rows.contains("\nBTC | \u{2013} |"),
            "{rows}"
        );
    }
    account.orders = data(
        ORDERS,
        &["9/13:02 - - 0 95800 - - -", "9/13:02 - 0.1 0 95700 - - -"],
    );
    let rows = rows_of(Tab::Orders, &account, &LIVE);
    assert!(rows[0].starts_with("BTC/USD | \u{2013} | Limit | \u{2013} | 0.0000 | 95,800.0"));
    assert!(
        rows[1].contains("| 0.1000 |") && rows[1].contains("| 95,700.0 |"),
        "{rows:?}"
    );
    account.hand_fills = data(FILLS, &["9/13:02 9 1 - 0 0.1 95000 95000 - - -"]);
    let rows = rows_of(Tab::History, &account, &LIVE);
    let row = "9 Dec 13:02 | BTC/USD | Buy | Limit | \u{2013} | 95,000.0 | \u{2013} | \u{2013}";
    assert_eq!(rows, [row]);

    account.orders = data("time id", &[]);
    account.fills = data("time order id", &[]);
    account.hand_fills = data("time order id", &[]);
    for tab in [Tab::Orders, Tab::History] {
        let mut panel = panel(tab, &account, &LIVE);
        assert_eq!(super::shown(&mut panel, &VIEW)[1], "\u{2013}", "{tab:?}");
    }
}
