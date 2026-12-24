//! The engine's averages as one node. This is the only module that names them, so a move of the
//! engine's maths (engine #454) changes nothing else here.

use achart_indicators::{Ema, Sma};
use achart_sdk::core::{
    Change, ColumnType, ColumnValues, Context, Dataset, Input, Node, NodeError, Schema,
    first_changed_row,
};

/// The `type` of a simple average.
pub(crate) const SIMPLE: &str = "sma";
/// The `type` of an exponential average.
pub(crate) const EXPONENTIAL: &str = "ema";
/// The output column of every type.
pub(crate) const COLUMN: &str = "ma";

/// The most additions one update makes, about a third of what the host's fuel for a request
/// (100 million) pays for: an addition costs about 65. The engine's simple average sums each
/// window afresh, so 200 bars over 10,000 rows would run out in one update.
const ADDITIONS_PER_UPDATE: usize = 500_000;
/// The most additions of an update whose input changed, since reading the rows that came takes
/// about 142 fuel each. A year of 1-minute bars, 525,600 rows, leaves about 25 million, and this
/// takes about 14. So the most bars an average can start on is about 600,000.
const ADDITIONS_WITH_NEW_ROWS: usize = 200_000;
/// What a row costs besides its window, in additions.
const ROW_COST: usize = 10;

/// One of the engine's averages, with its values in [`COLUMN`] instead of a column named after
/// the type.
///
/// It hands the average a long input in pieces, one an update, and asks the graph to update it
/// again until the average has every row. The values are those of one pass.
#[derive(Debug)]
pub(crate) struct Average {
    inner: Box<dyn Node>,
    /// The rows of a window, 1 for the exponential average, which only carries its last value on.
    window: usize,
    /// How many of the input's rows the average has.
    given: usize,
    /// The rows it has while more are to come, since a node reads its whole input.
    partial: Option<Dataset>,
}

impl Average {
    /// The average of type `kind` over `length` rows of `source`.
    ///
    /// # Errors
    ///
    /// If `kind` is neither [`SIMPLE`] nor [`EXPONENTIAL`], or `length` is 0.
    pub(crate) fn new(kind: &str, source: &str, length: u32) -> Result<Self, String> {
        let (inner, window) = match kind {
            SIMPLE => (Sma::new(source, length).map(boxed), length),
            EXPONENTIAL => (Ema::new(source, length).map(boxed), 1),
            _ => return Err(format!("`{kind}` isn't a type of average")),
        };
        Ok(Self {
            inner: inner.ok_or("the length must be at least one bar")?,
            window: usize::try_from(window).map_err(|error| error.to_string())?,
            given: 0,
            partial: None,
        })
    }

    /// Where a piece of at most `additions` that starts at row `start` ends in an input of `rows`
    /// rows. The rows before the first whole window have no value, so they come with the piece
    /// after them.
    fn piece_end(&self, start: usize, rows: usize, additions: usize) -> usize {
        let first_window = self.window.saturating_sub(1);
        let piece = additions / self.window.saturating_add(ROW_COST);
        start.max(first_window).saturating_add(piece).min(rows)
    }

