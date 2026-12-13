//! The catalog: Kraken's spot pairs, searched and paged for the app's picker (engine ADR 0067).
//!
//! When it is built, the catalog asks the REST API's `AssetPairs` for every pair, which is one
//! request of about 650 KiB, and answers the picker's requests from that list once it arrives.
//! Reading it takes 50 to 60 million of the 100 million instructions the desktop host gives an
//! update (measured on 1,438 pairs, December 2026), 20 to 25 million of them decoding the
//! response, so the list can grow by two thirds before it needs reading across updates.
//! Requests that come first wait for it. If the request fails, the waiting ones get the problem,
//! and the next request tries again. A catalog lives while the picker is open, so the list is
//! fetched once each time the picker opens.
//!
//! A query matches a pair whose v2 name (`BTC/USD`) or v1 name (`XBT/USD`) holds it, ignoring
//! case, spaces and the `/`, so `btcusd`, `btc usd` and `xbt` all find `BTC/USD`. Pairs whose
//! name starts with the query come first, then those that hold it, each alphabetically, so
//! `btc` lists `BTC/EUR` and `BTC/USD` before `ETH/BTC`. An empty query lists every pair
//! alphabetically. A cursor is the offset of the next page in decimal.

use achart_sdk::Settings;
use achart_sdk::catalog::{
    CatalogAnswer, CatalogRequest, Entry, EntryKind, Page, Problem, TimeUnit, Timeframe,
};
use achart_sdk::core::{Change, Context, Input, Node, NodeError, Schema};
use achart_sdk::host::service::{self, Serving};
use achart_sdk::host::{ErrorKind, HostError, HttpResponse, Token, net};

use crate::kraken::{ASSET_PAIRS_URL, INTERVALS, Interval, Pair, Refusal, parse_asset_pairs};
use crate::{DEFAULT_INTERVAL, SERVICE};

/// The catalog's node, which has no ports and serves `source.catalog`.
#[derive(Debug)]
pub(crate) struct KrakenCatalog {
    serving: Option<Serving>,
    pairs: Option<Vec<Pair>>,
    fetch: Option<Token<HttpResponse>>,
    /// Requests that wait for the list, by id.
    waiting: Vec<(u64, CatalogRequest)>,
    /// Answers the host refused while the bus was full, by request id, to send again.
    refused: Vec<(u64, Vec<u8>)>,
}

impl KrakenCatalog {
    /// A catalog that starts fetching the list at once.
    pub(crate) fn new() -> Self {
        // Natively there's no host, so the catalog runs without serving.
        let serving = service::serve(SERVICE).ok();
        let mut catalog = Self {
            serving,
            pairs: None,
            fetch: None,
            waiting: Vec::new(),
            refused: Vec::new(),
        };
        // A failure here shows at the first request, which tries again.
        let _started = catalog.start_fetch();
        catalog
    }

    /// Starts fetching the list.
    fn start_fetch(&mut self) -> Result<(), HostError> {
        self.fetch = Some(net::get(ASSET_PAIRS_URL)?);
        Ok(())
    }

    /// Answers `request` from the list, or `None` until the list has come.
    fn answer(&mut self, request: &CatalogRequest) -> Option<CatalogAnswer> {
        let pairs = self.pairs.as_deref()?;
        Some(
            page(pairs, request).unwrap_or_else(|message| CatalogAnswer::Problem {
                problem: Problem::Failed,
                message,
            }),
        )
    }

    /// Takes the list if it came, and answers what waits for it.
    fn read_fetch(&mut self) -> Vec<(u64, CatalogAnswer)> {
        let Some(outcome) = self.fetch.as_mut().and_then(Token::take) else {
            return Vec::new();
        };
        self.fetch = None;
        let problem = match outcome {
            Ok(response) => match parse_asset_pairs(response.status, &response.body) {
                Ok(pairs) => {
                    self.pairs = Some(pairs);
                    None
                }
                Err(refusal) => Some(kraken_problem(&refusal)),
            },
            Err(error) => Some(host_problem(&error)),
        };
        let waiting = std::mem::take(&mut self.waiting);
        waiting
            .into_iter()
            .map(|(id, request)| {
                let answer = match &problem {
                    Some(problem) => problem.clone(),
                    None => self
                        .answer(&request)
                        .unwrap_or_else(|| unavailable("no list")),
                };
                (id, answer)
            })
            .collect()
    }

    /// Answers `request` now, or holds it for the list, fetching it again if it failed before.
    fn take_request(&mut self, id: u64, request: CatalogRequest) -> Option<CatalogAnswer> {
        if let Some(answer) = self.answer(&request) {
            return Some(answer);
        }
        if self.fetch.is_none()
            && let Err(error) = self.start_fetch()
        {
            return Some(host_problem(&error));
        }
        self.waiting.push((id, request));
        None
    }
}

impl Node for KrakenCatalog {
    fn inputs(&self) -> Vec<Schema> {
        Vec::new()
    }

    fn outputs(&self) -> Vec<Schema> {
        Vec::new()
    }

