//! The sample source's node: bars on a grid of intervals, with prices from a random walk.

use achart_sdk::core::{
    Change, Column, ColumnMeta, ColumnSpec, ColumnType, ColumnValues, Context, Dataset, Input,
    Node, NodeError, Precision, Rng, Schema, Timestamp,
};
use achart_sdk::host::source::{self, ConnectionState};

/// How the prices move from one bar to the next.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Walk {
    /// The open of the first bar, which the walk moves to the nearest tick.
    pub(crate) start: f64,
    /// The tick size: every price is a multiple of it, as on a real market, and the chart
    /// shows as many decimals as it has.
    pub(crate) tick: f64,
    /// The most a bar's close moves from its open, as a share of the open. The high and low
    /// reach up to half of that beyond the open and close.
    pub(crate) volatility: f64,
    /// The mean volume of a bar. Each bar's is from half of it to one and a half times it.
    pub(crate) volume: f64,
}

/// A source of sample bars, one per interval, each dated when it opens.
///
/// Every number comes from [`Context::rng`], so graphs with the same seed that update at the
/// same times get the same bars, and a replay can run the node again instead of reading a
/// journal.
#[derive(Clone, Debug)]
pub(crate) struct SampleBars {
    walk: Walk,
    /// The length of a bar in nanoseconds. Always positive.
    interval: i64,
    /// How many bars the first update makes. At least one.
    history: usize,
    /// Whether later updates add the bars of the intervals that started since.
    live: bool,
    last_close: f64,
    bars: Bars,
    /// Whether the node told the host it is connected. Made-up bars need no network, so it
    /// is from the first update on.
    reported: bool,
}

impl SampleBars {
    /// A source whose first bar opens at `walk.start`, on the nearest tick.
    ///
    /// `None` unless the start and the tick are positive and finite, the volatility is from 0
    /// to 0.5, the
    /// volume is finite and at least 0, the interval is positive and the history is at least
    /// one bar. No price goes below one tick.
    pub(crate) fn new(walk: Walk, interval: i64, history: usize, live: bool) -> Option<Self> {
        let valid = walk.start.is_finite()
            && walk.start > 0.0
            && walk.tick.is_finite()
            && walk.tick > 0.0
            && (0.0..=0.5).contains(&walk.volatility)
            && walk.volume.is_finite()
            && walk.volume >= 0.0
            && interval > 0
            && history >= 1;
        valid.then(|| Self {
            walk,
            interval,
            history,
            live,
            last_close: on_tick(walk.start, walk.tick),
            bars: Bars::default(),
            reported: false,
        })
    }

    /// Tells the host, once, that the source is connected, so the status bar says so. It is
    /// a host call and sends nothing over the network.
    fn report_connected(&mut self) {
        if !self.reported {
            self.reported = true;
            // Natively there's no host, and a host that refuses it changes nothing shown.
            let _reported = source::set_connection_state(ConnectionState::Connected);
        }
    }

    /// Brings the bars up to the interval open at `now`, and says which rows are new.
    fn catch_up(&mut self, now: Timestamp, rng: &mut Rng) -> Result<Added, NodeError> {
        let latest = self.open_at(now)?;
        let Some(last) = self.bars.last_time() else {
            self.fill(latest, rng)?;
            return Ok(Added::Restarted);
        };
        if !self.live || latest <= last {
            return Ok(Added::Nothing);
        }
        let missed = latest.0.abs_diff(last.0) / self.interval.unsigned_abs();
        // After a long pause, such as a computer that slept, the bars in between would cost
        // more than the chart shows. The source starts over at `latest` instead.
        if usize::try_from(missed).map_or(true, |missed| missed > self.history) {
            self.bars = Bars::default();
            self.fill(latest, rng)?;
            return Ok(Added::Restarted);
        }
        let first_new = self.bars.len();
        let mut time = last;
        while time < latest {
            time = Timestamp(time.0 + self.interval);
            self.push_bar(time, rng)?;
        }
        Ok(Added::Appended { first_new })
    }

    /// The start of the interval `now` is in.
    fn open_at(&self, now: Timestamp) -> Result<Timestamp, NodeError> {
        now.0
            .checked_sub(now.0.rem_euclid(self.interval))
            .map(Timestamp)
            .ok_or_else(|| error(format!("{} is before the first interval", now.0)))
    }

    /// Makes `history` bars, the last of which opens at `last`.
    fn fill(&mut self, last: Timestamp, rng: &mut Rng) -> Result<(), NodeError> {
        let first = i64::try_from(self.history - 1)
            .ok()
            .and_then(|bars| bars.checked_mul(self.interval))
            .and_then(|span| last.0.checked_sub(span))
            .ok_or_else(|| error("the first bar would be earlier than a timestamp reaches"))?;
        let mut time = Timestamp(first);
        for _ in 0..self.history {
            self.push_bar(time, rng)?;
            // The last bar's time was checked above, so only a step past it can overflow.
            time = Timestamp(time.0.saturating_add(self.interval));
        }
        Ok(())
    }

