//! What the fields take and say, on the design's paper account.

use achart_plugin_account_view::books::Books;
use achart_plugin_account_view::numbers::money;

use super::made::{Account, FILLS, LIVE, ORDERS, data, time};
use super::{TERMS, holding, paper, read, ready, sums, sums as sums_of, wrong};
use achart_plugin_account_view::typed::Typed;

use crate::steps::MOST;
use crate::{
    Draft, Exits, Field, Kind, On, Problem, Resting, Side, Step, Sums, Texts, Unit, average_range,
    is_nothing, price_move, size_move, starting_exit, starting_price,
};

fn draft(side: Side, kind: Kind, price: &str, amount: &str) -> Draft {
    Draft {
        side,
        kind,
        texts: Texts {
            price: price.into(),
            amount: amount.into(),
            ..Texts::default()
        },
        ..Draft::default()
    }
}

/// The same as [`buy`], where a test has a side of that name.
fn buy_at(price: &str, amount: &str) -> Draft {
    buy(price, amount)
}

fn buy(price: &str, amount: &str) -> Draft {
    draft(Side::Buy, Kind::Limit, price, amount)
}

fn sell(price: &str, amount: &str) -> Draft {
    draft(Side::Sell, Kind::Limit, price, amount)
}

fn dollars(value: Option<f64>) -> String {
    value.map_or_else(|| "-".to_owned(), |value| money(value, "USD"))
}

fn near(value: Option<f64>, expected: f64) -> bool {
    value.is_some_and(|value| (value - expected).abs() < 1e-6)
}

#[test]
fn a_buy_with_a_stop_comes_to_what_the_design_shows() {
    let mut draft = buy("95,400.0", "0.0500");
    draft.exits.stop = true;
    draft.texts.stop = "94,700.0".into();
    let sums = sums(&draft, &read(&paper()));
    assert_eq!(sums.stops_at(), None);
    let seen = [sums.free, sums.value, sums.fee, sums.total].map(dollars);
    assert_eq!(seen, ["$31,540.21", "$4,770.00", "$11.93", "$4,781.93"]);
    assert!(near(sums.distance, (95_400.0 / 96_631.9 - 1.0) * 100.0));
    // The cash has to pay the higher fee, whatever it is in the end.
    assert_eq!(dollars(sums.worst), "$4,789.08");
    assert!(near(sums.share, 4_789.08 / 31_540.21 * 100.0));
    let stop = sums.stop.unwrap();
    assert!(near(stop.gain, -65.865), "{stop:?}");
    assert!(near(stop.distance, (94_700.0 / 95_400.0 - 1.0) * 100.0));
    assert_eq!(
        (stop.price, sums.target, sums.result),
        (Some(94_700.0), None, None)
    );
}

#[test]
fn a_target_rests_and_a_market_that_takes_both_exits_shows_both() {
    let mut draft = buy("95400", "0.05");
    draft.exits = Exits {
        stop: true,
        target: true,
    };
    draft.texts.stop = "94700".into();
    draft.texts.target = "97000".into();
    let mut account = paper();
    account.terms = data(TERMS, &["1 0.004 0.0025 - 0.0001 - 0.00000001 0.1 2"]);
    let sums = sums(&draft, &read(&account));
    assert_eq!(sums.stops_at(), None);
    let gain = 97_000.0 * 0.05 * (1.0 - 0.0025) - 95_400.0 * 0.05 * 1.0025;
    assert!(near(sums.target.unwrap().gain, gain), "{sums:?}");
    assert!(sums.stop.is_some());
}

#[test]
fn a_sale_says_what_it_brings_against_what_the_coins_cost() {
    let sums = sums(&sell("97,000.0", "0.0500"), &read(&paper()));
    let seen = [sums.value, sums.fee, sums.total].map(dollars);
    assert_eq!(seen, ["$4,850.00", "$12.13", "$4,837.88"]);
    assert_eq!((sums.free, sums.worst), (Some(0.1), None));
    assert!(near(sums.share, 50.0));
    // After the fee of the sale, and of the buy at the higher one.
    let cost = 0.05 * 95_060.0 * 1.004;
    assert!(near(sums.result, 4_850.0 * 0.9975 - cost));
    assert_eq!(sums.cuts, Some(Vec::new()), "it takes what is free");

    let unread = holding("0.25 - 0.1 1 1");
    let sums = sums_of(&sell("97000", "0.05"), &read(&unread));
    assert_eq!(sums.result, None, "nobody knows what they cost");
    assert_eq!(dollars(sums.total), "$4,837.88");
}

#[test]
fn an_order_that_takes_a_price_pays_the_higher_fee() {
    let books = read(&paper());
    let fee = |draft: &Draft| {
        let sums = sums(draft, &books);
        sums.fee.unwrap() / sums.value.unwrap()
    };
    let of = |side, kind, price| fee(&draft(side, kind, price, "0.01"));
    let is = |share: f64, expected: f64| (share - expected).abs() < 1e-9;
    assert!(is(of(Side::Buy, Kind::Limit, "96631.8"), 0.0025));
    assert!(
        is(of(Side::Buy, Kind::Limit, "96631.9"), 0.004),
        "it fills now"
    );
    assert!(is(of(Side::Sell, Kind::Limit, "96632.0"), 0.0025));
    assert!(is(of(Side::Sell, Kind::Limit, "96631.9"), 0.004));
    assert!(is(of(Side::Buy, Kind::Market, ""), 0.004));
    assert!(is(of(Side::Buy, Kind::Stop, "97000"), 0.004));
    let mut account = paper();
    account.terms = data(TERMS, &["1 0.004 - - - - - - -"]);
    let books = read(&account);
    let sums = sums_of(&buy("95400", "0.05"), &books);
    assert!(near(sums.fee, 4_770.0 * 0.004), "it has only one");
    account.terms = data(TERMS, &["1 - - - - - - - -"]);
    let sums = sums_of(&buy("95400", "0.05"), &read(&account));
    assert_eq!((sums.fee, sums.total, sums.worst), (None, None, None));
    assert_eq!(sums.stops_at(), None);
}

#[test]
fn a_size_can_be_typed_in_coins_in_money_or_in_percent() {
    let books = read(&paper());
    let size = |side, unit, amount: &str| {
        let draft = Draft {
            unit,
            ..draft(side, Kind::Limit, "100000", amount)
        };
        sums(&draft, &books).size
    };
    assert_eq!(
        size(Side::Buy, Unit::Coins, "0.0123456789"),
        Some(0.012_345_67)
    );
    assert_eq!(
        size(Side::Buy, Unit::Money, "$1,234.567"),
        Some(0.012_345_67)
    );
    assert_eq!(size(Side::Sell, Unit::Percent, "50%"), Some(0.05));
    // The fee is inside the 100%.
    let all = size(Side::Buy, Unit::Percent, "100").unwrap();
    assert!((all * 100_000.0 * 1.004 - 31_540.21).abs() < 0.002, "{all}");
    let half = size(Side::Buy, Unit::Percent, "50").unwrap();
    assert!((half * 2.0 - all).abs() < 2e-8);

    let mut account = paper();
    account.terms = data(TERMS, &["1 - - - - - - - -"]);
    let draft = Draft {
        unit: Unit::Percent,
        ..buy("95400", "50")
    };
    let unknown = sums(&draft, &read(&account));
    assert_eq!(
        (unknown.size, wrong(&unknown, Field::Amount).as_str()),
        (None, "Not known")
    );
}

