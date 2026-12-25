//! The node: the broker's ports around the account.

use achart_sdk::core::{Change, ColumnSpec, ColumnType, Context, Input, Node, NodeError, Schema};
use achart_sdk::host::{LogLevel, log};
use achart_trading::{
    fills_schema, hand_orders_schema, open_orders_schema, orders_schema, positions_schema, reason,
    terms_schema,
};

use crate::keeper::{Keeper, Opened, Sent, Told, Update, Wanted};
use crate::store::Store;
use crate::tables::{self, Bars, Fill, Known, Log};
use crate::{Costs, Market, Name, OpenOrder, Row, Standing, Time};

/// A paper broker in the graph.
#[derive(Debug)]
pub(crate) struct Paper<S> {
    keeper: Keeper<S>,
    costs: Costs,
    /// The account's market.
    market: String,
    /// Whether the app connected the source's row about its market, so its name and its steps come
    /// from there.
    has_terms: bool,
    /// The other market whose prices come, once the log says so.
    strange: Option<String>,
    /// Whether the log says that no account can count with the market's steps.
    says_unusable: bool,
    bars: Bars,
    /// What was said about the strategy's orders and about those by hand.
    logs: [Log; 2],
    /// The account as it was last saved, once it is read.
    saved: Option<Saved>,
    /// The time of the last row of `positions`.
    dated: Option<Time>,
}

/// What the node tells of a saved account.
#[derive(Debug)]
struct Saved {
    open_orders: Vec<OpenOrder>,
    standing: Standing,
    market: Market,
    /// Since when it knows the market.
    since: Time,
}

/// Whose prices the source has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Whose {
    /// The account's market's, as far as anybody can tell.
    Ours,
    /// The source hasn't said it yet.
    Unknown,
    Other,
}

/// What an update has to write anew.
#[derive(Clone, Copy, Debug)]
struct Anew {
    /// The node starts over, or the account was read or began. Every output starts with a reset
    /// then.
    begins: bool,
    /// Something was saved.
    saved: bool,
    /// A price came.
    priced: bool,
}

impl<S: Store> Paper<S> {
    pub(crate) fn new((wanted, has_terms): (Wanted, bool), store: S) -> Self {
        Self {
            costs: wanted.costs,
            market: wanted.market.clone(),
            strange: None,
            says_unusable: false,
            keeper: Keeper::new(wanted, store),
            has_terms,
            bars: Bars::default(),
            logs: Default::default(),
            saved: None,
            dated: None,
        }
    }

    /// Whose prices the source has, which it calls `named`. The log hears of another market once.
    fn whose(&mut self, named: Option<&str>) -> Whose {
        let Some(named) = named else {
            return if self.has_terms {
                Whose::Unknown
            } else {
                Whose::Ours
            };
        };
        if named == self.market {
            self.strange = None;
            return Whose::Ours;
        }
        if self.strange.as_deref() != Some(named) {
            log(
                LogLevel::Error,
                &format!(
                    "The account is for {:?}, but the prices are of {named:?}. It takes none of them, \
                     and no order.",
                    self.market
                ),
            );
            self.strange = Some(named.to_owned());
        }
        Whose::Other
    }

    /// Says once in the log if a new account waits for steps and those `known` can't be used.
    fn say_unusable(&mut self, known: Known) {
        let is_unusable = known == Known::Unusable && self.keeper.waits_for_market();
        if is_unusable && !self.says_unusable {
            log(
                LogLevel::Error,
                &format!(
                    "No account can begin in {:?}: the source's steps of its prices or sizes, or its \
                     smallest order, can't be used.",
                    self.market
                ),
            );
        }
        self.says_unusable = is_unusable;
    }

    /// Refuses the orders in `rows` and leaves the cancels.
    fn refuse_orders(&mut self, rows: &mut Vec<Row>, (strategy, now): (bool, Time)) {
        for row in rows.extract_if(.., |row| row.cancels.is_none()) {
            self.refuse(&Sent::new((row, strategy), now), now, reason::NO_PRICE);
        }
    }

