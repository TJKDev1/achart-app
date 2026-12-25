//! `test.faulty`: a node whose update fails, for the app's tests of what a panel for trading shows and
//! where its orders go then. The app never bundles it, and a test loads it under another plugin's id.
//!
//! It says that it is connected, as a source or the paper broker does. Then
//!
//! - it has the inputs of a panel for trading, and the first time that it starts over it answers with an
//!   error, once. That is when such a panel goes to another account;
//! - with the setting `traps`, it has no inputs and its second update traps, so the host stops it.

use achart_plugin_account_view::books;
use achart_sdk::core::{Change, Context, Input, Node, NodeError, Schema};
use achart_sdk::draw::text::Measure;
use achart_sdk::draw::theme::Lengths;
use achart_sdk::host::source::{self, ConnectionState};
use achart_sdk::panel::{Cursor, Event, Handled, View, Viewed};
use achart_sdk::{Panel, Settings};

#[derive(Debug)]
struct Faulty {
    traps: bool,
    has_run: bool,
    has_failed: bool,
}

impl Node for Faulty {
    fn inputs(&self) -> Vec<Schema> {
        if self.traps {
            Vec::new()
        } else {
            books::inputs()
        }
    }

    fn outputs(&self) -> Vec<Schema> {
        Vec::new()
    }

    fn update(
        &mut self,
        context: &mut Context<'_>,
        _inputs: &[Input<'_>],
    ) -> Result<Vec<Vec<Change>>, NodeError> {
        let is_first = !std::mem::replace(&mut self.has_run, true);
        if is_first {
            // Natively there is no host to tell.
            let _told = source::set_connection_state(ConnectionState::Connected);
            return Ok(Vec::new());
        }
        assert!(!self.traps, "the test asked for it");
        if context.starting_over() && !std::mem::replace(&mut self.has_failed, true) {
            return Err(NodeError {
                message: "the test asked for it".into(),
            });
        }
        Ok(Vec::new())
    }
}

impl Panel for Faulty {
    fn view(
        &mut self,
        _view: &View,
        _lengths: &Lengths,
        _measure: &dyn Measure,
    ) -> Result<Viewed, String> {
        Ok(Viewed {
            title: "Faulty".into(),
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
fn faulty(settings: &Settings) -> Result<Faulty, String> {
    Ok(Faulty {
        traps: settings.bool("traps").unwrap_or_default(),
        has_run: false,
        has_failed: false,
    })
}

achart_sdk::panel_plugin!(
    faulty,
    id = "test.faulty",
    name = "Faulty",
    permissions = []
);