#[test]
fn all_of_the_cash_buys_what_counting_step_by_step_finds() {
    // The steps of the price and the size, the fee and the slippage, the price and the cash.
    let markets = [
        ("0.25", "5", "0", "0", 3.25, 1_000.0),
        ("0.25", "0.5", "0.01", "0.001", 7.75, 99.99),
        ("5", "1", "0.004", "0", 15.0, 1_234.5),
        ("0.5", "0.2", "0.1", "0.02", 0.5, 12.34),
        ("1", "1", "0", "0", 3.0, 9.0),
        ("0.01", "0.01", "0.0026", "0.0005", 0.03, 1.0),
    ];
    for (price_step, size_step, fee, slippage, price, cash) in markets {
        let mut account = holding(&format!("0 - 0 {cash} {cash}"));
        let terms = format!("1 {fee} - {slippage} - - {size_step} {price_step} 1");
        account.terms = data(TERMS, &[&terms]);
        account.bars = data("time close", &[&format!("1 {price}")]);
        let draft = Draft {
            unit: Unit::Percent,
            ..draft(Side::Buy, Kind::Market, "", "100")
        };
        let bought = sums(&draft, &read(&account));
        let number = |text: &str| text.parse::<f64>().unwrap();
        let (step, fee, slip) = (number(price_step), number(fee), number(slippage));
        let slipped = ((price * slip / step).ceil() + price / step) * step;
        // Money has the decimals of both steps together, and the fee rounds up to the last one.
        let after = |text: &str| text.split_once('.').map_or(0, |(_, after)| after.len());
        let last: f64 = format!("1e{}", after(price_step) + after(size_step))
            .parse()
            .unwrap();
        let cost = |size: f64| {
            let value = slipped * size;
            value + (value * fee * last - 1e-6).ceil() / last
        };
        let mut most = 0.0;
        while cost(most + number(size_step)) <= cash + 1e-9 {
            most += number(size_step);
        }
        let size = bought.size.unwrap();
        assert!((size - most).abs() < 1e-9, "{terms}: {size} and {most}");
        assert!(near(bought.worst, cost(most)), "{terms}: {bought:?}");
        assert!(
            size == 0.0 || bought.stops_at().is_none(),
            "{terms}: {bought:?}"
        );
    }
}

/// What `draft` says is wrong with its price and its size on `books`.
fn faults(draft: &Draft, books: &Books) -> [String; 2] {
    let sums = sums(draft, books);
    [Field::Price, Field::Amount].map(|field| wrong(&sums, field))
}

#[test]
fn the_price_says_what_is_wrong_with_it() {
    let books = read(&paper());
    let said =
        |side, kind, price: &str| faults(&draft(side, kind, price, "0.01"), &books)[0].clone();
    let (buy, sell) = (Side::Buy, Side::Sell);
    assert_eq!(said(buy, Kind::Limit, " "), "Enter price");
    assert_eq!(said(buy, Kind::Limit, "abc"), "Not a price");
    assert_eq!(said(buy, Kind::Limit, "0"), "Not a price");
    assert_eq!(
        said(buy, Kind::Limit, "0.01"),
        "Not a price",
        "under half a step"
    );
    assert_eq!(said(buy, Kind::Limit, "95400"), "");
    assert_eq!(said(buy, Kind::Limit, "96631.9"), "Fills now");
    assert_eq!(said(sell, Kind::Limit, "96632"), "");
    assert_eq!(said(sell, Kind::Limit, "96631.9"), "Fills now");
    assert_eq!(said(buy, Kind::Stop, "96631.8"), "Below market");
    assert_eq!(said(buy, Kind::Stop, "96631.9"), "Fills now");
    assert_eq!(said(buy, Kind::Stop, "96632"), "");
    assert_eq!(said(sell, Kind::Stop, "96632"), "Above market");
    assert_eq!(said(sell, Kind::Stop, "96631.9"), "Fills now");
    assert_eq!(said(sell, Kind::Stop, "96631.8"), "");
    assert_eq!(said(buy, Kind::Limit, "80000"), "\u{2212}17% from last");
    assert_eq!(said(sell, Kind::Limit, "110000"), "+14% from last");
    assert_eq!(said(buy, Kind::Limit, "86968.7"), "\u{2212}10% from last");
    assert_eq!(said(buy, Kind::Limit, "86968.8"), "", "just under a tenth");
    assert_eq!(said(buy, Kind::Market, "abc"), "", "it has none of its own");

    let mut account = paper();
    account.bars = data("time close", &[]);
    let books = read(&account);
    let market = faults(&draft(buy, Kind::Market, "", "0.01"), &books);
    assert_eq!(market, ["No price", ""]);
    let limit = sums(&buy_at("95400", "0.01"), &books);
    assert_eq!((limit.stops_at(), limit.distance), (None, None));
}

#[test]
fn the_size_says_what_is_wrong_with_it() {
    let books = read(&paper());
    let said = |draft: &Draft| faults(draft, &books)[1].clone();
    assert_eq!(said(&buy("95400", "")), "Enter size");
    assert_eq!(said(&buy("95400", "one")), "Not a number");
    assert_eq!(said(&buy("95400", "0")), "Minimum 0.0001 BTC");
    assert_eq!(said(&buy("95400", "0.00009999")), "Minimum 0.0001 BTC");
    assert_eq!(said(&buy("95400", "0.0001")), "");
    assert_eq!(said(&buy("95400", "0.33")), "Over free $31,540.21");
    assert_eq!(said(&buy("", "0.33")), "", "it depends on the price");
    assert_eq!(said(&sell("97000", "0.1")), "");
    assert_eq!(said(&sell("97000", "0.10000001")), "Over free 0.1000");
    let market = |amount| draft(Side::Sell, Kind::Market, "", amount);
    assert_eq!(said(&market("0.25")), "", "all that is held");
    assert_eq!(said(&market("0.25000001")), "Over 0.2500 max");
    for draft in [buy("95400", "101"), sell("97000", "101")] {
        let draft = Draft {
            unit: Unit::Percent,
            ..draft
        };
        assert_eq!(said(&draft), "Over 100%");
    }

    let faults = |draft: &Draft, account: &Account| faults(draft, &read(account))[1].clone();
    let claimed = {
        let mut account = paper();
        account.orders = data(ORDERS, &["9/13:02 1 -0.25 0 - 94400 yes -"]);
        account
    };
    assert_eq!(
        faults(&sell("97000", "0.1"), &claimed),
        "All held by orders"
    );
    assert_eq!(
        faults(&sell("97000", "0.1"), &holding("0 - 0 1 1")),
        "Nothing to sell"
    );
    let mut account = paper();
    account.terms = data(TERMS, &["1 0.004 0.0025 - - 5 0.01 0.1 1"]);
    assert_eq!(faults(&buy("400", "0.01"), &account), "Minimum $5.00");
    assert_eq!(faults(&buy("500", "0.01"), &account), "");
    assert_eq!(
        faults(&buy("500", "0.001"), &account),
        "Minimum 0.01 BTC",
        "a step"
    );
    account.terms = data(TERMS, &["1 - - - - - - - -"]);
    let over = faults(&buy("95400", "0.34"), &account);
    assert_eq!(over, "Over free $31,540.21", "by its value alone");
    assert_eq!(faults(&buy("95400", "0.33"), &account), "");
}

#[test]
fn a_buy_doesnt_go_while_nobody_knows_the_free_cash() {
    let unread = holding("- - - - -");
    let books = read(&unread);
    for kind in [Kind::Limit, Kind::Stop, Kind::Market] {
        let sums = sums(&draft(Side::Buy, kind, "97000", "0.0001"), &books);
        assert_eq!((sums.free, sums.share), (None, None));
        assert_eq!(sums.stops_at(), Some(Field::Amount), "{kind:?}");
        assert_eq!(wrong(&sums, Field::Amount), "Not known");
    }
    // What is wrong with the size itself comes first, since the user can change that.
    let nothing = sums(&buy("95400", "0"), &books);
    assert_eq!(wrong(&nothing, Field::Amount), "Minimum 0.0001 BTC");
    let sale = sums(&sell("97000", "5"), &books);
    assert_eq!(sale.stops_at(), None, "a sale needs no cash");
}

