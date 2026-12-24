//! `test.catalog`: a source whose catalog lists made-up symbols, for the app's picker tests
//! (engine ADR 0067). The app never bundles it.
//!
//! Its node outputs three bars, one each `minutes`, the last of them open at its first update. It
//! keeps how many times it updated under `updates` in its store if the host grants it storage, so
//! the tests can see where the host keeps its store. Its catalog lists the 120 symbols `SYM000`
//! to `SYM119`, each in 1 or 5 minutes. A query matches each symbol that holds it, in any case,
//! and a cursor is the offset of the next page in decimal. A few queries make the catalog
//! misbehave, so the tests can see what the picker does then:
//!
//! - `silent` is never answered;
//! - `denied` is answered with `Denied`, and `down` with `Unavailable`;
//! - `refused` reads the catalog's store, and is answered with `Denied` when the host refuses
//!   that for want of the storage grant, or lists every symbol when it allows it;
//! - `fragile` lists the one symbol `FRAGILE`, whose node doesn't start once the host grants
//!   the plugin storage, so the tests can see a restart remove it;
//! - `paged-denied` lists every symbol's first page, and answers the next with `Denied`;
//! - `wide-denied` is answered with `Denied` and a message of 50 full-width letters, wider
//!   than the app's estimate, inside a right-to-left override and an isolate, then a line
//!   break, `key` and a control character;
//! - `bad` lists one entry whose values name a setting the schema doesn't have;
//! - `trap` makes the catalog trap, so the host closes it.

use achart_sdk::Settings;
use achart_sdk::catalog::{
    self, CatalogAnswer, CatalogRequest, Entry, EntryKind, Page, Problem, TimeUnit, Timeframe,
};
use achart_sdk::core::{
    Change, Column, ColumnSpec, ColumnType, ColumnValues, Context, Dataset, Input, Node, NodeError,
    Schema, Timestamp,
};
use achart_sdk::host::service::{self, Serving};
use achart_sdk::host::{HostError, storage};
use achart_sdk::services::{Provided, Services};
use achart_sdk::settings_schema::{Field, Group, SettingsSchema};

/// How many symbols the catalog lists.
const SYMBOLS: usize = 120;

const SETTINGS: SettingsSchema = SettingsSchema::new(&[Group::inputs(
    "Market",
    &[
        Field::text("symbol", "Symbol", "SYM000"),
        Field::int("minutes", "Minutes", 1, 1..=1440, 1),
        Field::int("retries", "Retries", 3, 0..=9, 1).advanced(),
    ],
)]);

const SERVICES: Services = Services {
    provides: &[Provided {
        name: catalog::SERVICE,
        version: catalog::VERSION,
    }],
    needs: &[],
};

/// How many bars a node outputs.
const BARS: i64 = 3;

/// The source's node, which outputs its bars once.
#[derive(Debug)]
struct Bars {
    minutes: i64,
    updates: u64,
}

impl Node for Bars {
    fn inputs(&self) -> Vec<Schema> {
        Vec::new()
    }

    fn outputs(&self) -> Vec<Schema> {
        vec![Schema {
            columns: vec![
                ColumnSpec::new("time", ColumnType::Timestamp),
                ColumnSpec::new("close", ColumnType::F64),
            ],
            key: Some(ColumnType::Timestamp),
            tags: Vec::new(),
        }]
    }

    fn update(
        &mut self,
        context: &mut Context<'_>,
        _inputs: &[Input<'_>],
    ) -> Result<Vec<Vec<Change>>, NodeError> {
        self.updates += 1;
        // Refused without the storage grant, which most tests don't give it.
        let _stored = storage::set("updates", self.updates.to_string().as_bytes());
        if self.updates > 1 && !context.starting_over() {
            return Ok(vec![Vec::new()]);
        }
        let length = self.minutes * 60_000_000_000;
        let open = context.now().0.div_euclid(length);
        let time = (1 - BARS..=0).map(|bar| Timestamp((open + bar) * length));
        let columns = vec![
            Column::new("time", ColumnValues::Timestamp(time.collect())),
            Column::new("close", ColumnValues::F64(vec![1.0, 2.0, 3.0])),
        ];
        let bars = Dataset::new(columns, Some("time")).map_err(|problem| NodeError {
            message: problem.to_string(),
        })?;
        Ok(vec![vec![Change::Reset(bars)]])
    }
}

/// The symbol whose node doesn't start with the storage grant.
const FRAGILE: &str = "FRAGILE";

fn bars(settings: &Settings) -> Result<Bars, String> {
    if settings.str("symbol") == Ok(FRAGILE) && storage::get("grant").is_ok() {
        return Err(format!("{FRAGILE} doesn't start with storage"));
    }
    Ok(Bars {
        minutes: settings.int("minutes")?,
        updates: 0,
    })
}

/// The catalog, which answers each request as it arrives.
#[derive(Debug)]
struct Symbols {
    serving: Option<Serving>,
}

impl Node for Symbols {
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
        let mut requests = Vec::new();
        if let Some(serving) = &mut self.serving {
            while let Some(request) = serving.next_request() {
                requests.push(request.map_err(node_error)?);
            }
        }
        for request in requests {
            let answer = match CatalogRequest::decode(&request.request) {
                Ok(asked) if asked.query == "silent" => continue,
                Ok(asked) => answer(&asked),
                Err(error) => problem(Problem::Failed, &error.to_string()),
            };
            let bytes = answer.encode().map_err(|error| NodeError {
                message: error.to_string(),
            })?;
            service::respond(request.id, &bytes).map_err(node_error)?;
        }
        Ok(Vec::new())
    }
}