    fn refuse(&mut self, sent: &Sent, now: Time, reason: &'static str) {
        // As the account dates its answers.
        let bar = self.bars.newest.filter(|_| sent.strategy);
        let time = bar.map_or(now, |bar| bar.time);
        let old = self.replaced_by(sent);
        if let Some(fill) = Fill::refusal(sent, old, (time, reason)) {
            self.log(fill);
        }
    }

    /// The order that `sent` was to replace, if it rests in the account.
    fn replaced_by(&self, sent: &Sent) -> Option<&OpenOrder> {
        let old = Name {
            strategy: sent.strategy,
            time: sent.row.replaces?,
            id: sent.row.id?,
        };
        let mut open = self.saved.iter().flat_map(|saved| &saved.open_orders);
        open.find(|order| order.name == old)
    }

    /// Notes what may be told.
    fn note(&mut self, told: Told, now: Time) {
        if let Some(opened) = told.opened {
            self.open(opened, now);
        }
        for sent in &told.refused {
            self.refuse(sent, now, reason::NO_ACCOUNT);
        }
        for sent in &told.in_use {
            self.refuse(sent, now, reason::IN_USE);
        }
        for news in told.news {
            for answer in &news.answers {
                self.log(answer.into());
            }
            if let Some(saved) = &mut self.saved {
                saved.open_orders = news.open_orders;
                saved.standing = news.standing;
            }
        }
    }

    fn open(&mut self, opened: Opened, now: Time) {
        for (log, strategy) in self.logs.iter_mut().zip([true, false]) {
            let history = opened.history.iter();
            let history = history.filter(|answer| answer.name.strategy == strategy);
            log.add_history(history.map(Fill::from));
        }
        self.saved = Some(Saved {
            open_orders: opened.open_orders,
            standing: opened.standing,
            market: opened.market,
            since: now,
        });
    }

    fn log(&mut self, fill: Fill) {
        let [by_strategy, by_hand] = &mut self.logs;
        let log = if fill.name.strategy {
            by_strategy
        } else {
            by_hand
        };
        log.push(fill);
    }

    /// The changes to the outputs, in their order.
    fn changes(&mut self, anew: Anew) -> Result<Vec<Vec<Change>>, NodeError> {
        let [by_strategy, by_hand] = &mut self.logs;
        let fills = by_strategy.changes(anew.begins)?;
        // Before the account is read the host would take an empty list as news.
        let hand_fills = if self.saved.is_none() && by_hand.is_silent() {
            Vec::new()
        } else {
            by_hand.changes(anew.begins)?
        };
        let Some(saved) = &self.saved else {
            return Ok(vec![fills, hand_fills, Vec::new(), Vec::new(), Vec::new()]);
        };
        let whole = |is_due: bool, rows: &dyn Fn() -> Result<_, NodeError>| {
            let change = is_due.then(|| rows().map(Change::Reset)).transpose()?;
            Ok::<Vec<Change>, NodeError>(change.into_iter().collect())
        };
        let open_orders = whole(anew.begins || anew.saved, &|| {
            tables::open_orders(&saved.open_orders)
        })?;
        let terms = whole(anew.begins, &|| {
            tables::terms(saved.market, self.costs, saved.since)
        })?;
        let positions = self.position(anew.begins, anew.saved || anew.priced)?;
        Ok(vec![fills, hand_fills, open_orders, positions, terms])
    }