#[test]
fn an_order_over_the_users_own_maximum_doesnt_go() {
    let books = read(&paper());
    let said = |draft: &Draft| {
        let on = On {
            books: &books,
            market: &ready(&LIVE),
            most_value: Some(5_000.0),
            own: None,
        };
        wrong(&Sums::of(draft, on), Field::Amount)
    };
    assert_eq!(said(&buy("100000", "0.05")), "");
    assert_eq!(said(&buy("100000", "0.0501")), "Over $5,000 max");
    assert_eq!(
        said(&sell("100000", "0.0501")),
        "",
        "a sale is never too large"
    );
}

#[test]
fn the_exits_say_what_is_wrong_with_them() {
    let mut account = paper();
    account.terms = data(TERMS, &["1 0.004 0.0025 - 0.0001 - 0.00000001 0.1 2"]);
    let books = read(&account);
    let said = |stop: &str, target: &str, kind| {
        let mut draft = draft(Side::Buy, kind, "95400", "0.05");
        draft.exits = Exits {
            stop: true,
            target: true,
        };
        (draft.texts.stop, draft.texts.target) = (stop.into(), target.into());
        let sums = sums(&draft, &books);
        let faults = [Field::Stop, Field::Target].map(|field| wrong(&sums, field));
        (faults, sums.stops_at())
    };
    let is = |stop: &str, target: &str| [stop.to_owned(), target.to_owned()];
    let limit = Kind::Limit;
    let missing = said("", "", limit);
    assert_eq!(
        missing,
        (is("Enter price", "Enter price"), Some(Field::Stop))
    );
    let wrong = said("x", "0", limit);
    assert_eq!(wrong, (is("Not a price", "Not a price"), Some(Field::Stop)));
    let past = said("95400", "95400", limit);
    assert_eq!(past, (is("Above entry", "Below entry"), Some(Field::Stop)));
    assert_eq!(said("95399.9", "95400.1", limit), (is("", ""), None));
    assert_eq!(said("95399.9", "95400", limit).1, Some(Field::Target));
    let market = said("96631.8", "96632", Kind::Market);
    assert_eq!(market.0, is("", ""), "against the last price");

    let mut sale = sell("97000", "0.05");
    sale.exits = Exits {
        stop: true,
        target: true,
    };
    let sums = sums(&sale, &books);
    assert_eq!(
        (sums.stop, sums.target, sums.stops_at()),
        (None, None, None)
    );
    let mut open = buy("", "0.05");
    open.exits.stop = true;
    open.texts.stop = "94700".into();
    let stop = sums_of(&open, &books).stop.unwrap();
    assert_eq!(
        (stop.price, stop.distance, stop.gain),
        (Some(94_700.0), None, None)
    );
}

#[test]
fn an_order_stops_at_the_first_field_that_is_wrong() {
    let books = read(&paper());
    let at = |draft: &Draft| sums(draft, &books).stops_at();
    assert_eq!(at(&Draft::default()), Some(Field::Price));
    assert_eq!(at(&buy("95400", "")), Some(Field::Amount));
    assert_eq!(
        at(&buy("96700", "0.05")),
        None,
        "that it fills now is no fault"
    );
    let empty = sums(&Draft::default(), &books);
    assert_eq!(
        empty.problem(Field::Price),
        Some(&Problem::Missing("Enter price"))
    );
    assert_eq!(empty.problem(Field::Stop), None);
}

#[test]
fn an_order_without_an_answer_still_claims_its_coins() {
    let books = read(&paper());
    let unknown = "unknown|5|9|-0.05||94000";
    let on = |lines: &[&str]| {
        let on = On {
            books: &books,
            market: &ready(lines),
            most_value: None,
            own: None,
        };
        Sums::of(&sell("97000", "0.01"), on).free
    };
    assert_eq!(on(&LIVE), Some(0.1));
    assert_eq!(on(&[LIVE[0], unknown]), Some(0.05));
    // One whose size can't be read could claim everything.
    let mut account = paper();
    account.orders = data(ORDERS, &["9/13:02 1 - 0 - 94400 yes -"]);
    let sums = sums(&sell("97000", "0.01"), &read(&account));
    assert_eq!((sums.free, sums.cuts), (None, None));
}

/// What `draft` comes to on `account` while nobody knows what became of the orders `unknown`. The one
/// with the id 7 is its own.
fn with_unknown(draft: &Draft, account: &Account, unknown: &[&str]) -> Sums {
    let lines: Vec<&str> = LIVE.iter().chain(unknown).copied().collect();
    let on = On {
        books: &read(account),
        market: &ready(&lines),
        most_value: None,
        own: Some((time("9/13:03").0, 7)),
    };
    Sums::of(draft, on)
}

/// The app's line on an order of 13:03 with an `id`, a size and what it waits for.
fn sent_at_three(rest: &str) -> String {
    format!("unknown|{}|{rest}", time("9/13:03").0)
}

#[test]
fn a_buy_nobody_knows_of_has_taken_its_cash() {
    let mut account = paper();
    account.terms = data(TERMS, &["1 0.004 0.0025 0.01 0.0001 - 0.00000001 0.1 1"]);
    let buy = buy("95400", "0.05");
    let free = |lines: &[&str]| {
        let lines: Vec<String> = lines.iter().map(|line| sent_at_three(line)).collect();
        let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
        with_unknown(&buy, &account, &lines).free
    };
    let cash = 31_540.21;
    assert!(near(free(&[]), cash));
    // The fee is that of one that takes a price, and only one without a limit may slip.
    let limit = 0.05 * 95_400.0 * 1.004;
    assert!(near(free(&["9|0.05|95400|"]), cash - limit));
    let stop = 0.05 * 97_000.0 * 1.01 * 1.004;
    assert!(near(free(&["9|0.05||97000"]), cash - stop));
    let market = 0.05 * 96_631.9 * 1.01 * 1.004;
    assert!((free(&["9|0.05||"]).unwrap() - (cash - market)).abs() < 0.02);
    let both = free(&["9|0.05|95400|", "10|0.05||97000"]);
    assert!(near(both, cash - limit - stop));
    // Neither does a sale take any, nor the order that the ticket still shows.
    assert!(near(free(&["9|-0.05|98000|", "7|0.05|95400|"]), cash));
    let strategys = free(&["7|0.05|95400||strategy"]);
    assert!(near(strategys, cash - limit), "another one of that name");
    let nothing = with_unknown(&buy, &account, &[&sent_at_three("9|0.5|95400|")]);
    assert_eq!(nothing.free, Some(0.0));
    assert_eq!(wrong(&nothing, Field::Amount), "Over free $0.00");
}

#[test]
fn a_buy_nobody_knows_of_counts_for_the_percentages() {
    let mut half = buy("95400", "100");
    half.unit = Unit::Percent;
    let line = sent_at_three("9|0.1|95400|");
    let whole = with_unknown(&half, &paper(), &[]);
    let rest = with_unknown(&half, &paper(), &[&line]);
    let sizes = whole.size.zip(rest.size).unwrap();
    assert!((sizes.0 - sizes.1 - 0.1).abs() < 1e-6, "{sizes:?}");
    // Without a price there is no telling what it took.
    let mut account = paper();
    account.bars = data("time close", &[]);
    let line = sent_at_three("9|0.1||");
    assert_eq!(with_unknown(&half, &account, &[&line]).free, None);
}

#[test]
fn an_order_the_broker_has_a_row_of_counts_as_that_row_says() {
    let free = |change: fn(&mut Account)| {
        let mut account = paper();
        change(&mut account);
        let line = sent_at_three("9|0.05|95400|");
        with_unknown(&buy("95400", "0.05"), &account, &[&line]).free
    };
    let cash = Some(31_540.21);
    assert_ne!(free(|_| {}), cash);
    let rests = free(|account| account.orders = data(ORDERS, &["9/13:03 9 0.05 0 95400 - - -"]));
    assert_eq!(rests, cash, "the broker's own number has it already");
    let refused = free(|account| {
        account.hand_fills = data(FILLS, &["9/13:03 9/13:03 9 0 0 0.05 - 95400 - no-cash -"]);
    });
    assert_eq!(refused, cash, "it took nothing");
}

