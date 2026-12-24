//! What the user typed and chose.

use achart_plugin_account_view::numbers::{amount, exact, money_decimals};
use achart_plugin_account_view::typed::{Counts, Text, Typed};

use crate::Step;

/// Which way an order trades.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Side {
    /// It buys coins.
    #[default]
    Buy,
    /// It sells coins that are held.
    Sell,
}

/// What an order waits for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    /// Nothing: it takes the next price.
    Market,
    /// A price that is no worse.
    #[default]
    Limit,
    /// A price that is no better, and then the next one.
    Stop,
}

/// What the size is typed in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Unit {
    /// The currency that is traded.
    #[default]
    Coins,
    /// The currency that pays for it.
    Money,
    /// A share of the most that can be bought or sold.
    Percent,
}

/// A field with a number.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    /// The order's price.
    Price,
    /// Its size.
    Amount,
    /// The price of its stop.
    Stop,
    /// The price of its target.
    Target,
}

impl Field {
    /// All of them, from the top.
    pub const ALL: [Self; 4] = [Self::Price, Self::Amount, Self::Stop, Self::Target];
}

/// The texts of the fields.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Texts {
    /// That of [`Field::Price`].
    pub price: Text,
    /// That of [`Field::Amount`].
    pub amount: Text,
    /// That of [`Field::Stop`].
    pub stop: Text,
    /// That of [`Field::Target`].
    pub target: Text,
}

impl Texts {
    /// The text of `field`.
    #[must_use]
    pub fn of(&self, field: Field) -> &Text {
        match field {
            Field::Price => &self.price,
            Field::Amount => &self.amount,
            Field::Stop => &self.stop,
            Field::Target => &self.target,
        }
    }

    /// The text of `field`, to change it.
    pub fn of_mut(&mut self, field: Field) -> &mut Text {
        match field {
            Field::Price => &mut self.price,
            Field::Amount => &mut self.amount,
            Field::Stop => &mut self.stop,
            Field::Target => &mut self.target,
        }
    }
}

/// Which exits an order carries.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Exits {
    /// A sale below the entry.
    pub stop: bool,
    /// A sale above the entry.
    pub target: bool,
}

/// The order the user is writing. The default is an empty ticket, which another account starts with.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Draft {
    /// Which way it trades.
    pub side: Side,
    /// What it waits for.
    pub kind: Kind,
    /// What its size is typed in.
    pub unit: Unit,
    /// What stands in the fields.
    pub texts: Texts,
    /// The exits it carries, which only a buy has.
    pub exits: Exits,
}

impl Draft {
    /// What the number in `field` counts, in a market whose money is `quote`.
    fn counts<'a>(&self, field: Field, quote: &'a str) -> Counts<'a> {
        match (field, self.unit) {
            (Field::Amount, Unit::Coins) => Counts::Coins,
            (Field::Amount, Unit::Percent) => Counts::Percent,
            (Field::Price | Field::Stop | Field::Target, _) | (Field::Amount, Unit::Money) => {
                Counts::Money(quote)
            }
        }
    }

    /// The number in `field`, in a market whose money is `quote`.
    #[must_use]
    pub fn read(&self, field: Field, quote: &str) -> Typed {
        Typed::read(self.texts.of(field).as_str(), self.counts(field, quote))
    }

    /// Writes the number in `field` as the market does, as when the user leaves the field: a price on
    /// the nearest step, and a size on the one below. Says whether the user has to see that before
    /// anything is sent: it is another number now, or a comma or a `k` in it could have been meant in
    /// another way.
    ///
    /// `price` and `size` are the market's steps. A text that is no number stays.
    pub fn settle(&mut self, field: Field, (price, size): (Step, Step), quote: &str) -> bool {
        let (counts, unit) = (self.counts(field, quote), self.unit);
        let write = |typed: f64| match (field, unit) {
            (Field::Price | Field::Stop | Field::Target, _) => {
                price.write_price(price.nearest(typed))
            }
            (Field::Amount, Unit::Coins) => size.write_size(size.down(typed)),
            (Field::Amount, Unit::Money) => {
                let step = Step::of_decimals(money_decimals(quote));
                amount(step.down(typed), quote)
            }
            (Field::Amount, Unit::Percent) => exact(Step::of_decimals(2).down(typed), 0),
        };
        self.texts.of_mut(field).settle(counts, write)
    }
}
