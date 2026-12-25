use std::str::FromStr as _;

use achart_sdk::core::{
    Change, Column, ColumnMeta, ColumnValues, Context, Dataset, Input, Node, NodeError, Precision,
    Rng, Schema, Timestamp, Unit,
};
use achart_sdk::panel::AppData;
use achart_sdk::view::{Notation, NumberFormat, ZoneOffsets};

use crate::books::{self, Books, Changed, Name, News, Order, Outcome, Prices, Terms, mixed};
use crate::market::{self as markets, Broker, MARKET, Market};
use crate::numbers::{
    self, add, amount, exact, is_zero, locale, money, needed_decimals, number, percentage,
    sure_decimals, with_decimals, with_sign,
};
use crate::reason::{What, is_cut, is_new_order, is_refusal, known, one_line};
use made::{Account, FILLS, LIVE, STANDING, TERMS, data, market, time};

mod engine;
mod half_em;
mod made;
mod pen;
mod typed;

/// A node that only reads an account.
#[derive(Debug, Default)]
struct Reader(Books);

impl Node for Reader {
    fn inputs(&self) -> Vec<Schema> {
        books::inputs()
    }

    fn outputs(&self) -> Vec<Schema> {
        Vec::new()
    }

    fn update(
        &mut self,
        context: &mut Context<'_>,
        inputs: &[Input<'_>],
    ) -> Result<Vec<Vec<Change>>, NodeError> {
        self.0
            .read(inputs, context.starting_over().then(|| context.now()));
        Ok(Vec::new())
    }
}

fn read(account: &Account) -> Books {
    let mut reader = Reader::default();
    account.give(&mut reader);
    reader.0
}

/// What a broker's news say when `rows` are the fills by hand, the newest first.
fn news(rows: &[&str]) -> Vec<News> {
    let mut account = Account::empty();
    account.hand_fills = data(FILLS, rows);
    read(&account).news
}

/// The size, the size asked for and the outcome of each.
fn sizes(news: &[News]) -> Vec<(Option<f64>, Option<f64>, Outcome)> {
    let sizes = news.iter().map(|one| (one.size, one.asked, one.outcome));
    sizes.collect()
}

#[test]
fn an_account_is_read_by_the_names_of_its_columns() {
    let books = read(&Account::paper());
    let standing = books.standing.unwrap();
    assert_eq!(
        (standing.position, standing.average, standing.free),
        (0.25, Some(95_060.0), Some(0.1))
    );
    let cash = (standing.cash, standing.free_cash);
    assert_eq!(cash, (Some(36_342.18), Some(31_540.21)));
    assert_eq!(
        (books.last, books.terms.taker_fee),
        (Some(96_631.9), Some(0.004))
    );
    assert!(books.knows_orders && books.knows_news);
    let stop = Order {
        name: Name {
            by_strategy: None,
            time: time("9/13:02").0,
            id: Some(1),
        },
        remaining: Some(-0.15),
        filled: Some(0.0),
        prices: Some(Prices {
            limit: None,
            stop: Some(94_400.0),
        }),
        closes: true,
        of: None,
        is_unknown: false,
    };
    assert_eq!(books.orders[0], stop);
    assert_eq!(books.orders.len(), 2);

    let mut account = Account::paper();
    let columns = "time id remaining limit stop closes of strategy";
    let rows = [
        "9/13:03 3 0 1 - - - -",
        "9/13:04 4 -0.1 97000 95000 no 9/13:02 yes",
    ];
    account.orders = data(columns, &rows);
    let orders = read(&account).orders;
    assert_eq!(orders.len(), 1, "one with nothing left is gone");
    let order = orders[0];
    assert!(
        order.of == Some(time("9/13:02").0)
            && !order.closes
            && order.name.by_strategy == Some(true)
    );
    assert_eq!(order.filled, None);
    assert_eq!(order.prices.unwrap().first(), Some(95_000.0));
}

#[test]
fn the_terms_are_read_and_what_cant_be_is_missing() {
    let columns = "time taker_fee maker_fee slippage min_size min_value size_step price_step exits";
    let terms = |row: &str| {
        let mut account = Account::empty();
        account.terms = data(columns, &["1 1 1 1 1 1 1 1 0", row]);
        read(&account).terms
    };
    let all = Terms {
        taker_fee: Some(0.004),
        maker_fee: Some(0.0025),
        slippage: Some(0.0005),
        min_size: Some(0.0001),
        min_value: Some(5.0),
        size_step: Some(0.01),
        price_step: Some(0.1),
        exits: Some(1),
    };
    assert_eq!(terms("2 0.004 0.0025 0.0005 0.0001 5 0.01 0.1 1"), all);
    let none = Terms::default();
    assert_eq!(terms("2 - - - - - - - -"), none);
    // The exchange may pay a maker, and nothing else can be below 0.
    let rebate = Terms {
        maker_fee: Some(-0.0001),
        ..none
    };
    assert_eq!(terms("2 - -0.0001 -1 -1 -1 -1 -1 -"), rebate);
    let zero = Terms {
        slippage: Some(0.0),
        min_size: Some(0.0),
        min_value: Some(0.0),
        ..none
    };
    assert_eq!(terms("2 - - 0 0 0 0 0 -"), zero, "a step of 0 is none");
    let mut account = Account::empty();
    account.terms = data(columns, &[]);
    assert_eq!(read(&account).terms, none);
}

#[test]
fn what_a_broker_lacks_is_missing_and_not_none() {
    let mut account = Account::paper();
    account.positions = data("time position", &["9/13:02 -"]);
    account.orders = data("time id", &["9/13:02 1"]);
    account.hand_fills = data("time order id", &[]);
    account.fills = data("time order id", &[]);
    account.terms = data("time", &["1"]);
    let books = read(&account);
    assert_eq!((books.standing, books.terms.taker_fee), (None, None));
    assert!(!books.knows_orders && !books.knows_news);
    assert_eq!(books.orders[0].remaining, None, "but it is there");
    account.fills = data("time order id quantity", &[]);
    assert!(read(&account).knows_news, "one of the two is enough");
    account.positions = data(STANDING, &[]);
    assert_eq!(read(&account).standing, None);

    // The prices of an order are known only with both columns and values that can be read.
    let prices = |columns: &str, row: &str| {
        let mut account = Account::paper();
        account.orders = data(
            &format!("time id remaining {columns}"),
            &[&format!("9 1 1 {row}")],
        );
        read(&account).orders[0].prices
    };
    let none = Prices::default();
    assert_eq!(prices("limit stop", "- -"), Some(none));
    let limit = Some(5.0);
    assert_eq!(prices("limit stop", "5 -"), Some(Prices { limit, ..none }));
    let unread = ["NaN -", "- NaN", "5 inf"].map(|row| prices("limit stop", row));
    assert_eq!(unread, [None; 3]);
    assert_eq!([prices("limit", "5"), prices("stop", "5")], [None; 2]);
}

#[test]
fn a_value_of_the_wrong_kind_reads_as_none() {
    let mut account = Account::paper();
    let columns = account.positions.columns().iter().cloned().map(|column| {
        if column.name == "average" {
            Column::new("average", ColumnValues::I64(vec![1]))
        } else {
            column
        }
    });
    account.positions = Dataset::new(columns.collect(), Some("time")).unwrap();
    let wrong = ["id", "of", "closes", "strategy"]
        .map(|name| Column::new(name, ColumnValues::F64(vec![1.0])));
    let mut columns = data("time remaining", &["9/13:02 1"]).columns().to_vec();
    columns.extend(wrong);
    account.orders = Dataset::new(columns, Some("time")).unwrap();
    let mut columns = data("time quantity remaining", &["9/13:02 1 0"])
        .columns()
        .to_vec();
    let wrong = ["order", "id", "reason", "message"];
    columns.extend(wrong.map(|name| Column::new(name, ColumnValues::F64(vec![1.0]))));
    account.hand_fills = Dataset::new(columns, Some("time")).unwrap();
    let books = read(&account);
    assert_eq!(books.standing.unwrap().average, None);
    let order = books.orders[0];
    assert_eq!((order.name.id, order.name.by_strategy), (None, None));
    assert!(!order.closes && order.of.is_none());
    let one = &books.news[0];
    assert_eq!((one.order, &one.reason, &one.message), (None, &None, &None));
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
    let mut books = Books::default();
    let mut read = |changed: usize, starting_over: bool| {
        let inputs = sets.iter().zip(&changes).enumerate();
        let inputs: Vec<_> = inputs
            .map(|(index, (dataset, changes))| Input {
                dataset,
                changes: if index == changed { changes } else { &[] },
            })
            .collect();
        let start = starting_over.then_some(Timestamp(0));
        (books.read(&inputs, start), books.news.len())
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
    let mut books = Books::default();
    assert_eq!(books.read(&[], Some(Timestamp(0))), Changed::Nothing);
    let names = books::inputs().into_iter().map(|schema| {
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

#[test]
fn decimals_are_those_of_the_steps_or_else_of_the_brokers_columns() {
    let mut account = Account::paper();
    let decimals = |account: &Account| {
        let decimals = read(account).decimals;
        (decimals.price, decimals.size, decimals.bars)
    };
    assert_eq!(decimals(&account), (Some(1), Some(4), Some(1)));
    account.terms = data(TERMS, &["1 0.004 0 -1"]);
    assert_eq!(decimals(&account), (None, None, Some(1)), "no steps");
    let of = |count| Precision::Decimals(count);
    // Each column that says it goes before those after it.
    account.hand_fills = precise(&account.hand_fills, "price", of(9));
    account.hand_fills = precise(&account.hand_fills, "quantity", of(9));
    assert_eq!(decimals(&account), (Some(9), Some(9), Some(1)));
    account.fills = precise(&account.fills, "price", of(8));
    account.fills = precise(&account.fills, "quantity", of(8));
    assert_eq!(decimals(&account), (Some(8), Some(8), Some(1)));
    account.orders = precise(&account.orders, "stop", of(7));
    account.orders = precise(&account.orders, "remaining", of(7));
    assert_eq!(decimals(&account), (Some(7), Some(7), Some(1)));
    account.orders = precise(&account.orders, "limit", of(6));
    assert_eq!(decimals(&account).0, Some(6));
    account.positions = precise(&account.positions, "average", of(5));
    account.positions = precise(&account.positions, "position", of(5));
    assert_eq!(decimals(&account), (Some(5), Some(5), Some(1)));
}

#[test]
fn a_step_can_have_twelve_decimals() {
    // The engine counts those of a step only up to the ninth.
    let step = Precision::Step(1e-12);
    let mut account = Account::empty();
    account.terms = data("time taker_fee", &["1 0"]);
    account.positions = data("time position average", &["1 1 1"]);
    for name in ["position", "average"] {
        account.positions = precise(&account.positions, name, step);
    }
    let decimals = |account: &Account| {
        let decimals = read(account).decimals;
        (decimals.price, decimals.size)
    };
    assert_eq!(decimals(&account), (Some(12), Some(12)));
    let steps = ["1 0.0000000001 0.00000000001"];
    account.terms = data("time size_step price_step", &steps);
    assert_eq!(decimals(&account), (Some(11), Some(10)));
}

#[test]
fn news_say_what_became_of_an_order_with_what_came_before() {
    let resting = "8/09:00 8 1 0 0.042 0.05 - 95000 - cut-to-cash -";
    let part = "8/10:00 8 1 0.02 0.022 - 95000 95000 - - -";
    let rest = "8/11:00 8 1 0.022 0 - 95000 95000 - - -";
    let end = "8/12:00 8 1 0 0 - - 95000 - cancelled -";
    let cut = |news: &[News]| {
        news.iter()
            .all(|one| one.cut.as_deref() == Some("cut-to-cash"))
    };

    let filled = news(&[resting, part, rest]);
    let asked = Some(0.05);
    assert_eq!(
        sizes(&filled),
        [
            (Some(0.022), asked, Outcome::Filled),
            (Some(0.02), asked, Outcome::PartlyFilled)
        ]
    );
    assert!(cut(&filled), "the cut and what was asked for stay with it");
    let ended = news(&[resting, part, end]);
    assert_eq!(sizes(&ended)[0], (Some(0.022), asked, Outcome::Ended));
    assert_eq!(ended[0].reason.as_deref(), Some("cancelled"));
    assert!(cut(&ended));
    let other = news(&[resting, "8/12:00 8 2 0 0 0.1 - - - late -"]);
    let refused = (None, Some(0.1), Outcome::EndedAtOnce);
    assert_eq!(sizes(&other), [refused], "another order");
    assert_eq!(other[0].cut, None);

    let newest = news(&[
        "8/09:00 8 1 0 -1 -1 - - 9 - -",
        "8/10:00 8 1 -1 -3 -4 9 - 9 - -",
    ]);
    let grown = (Some(-1.0), Some(-4.0), Outcome::PartlyFilled);
    assert_eq!(
        sizes(&newest),
        [grown],
        "the newest size that was asked for"
    );
    let untold = news(&["8/10:00 8 1 - 0 1 9 - 9 - -", "8/10:01 8 1 1 - 1 9 - 9 - -"]);
    let outcomes: Vec<Outcome> = untold.iter().map(|one| one.outcome).collect();
    assert_eq!(outcomes, [Outcome::Untold; 2]);
}

#[test]
fn news_are_the_newest_five_hundred_however_many_rows_there_are() {
    let mut rows = vec!["7/09:00 7 5000 0 0.3 0.3 - 9 - - -".to_owned()];
    rows.extend((0..1_250).map(|id| {
        let (hour, minute) = (id / 120, id / 2 % 60);
        format!("8/{hour:02}:{minute:02} 7 {id} 0.01 0 0.01 9 9 - - -")
    }));
    rows.push("9/13:00 7 5000 0 0 0.3 - 9 - cancelled -".to_owned());
    let found = news(&rows.iter().map(String::as_str).collect::<Vec<_>>());
    assert_eq!(found.len(), 500);
    assert_eq!(sizes(&found)[0], (Some(0.3), Some(0.3), Outcome::Ended));
    let ids = |index: usize| found[index].order.unwrap().1;
    assert_eq!((ids(1), ids(499)), (1_249, 751));
}

#[test]
fn rows_that_join_are_read_once_and_a_correction_again() {
    let early = "8/09:00 8 1 0 0.3 0.3 - 9 - - -";
    let end = "8/11:00 8 1 0 0 0.3 - 9 - cancelled -";
    let mut account = Account::empty();
    let mut reader = Reader::default();
    account.hand_fills = data(FILLS, &[early]);
    account.give(&mut reader);
    assert_eq!(reader.0.news, []);
    account.hand_fills = data(FILLS, &[early, end]);
    account.join(3, data(FILLS, &[end]), &mut reader);
    assert_eq!(
        sizes(&reader.0.news),
        [(Some(0.3), Some(0.3), Outcome::Ended)]
    );
    account.hand_fills = data(FILLS, &[end]);
    account.give_only(3, &mut reader);
    assert_eq!(
        sizes(&reader.0.news),
        [(None, Some(0.3), Outcome::EndedAtOnce)]
    );
    account.fills = data(FILLS, &["8/11:00 8 9 1 0 1 9 9 - - -"]);
    account.give_only(2, &mut reader);
    let by_hand: Vec<bool> = reader.0.news.iter().map(|one| one.by_hand).collect();
    assert_eq!(by_hand, [true, false]);
    account.give_nothing(&mut reader);
    account.give_bars(&mut reader);
    assert_eq!(reader.0.news.len(), 2);
}

#[test]
fn rows_that_look_the_same_are_counted_from_the_oldest() {
    let fill = |time: &str, price: &str| format!("{time} 9 1 0.1 0 0.1 {price} - - - -");
    let copies = |rows: &[String]| {
        let news = news(&rows.iter().map(String::as_str).collect::<Vec<_>>());
        news.iter().rev().map(|one| one.copy).collect::<Vec<_>>()
    };
    let same = |price| fill("9/13:02", price);
    assert_eq!(copies(&[same("90000"), same("91000")]), [0, 0]);
    let rows = [same("90000"), same("91000"), same("90000"), same("90000")];
    assert_eq!(copies(&rows), [0, 0, 1, 2]);
    assert_eq!(copies(&[same("90000"), fill("9/13:03", "90000")]), [0, 0]);
    // What tells two apart: the input, the order, the time, the size, what is left and the price.
    let rows = [
        "9/13:02 9 1 0.1 0 1 5 - - - -",
        "9/13:02 9 2 0.1 0 1 5 - - - -",
        "9/13:02 8 1 0.1 0 1 5 - - - -",
        "9/13:02 9 1 0.2 0 1 5 - - - -",
        "9/13:02 9 1 0.1 1 1 5 - - - -",
    ];
    assert!(news(&rows).iter().all(|one| one.copy == 0));
}

#[test]
fn a_name_is_an_orders_only_if_all_it_says_is_the_same() {
    let name = Name {
        by_strategy: Some(true),
        time: 5,
        id: Some(1),
    };
    let open = Name {
        by_strategy: None,
        ..name
    };
    assert!(name.is(name) && name.is(open) && open.is(name));
    let by_hand = Some(false);
    let others = [
        Name {
            by_strategy: by_hand,
            ..name
        },
        Name { time: 6, ..name },
        Name {
            id: Some(2),
            ..name
        },
        Name { id: None, ..name },
    ];
    assert!(others.iter().all(|other| !name.is(*other)));
    assert!(
        !others[3].is(others[3]),
        "one without an id is no known order"
    );
}

#[test]
fn an_order_without_an_answer_comes_first_and_only_once() {
    let mut account = Account::empty();
    let columns = "time id remaining strategy";
    account.orders = data(columns, &["1 1 0.5 no", "1 2 0.3 no", "1 3 0.1 no"]);
    let books = read(&account);
    // The app knows what it sent, and of the second the broker says more.
    let sent = |id| Order {
        name: Name {
            id: Some(id),
            ..books.orders[1].name
        },
        remaining: Some(0.4),
        ..Order::default()
    };
    let ids = |orders: Vec<Order>| {
        let orders = orders.into_iter();
        let orders = orders.map(|order| (order.name.id, order.remaining, order.is_unknown));
        orders.collect::<Vec<_>>()
    };
    assert_eq!(
        ids(books.orders_with(&[sent(9), sent(2)])),
        [
            (Some(9), Some(0.4), true),
            (Some(2), Some(0.3), true),
            (Some(1), Some(0.5), false),
            (Some(3), Some(0.1), false),
        ]
    );
    assert_eq!(books.orders_with(&[]), books.orders);
}

#[test]
fn the_broker_mentions_an_order_that_rests_or_that_it_has_news_of() {
    let mut account = Account::empty();
    account.orders = data("time id remaining strategy", &["9/13:02 1 0.5 yes"]);
    account.hand_fills = data(FILLS, &["9/13:03 9/13:03 7 0 0 0.05 - 95400 - no-cash -"]);
    account.fills = data(FILLS, &["9/13:03 9/13:03 5 0 0 0.05 - 95400 - no-cash -"]);
    let books = read(&account);
    let mentions = |by_strategy, at: &str, id| {
        books.mentions(Name {
            by_strategy: Some(by_strategy),
            time: time(at).0,
            id: Some(id),
        })
    };
    assert!(mentions(true, "9/13:02", 1) && mentions(false, "9/13:03", 7));
    assert!(mentions(true, "9/13:03", 5) && !mentions(false, "9/13:03", 5));
    let others = [
        mentions(false, "9/13:02", 1),
        mentions(true, "9/13:03", 7),
        mentions(true, "9/13:03", 1),
        mentions(false, "9/13:03", 8),
        mentions(false, "9/13:02", 7),
    ];
    assert_eq!(others, [false; 5]);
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

fn ready(lines: &[&str]) -> Market {
    let Ok(Some(Broker::Ready(market))) = markets::read(&market(lines)) else {
        panic!("{lines:?}");
    };
    market
}

#[test]
fn the_app_says_whether_the_account_is_read() {
    let read = |line: &str| markets::read(&market(&[LIVE[0], line])).unwrap().unwrap();
    assert_eq!(read("key-needed"), Broker::KeyNeeded);
    assert_eq!(read("unreadable"), Broker::Unreadable);
    assert_eq!(read("in-use"), Broker::InUse);
    assert_eq!(read("loading|long"), Broker::Loading);
    assert_eq!(read("loading"), Broker::Unknown);
    assert_eq!(Broker::default(), Broker::Unknown);
    let other = AppData {
        name: "news.1".into(),
        data: Vec::new(),
    };
    assert_eq!(markets::read(&other), Ok(None), "for another panel");
    assert!(ready(&LIVE).is_connected);
}

#[test]
fn rows_from_before_the_market_was_connected_are_of_another() {
    let of = |since: &str| Broker::Ready(ready(&[LIVE[0], since]));
    assert_eq!(ready(&[LIVE[0], "since|500"]).since, Some(Timestamp(500)));
    let account = Account::paper();
    let mut reader = Reader::default();
    let is_own = |reader: &Reader, since: &str| {
        let broker = of(since);
        let with = broker.with(&reader.0);
        assert!(*with == broker || *with == Broker::Loading);
        *with == broker
    };
    assert!(!is_own(&reader, "since|0"), "there are none");
    account.give_at(Timestamp(500), &mut reader, true);
    // More of the same rows don't make them another's.
    account.give_at(Timestamp(700), &mut reader, false);
    let seen =
        ["since|499", "since|500", "since|501", "since|700"].map(|line| is_own(&reader, line));
    assert_eq!(seen, [true, true, false, false]);
    for nothing in ["since|", "since|soon"] {
        assert!(!is_own(&reader, nothing), "{nothing}");
    }
    account.give_at(Timestamp(701), &mut reader, true);
    assert!(is_own(&reader, "since|700"));
    // Why there is no account stays as it is.
    let others = [
        Broker::Unknown,
        Broker::Missing,
        Broker::KeyNeeded,
        Broker::Loading,
        Broker::Unreadable,
    ];
    for broker in others {
        assert_eq!(broker.with(&Books::default()), &broker);
    }
}

#[test]
fn an_account_is_ready_once_it_says_what_is_held_what_rests_and_what_an_order_may_be() {
    let broker = Broker::Ready(ready(&LIVE));
    let is_ready = |account: &Account| {
        let mut reader = Reader::default();
        account.give(&mut reader);
        *broker.with(&reader.0) == broker
    };
    let whole = Account::paper();
    let without: [bool; 6] = std::array::from_fn(|index| is_ready(&whole.without(index)));
    assert_eq!(without, [false, false, true, true, false, true]);
    assert!(is_ready(&whole) && !is_ready(&Account::unsaid()));
    let mut untold = Account::paper();
    untold.terms = data(TERMS, &[]);
    assert!(!is_ready(&untold), "there is no row of it");
    untold.terms = data("time taker_fee", &["1 -"]);
    assert!(is_ready(&untold), "it says that it doesn't know");
}

#[test]
fn the_app_says_the_time_zone_and_the_orders_without_an_answer() {
    let zone = ready(&[
        LIVE[0],
        "offset|7|3600",
        "offset|1765065600|7200",
        "offset|x|1",
    ])
    .zone;
    let change = achart_sdk::view::OffsetChange {
        at: Timestamp(1_765_065_600_000_000_000),
        offset_seconds: 7_200,
    };
    assert_eq!(zone, ZoneOffsets::new(3_600, vec![change]).unwrap());
    assert_eq!(ready(&LIVE).zone, ZoneOffsets::new(0, Vec::new()).unwrap());

    let unknown = ready(&[
        LIVE[0],
        "unknown|1765285320000000000|9|-0.05||95800",
        "unknown|5|1|2|3|4|strategy",
        "unknown|soon|9|0.05|95800",
        "unknown|5|9|inf|95800",
    ])
    .unknown;
    assert_eq!(unknown.len(), 2, "a damaged line is none");
    let order = |by_strategy, (time, id), size, limit, stop| Order {
        name: Name {
            by_strategy: Some(by_strategy),
            time,
            id: Some(id),
        },
        remaining: Some(size),
        prices: Some(Prices { limit, stop }),
        ..Order::default()
    };
    let at = time("9/13:02").0;
    assert_eq!(
        unknown[0],
        order(false, (at, 9), -0.05, None, Some(95_800.0))
    );
    assert_eq!(unknown[1], order(true, (5, 1), 2.0, Some(3.0), Some(4.0)));
}

#[test]
fn a_number_is_written_as_it_is() {
    assert_eq!([exact(0.25, 0), exact(0.25, 4)], ["0.25", "0.2500"]);
    assert_eq!([exact(1_200.0, 0), exact(1_200.0, 1)], ["1,200", "1,200.0"]);
    assert_eq!(exact(0.300_000_000_000_000_04, 0), "0.3");
    assert_eq!(exact(-0.000_04, 2), "\u{2212}0.00004");
    assert_eq!(exact(0.000_000_000_012, 0), "0.000000000012");
    assert_eq!(
        exact(-0.000_000_000_000_012, 2),
        "\u{2212}0.00000000000001",
        "never 0"
    );
    assert_eq!(exact(1_234.000_000_000_5, 0), "1,234.0000000005");
    assert_eq!(
        [0, 12].map(|least| exact(95_060.3, least)),
        ["95,060.3", "95,060.300000000000"]
    );
    assert_eq!(exact(95_060.3_f64.next_up(), 1), "95,060.3");
    assert_eq!(exact(0.0, 2), "0.00");
    assert_eq!(exact(0.123_456_789, 9), "0.123456789");
    let needed = [0.0, 5.0, 0.25, 0.123_456_78, 1e-12].map(needed_decimals);
    assert_eq!(needed, [0, 0, 2, 8, 12]);
    let sure = [0.0, 9.9, -95_060.3, 123_456_789_012_345.0, 1e15].map(sure_decimals);
    assert_eq!(sure, [12, 12, 10, 0, 0]);
    let written = |least, most| with_decimals(1_234.567_890_123_456, least, most);
    assert_eq!(written(4, 12), "1,234.567890123456");
    assert_eq!([written(4, 0), written(0, 0)], ["1,234.5679", "1,235"]);
    let round = [(0, 4), (2, 4), (4, 4)].map(|(least, most)| with_decimals(1_200.0, least, most));
    assert_eq!(round, ["1,200", "1,200.00", "1,200.0000"]);
}

#[test]
fn a_sum_has_no_more_digits_than_it_can() {
    assert_eq!(exact(add(0.1, 0.2), 0), "0.3");
    assert_eq!(exact(add(68_137_778.7, -68_060_380.8), 0), "77,397.9");
    assert_eq!(exact(add(-0.5, 0.25), 0), "\u{2212}0.25");
    assert_eq!(exact(add(1.0, 0.000_000_01), 0), "1.00000001");
}

#[test]
fn money_has_its_sign_and_its_decimals() {
    let written = |quote: &str| money(-50_000.0, quote);
    let signs = ["USD", "EUR", "GBP", "JPY"].map(written);
    assert_eq!(signs[0], "\u{2212}$50,000.00");
    assert_eq!(signs[1], "\u{2212}\u{20ac}50,000.00");
    assert_eq!(signs[2], "\u{2212}\u{a3}50,000.00");
    assert_eq!(signs[3], "\u{2212}\u{a5}50,000");
    for quote in ["CHF", "CAD", "AUD", "USDT", "USDC", "DAI"] {
        assert_eq!(written(quote), format!("\u{2212}50,000.00 {quote}"));
    }
    assert_eq!(written("KRW"), "\u{2212}50,000 KRW");
    assert_eq!(written("BTC"), "\u{2212}50,000.00000000 BTC");
    assert_eq!(money(-0.001, "USD"), "$0.00", "no minus on nothing");
    assert_eq!(amount(-1.0, "USD"), "\u{2212}1.00");
}

#[test]
fn a_plus_stands_only_before_more_than_nothing() {
    let signed = |value: f64| with_sign(value, percentage(value));
    let signed = [1.5, -1.5, 0.001, 0.0].map(signed);
    assert_eq!(signed, ["+1.50%", "\u{2212}1.50%", "0.00%", "0.00%"]);
    assert!(is_zero("$0.00") && !is_zero("0.90") && !is_zero("0.10"));
    let locale = locale();
    let when = time("9/13:02");
    let zone = ZoneOffsets::new(0, Vec::new()).unwrap();
    let parts = achart_sdk::view::TimeParts::MonthAndDay;
    assert_eq!(locale.time(when, &zone, parts), "9 Dec");
    let clock = achart_sdk::view::TimeParts::Clock(achart_sdk::view::ClockPrecision::Minute);
    assert_eq!(locale.time(when, &zone, clock), "13:02");
}

#[test]
fn every_word_of_the_engines_has_ours() {
    let stopped = [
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
        ("exchange", ""),
    ];
    let cut = [
        ("cut-to-cash", "Cut to cash"),
        ("cut-to-free", "Cut to holdings"),
    ];
    let ended = [
        ("cancelled", "Cancelled"),
        ("replaced", "Replaced"),
        ("expired", "Expired"),
        ("flat", "Position closed"),
        ("partner-filled", "Other exit filled"),
        ("reset", "Reset"),
    ];
    let is = |words: &[(&str, &'static str)], what: What| {
        let mut words = words.iter();
        words.all(|&(word, ours)| {
            known(Some(word)) == Some((what, ours)) && is_cut(word) == (what == What::CutDown)
        })
    };
    assert!(is(&stopped, What::Stopped) && is(&cut, What::CutDown) && is(&ended, What::Ended));
    assert_eq!([known(None), known(Some("new-word"))], [None, None]);
}

#[test]
fn an_order_that_never_rested_was_refused_unless_it_says_how_it_ended() {
    let one = |reason: &str| news(&[&format!("8 8 1 0 0 0.05 - 9 - {reason} -")]).remove(0);
    let rested = |reason: &str| {
        let resting = "7 8 1 0 0.05 0.05 - 9 - - -";
        news(&[resting, &format!("8 8 1 0 0 0.05 - 9 - {reason} -")]).remove(0)
    };
    let says = |news: News| (is_refusal(&news), is_new_order(&news));
    for word in ["late", "new-word", "cut-to-free"] {
        assert_eq!(says(one(word)), (true, true), "{word}");
        assert_eq!(says(rested(word)), (false, false), "{word}");
    }
    assert_eq!(
        says(one("expired")),
        (false, true),
        "a new order all the same"
    );
    assert_eq!(says(rested("expired")), (false, false));
    assert_eq!(says(one("cancelled")), (false, false));
    assert_eq!(says(one("-")), (false, false));
}

#[test]
fn a_stop_that_the_broker_made_ended_and_was_never_refused() {
    let columns = "time order id quantity remaining asked reason of";
    let one = |row: &str| {
        let mut account = Account::empty();
        account.hand_fills = data(columns, &[row]);
        let news = read(&account).news.remove(0);
        (is_refusal(&news), is_new_order(&news))
    };
    let (ended, refused) = ((false, true), (true, true));
    // Its id is the entry's and 2^32, and it has the entry's time.
    assert_eq!(
        one("8/10:00 8/09:00 4294967296 0 0 -0.05 nothing-free 8/09:00"),
        ended
    );
    let moved = one("8/10:00 8/09:30 4294967296 0 0 -0.05 nothing-free 8/09:00");
    assert_eq!(moved, refused, "one that was to take its place");
    let own = one("8/10:00 8/09:00 4294967295 0 0 -0.05 nothing-free 8/09:00");
    assert_eq!(own, refused, "a stop placed by itself");
    let untold = one("8/10:00 8/09:00 4294967296 0 0 -0.05 nothing-free -");
    assert_eq!(untold, refused, "a broker that doesn't say");
}

#[test]
fn the_exchanges_own_words_are_plain_text_on_one_line() {
    assert_eq!(one_line(" a\u{7}b \n\t c "), "a b c");
    assert_eq!(
        one_line("\u{e4}\u{a0}\u{4fdd}\u{8a3c}!"),
        "\u{e4} \u{4fdd}\u{8a3c}!"
    );
    let marks = "\u{ad}\u{34f}\u{61c}\u{180e}\u{200b}\u{200f}\u{202a}\u{202e}\u{2060}\u{206f}\u{feff}\u{fff9}\u{fffb}\u{e0000}\u{e007f}";
    assert_eq!(one_line(&format!("a{marks}b")), "ab");
}

#[test]
fn a_number_is_written_as_the_app_writes_it() {
    let mut rng = Rng::new(3);
    let mut values = vec![
        0.125, 0.375, 2.5, 0.5, 1.005, 24_157.975, -0.004, -0.0, 999.995, 1e14,
    ];
    for _ in 0..10_000 {
        let size = f64::from_str(&format!("1e{}", rng.next_u64() % 28)).unwrap() / 1e13;
        let value = (rng.next_f64() - 0.5) * size;
        // An `f64` has 15 digits for sure. What it has after them the two may read in another way.
        values.extend(
            [format!("{value:.14e}"), format!("{:.4}", value % 1e9)]
                .map(|text| f64::from_str(&text).unwrap()),
        );
    }
    for value in values {
        for decimals in [0, 1, 2, 5, 8, 9] {
            let format = NumberFormat {
                precision: Precision::Decimals(decimals),
                unit: Unit::None,
                notation: Notation::Standard,
                min_decimals: 0,
            };
            let app = locale().number(Some(value), &format);
            assert_eq!(number(value, decimals), app, "{value:e} {decimals}");
        }
    }
}

#[test]
fn a_half_goes_up_and_a_number_gets_its_zeros_and_commas() {
    let written = [
        (0.125, 2),
        (-0.375, 2),
        (24_157.975, 2),
        (999.5, 0),
        (1e6, 0),
        (123_456.0, 1),
        (0.049, 1),
        (1e18, 0),
    ];
    assert_eq!(
        written.map(|(value, decimals)| number(value, decimals)),
        [
            "0.13",
            "\u{2212}0.38",
            "24,157.97",
            "1,000",
            "1,000,000",
            "123,456.0",
            "0.0",
            "1,000,000,000,000,000,000"
        ]
    );
    assert_eq!(number(f64::NAN, 2), locale().missing);
    // Past the 15th digit nothing is sure, and nothing is lost.
    assert_eq!(needed_decimals(1e-14), 14);
    assert_eq!(needed_decimals(8.99e30), 0);
}

#[test]
fn a_number_that_no_market_has_reads_as_none() {
    let read = |value: f64| numbers::read(value);
    let most = 9_007_199_254_740_992_f64;
    assert_eq!(
        [most, -most, f64::INFINITY, f64::NAN, 1e300].map(read),
        [None; 5]
    );
    assert_eq!(
        [-most.next_down(), 0.25].map(read),
        [Some(-most.next_down()), Some(0.25)]
    );
    assert_eq!([1e-18, -1e-18].map(read), [Some(1e-18), Some(-1e-18)]);
    assert_eq!([9.9e-19, -5e-324, 0.0].map(read), [Some(0.0); 3]);
}

#[test]
fn the_exchanges_own_words_end_after_two_hundred_letters() {
    let message = |text: &str| {
        let row = format!("9/13:02 9 1 0.1 0 0.1 5 - - - {text}");
        news(&[&row]).remove(0).message.unwrap()
    };
    let [whole, longer] = [200, 201].map(|letters| "\u{20ac}".repeat(letters));
    assert_eq!(message(&whole), whole);
    assert_eq!(message(&longer), whole);
    assert_eq!(message(&"a".repeat(201)), "a".repeat(200));
}

#[test]
fn numbers_mix_into_one_that_tells_them_apart() {
    assert_eq!(mixed([]), 0xcbf2_9ce4_8422_2325);
    assert_eq!(mixed([1, 2]), 0xb819_e426_3c62_9397);
    let all = (0..100).flat_map(|one| (0..100).map(move |other| mixed([one, other])));
    let all: std::collections::BTreeSet<u64> = all.collect();
    assert_eq!(all.len(), 10_000);
}