#[test]
fn a_sale_nobody_knows_of_gives_way_to_no_other() {
    let market = |amount: &str| draft(Side::Sell, Kind::Market, "", amount);
    let line = sent_at_three("9|-0.05|98000|");
    let on = |amount: &str, lines: &[&str]| with_unknown(&market(amount), &paper(), lines);
    assert_eq!(on("0.01", &[]).free, Some(0.25));
    assert_eq!(on("0.01", &[&line]).free, Some(0.2));
    let own = line.replace("|9|", "|7|");
    assert_eq!(on("0.01", &[&own]).free, Some(0.25));
    let strategys = format!("{line}|strategy");
    assert_eq!(on("0.01", &[&strategys]).free, Some(0.2));
    // What it leaves is sure only if it touches none.
    assert_eq!(on("0.05", &[&line]).cuts, Some(Vec::new()));
    assert_eq!(on("0.2", &[&line]).cuts, None);
    assert!(on("0.2", &[]).cuts.is_some_and(|cuts| !cuts.is_empty()));
    let all = sent_at_three("9|-0.25|98000|");
    let nothing = on("0.01", &[&all]);
    assert_eq!(wrong(&nothing, Field::Amount), "All held by orders");
}

#[test]
fn a_stop_and_its_target_claim_the_same_coins_once() {
    let columns = "time id remaining limit stop closes of strategy";
    // Their ids are the entry's and one and two times 2^32.
    let pair = [
        "9/12:00 4294967303 -0.1 - 94400 yes 9/12:00 no",
        "9/12:30 8589934599 -0.08 98000 - yes 9/12:00 no",
    ];
    let free = |rows: &[&str]| {
        let mut account = paper();
        account.orders = data(columns, rows);
        sums(&sell("97000", "0.01"), &read(&account)).free
    };
    assert_eq!(free(&pair), Some(0.15));
    let other_id = "9/12:30 8589934600 -0.08 98000 - yes 9/12:00 no";
    assert_eq!(
        free(&[pair[0], other_id]),
        Some(0.07),
        "another order's target"
    );
    let other_time = "9/12:30 8589934599 -0.08 98000 - yes 9/12:01 no";
    assert_eq!(free(&[pair[0], other_time]), Some(0.07));
    let other_input = "9/12:30 8589934599 -0.08 98000 - yes 9/12:00 yes";
    assert_eq!(free(&[pair[0], other_input]), Some(0.07));

    // They get smaller together, down to what is left.
    let mut account = paper();
    account.orders = data(columns, &pair);
    let left = |amount: &str| {
        let sale = draft(Side::Sell, Kind::Market, "", amount);
        let cuts = sums(&sale, &read(&account)).cuts;
        let cuts = cuts
            .iter()
            .flatten()
            .map(|cut| (cut.kind, cut.before, cut.after, cut.size));
        cuts.collect::<Vec<_>>()
    };
    let one = |kind, after, size| [(kind, 1, Some(after), Some(size))];
    assert_eq!(left("0.15"), []);
    assert_eq!(left("0.16"), one(Resting::Stop, 1, 0.09));
    assert_eq!(left("0.18"), one(Resting::StopAndTarget, 1, 0.07));
    assert_eq!(left("0.25"), one(Resting::StopAndTarget, 0, 0.0));
}

#[test]
fn a_sale_by_hand_that_waits_for_a_price_keeps_its_coins_and_a_strategys_doesnt() {
    let free = |kind, strategy: &str| {
        let mut account = paper();
        let row = format!("9/12:00 1 -0.1 - - yes {strategy}");
        account.orders = data("time id remaining limit stop closes strategy", &[&row]);
        sums(&draft(Side::Sell, kind, "97000", "0.01"), &read(&account)).free
    };
    for kind in [Kind::Market, Kind::Limit] {
        assert_eq!(
            [free(kind, "no"), free(kind, "yes")],
            [Some(0.15), Some(0.25)]
        );
    }
}

#[test]
fn that_nobody_knows_what_changes_isnt_that_nothing_does() {
    let cuts = |columns: &str, rows: &[&str], amount: &str| {
        let mut account = paper();
        account.orders = data(columns, rows);
        let sale = draft(Side::Sell, Kind::Market, "", amount);
        sums(&sale, &read(&account)).cuts
    };
    let columns = "time id remaining limit stop";
    let nothing = Some(Vec::new());
    assert_eq!(cuts(columns, &[], "0.25"), nothing);
    assert_eq!(
        cuts(columns, &["9 1 0.1 95000 -"], "0.25"),
        nothing,
        "a buy"
    );
    assert_eq!(
        cuts(columns, &["9 1 -0.1 - 94000"], ""),
        nothing,
        "no size yet"
    );
    assert_eq!(cuts(columns, &["9 1 -0.1 - 94000"], "0.1"), nothing);
    assert_eq!(cuts(columns, &["9 1 - - 94000"], "0.1"), None, "no size");
    assert_eq!(
        cuts(columns, &["9 1 -0.1 - NaN"], "0.1"),
        None,
        "maybe a stop"
    );
    assert_eq!(
        cuts("time id", &[], "0.1"),
        None,
        "a broker that lists none"
    );

    let orders = |position: &str, rows: &[&str]| {
        let mut account = holding(position);
        account.orders = data(columns, rows);
        let sale = sums(&sell("97000", "0.1"), &read(&account));
        (sale.free, sale.cuts)
    };
    assert_eq!(orders("- - - 1 1", &["9 1 -0.1 - 94000"]), (None, None));
    assert_eq!(
        orders("- - - 1 1", &[]),
        (None, nothing),
        "there is nothing to change"
    );
    let mut account = paper();
    account.orders = data("time id", &[]);
    let sale = sums(&sell("97000", "0.1"), &read(&account));
    assert_eq!((sale.free, sale.stops_at()), (None, None));
    let bought = sums(&buy("95400", "0.05"), &read(&account));
    assert_eq!(bought.cuts, Some(Vec::new()));
}

/// What a sale of `amount` leaves when `rows` rest: whose, which, how many and how much.
fn left(amount: &str, rows: &[&str]) -> Vec<(bool, Resting, Option<usize>, Option<f64>)> {
    let mut account = paper();
    let columns = "time id remaining limit stop closes of strategy";
    account.orders = data(columns, rows);
    let sale = draft(Side::Sell, Kind::Market, "", amount);
    let cuts = sums(&sale, &read(&account)).cuts.unwrap().into_iter();
    cuts.map(|cut| (cut.by_strategy, cut.kind, cut.after, cut.size))
        .collect()
}

const LIMIT: &str = "9/12:00 1 -0.1 98000 - yes - no";
const STOP: &str = "9/12:01 2 -0.15 - 94400 yes - no";

#[test]
fn the_users_own_limits_give_way_first_and_stops_last() {
    let (limit, stop) = (LIMIT, STOP);
    let (hand, strategy) = (false, true);
    let ends = Some(0);
    assert_eq!(
        left("0.05", &[limit, stop]),
        [(hand, Resting::Limit, Some(1), Some(0.05))]
    );
    assert_eq!(
        left("0.15", &[limit, stop]),
        [
            (hand, Resting::Limit, ends, Some(0.0)),
            (hand, Resting::Stop, Some(1), Some(0.1)),
        ]
    );
    // The user's own go first, also the stops.
    let its = "9/11:00 1 -0.1 98000 - yes - yes";
    assert_eq!(
        left("0.1", &[its, stop]),
        [(hand, Resting::Stop, Some(1), Some(0.05))]
    );
    assert_eq!(
        left("0.2", &[its, stop])[1],
        (strategy, Resting::Limit, Some(1), Some(0.05))
    );
}