    /// Adds the bar that opens at `time`, at the last close. Its prices are on ticks and its
    /// volume is whole.
    fn push_bar(&mut self, time: Timestamp, rng: &mut Rng) -> Result<(), NodeError> {
        let Walk {
            tick,
            volatility,
            volume,
            ..
        } = self.walk;
        let open = self.last_close;
        let close = on_tick(
            open * (1.0 + volatility * (2.0 * rng.next_f64() - 1.0)),
            tick,
        );
        let high = on_tick(
            open.max(close) * (1.0 + volatility * rng.next_f64() / 2.0),
            tick,
        );
        let low = on_tick(
            open.min(close) * (1.0 - volatility * rng.next_f64() / 2.0),
            tick,
        );
        let volume = (volume * (0.5 + rng.next_f64())).round();
        // The high is the largest price, so it overflows first.
        if !high.is_finite() {
            return Err(error(format!("the price overflowed after {open}")));
        }
        self.bars.push([open, high, low, close, volume], time);
        self.last_close = close;
        Ok(())
    }
}

impl Node for SampleBars {
    fn inputs(&self) -> Vec<Schema> {
        Vec::new()
    }

    fn outputs(&self) -> Vec<Schema> {
        vec![bars_schema()]
    }

    fn update(
        &mut self,
        context: &mut Context<'_>,
        _: &[Input<'_>],
    ) -> Result<Vec<Vec<Change>>, NodeError> {
        self.report_connected();
        let added = self.catch_up(context.now(), context.rng())?;
        // A node starting over must begin with a reset, even with nothing new.
        let added = if context.starting_over() {
            Added::Restarted
        } else {
            added
        };
        let changes = match added {
            Added::Restarted => vec![Change::Reset(self.bars.rows_from(0, self.walk.tick)?)],
            Added::Appended { first_new } => vec![Change::Append(
                self.bars.rows_from(first_new, self.walk.tick)?,
            )],
            Added::Nothing => Vec::new(),
        };
        Ok(vec![changes])
    }

    /// A bar is added once its interval opens, dated at the open, so it is at most an interval
    /// old when it arrives if the host steps at least once an interval.
    fn live_window(&self) -> u64 {
        self.interval.unsigned_abs()
    }
}

/// Which bars [`SampleBars::catch_up`] added.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Added {
    /// None: no interval started since the last bar, or the source isn't live.
    Nothing,
    /// New bars after the old ones, from row `first_new` on.
    Appended { first_new: usize },
    /// A whole new set of bars in place of the old ones.
    Restarted,
}

/// The engine's bar schema, which the app's charts and indicators read.
fn bars_schema() -> Schema {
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

/// The names of the price columns, in the order [`Bars::push`] takes their values.
const PRICE_COLUMNS: [&str; 5] = ["open", "high", "low", "close", "volume"];

/// The bars made so far, as columns.
#[derive(Clone, Debug, Default)]
struct Bars {
    time: Vec<Timestamp>,
    /// One list per name in [`PRICE_COLUMNS`].
    prices: [Vec<f64>; 5],
}

impl Bars {
    fn push(&mut self, prices: [f64; 5], time: Timestamp) {
        self.time.push(time);
        for (column, price) in self.prices.iter_mut().zip(prices) {
            column.push(price);
        }
    }

    fn len(&self) -> usize {
        self.time.len()
    }

    fn last_time(&self) -> Option<Timestamp> {
        self.time.last().copied()
    }

    /// The bars from row `first` on, as a dataset of [`bars_schema`] whose prices are on
    /// multiples of `tick` and whose volumes are whole.
    fn rows_from(&self, first: usize, tick: f64) -> Result<Dataset, NodeError> {
        let tail = |values: &[f64]| values.get(first..).unwrap_or_default().to_vec();
        let mut columns = vec![Column::new(
            "time",
            ColumnValues::Timestamp(self.time.get(first..).unwrap_or_default().to_vec()),
        )];
        for (name, values) in PRICE_COLUMNS.into_iter().zip(&self.prices) {
            let precision = if name == "volume" {
                Precision::Decimals(0)
            } else {
                Precision::Step(tick)
            };
            let meta = ColumnMeta {
                precision,
                ..ColumnMeta::default()
            };
            columns.push(Column::new(name, ColumnValues::F64(tail(values))).with_meta(meta));
        }
        // The times only go up, which is all a dataset asks of its key.
        Dataset::new(columns, Some("time"))
            .map_err(|problem| error(format!("the bars aren't a dataset: {problem}")))
    }
}

/// The multiple of `tick` nearest `price`, and at least one tick, so a price never reaches 0.
fn on_tick(price: f64, tick: f64) -> f64 {
    ((price / tick).round() * tick).max(tick)
}

fn error(message: impl Into<String>) -> NodeError {
    NodeError {
        message: message.into(),
    }
}

#[cfg(test)]
#[expect(clippy::float_cmp, reason = "a bar opens at exactly the last close")]
mod tests;