/// The answer to `request`.
fn answer(request: &CatalogRequest) -> CatalogAnswer {
    match request.query.as_str() {
        "denied" => return problem(Problem::Denied, "no key"),
        "refused" if storage::get("grant").is_err() => {
            return problem(Problem::Denied, "no storage");
        }
        "wide-denied" => {
            let letters = "\u{FF37}".repeat(50);
            let message = format!("\u{202E}\u{2067}{letters}\u{2069}\u{202C}\nkey\u{7}");
            return problem(Problem::Denied, &message);
        }
        "down" => return problem(Problem::Unavailable, "the server is down"),
        "fragile" => {
            return CatalogAnswer::Page(Page {
                entries: vec![entry(FRAGILE)],
                next: None,
            });
        }
        "trap" => trap(),
        "paged-denied" if request.after.is_some() => {
            return problem(Problem::Denied, "no key for more");
        }
        "bad" => {
            let mut entry = entry("SYM000");
            entry.settings = entry.settings.with("colour", "red");
            return CatalogAnswer::Page(Page {
                entries: vec![entry],
                next: None,
            });
        }
        _ => {}
    }
    let query = match request.query.as_str() {
        "paged-denied" | "refused" => String::new(),
        query => query.to_uppercase(),
    };
    let offset = request
        .after
        .as_deref()
        .and_then(|cursor| std::str::from_utf8(cursor).ok()?.parse::<usize>().ok())
        .unwrap_or(0);
    let matching: Vec<String> = (0..SYMBOLS)
        .map(|index| format!("SYM{index:03}"))
        .filter(|symbol| symbol.contains(&query))
        .collect();
    let limit = usize::try_from(request.limit).unwrap_or(usize::MAX);
    let entries: Vec<Entry> = matching
        .iter()
        .skip(offset)
        .take(limit)
        .map(|symbol| entry(symbol))
        .collect();
    let end = offset.saturating_add(entries.len());
    let next = (end < matching.len()).then(|| end.to_string().into_bytes());
    CatalogAnswer::Page(Page { entries, next })
}

#[expect(clippy::panic, reason = "the tests need a catalog that traps")]
fn trap() -> ! {
    panic!("the query asks for a trap");
}

fn problem(problem: Problem, message: &str) -> CatalogAnswer {
    CatalogAnswer::Problem {
        problem,
        message: message.into(),
    }
}

fn entry(symbol: &str) -> Entry {
    let timeframe = |count: u32| Timeframe {
        count,
        unit: TimeUnit::Minutes,
        settings: Settings::new().with("minutes", i64::from(count)),
    };
    Entry {
        id: symbol.into(),
        title: format!("{symbol}/USD"),
        detail: "Test exchange".into(),
        kind: EntryKind::Symbol(symbol.into()),
        settings: Settings::new().with("symbol", symbol),
        timeframes: vec![timeframe(1), timeframe(5)],
    }
}

fn node_error(error: HostError) -> NodeError {
    NodeError {
        message: error.message,
    }
}

#[expect(
    clippy::unnecessary_wraps,
    reason = "the SDK's macro takes a function that can refuse the settings"
)]
fn symbols(_settings: &Settings) -> Result<Symbols, String> {
    // Natively there's no host, so the catalog runs without serving.
    let serving = service::serve(catalog::SERVICE).ok();
    Ok(Symbols { serving })
}

achart_sdk::compute_plugin!(
    bars,
    id = "test.catalog",
    settings = SETTINGS,
    services = SERVICES,
    catalog = symbols,
    permissions = [achart_sdk::Permission::Storage],
);
