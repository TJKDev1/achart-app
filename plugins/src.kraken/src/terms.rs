//! What Kraken takes in an order for the pair: the source's second output.
//!
//! A broker needs the steps of the market's prices and sizes and its smallest order, which bars
//! don't say. The node asks for them once, after the history, so a chart's bars never wait for them.
//! A request that fails is tried again after its own backoff for as long as the node runs, whatever
//! the reason, and never fails the node: a chart needs no terms. A pair that Kraken doesn't list
//! fails the history first.

use achart_sdk::core::{
    Change, Column, ColumnSpec, ColumnType, ColumnValues, Dataset, NodeError, Rng, Schema,
    Timestamp,
};
use achart_sdk::host::{HttpResponse, LogLevel, Token, log, net};

use crate::backoff::Backoff;
use crate::kraken::{Terms, parse_terms, terms_url};
use crate::source::{host_refusal, least_wait};

/// The columns after `time`, each missing where Kraken says nothing: the smallest order, in the base
/// currency and in the quote currency, and the steps of sizes and prices.
const COLUMNS: [&str; 4] = ["min_size", "min_value", "size_step", "price_step"];

/// One row, dated when the node learned it, or none until then.
pub(crate) fn terms_schema() -> Schema {
    let numbers = COLUMNS.map(|name| ColumnSpec::new(name, ColumnType::F64));
    Schema {
        columns: [ColumnSpec::new("time", ColumnType::Timestamp)]
            .into_iter()
            .chain(numbers)
            .collect(),
        key: Some(ColumnType::Timestamp),
        tags: Vec::new(),
    }
}

/// The terms of one pair, or the way to them.
#[derive(Debug, Default)]
pub(crate) struct MarketTerms {
    request: Option<Token<HttpResponse>>,
    backoff: Backoff,
    known: Option<(Timestamp, Terms)>,
    is_sent: bool,
}

impl MarketTerms {
    /// Whether to [`ask`](Self::ask) at `now`.
    pub(crate) fn is_due(&self, now: Timestamp) -> bool {
        self.known.is_none() && self.request.is_none() && self.backoff.ready(now)
    }

    /// Asks for the terms of `pair`.
    pub(crate) fn ask(&mut self, pair: &str, now: Timestamp, rng: &mut Rng) {
        match net::get(&terms_url(pair)) {
            Ok(token) => self.request = Some(token),
            Err(error) => {
                let wait = least_wait(&host_refusal(&error, crate::kraken::REST_HOST));
                self.backoff.failed(now, rng, wait);
            }
        }
    }

    /// Takes the answer, if it came.
    pub(crate) fn read(&mut self, now: Timestamp, rng: &mut Rng) {
        let Some(answer) = self.request.as_mut().and_then(Token::take) else {
            return;
        };
        self.request = None;
        let terms = match answer {
            Ok(response) => parse_terms(response.status, &response.body),
            Err(error) => Err(host_refusal(&error, crate::kraken::REST_HOST)),
        };
        match terms {
            Ok(terms) => self.known = Some((now, terms)),
            Err(refusal) => {
                log(
                    LogLevel::Warn,
                    &format!("Kraken's terms of the pair failed: {}", refusal.message()),
                );
                self.backoff.failed(now, rng, least_wait(&refusal));
            }
        }
    }

    /// Drops the request in flight.
    pub(crate) fn stop(&mut self) {
        self.request = None;
    }

    /// The change that tells the terms once. `reset` asks for all there is, as from a node that
    /// starts over.
    ///
    /// # Errors
    ///
    /// If the row can't make a dataset, which its fixed columns rule out.
    pub(crate) fn take_changes(&mut self, reset: bool) -> Result<Vec<Change>, NodeError> {
        if reset {
            self.is_sent = self.known.is_some();
            return Ok(vec![Change::Reset(self.rows()?)]);
        }
        if self.is_sent || self.known.is_none() {
            return Ok(Vec::new());
        }
        self.is_sent = true;
        Ok(vec![Change::Append(self.rows()?)])
    }

    fn rows(&self) -> Result<Dataset, NodeError> {
        let known = self.known.iter();
        let values: Vec<[f64; 4]> = known
            .clone()
            .map(|(_, terms)| {
                [
                    terms.min_size,
                    terms.min_value.unwrap_or(f64::NAN),
                    terms.size_step,
                    terms.price_step,
                ]
            })
            .collect();
        let times = known.map(|&(time, _)| time).collect();
        let mut columns = vec![Column::new("time", ColumnValues::Timestamp(times))];
        columns.extend(COLUMNS.iter().enumerate().map(|(at, &name)| {
            let column = values.iter().filter_map(|row| row.get(at).copied());
            Column::new(name, ColumnValues::F64(column.collect()))
        }));
        Dataset::new(columns, Some("time")).map_err(|problem| NodeError {
            message: format!("the terms aren't a dataset: {problem}"),
        })
    }
}

#[cfg(test)]
mod tests;
