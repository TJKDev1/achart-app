//! Which market this is and what Kraken takes in an order for it: the source's second output.
//!
//! Bars don't say whose they are, so a broker that is connected to the wrong source would fill its
//! orders at another market's prices. The output names the market with the first bars, or before.
//!
//! A broker also needs the steps of the market's prices and sizes and its smallest order. The node
//! asks for them once, after the history, so a chart's bars never wait for them.
//! A request that fails is tried again after its own backoff for as long as the node runs, whatever
//! the reason, and never fails the node: a chart needs no terms. An answer that is odd fails too. A pair that Kraken doesn't list
//! fails the history first.

use std::fmt;

use achart_sdk::core::{
    Change, Column, ColumnSpec, ColumnType, ColumnValues, Dataset, NodeError, Rng, Schema,
    StrValues, Timestamp,
};
use achart_sdk::host::{HostError, HttpResponse, LogLevel, log, net};

use crate::backoff::Backoff;
use crate::kraken::{Terms, parse_terms, terms_url};
use crate::source::{host_refusal, least_wait};

/// What tells this source's markets from those of another, in front of the pair.
const SOURCE: &str = "src.kraken";
/// The texts after `time`: the market, and the currency its prices are in.
const TEXTS: [&str; 2] = ["market", "currency"];
/// The numbers after those, each missing where Kraken says nothing or hasn't yet: the smallest order,
/// in the base currency and in the quote currency, and the steps of sizes and prices.
const NUMBERS: [&str; 4] = ["min_size", "min_value", "size_step", "price_step"];
/// How many of a stop and a target an order may carry, which is the last column. Kraken's spot orders
/// have room for one.
const EXITS: (&str, i64) = ("exits", 1);

/// One row, dated when the node started.
pub(crate) fn market_schema() -> Schema {
    let texts = TEXTS.map(|name| ColumnSpec::new(name, ColumnType::Str));
    let numbers = NUMBERS.map(|name| ColumnSpec::new(name, ColumnType::F64));
    Schema {
        columns: [ColumnSpec::new("time", ColumnType::Timestamp)]
            .into_iter()
            .chain(texts)
            .chain(numbers)
            .chain([ColumnSpec::new(EXITS.0, ColumnType::I64)])
            .collect(),
        key: Some(ColumnType::Timestamp),
        tags: Vec::new(),
    }
}

/// A request under way, which ends once this is dropped. It gives its answer once.
struct Request(Box<dyn FnMut() -> Option<Result<HttpResponse, HostError>>>);

impl fmt::Debug for Request {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Request")
    }
}

/// The terms of one pair, or the way to them.
#[derive(Debug)]
pub(crate) struct MarketTerms {
    pair: String,
    /// When the row was first sent.
    since: Option<Timestamp>,
    request: Option<Request>,
    backoff: Backoff,
    known: Option<Terms>,
    /// Whether the output has them.
    is_sent: bool,
}

impl MarketTerms {
    /// Those of `pair`, a [`pair_name`](crate::kraken::pair_name).
    pub(crate) fn new(pair: String) -> Self {
        Self {
            pair,
            since: None,
            request: None,
            backoff: Backoff::default(),
            known: None,
            is_sent: false,
        }
    }

    /// Whether to [`ask`](Self::ask) at `now`.
    pub(crate) fn is_due(&self, now: Timestamp) -> bool {
        self.known.is_none() && self.request.is_none() && self.backoff.ready(now)
    }

    /// Asks for the terms.
    pub(crate) fn ask(&mut self, now: Timestamp, rng: &mut Rng) {
        match net::get(&terms_url(&self.pair)) {
            Ok(mut token) => self.request = Some(Request(Box::new(move || token.take()))),
            Err(error) => {
                let wait = least_wait(&host_refusal(&error, crate::kraken::REST_HOST));
                self.backoff.failed(now, rng, wait);
            }
        }
    }

    /// Ends the request under way, if there is one.
    pub(crate) fn stop(&mut self) {
        self.request = None;
    }

    /// Takes the answer, if it came.
    pub(crate) fn read(&mut self, now: Timestamp, rng: &mut Rng) {
        let request = self.request.as_mut();
        let Some(answer) = request.and_then(|Request(take)| take()) else {
            return;
        };
        self.request = None;
        let terms = match answer {
            Ok(response) => parse_terms(response.status, &response.body, &self.pair),
            Err(error) => Err(host_refusal(&error, crate::kraken::REST_HOST)),
        };
        match terms {
            Ok(terms) => self.known = Some(terms),
            Err(refusal) => {
                log(
                    LogLevel::Warn,
                    &format!("Kraken's terms of the pair failed: {}", refusal.message()),
                );
                self.backoff.failed(now, rng, least_wait(&refusal));
            }
        }
    }

    /// The change at `now` that brings the output up to date. `reset` asks for all there is, as from a
    /// node that starts over, which the first one does.
    ///
    /// # Errors
    ///
    /// If the row can't make a dataset, which its fixed columns rule out.
    pub(crate) fn take_changes(
        &mut self,
        reset: bool,
        now: Timestamp,
    ) -> Result<Vec<Change>, NodeError> {
        let since = *self.since.get_or_insert(now);
        let is_new = self.known.is_some() && !self.is_sent;
        self.is_sent = self.known.is_some();
        Ok(if reset {
            vec![Change::Reset(self.row(since)?)]
        } else if is_new {
            vec![Change::UpdateLast(self.row(since)?)]
        } else {
            Vec::new()
        })
    }

    fn row(&self, since: Timestamp) -> Result<Dataset, NodeError> {
        let currency = self.pair.split_once('/').map_or("", |(_, quote)| quote);
        let texts = [&*format!("{SOURCE}:{}", self.pair), currency];
        let known = self.known;
        let numbers = [
            known.map(|terms| terms.min_size),
            known.and_then(|terms| terms.min_value),
            known.map(|terms| terms.size_step),
            known.map(|terms| terms.price_step),
        ];
        let failed = |problem: &dyn fmt::Display| NodeError {
            message: format!("the market isn't a dataset: {problem}"),
        };
        let mut columns = vec![Column::new("time", ColumnValues::Timestamp(vec![since]))];
        for (name, text) in TEXTS.into_iter().zip(texts) {
            let text = StrValues::from_strs([text]).ok_or_else(|| failed(&"it is too long"))?;
            columns.push(Column::new(name, ColumnValues::Str(text)));
        }
        columns.extend(NUMBERS.into_iter().zip(numbers).map(|(name, number)| {
            let number = number.unwrap_or(f64::NAN);
            Column::new(name, ColumnValues::F64(vec![number]))
        }));
        columns.push(Column::new(EXITS.0, ColumnValues::I64(vec![EXITS.1])));
        Dataset::new(columns, Some("time")).map_err(|problem| failed(&problem))
    }
}

#[cfg(test)]
mod tests;
