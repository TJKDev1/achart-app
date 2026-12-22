//! The bars a source holds, and the changes that bring a chart up to them.
//!
//! Bars arrive from the REST history and the WebSocket in any order and overlap. [`Bars`] keeps
//! one per open time and remembers what changed since the chart last heard, so an update sends
//! the smallest changes: an append for a new bar, an update of the last row while a bar forms,
//! and a revise only when an older bar changed.
//!
//! [`Bars`] also declares how many decimals the columns show, once a history says how many
//! Kraken writes. The engine takes new column metadata only with a reset, so a change of
//! decimals sends the bars whole.

use achart_sdk::core::{
    Change, Column, ColumnMeta, ColumnSpec, ColumnType, ColumnValues, Dataset, NodeError,
    Precision, Schema, Timestamp,
};

use crate::kraken::{Bar, Ohlc};

/// The engine's bar schema, which the app's charts and indicators read: keyed by `time`, when
/// each bar opens.
pub(crate) fn bars_schema() -> Schema {
    Schema {
        columns: vec![
            ColumnSpec::new("time", ColumnType::Timestamp),
            ColumnSpec::new("open", ColumnType::F64),
            ColumnSpec::new("high", ColumnType::F64),
            ColumnSpec::new("low", ColumnType::F64),
            ColumnSpec::new("close", ColumnType::F64),
            ColumnSpec::new("volume", ColumnType::F64),
        ],
        key: Some(ColumnType::Timestamp),
        tags: Vec::new(),
    }
}

/// The bars, oldest first, each open time once.
#[derive(Clone, Debug, Default)]
pub(crate) struct Bars {
    list: Vec<Bar>,
    /// How many rows the chart has: the length when changes were last taken.
    sent: usize,
    /// The first row that changed since then, if one did.
    first_changed: Option<usize>,
    /// Whether the bars were replaced whole since then, or the decimals changed.
    replaced: bool,
    /// What the price columns declare: Auto until a history says.
    price_precision: Precision,
    /// What the volume column declares: Auto until a history has a trade.
    volume_precision: Precision,
}

impl Bars {
    pub(crate) fn last_time(&self) -> Option<Timestamp> {
        self.list.last().map(|bar| bar.time)
    }

    pub(crate) fn last(&self) -> Option<Bar> {
        self.list.last().copied()
    }

    /// The bars that open after `time`, oldest first.
    pub(crate) fn after(&self, time: Timestamp) -> Vec<Bar> {
        let first = self.list.partition_point(|bar| bar.time <= time);
        self.list.get(first..).unwrap_or_default().to_vec()
    }

    /// Puts each of `bars` in its place: a new open time adds a bar, a known one replaces it.
    /// For two bars of one time, the later in `bars` wins.
    pub(crate) fn merge(&mut self, bars: &[Bar]) {
        for &bar in bars {
            let at = match self
                .list
                .binary_search_by_key(&bar.time, |known| known.time)
            {
                Ok(at) => {
                    if self.list.get(at) == Some(&bar) {
                        continue;
                    }
                    if let Some(known) = self.list.get_mut(at) {
                        *known = bar;
                    }
                    at
                }
                Err(at) => {
                    self.list.insert(at, bar);
                    at
                }
            };
            self.first_changed = Some(self.first_changed.map_or(at, |first| first.min(at)));
        }
    }

    /// Replaces every bar with `bars`, as after a gap the history can't fill.
    pub(crate) fn replace(&mut self, bars: &[Bar]) {
        self.list.clear();
        self.merge(bars);
        self.replaced = true;
    }

