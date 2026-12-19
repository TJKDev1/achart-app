//! `test.search`: a palette search provider for the app's palette tests (engine ADR 0075). The
//! app never bundles it.
//!
//! Its node does nothing. Its palette provider answers every query with the one row `Found`,
//! which opens the symbol `FOUND`.

use achart_sdk::Settings;
use achart_sdk::core::{Change, Context, Input, Node, NodeError, Schema};
use achart_sdk::host::service::Serving;
use achart_sdk::palette::{self, Row, RowAction, SEARCH_SERVICE, SEARCH_VERSION, SearchAnswer};
use achart_sdk::services::{Provided, Services};

const SERVICES: Services = Services {
    provides: &[Provided {
        name: SEARCH_SERVICE,
        version: SEARCH_VERSION,
    }],
    needs: &[],
};

/// The plugin's node, which has no ports and does nothing.
#[derive(Debug)]
struct Idle;

impl Node for Idle {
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
        Ok(Vec::new())
    }
}

/// The palette provider, which answers each search it's sent.
#[derive(Debug)]
struct Search {
    /// The searches the host sends, or `None` natively, where there's no host.
    serving: Option<Serving>,
}

impl Node for Search {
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
        let Some(serving) = &mut self.serving else {
            return Ok(Vec::new());
        };
        while let Some(request) = serving.next_request() {
            let request = request.map_err(|error| NodeError {
                message: error.message,
            })?;
            palette::answer_search(&request, |_| SearchAnswer::Rows(vec![found()])).map_err(
                |error| NodeError {
                    message: error.to_string(),
                },
            )?;
        }
        Ok(Vec::new())
    }
}

/// The one row every answer holds.
fn found() -> Row {
    Row {
        id: "found".into(),
        title: "Found".into(),
        hint: String::new(),
        action: RowAction::Symbol("FOUND".into()),
    }
}

#[expect(
    clippy::unnecessary_wraps,
    reason = "the SDK's macro takes a function that can refuse the settings"
)]
fn idle(_settings: &Settings) -> Result<Idle, String> {
    Ok(Idle)
}

#[expect(
    clippy::unnecessary_wraps,
    reason = "the SDK's macro takes a function that can refuse the settings"
)]
fn search(_settings: &Settings) -> Result<Search, String> {
    // Natively there's no host, so the provider runs without serving.
    let serving = palette::serve_search().ok();
    Ok(Search { serving })
}

achart_sdk::compute_plugin!(
    idle,
    id = "test.search",
    services = SERVICES,
    palette = search,
    permissions = [],
);
