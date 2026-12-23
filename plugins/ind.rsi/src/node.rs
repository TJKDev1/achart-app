//! The index as a node that updates incrementally.

use achart_indicator_maths::{Indicator as _, Rsi};
use achart_sdk::core::{
    Change, Column, ColumnMeta, ColumnSpec, ColumnType, ColumnValues, Context, Dataset, Input,
    Node, NodeError, Precision, Schema, SentEnd, Timestamp, Validity, changes_from_row,
    first_changed_row,
};

/// The output column.
pub(crate) const COLUMN: &str = "rsi";
/// The decimals the index shows, whatever its column has: it runs from 0 to 100, not in prices.
const DECIMALS: u8 = 2;

/// The relative strength index of one column.
///
/// A row without a value has no index, and the next one carries on from the last value before it.
/// The first index is on value `length + 1`.
///
/// Each value depends on all the ones before it. The node keeps the maths as it was before the
/// last row, so a new bar or a change of the forming one costs a row or two, and a change further
/// back works out every row again.
#[derive(Debug)]
pub(crate) struct RelativeStrength {
    source: String,
    /// The maths before any row.
    empty: Rsi,
    /// The maths after the first `settled_rows` rows, which is all of them but the last.
    settled: Rsi,
    settled_rows: usize,
    /// The value of each row sent, `None` where it has none.
    values: Vec<Option<f64>>,
    /// Where the output rows sent end, `None` while none were.
    sent_end: Option<SentEnd>,
}

impl RelativeStrength {
    /// The index of `source` over `length` changes.
    ///
    /// # Errors
    ///
    /// If `length` isn't one the maths takes.
    pub(crate) fn new(source: &str, length: u32) -> Result<Self, String> {
        let empty = Rsi::new(length).map_err(|error| format!("bad length: {error}"))?;
        Ok(Self {
            source: source.to_owned(),
            settled: empty.clone(),
            empty,
            settled_rows: 0,
            values: Vec::new(),
            sent_end: None,
        })
    }

    /// Works out the index of every row of `column` that the kept maths is behind on, which
    /// covers each one from row `first` on.
    fn work_out_from(&mut self, first: usize, column: Source<'_>) {
        if first < self.settled_rows {
            self.settled = self.empty.clone();
            self.settled_rows = 0;
        }
        self.values.truncate(self.settled_rows);
        let rows = column.values.len();
        while self.settled_rows < rows {
            let value = column.get(self.settled_rows);
            if self.settled_rows + 1 == rows {
                self.values.push(self.settled.peek(value));
                break;
            }
            self.values.push(self.settled.push(value));
            self.settled_rows += 1;
        }
    }

    /// The output rows from row `first` on, at `times`, under the licence of `meta`, the
    /// source's.
    fn rows_from(
        &self,
        first: usize,
        times: &[Timestamp],
        meta: &ColumnMeta,
    ) -> Result<Dataset, NodeError> {
        let times = times.get(first..).unwrap_or_default().to_vec();
        let values = self.values.get(first..).unwrap_or_default();
        // A row without a value holds 0, since NaN would make the rows unequal to themselves.
        let numbers = values.iter().map(|value| value.unwrap_or(0.0)).collect();
        let validity = Validity::from_bools(values.iter().map(Option::is_some));
        let meta = ColumnMeta {
            precision: Precision::Decimals(DECIMALS),
            licence: meta.licence,
            ..ColumnMeta::default()
        };
        Dataset::new(
            vec![
                Column::new("time", ColumnValues::Timestamp(times)),
                Column::with_validity(COLUMN, ColumnValues::F64(numbers), validity).with_meta(meta),
            ],
            Some("time"),
        )
        .map_err(|error| failed(format!("couldn't build the index's rows: {error}")))
    }
}

impl Node for RelativeStrength {
    fn inputs(&self) -> Vec<Schema> {
        vec![keyed_by_time(vec![ColumnSpec::new(
            self.source.as_str(),
            ColumnType::F64,
        )])]
    }

    fn outputs(&self) -> Vec<Schema> {
        vec![keyed_by_time(vec![
            ColumnSpec::new("time", ColumnType::Timestamp),
            ColumnSpec::new(COLUMN, ColumnType::F64),
        ])]
    }

    fn update(
        &mut self,
        context: &mut Context<'_>,
        inputs: &[Input<'_>],
    ) -> Result<Vec<Vec<Change>>, NodeError> {
        let [input] = inputs else {
            return Err(failed(format!("RSI has one input, got {}", inputs.len())));
        };
        let (times, column) = time_and_source(input.dataset, &self.source)?;
        let sent = self.values.len();
        let first_changed = if context.starting_over() {
            None
        } else {
            first_changed_row(sent, input.changes)
        };
        let first = first_changed.unwrap_or(0).min(times.len());
        self.work_out_from(first, column);
        let rows = self.rows_from(first, times, &column.column.meta)?;
        let sent_end = std::mem::replace(&mut self.sent_end, SentEnd::of_times(times));
        let changes = if first_changed.is_some() {
            changes_from_row(first, sent, rows, sent_end)
        } else {
            vec![Change::Reset(rows)]
        };
        Ok(vec![changes])
    }
}

/// The column the index reads.
#[derive(Clone, Copy)]
struct Source<'a> {
    column: &'a Column,
    values: &'a [f64],
}

impl Source<'_> {
    /// The value of `row`, or `None` if it has none.
    fn get(self, row: usize) -> Option<f64> {
        let value = *self.values.get(row)?;
        self.column.is_valid(row).then_some(value)
    }
}

/// The times of `rows` and their column called `name`. The graph checks both against
/// [`RelativeStrength::inputs`] before it wires the node.
fn time_and_source<'a>(
    rows: &'a Dataset,
    name: &str,
) -> Result<(&'a [Timestamp], Source<'a>), NodeError> {
    let Some(ColumnValues::Timestamp(times)) = rows.key().map(|key| &key.values) else {
        return Err(failed("the input has no time key".into()));
    };
    let column = rows.column(name);
    let Some((column, ColumnValues::F64(values))) = column.map(|column| (column, &column.values))
    else {
        return Err(failed(format!("the input has no numbers called `{name}`")));
    };
    Ok((times, Source { column, values }))
}

fn keyed_by_time(columns: Vec<ColumnSpec>) -> Schema {
    Schema {
        columns,
        key: Some(ColumnType::Timestamp),
        tags: Vec::new(),
    }
}

fn failed(message: String) -> NodeError {
    NodeError { message }
}