    /// Declares the decimals `ohlc` gives. Prices show all that Kraken writes. Volumes show
    /// what [`volume_decimals`] picks from the first history with trades and then keep it, so
    /// a reconnect's short history doesn't change them.
    pub(crate) fn set_decimals(&mut self, ohlc: &Ohlc) {
        let Some(written) = ohlc.decimals else {
            return;
        };
        let price = Precision::Decimals(written.price);
        let volume = match self.volume_precision {
            Precision::Auto => volume_decimals(&ohlc.bars, written.volume)
                .map_or(Precision::Auto, Precision::Decimals),
            known @ (Precision::Decimals(_) | Precision::Step(_)) => known,
        };
        if (price, volume) != (self.price_precision, self.volume_precision) {
            self.price_precision = price;
            self.volume_precision = volume;
            self.replaced = true;
        }
    }

    /// The changes since they were last taken, oldest first, which bring a dataset of the bars
    /// then up to the bars now. `reset` asks for the bars whole, as a node starting over must
    /// send them.
    ///
    /// # Errors
    ///
    /// If the bars can't make a dataset, which a sorted key rules out.
    pub(crate) fn take_changes(&mut self, reset: bool) -> Result<Vec<Change>, NodeError> {
        let first = self.first_changed.take();
        let replaced = std::mem::take(&mut self.replaced);
        let sent = std::mem::replace(&mut self.sent, self.list.len());
        let len = self.list.len();
        if reset || replaced || sent == 0 {
            // A chart that has nothing yet gets a reset too, since it may have none.
            return Ok(if reset || replaced || len > 0 {
                vec![Change::Reset(self.rows(0..len)?)]
            } else {
                Vec::new()
            });
        }
        let Some(first) = first else {
            return Ok(Vec::new());
        };
        let last = sent - 1;
        Ok(if first >= sent {
            vec![Change::Append(self.rows(sent..len)?)]
        } else if first == last {
            // The bar that was forming changed, and new ones may follow it.
            let mut changes = vec![Change::UpdateLast(self.rows(last..sent)?)];
            if len > sent {
                changes.push(Change::Append(self.rows(sent..len)?));
            }
            changes
        } else {
            vec![Change::Revise {
                rows: first..sent,
                with: self.rows(first..len)?,
            }]
        })
    }

    /// The bars in `range` as a dataset of [`bars_schema`].
    fn rows(&self, range: core::ops::Range<usize>) -> Result<Dataset, NodeError> {
        let bars = self.list.get(range).unwrap_or_default();
        let column = |name, precision, value: fn(&Bar) -> f64| {
            Column::new(name, ColumnValues::F64(bars.iter().map(value).collect())).with_meta(
                ColumnMeta {
                    precision,
                    ..ColumnMeta::default()
                },
            )
        };
        let columns = vec![
            Column::new(
                "time",
                ColumnValues::Timestamp(bars.iter().map(|bar| bar.time).collect()),
            ),
            column("open", self.price_precision, |bar| bar.open),
            column("high", self.price_precision, |bar| bar.high),
            column("low", self.price_precision, |bar| bar.low),
            column("close", self.price_precision, |bar| bar.close),
            column("volume", self.volume_precision, |bar| bar.volume),
        ];
        Dataset::new(columns, Some("time")).map_err(|problem| NodeError {
            message: format!("the bars aren't a dataset: {problem}"),
        })
    }
}

/// The decimals that show the median volume of the `bars` that traded with four significant
/// digits, and at most `written`: none for thousands of DOGE, one for 167.4 BTC. Kraken writes
/// volumes with 5 or 8 decimals, too long to read in a legend. `None` if no bar traded.
fn volume_decimals(bars: &[Bar], written: u8) -> Option<u8> {
    let mut traded: Vec<f64> = bars
        .iter()
        .map(|bar| bar.volume)
        .filter(|&volume| volume > 0.0)
        .collect();
    traded.sort_unstable_by(f64::total_cmp);
    let mut scaled = *traded.get(traded.len() / 2)?;
    let mut decimals = 0;
    while scaled < 1_000.0 && decimals < written {
        scaled *= 10.0;
        decimals += 1;
    }
    Some(decimals)
}

#[cfg(test)]
mod tests;