    /// The change to `positions`, which has one row for each bar.
    fn position(&mut self, begins: bool, is_due: bool) -> Result<Vec<Change>, NodeError> {
        let (Some(saved), Some(bar)) = (&self.saved, self.bars.newest) else {
            return Ok(Vec::new());
        };
        let dated = self.dated.filter(|_| !begins);
        if !is_due && dated.is_some() {
            return Ok(Vec::new());
        }
        // After a jump back the newest bar is an older one, and no row is dated before the last.
        let time = bar.time.max(dated.unwrap_or(Time::MIN));
        let row = tables::position(&saved.standing, time, bar.close)?;
        self.dated = Some(time);
        Ok(vec![match dated {
            None => Change::Reset(row),
            Some(dated) if dated == time => Change::UpdateLast(row),
            Some(_) => Change::Append(row),
        }])
    }
}

impl<S: Store> Node for Paper<S> {
    fn inputs(&self) -> Vec<Schema> {
        let schema = |texts: &[&str], numbers: &[&str]| {
            let all = |names: &[&str], of: ColumnType| {
                let columns = names.iter().map(|&name| ColumnSpec::new(name, of));
                columns.collect::<Vec<_>>()
            };
            let columns = [
                all(&["time"], ColumnType::Timestamp),
                all(texts, ColumnType::Str),
                all(numbers, ColumnType::F64),
            ];
            Schema {
                columns: columns.concat(),
                key: Some(ColumnType::Timestamp),
                tags: Vec::new(),
            }
        };
        vec![
            schema(&[], &["open", "high", "low", "close"]),
            // A strategy may know nothing of the further columns (engine ADR 0105).
            Schema {
                columns: orders_schema().columns.into_iter().take(7).collect(),
                ..orders_schema()
            },
            hand_orders_schema(),
            // A source knows only a part of its market's terms.
            schema(
                &["market", "currency"],
                &["min_size", "size_step", "price_step"],
            ),
        ]
    }

    fn input_is_optional(&self, port: usize) -> bool {
        port > 0
    }

    fn outputs(&self) -> Vec<Schema> {
        vec![
            fills_schema(),
            fills_schema(),
            open_orders_schema(),
            positions_schema(),
            terms_schema(),
        ]
    }

    fn update(
        &mut self,
        context: &mut Context<'_>,
        inputs: &[Input<'_>],
    ) -> Result<Vec<Vec<Change>>, NodeError> {
        let [bars, orders, hand_orders, terms] = inputs else {
            return Err(NodeError {
                message: "the broker has four inputs".into(),
            });
        };
        let now = context.now().0;
        let named = tables::named(terms.dataset);
        let whose = self.whose(named.map(|(market, _)| market));
        let prices = self.bars.read(bars, whose == Whose::Ours);
        let has_price = !matches!(prices, crate::Prices::None);
        let (is_reset, mut strategy_rows) = tables::sent(orders.changes);
        // Every input begins with a reset when the broker itself starts over, whatever its strategy
        // does (engine ADR 0105).
        let strategy_reset = is_reset && !context.starting_over();
        let (_, mut hand_rows) = tables::sent(hand_orders.changes);
        if whose == Whose::Other {
            self.refuse_orders(&mut strategy_rows, (true, now));
            self.refuse_orders(&mut hand_rows, (false, now));
        }
        let known = match whose {
            Whose::Ours => tables::market(bars.dataset, terms.dataset, self.has_terms),
            Whose::Unknown | Whose::Other => Known::Nothing,
        };
        let told = self.keeper.update(Update {
            now,
            // The prices of another market never become the ones it waits for either.
            is_unusable: known == Known::Unusable || whose == Whose::Other,
            has_cause: inputs.iter().any(|input| !input.changes.is_empty()),
            market: match known {
                Known::Market(market) => Some(market),
                Known::Nothing | Known::Unusable => None,
            },
            currency: named.map(|(_, currency)| currency.to_owned()),
            strategy_reset,
            strategy_rows,
            prices,
            hand_rows,
            newest: self.bars.newest,
        });
        self.say_unusable(known);
        let anew = Anew {
            begins: context.starting_over() || told.opened.is_some(),
            saved: !told.news.is_empty(),
            priced: has_price,
        };
        self.note(told, now);
        self.changes(anew)
    }
}

#[cfg(test)]
mod tests;