#[test]
fn what_a_sale_leaves_is_named_only_as_far_as_it_is_sure() {
    let (limit, stop, hand) = (LIMIT, STOP, false);
    // Of 0.02 and 0.05 with 0.03 to cut, the one that ends is the newest.
    let two = [
        "9/12:00 1 -0.02 - 94400 yes - no",
        "9/12:01 2 -0.05 - 94000 yes - no",
    ];
    assert_eq!(
        left("0.21", &two),
        [(hand, Resting::Stop, None, Some(0.04))]
    );
    assert_eq!(
        left("0.19", &two),
        [(hand, Resting::Stop, Some(2), Some(0.06))]
    );
    assert_eq!(left("0.18", &two), []);
    // Beside a target without a stop, nobody knows which of the two gives way.
    let target = "9/12:00 8589934592 -0.05 98000 - yes 9/12:00 no";
    let mixed = [limit, target];
    let either = [
        (hand, Resting::Limit, None, None),
        (hand, Resting::Target, None, None),
    ];
    assert_eq!(left("0.2", &mixed), either);
    // A small one ends only if it is the one that gives way.
    let small = "9/12:02 3 -0.00005 - 94000 yes - no";
    let either = [(hand, Resting::Stop, None, Some(0.100_05))];
    assert_eq!(left("0.14995", &[stop, small]), either);
    // One left with less than the smallest order ends.
    let small = left("0.24995", &[stop]);
    assert_eq!(small, [(hand, Resting::Stop, Some(0), Some(0.0))]);
}

/// Which kind a cut is of, how many there were and are, and how much they cover.
type Named = (Resting, usize, Option<usize>, Option<f64>);

/// What a sale at the market of `sold` leaves of `held` coins when `rows` rest and orders are at least
/// `least`.
fn named_of(
    (held, least, price): (&str, &str, &str),
    sold: &str,
    rows: &[&str],
) -> Option<Vec<Named>> {
    let mut account = holding(&format!("{held} 1 {held} 1 1"));
    account.terms = data(TERMS, &[&format!("1 0 0 0 {least} - 1 1 1")]);
    account.bars = data("time close", &[&format!("1 {price}")]);
    let columns = "time id remaining limit stop closes of strategy";
    account.orders = data(columns, rows);
    let sums = sums(&draft(Side::Sell, Kind::Market, "", sold), &read(&account));
    assert_eq!(sums.stops_at(), None, "{sums:?}");
    let cuts = sums.cuts?.into_iter();
    Some(
        cuts.map(|cut| (cut.kind, cut.before, cut.after, cut.size))
            .collect(),
    )
}

/// Only how many are left, and how much.
fn cuts_of(
    market: (&str, &str, &str),
    sold: &str,
    rows: &[&str],
) -> Option<Vec<(Option<usize>, Option<f64>)>> {
    let named = named_of(market, sold, rows)?.into_iter();
    Some(named.map(|(_, _, after, size)| (after, size)).collect())
}

#[test]
fn what_is_said_of_a_stop_is_what_it_covers_itself() {
    // They came with one order, so they share their coins.
    let of = |stop: &str, target: &str, sold: &str| {
        let rows = [
            format!("9/12:30 4294967297 -{stop} - 50 yes 9/12:00 no"),
            format!("9/12:30 8589934593 -{target} 200 - yes 9/12:00 no"),
        ];
        let rows = rows.each_ref().map(String::as_str);
        named_of(("25", "1", "100"), sold, &rows).unwrap()
    };
    let one = |kind, after, size| (kind, 1, Some(after), Some(size));
    let (stop, target) = (Resting::Stop, Resting::Target);
    assert_eq!(
        of("5", "20", "10"),
        [one(stop, 1, 5.0), one(target, 1, 15.0)]
    );
    assert_eq!(of("20", "5", "10"), [one(stop, 1, 15.0)]);
    // Both are left with the same.
    let both = |after, size| [one(Resting::StopAndTarget, after, size)];
    assert_eq!(of("20", "20", "10"), both(1, 15.0));
    assert_eq!(of("5", "20", "20"), both(1, 5.0));
    assert_eq!(of("5", "20", "22"), both(1, 3.0));
    assert_eq!(of("5", "20", "25"), both(0, 0.0));
}

#[test]
fn a_buy_that_rests_is_no_reason_to_know_nothing() {
    let mut account = holding("- - - 1 1");
    let columns = "time id remaining limit stop";
    account.orders = data(columns, &["9 1 0.1 95000 -", "9 2 0 95000 -"]);
    let sale = draft(Side::Sell, Kind::Market, "", "0.1");
    assert_eq!(sums(&sale, &read(&account)).cuts, Some(Vec::new()));
}

#[test]
fn what_changes_isnt_known_while_another_sale_is_about_to_trade() {
    // The stop would be left with 7 without the other sale, and has 3 once both are through.
    let stop = "9/12:00 1 -10 - 50 yes - no";
    let of = |others: &[&str]| {
        let rows: Vec<&str> = [stop].into_iter().chain(others.iter().copied()).collect();
        cuts_of(("10", "1", "100"), "3", &rows)
    };
    assert_eq!(of(&[]), Some(vec![(Some(1), Some(7.0))]));
    for its in ["no", "yes", "-"] {
        assert_eq!(of(&[&format!("9/12:01 2 -4 - - yes - {its}")]), None);
        let passed = format!("9/12:01 2 -4 - 100 yes - {its}");
        assert_eq!(of(&[&passed]), None, "a stop at the last price");
        let limit = format!("9/12:01 2 -4 100 - yes - {its}");
        assert_eq!(of(&[&limit]), None, "a limit at the last price");
        // The price may have been at the stop before.
        for stop in ["100", "99"] {
            let both = format!("9/12:01 2 -4 100 {stop} yes - {its}");
            assert_eq!(of(&[&both]), None, "a limit at the last price with a stop");
        }
    }
    // These wait for another price, so all that changes is sure again.
    for rests in ["- 99", "101 -", "101 100", "101 99"] {
        let row = format!("9/12:01 2 -4 {rests} yes - no");
        assert!(of(&[&row]).is_some(), "{rests}");
    }
}

#[test]
fn a_limit_changes_no_other_order() {
    let cuts = |rows: &[&str]| {
        let mut account = paper();
        let columns = "time id remaining limit stop closes strategy";
        account.orders = data(columns, rows);
        sums(&sell("97000", "0.05"), &read(&account)).cuts
    };
    let nothing = Some(Vec::new());
    assert_eq!(cuts(&["9 1 -0.2 - 94000 yes no"]), nothing);
    assert_eq!(cuts(&["9 1 -0.2 - - yes no"]), nothing);
    assert_eq!(cuts(&["9 1 -0.2 - 97000 yes yes"]), nothing);
    assert_eq!(
        cuts(&["9 1 -0.2 - - yes yes"]),
        None,
        "it goes later and has less then"
    );
}

#[test]
fn a_stop_by_hand_that_the_price_has_passed_keeps_its_coins() {
    let free = |kind, row: &str| {
        let mut account = paper();
        let columns = "time id remaining limit stop closes strategy";
        account.orders = data(columns, &[row]);
        sums(&draft(Side::Sell, kind, "97000", "0.01"), &read(&account)).free
    };
    let market = |row: &str| free(Kind::Market, row);
    assert_eq!(market("9 1 -0.1 - 96631.9 yes no"), Some(0.15));
    assert_eq!(market("9 1 -0.1 - 97000 yes -"), Some(0.15));
    assert_eq!(market("9 1 -0.1 - 96631.8 yes no"), Some(0.25));
    assert_eq!(market("9 1 -0.1 98000 97000 yes no"), Some(0.25));
    assert_eq!(market("9 1 -0.1 - 97000 yes yes"), Some(0.25));
    assert_eq!(market("9 1 -0.1 - NaN yes no"), None, "it may be one");
    assert_eq!(market("9 1 -0.1 - NaN yes yes"), Some(0.25));
    assert_eq!(free(Kind::Limit, "9 1 -0.1 - 97000 yes yes"), Some(0.15));
    assert_eq!(free(Kind::Limit, "9 1 -0.1 - NaN yes no"), Some(0.15));
}