    fn update(
        &mut self,
        _context: &mut Context<'_>,
        _inputs: &[Input<'_>],
    ) -> Result<Vec<Vec<Change>>, NodeError> {
        let mut answers = self.read_fetch();
        let mut requests = Vec::new();
        if let Some(serving) = &mut self.serving {
            while let Some(request) = serving.next_request() {
                let request = request.map_err(|error| NodeError {
                    message: error.message,
                })?;
                requests.push((request.id, request.request));
            }
        }
        for (id, bytes) in requests {
            let answer = match CatalogRequest::decode(&bytes) {
                Ok(request) => self.take_request(id, request),
                Err(error) => Some(CatalogAnswer::Problem {
                    problem: Problem::Failed,
                    message: error.to_string(),
                }),
            };
            answers.extend(answer.map(|answer| (id, answer)));
        }
        let mut encoded = std::mem::take(&mut self.refused);
        for (id, answer) in answers {
            let bytes = answer.encode().map_err(|error| NodeError {
                message: error.to_string(),
            })?;
            encoded.push((id, bytes));
        }
        for (id, bytes) in encoded {
            if let Err(error) = service::respond(id, &bytes)
                && send_again(&error)
            {
                self.refused.push((id, bytes));
            }
        }
        Ok(Vec::new())
    }
}

/// Whether an answer the host refused with `error` may go through at the next update: Too large
/// means the bus is full until its next delivery. Any other refusal, such as for a request the
/// host already failed, would fail again.
fn send_again(error: &HostError) -> bool {
    error.kind == ErrorKind::TooLarge
}

fn unavailable(message: &str) -> CatalogAnswer {
    CatalogAnswer::Problem {
        problem: Problem::Unavailable,
        message: message.into(),
    }
}

/// The problem a failed fetch gives: a refused grant is Denied, and anything else Unavailable,
/// which the app offers to try again.
fn host_problem(error: &HostError) -> CatalogAnswer {
    let problem = match error.kind {
        ErrorKind::Denied => Problem::Denied,
        ErrorKind::Failed | ErrorKind::Malformed | ErrorKind::TooLarge | ErrorKind::UnknownCall => {
            Problem::Unavailable
        }
    };
    CatalogAnswer::Problem {
        problem,
        message: error.message.clone(),
    }
}

/// The problem Kraken's refusal gives: Unavailable if it may pass, Failed if not.
fn kraken_problem(refusal: &Refusal) -> CatalogAnswer {
    let problem = match refusal {
        Refusal::Transient(_) => Problem::Unavailable,
        Refusal::Permanent(_) => Problem::Failed,
    };
    CatalogAnswer::Problem {
        problem,
        message: format!("Kraken: {}", refusal.message()),
    }
}

/// `text` in upper case, as Kraken's ASCII names are, without spaces, `/`, `-` or `_`, as a search compares it.
fn search_key(text: &str) -> String {
    text.chars()
        .filter(|character| !matches!(character, ' ' | '/' | '-' | '_'))
        .map(|character| character.to_ascii_uppercase())
        .collect()
}

/// How well `pair` matches `query`, a [`search_key`]: 0 if one of its names starts with it, 1
/// if one holds it, or `None` if neither does.
fn rank(pair: &Pair, query: &str) -> Option<u8> {
    let keys = [pair.symbol.as_str(), pair.v1.as_str()].map(search_key);
    if keys.iter().any(|key| key.starts_with(query)) {
        Some(0)
    } else if keys.iter().any(|key| key.contains(query)) {
        Some(1)
    } else {
        None
    }
}

/// The page of `pairs`, sorted by v2 name, that `request` asks for.
///
/// # Errors
///
/// A cursor this catalog didn't give.
pub(crate) fn page(pairs: &[Pair], request: &CatalogRequest) -> Result<CatalogAnswer, String> {
    let offset = match &request.after {
        Some(cursor) => std::str::from_utf8(cursor)
            .ok()
            .and_then(|text| text.parse::<usize>().ok())
            .ok_or("the cursor isn't one this catalog gave")?,
        None => 0,
    };
    let query = search_key(&request.query);
    let ranks: Vec<Option<u8>> = pairs.iter().map(|pair| rank(pair, &query)).collect();
    // Best rank first, each rank in the list's alphabetical order.
    let matching: Vec<&Pair> = (0..=1)
        .flat_map(|best| {
            pairs
                .iter()
                .zip(&ranks)
                .filter_map(move |(pair, &rank)| (rank == Some(best)).then_some(pair))
        })
        .collect();
    let limit = usize::try_from(request.limit).unwrap_or(usize::MAX);
    let entries: Vec<Entry> = matching
        .iter()
        .skip(offset)
        .take(limit)
        .map(|&pair| entry(pair))
        .collect();
    let end = offset.saturating_add(entries.len());
    let next = (end < matching.len()).then(|| end.to_string().into_bytes());
    Ok(CatalogAnswer::Page(Page { entries, next }))
}

/// The entry of `pair`: its v2 name loads it, in each interval, the default first.
pub(crate) fn entry(pair: &Pair) -> Entry {
    let default = INTERVALS
        .iter()
        .filter(|interval| interval.setting == DEFAULT_INTERVAL);
    let others = INTERVALS
        .iter()
        .filter(|interval| interval.setting != DEFAULT_INTERVAL);
    Entry {
        id: pair.symbol.clone(),
        title: pair.symbol.clone(),
        detail: "Kraken spot".into(),
        kind: EntryKind::Symbol(pair.symbol.clone()),
        settings: Settings::new().with("pair", pair.symbol.as_str()),
        timeframes: default
            .chain(others)
            .map(|&interval| timeframe(interval))
            .collect(),
    }
}

/// An interval as a catalog's timeframe: the largest unit it is a whole number of.
fn timeframe(interval: Interval) -> Timeframe {
    let minutes = interval.minutes;
    let (count, unit) = if minutes.is_multiple_of(10_080) {
        (minutes / 10_080, TimeUnit::Weeks)
    } else if minutes.is_multiple_of(1_440) {
        (minutes / 1_440, TimeUnit::Days)
    } else if minutes.is_multiple_of(60) {
        (minutes / 60, TimeUnit::Hours)
    } else {
        (minutes, TimeUnit::Minutes)
    };
    Timeframe {
        count,
        unit,
        settings: Settings::new().with("interval", interval.setting),
    }
}

#[cfg(test)]
mod tests;
