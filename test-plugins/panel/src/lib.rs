//! `test.panel`: a panel with nothing in it, for the app's tests of a dock with two panels. The app
//! never bundles it.

use achart_sdk::core::{Change, Context, Input, Node, NodeError, Schema};
use achart_sdk::draw::text::Measure;
use achart_sdk::draw::theme::Lengths;
use achart_sdk::panel::{Cursor, Event, Handled, View, Viewed};
use achart_sdk::{Panel, Settings};

/// The panel, which draws nothing and leaves every event to the host.
#[derive(Debug)]
struct Empty;

impl Node for Empty {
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

impl Panel for Empty {
    fn view(
        &mut self,
        _view: &View,
        _lengths: &Lengths,
        _measure: &dyn Measure,
    ) -> Result<Viewed, String> {
        Ok(Viewed {
            title: "Empty".into(),
            ..Viewed::default()
        })
    }

    fn input(
        &mut self,
        _event: &Event,
        _lengths: &Lengths,
        _measure: &dyn Measure,
    ) -> Result<Handled, String> {
        Ok(Handled {
            used: false,
            redraw: false,
            wake: false,
            cursor: Cursor::Arrow,
        })
    }
}

#[expect(
    clippy::unnecessary_wraps,
    reason = "the SDK's macro takes a function that can refuse the settings"
)]
fn empty(_settings: &Settings) -> Result<Empty, String> {
    Ok(Empty)
}

achart_sdk::panel_plugin!(empty, id = "test.panel", name = "Empty", permissions = []);