#[test]
fn a_sum_that_depends_on_the_newest_order_isnt_named() {
    // With the 2 and the 4 as the newest, the sum is 6 and not 7.
    let stops = [
        "9/12:00 1 -2 - 50 yes - no",
        "9/12:00 2 -3 - 50 yes - no",
        "9/12:00 3 -4 - 50 yes - no",
    ];
    let of = |sold: &str, rows: &[&str]| cuts_of(("9", "2", "100"), sold, rows).unwrap();
    assert_eq!(of("2", &stops), [(None, None)]);
    assert_eq!(of("9", &stops), [(Some(0), Some(0.0))]);
    // More than it tries say nothing, unless all of them end.
    let eight: Vec<String> = (1..=8)
        .map(|id| format!("9/12:00 {id} -1 - 50 yes - no"))
        .collect();
    let mut rows: Vec<&str> = eight.iter().map(String::as_str).collect();
    let sure = |rows: &[&str], sold: &str| cuts_of(("9", "1", "100"), sold, rows).unwrap();
    assert_eq!(sure(&rows, "3"), [(Some(6), Some(6.0))]);
    rows.push("9/12:00 9 -1 - 50 yes - no");
    assert_eq!(sure(&rows, "3"), [(None, None)]);
    assert_eq!(sure(&rows, "9"), [(Some(0), Some(0.0))]);
}

#[test]
fn a_rebate_makes_a_limit_cheaper_and_offers_no_more() {
    let mut account = paper();
    account.terms = data(TERMS, &["1 0.004 -0.0001 - 0.0001 - 0.00000001 0.1 1"]);
    let books = read(&account);
    let mut draft = buy("95400", "0.05");
    draft.exits.target = true;
    draft.texts.target = "97000".into();
    let bought = sums(&draft, &books);
    let seen = [bought.fee, bought.total, bought.worst].map(dollars);
    assert_eq!(seen, ["\u{2212}$0.48", "$4,769.52", "$4,789.08"]);
    let gain = 1_600.0 * 0.05 + 0.477 + 97_000.0 * 0.05 * 0.0001;
    assert!(near(bought.target.unwrap().gain, gain), "{bought:?}");
    let sold = sums(&sell("97000", "0.05"), &books);
    assert!(
        near(sold.fee, -0.485) && near(sold.total, 4_850.485),
        "{sold:?}"
    );

    // The cash has to pay the order before it fills, at the fee of one that takes a price.
    let all = |books: &Books| {
        let draft = Draft {
            unit: Unit::Percent,
            ..buy("95400", "100")
        };
        sums(&draft, books).size
    };
    assert_eq!(all(&books), all(&read(&paper())));
}

#[test]
fn leaving_a_field_puts_its_number_on_a_step() {
    let steps = (Step::new(Some(0.5)), Step::new(Some(0.0001)));
    let settle = |field: Field, unit, text: &str, steps| {
        let mut draft = Draft {
            unit,
            ..Draft::default()
        };
        draft.texts.of_mut(field).edit(text);
        let has_changed = draft.settle(field, steps, "USD");
        (draft.texts.of(field).as_str().to_owned(), has_changed)
    };
    let coins = Unit::Coins;
    let is = |text: &str, has_changed| (text.to_owned(), has_changed);
    for field in [Field::Price, Field::Stop, Field::Target] {
        assert_eq!(settle(field, coins, "95400", steps), is("95,400.0", false));
        assert_eq!(settle(field, coins, "95.4k", steps), is("95,400.0", true));
        assert_eq!(settle(field, coins, "95400.3", steps), is("95,400.5", true));
        assert_eq!(settle(field, coins, "x", steps), is("x", false));
    }
    let amount = |unit, text| settle(Field::Amount, unit, text, steps);
    assert_eq!(amount(coins, ".05"), is("0.0500", false));
    assert_eq!(amount(coins, "0.05019"), is("0.0501", true), "never more");
    assert_eq!(amount(coins, "0.00005"), is("0.0000", true));
    assert_eq!(amount(Unit::Money, "1234.569"), is("1,234.56", true));
    assert_eq!(amount(Unit::Money, "1234.5"), is("1,234.50", false));
    assert_eq!(amount(Unit::Percent, "33.339"), is("33.33", true));
    assert_eq!(amount(Unit::Percent, "50"), is("50", false));
    // Without steps nothing is rounded that a market could take.
    let open = (Step::new(None), Step::new(None));
    assert_eq!(
        settle(Field::Price, coins, "0.00001234", open),
        is("0.00001234", false)
    );
    assert_eq!(
        settle(Field::Amount, coins, "0.12345678", open),
        is("0.12345678", false)
    );
    let fine = "0.000000001234";
    let twelfth = (Step::new(Some(1e-12)), Step::new(Some(1e-12)));
    for steps in [open, twelfth] {
        assert_eq!(settle(Field::Amount, coins, fine, steps), is(fine, false));
    }
    assert_eq!(settle(Field::Price, coins, fine, twelfth), is(fine, false));
    assert_eq!(settle(Field::Stop, coins, fine, open), is(fine, false));
    // A number of 16 digits stays the same too.
    let long = "1,234.567890123456";
    assert_eq!(
        settle(Field::Amount, coins, "1234.567890123456", twelfth),
        is(long, false)
    );
    assert_eq!(
        settle(Field::Price, coins, "1234.567890123456", twelfth),
        is(long, false)
    );
    let whole = (Step::new(Some(5.0)), Step::new(Some(10.0)));
    assert_eq!(settle(Field::Price, coins, "97", whole), is("95", true));
    assert_eq!(settle(Field::Amount, coins, "97", whole), is("90", true));
}

/// Checks that the `numbers` are just the `expected` ones, to the last digit.
fn are<const N: usize>(numbers: [f64; N], expected: [f64; N]) {
    assert_eq!(
        numbers.map(f64::to_bits),
        expected.map(f64::to_bits),
        "{numbers:?}"
    );
}

#[test]
fn a_number_on_a_step_stays_on_it() {
    for size in [0.1, 0.000_000_01, 0.25, 0.05, 2.5, 1.0, 5.0, 0.3] {
        let step = Step::new(Some(size));
        for count in [1, 3, 7, 1_001, 123_456_789, MOST] {
            let value = step.of(count);
            are(
                [step.nearest(value), step.down(value), step.up(value)],
                [value; 3],
            );
        }
        are([step.size()], [size]);
    }
    let step = Step::new(Some(0.1));
    are(
        [step.down(0.29), step.up(0.21), step.nearest(0.26)],
        [0.2, 0.3, 0.3],
    );
    // One that was worked out may be a hair off, and one that was typed isn't.
    let hair = 0.3_f64.next_down().next_down();
    are([step.down(hair), step.up(0.3_f64.next_up())], [0.3, 0.3]);
    are([step.down(0.299_999_999_9)], [0.2]);
    are([step.up(0.300_000_000_1)], [0.4]);
    let fine = Step::new(Some(0.000_000_01));
    // With 16 digits too.
    are([fine.down(30_000_000.000_000_007)], [30_000_000.0]);
    // And not 95060.30000000001.
    are([step.nearest(95_060.3)], [95_060.3]);
    are([Step::of_decimals(2).down(1.239)], [1.23]);
}

