use std::cell::RefCell;
use std::rc::Rc;

use super::*;

const TERMS: Terms = Terms {
    min_size: 50.0,
    min_value: None,
    size_step: 0.01,
    price_step: 0.5,
};

fn kraken(pair: &str) -> MarketTerms {
    MarketTerms::new(pair.to_owned())
}

/// The only row of the only change in `changes`, and whether it is a reset.
fn only(changes: &[Change]) -> (bool, &Dataset) {
    match changes {
        [Change::Reset(row)] => (true, row),
        [Change::UpdateLast(row)] => (false, row),
        _ => panic!("a reset or a new last row, not {changes:?}"),
    }
}

fn text<'a>(row: &'a Dataset, name: &str) -> &'a str {
    let ColumnValues::Str(texts) = &row.column(name).unwrap().values else {
        panic!("{name} is no text");
    };
    texts.get(0).unwrap()
}

fn number(row: &Dataset, name: &str) -> Option<f64> {
    let ColumnValues::F64(numbers) = &row.column(name).unwrap().values else {
        panic!("{name} is no number");
    };
    Some(numbers[0]).filter(|number| !number.is_nan())
}

#[test]
fn the_market_is_named_at_once_and_its_terms_follow() {
    let mut terms = kraken("ETH/BTC");
    let start = Timestamp(7);
    let changes = terms.take_changes(true, start).unwrap();
    let (is_reset, row) = only(&changes);
    assert!(is_reset);
    assert_eq!(row.row_count(), 1);
    assert_eq!(text(row, "market"), "src.kraken:ETH/BTC");
    assert_eq!(text(row, "currency"), "BTC");
    assert_eq!(NUMBERS.map(|name| number(row, name)), [None; 4]);
    // It is the same for every pair, so there is nothing to ask.
    let exits = &row.column("exits").unwrap().values;
    assert_eq!(exits, &ColumnValues::I64(vec![1]));
    let columns = row.columns().iter().map(|column| column.name.as_str());
    let schema = market_schema();
    assert!(columns.eq(schema.columns.iter().map(|column| column.name.as_str())));

    assert_eq!(terms.take_changes(false, Timestamp(8)).unwrap(), []);
    terms.known = Some(TERMS);
    let changes = terms.take_changes(false, Timestamp(9)).unwrap();
    let (is_reset, row) = only(&changes);
    assert!(!is_reset);
    assert_eq!(text(row, "market"), "src.kraken:ETH/BTC");
    // Kraken said nothing of a smallest value.
    let numbers = [Some(50.0), None, Some(0.01), Some(0.5)];
    assert_eq!(NUMBERS.map(|name| number(row, name)), numbers);
    let time = ColumnValues::Timestamp(vec![start]);
    assert_eq!(row.column("time").unwrap().values, time);
}

#[test]
fn the_terms_are_told_once_and_again_by_a_node_that_starts_over() {
    let mut terms = kraken("BTC/USD");
    terms.known = Some(TERMS);
    for _ in 0..2 {
        let changes = terms.take_changes(true, Timestamp(7)).unwrap();
        let (is_reset, row) = only(&changes);
        assert!(is_reset);
        assert_eq!(number(row, "min_size"), Some(50.0));
        let after = terms.take_changes(false, Timestamp(8)).unwrap();
        assert_eq!(after, [], "the reset had them");
    }
}

/// Terms whose request is under way until `answer` has something.
fn asked(answer: &Rc<RefCell<Option<HttpResponse>>>) -> MarketTerms {
    let (mut terms, answer) = (kraken("BTC/USD"), Rc::clone(answer));
    terms.request = Some(Request(Box::new(move || answer.take().map(Ok))));
    terms
}

/// Kraken bans who asks too often, and an answer can take longer than the wait between two requests.
#[test]
fn nothing_is_asked_for_twice_while_a_request_is_under_way() {
    let (answer, mut rng) = (Rc::default(), Rng::new(1));
    let mut terms = asked(&answer);
    for second in 0..100 {
        let now = Timestamp(second * 1_000_000_000);
        terms.read(now, &mut rng);
        assert!(!terms.is_due(now), "after {second} s");
    }
    let now = Timestamp(100_000_000_000);
    *answer.borrow_mut() = Some(HttpResponse {
        status: 200,
        headers: Vec::new(),
        body: include_bytes!("../fixtures/asset_pair.json").to_vec(),
    });
    terms.read(now, &mut rng);
    assert_eq!(terms.known.map(|terms| terms.price_step), Some(0.1));
    assert!(!terms.is_due(now), "they are known");
    assert!(kraken("BTC/USD").is_due(now));
}

/// A source that is gone has nobody left to take the answer.
#[test]
fn a_request_ends_when_the_terms_stop() {
    let answer = Rc::default();
    let mut terms = asked(&answer);
    assert_eq!(Rc::strong_count(&answer), 2);
    terms.stop();
    assert_eq!(Rc::strong_count(&answer), 1);
}

#[test]
fn the_market_belongs_to_this_plugin() {
    let wasm = achart_host_wasmtime::build_plugin!().unwrap();
    assert_eq!(achart_host::read_manifest(&wasm).unwrap().id, SOURCE);
}

/// The engine writes nodes to its log, where an answer of Kraken's has no place.
#[test]
fn a_request_shows_nothing_of_its_answer() {
    let request = Request(Box::new(|| None));
    assert_eq!(format!("{request:?}"), "Request");
}
