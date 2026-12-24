use super::*;

const TERMS: Terms = Terms {
    min_size: 50.0,
    min_value: None,
    size_step: 0.01,
    price_step: 0.5,
};

/// The rows in `change` and whether it is a reset.
fn rows(change: &Change) -> (bool, usize) {
    match change {
        Change::Reset(rows) => (true, rows.row_count()),
        Change::Append(rows) => (false, rows.row_count()),
        Change::UpdateLast(_) | Change::Revise { .. } => panic!("the terms never change"),
    }
}

#[test]
fn the_terms_are_told_once_and_again_by_a_node_that_starts_over() {
    let mut terms = MarketTerms::default();
    let told = |terms: &mut MarketTerms, reset| -> Vec<(bool, usize)> {
        let changes = terms.take_changes(reset).unwrap();
        changes.iter().map(rows).collect()
    };
    assert_eq!(told(&mut terms, true), [(true, 0)], "none are known");
    assert_eq!(told(&mut terms, false), []);
    terms.known = Some((Timestamp(7), TERMS));
    assert_eq!(told(&mut terms, false), [(false, 1)]);
    assert_eq!(told(&mut terms, false), []);
    assert_eq!(told(&mut terms, true), [(true, 1)]);
    assert_eq!(told(&mut terms, false), [], "the reset had them");
}

#[test]
fn what_kraken_doesnt_say_is_missing() {
    let mut terms = MarketTerms {
        known: Some((Timestamp(7), TERMS)),
        ..MarketTerms::default()
    };
    let changes = terms.take_changes(false).unwrap();
    let [Change::Append(rows)] = &changes[..] else {
        panic!("one row");
    };
    let ColumnValues::F64(values) = &rows.column("min_value").unwrap().values else {
        panic!("a number");
    };
    assert!(values[0].is_nan());
    assert!(
        rows.columns()
            .iter()
            .map(|column| column.name.as_str())
            .eq(terms_schema()
                .columns
                .iter()
                .map(|column| column.name.as_str()))
    );
}
