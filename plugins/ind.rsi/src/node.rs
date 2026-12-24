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

/// The most rows one update works out, which takes about 12 of the 100 million fuel the host pays
/// for in a request. Reading the input takes about 147 a row more, and all of it comes with the
/// first update. So the most bars the index can start on is about 600,000, and a year of 1-minute
/// bars is 525,600.
const ROWS_PER_UPDATE: usize = 20_000;

/// The relative strength index of one column.
///
/// A row without a value has no index, and the next one carries on from the last value before it.
/// The first index is on value `length + 1`.
///
/// Each value depends on all the ones before it. The node keeps the maths as it was before the
/// last row, so a new bar or a change of the forming one costs a row or two, and a change further
/// back works out every row again. It works through many rows in pieces, one an update, and asks
/// the graph to update it again until it has them all.
#[derive(Debug)]
pub(crate) struct RelativeStrength {
    source: String,
    /// The maths before any row.
    empty: Rsi,
    /// The maths after the first `settled_rows` rows: as a rule all but the last, which may still
    /// change, and every one after a piece or once a last row was taken out.
    settled: Rsi,
    settled_rows: usize,
    /// The value of each row sent, `None` where it has none.
    values: Vec<Option<f64>>,
    /// Where the output rows sent end, `None` while none were.
    sent_end: Option<SentEnd>,
    /// Whether the input has more rows than the pieces so far.
    in_pieces: bool,
    /// How many rows the input had at the last update, which its changes count from.
    input_rows: usize,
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
            in_pieces: false,
            input_rows: 0,
        })
    }

    /// Works out the rows of `column` from `first` on, starting over if the kept maths is already
    /// past it, and at most [`ROWS_PER_UPDATE`]. Returns the row it stopped before.
    fn work_out_from(&mut self, first: usize, column: Source<'_>) -> usize {
        if first < self.settled_rows {
            self.settled = self.empty.clone();
            self.settled_rows = 0;
        }
        self.values.truncate(self.settled_rows);
        let rows = column.values.len();
        let end = rows.min(self.settled_rows.saturating_add(ROWS_PER_UPDATE));
        while self.settled_rows < end {
            let value = column.get(self.settled_rows);
            if self.settled_rows + 1 == rows {
                self.values.push(self.settled.peek(value));
                break;
            }
            self.values.push(self.settled.push(value));
            self.settled_rows += 1;
        }
        end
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
        let input_rows = std::mem::replace(&mut self.input_rows, column.values.len());
        let first_changed = if context.starting_over() {
            None
        } else {
            // Between two pieces the bar that ticks is past the rows sent, so nothing starts over.
            first_changed_row(input_rows, input.changes).map(|first| first.min(sent))
        };
        let first = first_changed.unwrap_or(0).min(times.len());
        let end = self.work_out_from(first, column);
        let times = times.get(..end).unwrap_or_default();
        // A piece that ends before the first changed row leaves out those sent after it.
        let first = first.min(end);
        let rows = self.rows_from(first, times, &column.column.meta)?;
        let sent_end = std::mem::replace(&mut self.sent_end, SentEnd::of_times(times));
        let has_more = end < column.values.len();
        // The rows of a piece are history, and only a revise says so.
        let is_piece = std::mem::replace(&mut self.in_pieces, has_more) || has_more;
        if has_more {
            context.update_again();
        }
        let changes = if first_changed.is_none() {
            vec![Change::Reset(rows)]
        } else if is_piece {
            vec![Change::Revise {
                rows: first..sent,
                with: rows,
            }]
        } else {
            changes_from_row(first, sent, rows, sent_end)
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