    /// Updates the average with as much of what changed in its input as one update may.
    fn update_inner(
        &mut self,
        context: &mut Context<'_>,
        inputs: &[Input<'_>],
    ) -> Result<Vec<Vec<Change>>, NodeError> {
        let [input] = inputs else {
            return self.inner.update(context, inputs);
        };
        let rows = input.dataset.row_count();
        // Counting from the rows the average has gives a row at or before the first one that it
        // lacks or that changed.
        let changed = if context.starting_over() {
            None
        } else {
            first_changed_row(self.given, input.changes)
        };
        let start = changed.unwrap_or(0).min(rows);
        let additions = if input.changes.is_empty() {
            ADDITIONS_PER_UPDATE
        } else {
            ADDITIONS_WITH_NEW_ROWS
        };
        let end = self.piece_end(start, rows, additions);
        if end == rows && self.partial.is_none() {
            self.given = rows;
            return self.inner.update(context, inputs);
        }
        self.update_piece(context, input.dataset, (start, end, changed.is_none()))
    }

    /// Gives the average rows `start..end` of `dataset` in place of those it has from `start`
    /// on, or in place of all of them for a `reset`.
    fn update_piece(
        &mut self,
        context: &mut Context<'_>,
        dataset: &Dataset,
        (start, end, reset): (usize, usize, bool),
    ) -> Result<Vec<Vec<Change>>, NodeError> {
        let copy = |rows| {
            dataset.copy_rows(rows).ok_or_else(|| NodeError {
                message: "a piece of the input is out of range".into(),
            })
        };
        let with = copy(start..end)?;
        let change = if reset {
            Change::Reset(with)
        } else {
            let rows = start..self.given;
            Change::Revise { rows, with }
        };
        let rows = match self.partial.take() {
            Some(mut rows) => {
                change.apply(&mut rows).map_err(|error| NodeError {
                    message: format!("couldn't add a piece of the input: {error}"),
                })?;
                rows
            }
            None => copy(0..end)?,
        };
        let changes = [change];
        let input = Input {
            dataset: &rows,
            changes: &changes,
        };
        let sent = self.given.saturating_sub(self.window.saturating_sub(1));
        let outputs = self.inner.update(context, &[input])?;
        self.given = end;
        if end < dataset.row_count() {
            self.partial = Some(rows);
            context.update_again();
        }
        Ok(outputs
            .into_iter()
            .map(|changes| as_history(changes, sent))
            .collect())
    }
}

/// `changes` to an output of `sent` rows with its appends as revises at the end. The rows of a
/// piece are history, and only a revise says so.
fn as_history(changes: Vec<Change>, sent: usize) -> Vec<Change> {
    let mut len = sent;
    changes
        .into_iter()
        .map(|change| match change {
            Change::Append(with) => {
                let rows = len..len;
                len = len.saturating_add(with.row_count());
                Change::Revise { rows, with }
            }
            Change::Revise { rows, with } => {
                len = len
                    .saturating_sub(rows.len())
                    .saturating_add(with.row_count());
                Change::Revise { rows, with }
            }
            Change::Reset(_) | Change::UpdateLast(_) => change,
        })
        .collect()
}

impl Node for Average {
    fn inputs(&self) -> Vec<Schema> {
        self.inner.inputs()
    }

    fn outputs(&self) -> Vec<Schema> {
        let mut outputs = self.inner.outputs();
        for column in outputs.iter_mut().flat_map(|schema| &mut schema.columns) {
            if column.column_type == ColumnType::F64 {
                COLUMN.clone_into(&mut column.name);
            }
        }
        outputs
    }

    fn update(
        &mut self,
        context: &mut Context<'_>,
        inputs: &[Input<'_>],
    ) -> Result<Vec<Vec<Change>>, NodeError> {
        let rename = |changes: Vec<Change>| changes.into_iter().map(renamed).collect();
        let ports = self.update_inner(context, inputs)?;
        ports.into_iter().map(rename).collect()
    }
}

fn boxed(node: impl Node + 'static) -> Box<dyn Node> {
    Box::new(node)
}

/// `change` with its values in [`COLUMN`].
fn renamed(change: Change) -> Result<Change, NodeError> {
    Ok(match change {
        Change::Reset(rows) => Change::Reset(renamed_rows(&rows)?),
        Change::Append(rows) => Change::Append(renamed_rows(&rows)?),
        Change::UpdateLast(row) => Change::UpdateLast(renamed_rows(&row)?),
        Change::Revise { rows, with } => Change::Revise {
            rows,
            with: renamed_rows(&with)?,
        },
    })
}

/// `rows` with their `f64` column, the average's values, named [`COLUMN`].
fn renamed_rows(rows: &Dataset) -> Result<Dataset, NodeError> {
    let mut columns = rows.columns().to_vec();
    for column in &mut columns {
        if matches!(column.values, ColumnValues::F64(_)) {
            COLUMN.clone_into(&mut column.name);
        }
    }
    let key = rows.key().map(|key| key.name.as_str());
    Dataset::new(columns, key).map_err(|error| NodeError {
        message: format!("couldn't name the average's column: {error}"),
    })
}
