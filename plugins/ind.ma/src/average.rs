//! The engine's averages as one node. This is the only module that names them, so a move of the
//! engine's maths (engine #454) changes nothing else here.

use achart_indicators::{Ema, Sma};
use achart_sdk::core::{
    Change, ColumnType, ColumnValues, Context, Dataset, Input, Node, NodeError, Schema,
};

/// The `type` of a simple average.
pub(crate) const SIMPLE: &str = "sma";
/// The `type` of an exponential average.
pub(crate) const EXPONENTIAL: &str = "ema";
/// The output column of every type.
pub(crate) const COLUMN: &str = "ma";

/// One of the engine's averages, with its values in [`COLUMN`] instead of a column named after
/// the type.
#[derive(Debug)]
pub(crate) struct Average {
    inner: Box<dyn Node>,
}

impl Average {
    /// The average of type `kind` over `length` rows of `source`.
    ///
    /// # Errors
    ///
    /// If `kind` is no type, or `length` is 0.
    pub(crate) fn new(kind: &str, source: &str, length: u32) -> Result<Self, String> {
        let inner = match kind {
            SIMPLE => Sma::new(source, length).map(boxed),
            EXPONENTIAL => Ema::new(source, length).map(boxed),
            _ => return Err(format!("`{kind}` is no type of average")),
        };
        let inner = inner.ok_or("the length must be at least one bar")?;
        Ok(Self { inner })
    }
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
        let ports = self.inner.update(context, inputs)?;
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
