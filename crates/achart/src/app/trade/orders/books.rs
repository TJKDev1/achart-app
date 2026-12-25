//! What a paper broker's rows say of an order.

use achart_core::{ColumnValues, Dataset, NodeId, Timestamp};
use achart_desktop::{Host, NewOrder, OrderName};

use super::words::{Became, known, name_of};

/// The broker's lists of what rests and of what became of each order.
#[derive(Clone, Copy, Debug)]
pub(super) struct Books<'a> {
    open: Option<&'a Dataset>,
    /// The news of the orders by hand, then those of a strategy's.
    news: [Option<&'a Dataset>; 2],
}

/// An order that rests.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Resting {
    pub(super) name: OrderName,
    /// Below 0 for a sale.
    pub(super) size: f64,
    pub(super) limit: Option<f64>,
    pub(super) stop: Option<f64>,
    pub(super) closes: bool,
    /// Whether it came with another order, as its stop or its target.
    is_exit: bool,
}

impl Resting {
    /// What it is for, as the user would place it.
    pub(super) fn as_new(&self) -> NewOrder {
        NewOrder {
            limit: self.limit,
            stop: self.stop,
            closes: self.closes,
            ..NewOrder::market(self.size)
        }
    }

    /// What the app calls it: `stop` or `target` if it came with another order, or as [`name_of`].
    pub(super) fn word(&self) -> String {
        match (self.is_exit, self.stop) {
            (true, Some(_)) => "stop".to_owned(),
            (true, None) => "target".to_owned(),
            (false, _) => name_of(self.size, self.limit, self.stop),
        }
    }
}

impl<'a> Books<'a> {
    /// Those of `broker`. Without any if it isn't there or hasn't said anything.
    pub(super) fn of(host: &'a Host, broker: NodeId) -> Self {
        let output = |port| host.graph().output(port);
        match host.broker_ports(broker) {
            Ok(ports) => Self {
                open: output(ports.open_orders),
                news: [output(ports.hand_fills), output(ports.fills)],
            },
            Err(_) => Self {
                open: None,
                news: [None; 2],
            },
        }
    }

    /// The orders that rest.
    pub(super) fn open(&self) -> impl Iterator<Item = Resting> + use<'a> {
        let open = self.open;
        let rows = 0..open.map_or(0, Dataset::row_count);
        rows.filter_map(move |row| {
            let open = open?;
            Some(Resting {
                name: OrderName {
                    strategy: flag(open, "strategy", row)?,
                    time: time(open, "time", row)?,
                    id: whole(open, "id", row)?,
                },
                size: number(open, "remaining", row)?,
                limit: number(open, "limit", row),
                stop: number(open, "stop", row),
                closes: flag(open, "closes", row).unwrap_or_default(),
                is_exit: time(open, "of", row).is_some(),
            })
        })
    }

    /// What became of the order `name`, if a row says so. One that rests now does, whatever an older
    /// row says of it.
    pub(super) fn became(&self, name: OrderName) -> Option<Became> {
        if let Some(rests) = self.open().find(|order| order.name == name) {
            return Some(Became::Rests(rests.size));
        }
        let [by_hand, strategys] = self.news;
        let news = if name.strategy { strategys } else { by_hand }?;
        let is_it = |row: &usize| {
            time(news, "order", *row) == Some(name.time) && whole(news, "id", *row) == Some(name.id)
        };
        let rows: Vec<_> = (0..news.row_count()).filter(is_it).collect();
        let &last = rows.last()?;
        if number(news, "remaining", last)? != 0.0 {
            return None;
        }
        let filled = rows.iter().filter_map(|&row| number(news, "quantity", row));
        let filled: f64 = filled.sum();
        if filled != 0.0 {
            return Some(Became::Filled(filled));
        }
        let (is_end, why) = known(text(news, "reason", last).unwrap_or_default());
        // The broker made it itself, so it never refused it.
        let is_exit = time(news, "of", last).is_some();
        Some(if is_end || is_exit {
            Became::Ended(why)
        } else {
            Became::Refused(why)
        })
    }
}

/// The values of the column `name` of `rows`, if `row` has one there.
fn values<'a>(rows: &'a Dataset, name: &str, row: usize) -> Option<&'a ColumnValues> {
    let column = rows.column(name)?;
    column.is_valid(row).then_some(&column.values)
}

fn number(rows: &Dataset, name: &str, row: usize) -> Option<f64> {
    match values(rows, name, row)? {
        ColumnValues::F64(values) => values.get(row).copied(),
        ColumnValues::Timestamp(_)
        | ColumnValues::I64(_)
        | ColumnValues::Bool(_)
        | ColumnValues::Str(_) => None,
    }
}

fn whole(rows: &Dataset, name: &str, row: usize) -> Option<i64> {
    match values(rows, name, row)? {
        ColumnValues::I64(values) => values.get(row).copied(),
        ColumnValues::Timestamp(_)
        | ColumnValues::F64(_)
        | ColumnValues::Bool(_)
        | ColumnValues::Str(_) => None,
    }
}

fn time(rows: &Dataset, name: &str, row: usize) -> Option<Timestamp> {
    match values(rows, name, row)? {
        ColumnValues::Timestamp(values) => values.get(row).copied(),
        ColumnValues::F64(_)
        | ColumnValues::I64(_)
        | ColumnValues::Bool(_)
        | ColumnValues::Str(_) => None,
    }
}

fn flag(rows: &Dataset, name: &str, row: usize) -> Option<bool> {
    match values(rows, name, row)? {
        ColumnValues::Bool(values) => values.get(row).copied(),
        ColumnValues::Timestamp(_)
        | ColumnValues::F64(_)
        | ColumnValues::I64(_)
        | ColumnValues::Str(_) => None,
    }
}

fn text<'a>(rows: &'a Dataset, name: &str, row: usize) -> Option<&'a str> {
    match values(rows, name, row)? {
        ColumnValues::Str(values) => values.get(row),
        ColumnValues::Timestamp(_)
        | ColumnValues::F64(_)
        | ColumnValues::I64(_)
        | ColumnValues::Bool(_) => None,
    }
}

/// The number in the last row of the column `name`, in whichever output of `broker` has one.
pub(super) fn last_number(host: &Host, broker: NodeId, name: &str) -> Option<f64> {
    let graph = host.graph();
    let places = 0..graph.outputs(broker)?.len();
    let mut outputs = places.filter_map(|place| graph.output(broker.output(place)));
    outputs.find_map(|rows| number(rows, name, rows.row_count().checked_sub(1)?))
}
