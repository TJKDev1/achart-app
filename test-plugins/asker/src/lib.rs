//! `test.asker`: a panel with a word for each order that it can request, for the app's tests of what
//! becomes of one. The app never bundles it, and a test loads it as one of the panels for trading, whose
//! inputs it has.
//!
//! Each word is a line of its own, and a press on it requests what [`WORDS`] says. What goes to an order
//! goes to the last one that rests. The panel checks nothing and never says what became of a request, so
//! the words that a test finds are the app's.

use achart_plugin_account_view::books::{self, Books, Name};
use achart_sdk::core::{Change, Context, Input, Node, NodeError, Schema, Timestamp};
use achart_sdk::draw::input::{Button, Input as Pressed, PointerAction};
use achart_sdk::draw::text::Measure;
use achart_sdk::draw::theme::{ColorToken, FontToken, Lengths, WeightToken};
use achart_sdk::draw::{Command, Font, Length, Point, Weight};
use achart_sdk::host::order::{NewOrder, OrderName, OrderRequest, request_order};
use achart_sdk::panel::{Event, Handled, View, Viewed};
use achart_sdk::{Orders, Panel, Permission, Settings};

/// The words, from the top.
const WORDS: [&str; 8] = [
    "Ask buy",
    "Ask too much",
    "Ask limit",
    "Ask target",
    "Ask stop",
    "Ask close",
    "Ask cancel",
    "Ask move",
];
/// The height of a line, in pixels.
const LINE: f32 = 20.0;

#[derive(Debug, Default)]
struct Asker {
    books: Books,
}

impl Asker {
    /// The last order that rests.
    fn resting(&self) -> Option<OrderName> {
        let Name {
            by_strategy,
            time,
            id,
        } = self.books.orders.last()?.name;
        Some(OrderName {
            strategy: by_strategy?,
            time: Timestamp(time),
            id: id?,
        })
    }

    /// What `word` requests, below the price of 100 or so that the tests have.
    fn request(&self, word: &str) -> Option<OrderRequest> {
        let limit_at = |limit| NewOrder {
            limit: Some(limit),
            until: Some(NewOrder::UNTIL_CANCELLED),
            ..NewOrder::market(2.0)
        };
        Some(match word {
            "Ask buy" => OrderRequest::Place(NewOrder::market(1.0)),
            "Ask too much" => OrderRequest::Place(NewOrder::market(-1000.0)),
            "Ask limit" => OrderRequest::Place(limit_at(50.0)),
            "Ask target" => OrderRequest::Place(NewOrder {
                quantity: -1.0,
                ..limit_at(110.0)
            }),
            "Ask stop" => OrderRequest::Place(NewOrder {
                stop: Some(20.0),
                closes: true,
                until: Some(NewOrder::UNTIL_CANCELLED),
                ..NewOrder::market(-1.0)
            }),
            "Ask close" => OrderRequest::Close,
            "Ask cancel" => OrderRequest::Cancel(self.resting()?),
            "Ask move" => OrderRequest::Replace {
                order: self.resting()?,
                with: limit_at(40.0),
            },
            _ => return None,
        })
    }
}

impl Node for Asker {
    fn inputs(&self) -> Vec<Schema> {
        books::inputs()
    }

    fn input_is_optional(&self, _port: usize) -> bool {
        true
    }

    fn outputs(&self) -> Vec<Schema> {
        Vec::new()
    }

    fn update(
        &mut self,
        context: &mut Context<'_>,
        inputs: &[Input<'_>],
    ) -> Result<Vec<Vec<Change>>, NodeError> {
        let start = context.starting_over().then(|| context.now());
        let _changed = self.books.read(inputs, start);
        Ok(Vec::new())
    }
}

impl Panel for Asker {
    fn view(
        &mut self,
        _view: &View,
        _lengths: &Lengths,
        _measure: &dyn Measure,
    ) -> Result<Viewed, String> {
        let feet = (1_u8..).map(|line| f32::from(line) * LINE);
        let words = WORDS.iter().zip(feet).map(|(word, foot)| Command::Text {
            origin: Point::new(0.0, foot - LINE / 4.0),
            content: (*word).to_owned(),
            size: Length::Pixels(LINE / 2.0),
            color: ColorToken::Text.into(),
            font: Font::Token(FontToken::Ui),
            weight: Weight::Token(WeightToken::Text),
        });
        Ok(Viewed {
            commands: words.collect(),
            title: "Asker".into(),
            ..Viewed::default()
        })
    }

    fn input(
        &mut self,
        event: &Event,
        _lengths: &Lengths,
        _measure: &dyn Measure,
    ) -> Result<Handled, String> {
        if let Event::Input(Pressed::Pointer(pointer)) = event
            && pointer.action == PointerAction::Pressed(Button::Primary)
        {
            let mut feet = (1_u8..).map(|line| f32::from(line) * LINE);
            let line = feet.position(|foot| pointer.point.y < foot);
            let word = line.and_then(|line| WORDS.get(line));
            if let Some(request) = word.and_then(|word| self.request(word)) {
                // The order goes on without the call, which would only tell the panel of it.
                let _call = request_order(request, None).map_err(|error| error.message)?;
            }
        }
        Ok(Handled {
            used: true,
            ..Handled::default()
        })
    }
}

#[expect(
    clippy::unnecessary_wraps,
    reason = "the SDK's macro takes a function that can refuse the settings"
)]
fn asker(_settings: &Settings) -> Result<Asker, String> {
    Ok(Asker::default())
}

achart_sdk::panel_plugin!(
    asker,
    id = "test.asker",
    name = "Asker",
    permissions = [Permission::Orders(Orders::Paper)]
);