#[test]
fn an_arrow_key_moves_by_a_round_number_of_the_markets_steps() {
    let price = |price: f64, step: f64| price_move(price, Step::new(Some(step)));
    let size = |price: f64, step: f64| size_move(price, Step::new(Some(step)));
    // As in the design.
    are([price(96_631.9, 0.1), size(96_631.9, 1e-8)], [10.0, 0.01]);
    let moves = [13.0, 15.0, 30.0, 33.0, 69.0, 72.0].map(|share| price(share * 1e4, 0.01));
    are(moves, [10.0, 20.0, 20.0, 50.0, 50.0, 100.0]);
    // At least a step, and always on one.
    are(
        [
            price(1.0, 0.01),
            price(0.000_012, 1e-9),
            size(96_631.9, 1.0),
        ],
        [0.01, 1e-9, 1.0],
    );
    are([price(12_000.0, 0.25), price(5_000.0, 0.3)], [1.0, 0.6]);
    are([size(200.0, 1.0), size(0.000_02, 1.0)], [5.0, 50_000_000.0]);
}

/// Bars with these highs and lows.
fn bars(rows: &[(&str, &str)]) -> achart_sdk::core::Dataset {
    let rows = rows
        .iter()
        .enumerate()
        .map(|(day, (high, low))| format!("{} {high} {low}", day + 1));
    let rows: Vec<String> = rows.collect();
    data(
        "time high low",
        &rows.iter().map(String::as_str).collect::<Vec<_>>(),
    )
}

#[test]
fn the_average_range_is_of_the_last_fourteen_bars() {
    let mut rows = vec![("1000", "0")];
    rows.extend([("110", "90"); 7]);
    rows.extend([("110", "100"); 7]);
    assert_eq!(average_range(&bars(&rows)), Some(15.0));
    assert_eq!(average_range(&bars(&rows[2..])), None, "only thirteen");
    rows[14] = ("-", "100");
    assert_eq!(average_range(&bars(&rows)), None, "a gap");
    rows[14] = ("NaN", "100");
    assert_eq!(average_range(&bars(&rows)), None);
    assert_eq!(average_range(&data("time close", &["1 1"; 14][..1])), None);
}

#[test]
fn prices_start_a_bars_range_from_where_the_market_is() {
    let step = Step::new(Some(0.1));
    let start = |kind, side| starting_price(kind, side, 96_631.9, 520.0, step);
    assert_eq!(start(Kind::Limit, Side::Buy), Some(96_370.0));
    assert_eq!(start(Kind::Limit, Side::Sell), Some(96_890.0));
    assert_eq!(start(Kind::Stop, Side::Buy), Some(96_890.0));
    assert_eq!(start(Kind::Stop, Side::Sell), Some(96_370.0));
    assert_eq!(starting_exit(true, 95_400.0, 520.0, step), Some(94_880.0));
    assert_eq!(starting_exit(false, 95_400.0, 520.0, step), Some(96_440.0));
    assert_eq!(
        starting_exit(true, 100.0, 500.0, step),
        None,
        "under nothing"
    );
    assert_eq!(
        starting_exit(true, 1_000.0, 1_000.0, step),
        None,
        "at nothing"
    );
    assert_eq!(starting_exit(true, 100.0, 0.0, step), None, "no range");
    let between = [true, false].map(|is_stop| starting_exit(is_stop, 95_403.0, 0.0, step));
    assert_eq!(between, [None; 2], "no range from a price that isn't round");
    let between = [true, false].map(|is_stop| starting_exit(is_stop, 95_408.0, 0.0, step));
    assert_eq!(between, [None; 2], "nor from one that rounds up");
    assert_eq!(
        starting_exit(true, 95_400.0, 1.0, step),
        None,
        "it would be the entry"
    );
    assert_eq!(
        starting_exit(false, 95_400.0, 1.0, step),
        None,
        "so would it"
    );
}

#[test]
fn a_gain_that_shows_as_nothing_is_none() {
    assert!(is_nothing(0.004, "USD") && is_nothing(-0.004, "USD"));
    assert!(!is_nothing(0.006, "USD") && !is_nothing(-0.006, "USD"));
}

#[test]
fn another_account_starts_with_an_empty_ticket() {
    let empty = Draft::default();
    assert_eq!(
        (empty.side, empty.kind, empty.unit),
        (Side::Buy, Kind::Limit, Unit::Coins)
    );
    let texts = Field::ALL.map(|field| empty.texts.of(field).as_str().to_owned());
    assert_eq!(texts, [""; 4]);
    assert_eq!(empty.exits, Exits::default());
}

#[test]
fn a_comma_is_seen_before_anything_goes() {
    let steps = (Step::new(Some(0.1)), Step::new(Some(0.0001)));
    let mut draft = buy("95400,5", "1,500");
    assert_eq!(sums(&draft, &read(&paper())).price, Some(95_400.5));
    assert!(draft.settle(Field::Price, steps, "USD"));
    assert!(draft.settle(Field::Amount, steps, "USD"));
    let texts = Field::ALL.map(|field| draft.texts.of(field).as_str().to_owned());
    assert_eq!(texts, ["95,400.5", "1,500.0000", "", ""]);
    for field in Field::ALL {
        assert!(!draft.settle(field, steps, "USD"), "it wrote that itself");
    }
    // The same text pasted later could mean 1.5 again.
    draft.texts.amount.edit("1");
    draft.texts.amount.edit("1,500.0000");
    assert!(draft.settle(Field::Amount, steps, "USD"));
    assert!(!draft.settle(Field::Amount, steps, "USD"));
}

#[test]
fn a_field_takes_only_the_sign_of_what_it_counts() {
    let read = |unit, field, text: &str| {
        let mut draft = Draft {
            unit,
            ..Draft::default()
        };
        draft.texts.of_mut(field).edit(text);
        draft.read(field, "USD") != Typed::Wrong
    };
    let of = |unit, field| ["$5", "5%", "5"].map(|text| read(unit, field, text));
    assert_eq!(of(Unit::Coins, Field::Amount), [false, false, true]);
    assert_eq!(of(Unit::Money, Field::Amount), [true, false, true]);
    assert_eq!(of(Unit::Percent, Field::Amount), [false, true, true]);
    for field in [Field::Price, Field::Stop, Field::Target] {
        for unit in [Unit::Coins, Unit::Money, Unit::Percent] {
            assert_eq!(of(unit, field), [true, false, true]);
        }
    }
    let said = faults(&buy("95400", "$500"), &self::read(&paper()));
    assert_eq!(said[1], "Not a number");
}

/// The size that all of `cash` buys with a stop at `price` in a market with these terms.
fn all_of(cash: &str, price: &str, terms: &str) -> (f64, Sums) {
    let mut account = holding(&format!("0 - 0 {cash} {cash}"));
    account.terms = data(TERMS, &[terms]);
    account.bars = data("time close", &["1 0.00001"]);
    let draft = Draft {
        unit: Unit::Percent,
        ..draft(Side::Buy, Kind::Stop, price, "100")
    };
    let sums = sums(&draft, &read(&account));
    (sums.size.unwrap(), sums)
}

#[test]
fn all_of_the_cash_is_never_a_hair_more_than_there_is() {
    // The `f64` of this cash is above what the account has, and so is the text of the one before.
    let cash = "412.70528354325273";
    let terms = "1 0 0 0.000001 - - 0.00000001 0.000001 1";
    let (size, sums) = all_of(cash, "0.000038", terms);
    // The slippage makes the price a step worse.
    let steps = Step::new(Some(1e-8)).count(size).unwrap();
    let cost = steps * 39;
    assert!(
        (41_270_528_354_325_200..41_270_528_354_325_265).contains(&cost),
        "{cost}"
    );
    assert_eq!(sums.stops_at(), None);
}

#[test]
fn cash_of_more_digits_than_are_sure_is_counted_below_all_it_can_be() {
    // In the last of 14 decimals the cash is 5e15 + 2, and may have been rounded up by over 2. So it
    // doesn't pay for the 2,500,000 that cost 5e15.
    let terms = "1 0 0 0 - - 0.00000001 0.000001 1";
    let (size, _) = all_of("50.00000000000002", "0.00002", terms);
    let steps = Step::new(Some(1e-8)).count(size);
    assert_eq!(steps, Some(249_999_999_999_999));
}

