//! The engine's own columns, whose names and types the panels have to read.

use achart_sdk::core::{Column, ColumnType, ColumnValues, Dataset, Schema, StrValues, Timestamp};
use achart_trading::{fills_schema, open_orders_schema, positions_schema, terms_schema};

use super::made::{Account, data};
use super::read;
use crate::books::{Name, Outcome, Prices, Standing, Terms, inputs};

/// A row with a value in every column of `schema`: the number of the column, counted from 1, or that
/// many nanoseconds, or its name.
fn row(schema: &Schema) -> Dataset {
    let columns = (1_u8..).zip(&schema.columns).map(|(number, column)| {
        let values = match column.column_type {
            ColumnType::F64 => ColumnValues::F64(vec![f64::from(number)]),
            ColumnType::I64 => ColumnValues::I64(vec![number.into()]),
            ColumnType::Timestamp => ColumnValues::Timestamp(vec![Timestamp(number.into())]),
            ColumnType::Bool => ColumnValues::Bool(vec![true]),
            ColumnType::Str => {
                ColumnValues::Str(StrValues::from_strs([column.name.as_str()]).unwrap())
            }
        };
        Column::new(column.name.clone(), values)
    });
    Dataset::new(columns.collect(), Some("time")).unwrap()
}

/// The number of the column `name` in `schema`.
fn number(schema: &Schema, name: &str) -> u8 {
    let at = schema.columns.iter().position(|column| column.name == name);
    u8::try_from(at.unwrap() + 1).unwrap()
}

/// An account with such a row in each output of its broker.
fn whole() -> Account {
    Account {
        positions: row(&positions_schema()),
        orders: row(&open_orders_schema()),
        fills: row(&fills_schema()),
        hand_fills: row(&fills_schema()),
        terms: row(&terms_schema()),
        bars: data("time close", &["1 1"]),
    }
}

#[test]
fn a_broker_with_the_engines_outputs_fits_the_inputs() {
    let outputs = [
        positions_schema(),
        open_orders_schema(),
        fills_schema(),
        fills_schema(),
        terms_schema(),
    ];
    let inputs = inputs();
    assert_eq!(inputs.len(), outputs.len() + 1, "and the bars");
    for (output, input) in outputs.iter().zip(&inputs) {
        assert_eq!(output.satisfies(input), Ok(()));
    }
}

#[test]
fn every_value_that_is_read_is_in_the_engines_column() {
    let books = read(&whole());
    let of = |schema: &Schema, name: &str| Some(f64::from(number(schema, name)));

    let schema = positions_schema();
    let standing = Standing {
        position: of(&schema, "position").unwrap(),
        average: of(&schema, "average"),
        free: of(&schema, "free"),
        cash: of(&schema, "cash"),
        free_cash: of(&schema, "free_cash"),
    };
    assert_eq!(books.standing, Some(standing));

    let schema = terms_schema();
    let terms = Terms {
        taker_fee: of(&schema, "taker_fee"),
        maker_fee: of(&schema, "maker_fee"),
        slippage: of(&schema, "slippage"),
        min_size: of(&schema, "min_size"),
        min_value: of(&schema, "min_value"),
        size_step: of(&schema, "size_step"),
        price_step: of(&schema, "price_step"),
        exits: Some(number(&schema, "exits").into()),
    };
    assert_eq!(books.terms, terms);

    let schema = open_orders_schema();
    let [order] = books.orders.as_slice() else {
        panic!("{:?}", books.orders);
    };
    let name = Name {
        by_strategy: Some(true),
        time: number(&schema, "time").into(),
        id: Some(number(&schema, "id").into()),
    };
    assert_eq!(order.name, name);
    let sizes = [order.remaining, order.filled];
    assert_eq!(sizes, [of(&schema, "remaining"), of(&schema, "filled")]);
    let prices = |schema: &Schema| {
        Some(Prices {
            limit: of(schema, "limit"),
            stop: of(schema, "stop"),
        })
    };
    assert_eq!(order.prices, prices(&schema));
    assert!(order.closes);
    assert_eq!(order.of, Some(number(&schema, "of").into()));
}

#[test]
fn every_fill_is_read_from_the_engines_columns() {
    let schema = fills_schema();
    let of = |name: &str| Some(f64::from(number(&schema, name)));
    let books = read(&whole());
    assert_eq!(books.news.len(), 2, "one of each input");
    for one in &books.news {
        let order = (
            number(&schema, "order").into(),
            number(&schema, "id").into(),
        );
        assert_eq!(one.order, Some(order));
        assert_eq!(one.time, Timestamp(number(&schema, "time").into()));
        assert_eq!(one.outcome, Outcome::PartlyFilled);
        let sizes = [one.size, one.remaining, one.asked, one.price];
        let names = ["quantity", "remaining", "asked", "price"];
        assert_eq!(sizes, names.map(of));
        let prices = Prices {
            limit: of("limit"),
            stop: of("stop"),
        };
        assert_eq!(one.prices, Some(prices));
        let texts = [&one.reason, &one.message].map(Option::as_deref);
        assert_eq!(texts, ["reason", "message"].map(Some));
    }
}