#[test]
fn a_buy_holds_no_more_than_an_f64_counts() {
    let terms = "1 0 0 0 - - 0.00000001 0.00000001 1";
    let said = |held: &str, orders: &[&str], unit, amount: &str| {
        let mut account = holding(&format!("{held} 1 0 1105581.89 1105581.89"));
        account.terms = data(TERMS, &[terms]);
        account.bars = data("time close", &["1 0.0115"]);
        account.orders = data("time id remaining limit stop", orders);
        let draft = Draft {
            unit,
            ..buy("0.01150449", amount)
        };
        let sums = sums(&draft, &read(&account));
        (sums.size.unwrap(), wrong(&sums, Field::Amount))
    };
    let all = |held: &str, orders: &[&str]| said(held, orders, Unit::Percent, "100");
    let is = |size: f64| (size, String::new());
    assert_eq!(all("0", &[]), is(90_000_000.0));
    assert_eq!(all("10000000.5", &[]), is(79_999_999.5));
    let orders = ["9 1 1000000 0.01 -", "9 2 -5 1 -"];
    assert_eq!(all("0", &orders), is(89_000_000.0));
    let typed = |amount: &str| said("0", &[], Unit::Coins, amount).1;
    assert_eq!(typed("90000000"), "");
    assert_eq!(typed("90000000.00000001"), "Too large");
    assert_eq!(typed("900000000000"), "Too large");
    assert_eq!(all("90000000", &[]).1, "Too large");
    // Nor does a price have more steps.
    let books = read(&paper());
    let price = |price: &str| faults(&buy(price, "0.01"), &books)[0].clone();
    assert_eq!(price("900000000000000.1"), "Not a price");
    assert_eq!(price("900000000000000"), "Fills now");
}

#[test]
fn an_order_at_the_market_counts_from_the_step_below_the_last_price() {
    let of = |last: &str, stop: &str| {
        let mut account = holding("0 - 0 1000 1000");
        account.terms = data(TERMS, &["1 0 0 0 1 - 1 1 1"]);
        account.bars = data("time close", &[&format!("1 {last}")]);
        let mut draft = draft(Side::Buy, Kind::Market, "", "1");
        draft.exits.stop = true;
        draft.texts.stop = stop.into();
        let sums = sums(&draft, &read(&account));
        let said = [Field::Price, Field::Stop].map(|field| wrong(&sums, field));
        (sums.price, said)
    };
    let is = |price, said: [&str; 2]| (price, said.map(str::to_owned));
    assert_eq!(of("100.4", "100"), is(Some(100.0), ["", "Above entry"]));
    assert_eq!(of("100.4", "99"), is(Some(100.0), ["", ""]));
    assert_eq!(of("0.4", "1"), is(None, ["No price", ""]));
}

#[test]
fn an_order_has_no_more_exits_than_the_broker_takes() {
    let said = |most: &str, stop, target| {
        let mut account = paper();
        let terms = format!("1 0.004 0.0025 - 0.0001 - 0.00000001 0.1 {most}");
        account.terms = data(TERMS, &[&terms]);
        let mut draft = buy("95400", "0.05");
        draft.exits = Exits { stop, target };
        draft.texts.stop = "94700".into();
        draft.texts.target = "97000".into();
        let sums = sums(&draft, &read(&account));
        [Field::Stop, Field::Target].map(|field| wrong(&sums, field))
    };
    assert_eq!(said("2", true, true), ["", ""]);
    for most in ["1", "-"] {
        assert_eq!(said(most, true, true), ["", "Only one exit"]);
        assert_eq!(said(most, true, false), ["", ""]);
        assert_eq!(said(most, false, true), ["", ""]);
    }
    assert_eq!(said("0", true, true), ["No exits", "No exits"]);
    assert_eq!(said("0", true, false), ["No exits", ""]);
    assert_eq!(said("0", false, true), ["", "No exits"]);
    assert_eq!(said("0", false, false), ["", ""]);
}

#[test]
fn limits_on_the_value_are_compared_to_the_last_digit() {
    let said = |price: &str, amount: &str, least: &str, most: Option<f64>| {
        let mut account = holding("0 - 0 1000 1000");
        account.terms = data(TERMS, &[&format!("1 0 0 0 0.01 {least} 0.01 0.01 1")]);
        account.bars = data("time close", &["1 13"]);
        let on = On {
            books: &read(&account),
            market: &ready(&LIVE),
            most_value: most,
            own: None,
        };
        wrong(&Sums::of(&buy(price, amount), on), Field::Amount)
    };
    // An `f64` makes 7.000000000000001 and 28.999999999999996 of these.
    assert_eq!(said("6.25", "1.12", "-", Some(7.0)), "");
    assert_eq!(said("6.25", "1.13", "-", Some(7.0)), "Over $7 max");
    assert_eq!(said("12.5", "2.32", "29", None), "");
    assert_eq!(said("12.5", "2.31", "29", None), "Minimum $29.00");
    // One with more decimals than the market's money.
    assert_eq!(said("6.25", "1.12", "-", Some(6.999_99)), "Over $7 max");
    assert_eq!(said("6.25", "1.12", "7.00001", None), "Minimum $7.00");
}

#[test]
fn a_market_without_terms_takes_what_was_typed() {
    let mut account = paper();
    account.terms = data(TERMS, &["1 0.004 - - - - - - -"]);
    let books = read(&account);
    let of = |price: &str, amount: &str| {
        let sums = sums(&buy(price, amount), &books);
        (sums.size, faults(&buy(price, amount), &books)[1].clone())
    };
    assert_eq!(of("95400", "0.000000001234").0, Some(0.000_000_001_234));
    assert_eq!(of("95400", "0.05"), (Some(0.05), String::new()));
    assert_eq!(of("0.000000001234", "12345.678").0, Some(12_345.678));
    assert_eq!(of("95400", "0"), (Some(0.0), "Not a size".to_owned()));
    let all = Draft {
        unit: Unit::Percent,
        ..buy("95400.3", "100")
    };
    let all = sums(&all, &books);
    assert_eq!(all.stops_at(), None, "{all:?}");
    let left = 31_540.21 - all.worst.unwrap();
    assert!((0.0..1e-6).contains(&left), "{left}");
}

#[test]
fn a_remark_never_takes_the_place_of_a_mistake() {
    let remark = || Problem::Odd("Fills now".to_owned());
    let mistakes = [
        Problem::Wrong("Not a price".to_owned()),
        Problem::Missing("Enter price"),
    ];
    for mistake in mistakes {
        for problems in [[mistake.clone(), remark()], [remark(), mistake.clone()]] {
            let mut sums = Sums::default();
            for problem in problems {
                sums.say(Field::Price, problem);
            }
            assert_eq!(sums.problem(Field::Price), Some(&mistake));
            assert_eq!(sums.stops_at(), Some(Field::Price));
        }
    }
    let mut sums = Sums::default();
    sums.say(Field::Price, remark());
    assert_eq!(sums.problem(Field::Price), Some(&remark()));
    assert_eq!(sums.stops_at(), None);
}

#[test]
fn a_price_is_far_from_the_last_one_past_a_tenth_of_it() {
    let mut account = paper();
    account.bars = data("time close", &["9/13:04 1000"]);
    let books = read(&account);
    let said = |side, price: &str| {
        let sums = sums(&draft(side, Kind::Limit, price, "0.01"), &books);
        wrong(&sums, Field::Price)
    };
    assert_eq!(said(Side::Buy, "900"), "");
    assert_eq!(said(Side::Buy, "899.9"), "\u{2212}10% from last");
    assert_eq!(said(Side::Sell, "1100"), "");
    assert_eq!(said(Side::Sell, "1100.1"), "+10% from last");
}

#[test]
fn nothing_has_no_share() {
    let broke = read(&holding("0 - 0 0 0"));
    for draft in [buy("95400", "0.05"), sell("97000", "0.05")] {
        let sums = sums(&draft, &broke);
        assert_eq!((sums.free, sums.share), (Some(0.0), None));
    }
}
