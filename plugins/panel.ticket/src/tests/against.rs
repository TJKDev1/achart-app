//! The ticket and the paper account side by side: what the ticket offers is what the account takes,
//! and what it says is left of the other orders is what the account leaves.

use std::collections::BTreeMap;

use achart_plugin_account_view::books::Books;
use achart_plugin_broker_paper::{
    Account as Paper, Bar, Costs, Market, Name, Prices, Reason, Row, Step, UNTIL_CANCELLED,
};

use super::made::{Account, STANDING, data};
use super::{read, sums, wrong};
use crate::{Draft, Exits, Field, Kind, Resting, Side, Texts, Unit};

const SECOND: i64 = 1_000_000_000;

/// Numbers that look random and are the same in every run.
pub(super) struct Dice(pub(super) u64);

impl Dice {
    pub(super) fn below(&mut self, end: u64) -> i64 {
        let next = self.0.wrapping_mul(6_364_136_223_846_793_005);
        self.0 = next.wrapping_add(1_442_695_040_888_963);
        i64::try_from((self.0 >> 33) % end).unwrap()
    }

    pub(super) fn one_of<T: Copy>(&mut self, of: &[T]) -> T {
        of[usize::try_from(self.below(of.len() as u64)).unwrap()]
    }
}

/// `steps` of `10^-decimals`, as a source writes it.
pub(super) fn exact(steps: i64, decimals: u8) -> f64 {
    format!("{steps}e-{decimals}").parse().unwrap()
}

/// A paper account in a market with its own steps and costs, and its clock.
struct Desk {
    paper: Paper,
    decimals: (u8, u8),
    /// The fee and the slippage in millionths.
    costs: (u32, u32),
    smallest: f64,
    price: f64,
    now: i64,
}

impl Desk {
    fn new(dice: &mut Dice) -> Self {
        let decimals = (dice.one_of(&[0, 1, 2, 5]), dice.one_of(&[0, 1, 4, 8]));
        let fee = dice.one_of(&[0, 1, 2_600, 4_000, 99_999]);
        let slippage = dice.one_of(&[0, 1, 500, 20_000]);
        // Small prices too, where one step is a big share.
        let most = dice.one_of(&[3, 50, 9_000_000]);
        let price = exact(1 + dice.below(most), decimals.0);
        // One in four is between two steps, as where the broker was given a coarser step.
        let between = exact(dice.one_of(&[0, 0, 0, 4]), decimals.0 + 1);
        let smallest = exact(1 + dice.below(20), decimals.1);
        let market = Market::new(decimals.0, decimals.1, Some(smallest)).unwrap();
        let balance = exact(1 + dice.below(5_000_000_000), dice.one_of(&[0, 2, 4]));
        // Up to the most coins that an account holds, and past that.
        let coins = dice.one_of(&[10_000_000_000_000, 10_000_000_000_000_000]);
        let balance = balance.min((price * exact(coins, decimals.1)).ceil());
        let costs = Costs::new(fee, slippage).unwrap();
        let mut desk = Self {
            paper: Paper::new(market, costs, balance).unwrap(),
            decimals,
            costs: (fee, slippage),
            smallest,
            price: price + between,
            now: 0,
        };
        desk.trade(Vec::new(), Vec::new());
        desk
    }

    /// One step at the same price with these rows of a strategy and by hand.
    fn trade(&mut self, strategy_rows: Vec<Row>, hand_rows: Vec<Row>) -> Vec<(Name, Reason)> {
        let price = Some(self.price);
        let bar = Bar {
            time: self.now,
            open: price,
            high: price,
            low: price,
            close: price,
        };
        self.step(Step {
            strategy_rows,
            hand_rows,
            prices: Prices::Live(vec![bar]),
            ..Step::default()
        })
    }

    /// Places the order of `row` by hand before the next price comes.
    fn place(&mut self, row: Row) -> Vec<(Name, Reason)> {
        self.step(Step {
            hand_rows: vec![row],
            ..Step::default()
        })
    }

    /// Says what was refused or cut.
    fn step(&mut self, step: Step) -> Vec<(Name, Reason)> {
        let answers = self.paper.step(&Step {
            now: self.now,
            ..step
        });
        self.now += SECOND;
        let answers = answers.into_iter();
        let told = answers.filter_map(|answer| Some((answer.name, answer.reason?)));
        told.collect()
    }

    fn row(&self, id: i64, quantity: f64) -> Row {
        Row {
            time: self.now,
            id: Some(id),
            quantity: Some(quantity),
            until: Some(UNTIL_CANCELLED),
            ..Row::default()
        }
    }

    /// The step at `share` of the price, or the first one.
    fn steps_of_price(&self, share: f64) -> f64 {
        let decimals = usize::from(self.decimals.0);
        let price: f64 = format!("{:.decimals$}", self.price * share)
            .parse()
            .unwrap();
        price.max(exact(1, self.decimals.0))
    }

    /// How many of the market's steps `size` is, which its text says to the last digit.
    fn steps_of(&self, size: f64) -> i64 {
        let decimals = usize::from(self.decimals.1);
        let digits = format!("{size:.decimals$}").replace('.', "");
        digits.parse().unwrap()
    }

    /// `size` and `more` of the market's steps.
    fn steps_more(&self, size: f64, more: i64) -> f64 {
        exact(self.steps_of(size) + more, self.decimals.1)
    }

    /// What the account says, read from its outputs as the ticket gets them.
    fn books(&self) -> Books {
        let share = |millionths: u32| exact(millionths.into(), 6);
        let steps = (exact(1, self.decimals.0), exact(1, self.decimals.1));
        let standing = self.paper.standing();
        let text = |value: Option<f64>| value.map_or("-".to_owned(), |value| value.to_string());
        let average = text(standing.average);
        let row = format!(
            "1 {} {average} {} {} {}",
            standing.position, standing.free_position, standing.cash, standing.free_cash
        );
        let terms = format!(
            "1 {0} {0} {1} {2} {3} {4} 1",
            share(self.costs.0),
            share(self.costs.1),
            self.smallest,
            steps.1,
            steps.0
        );
        let mut orders = self.paper.open_orders();
        // The order the contract gives them in.
        orders.sort_by_key(|order| (order.name.time, order.name.id, order.name.strategy));
        let mut account = Account {
            positions: data(STANDING, &[&row]),
            terms: data(
                "time taker_fee maker_fee slippage min_size size_step price_step exits",
                &[&terms],
            ),
            bars: data("time close", &[&format!("1 {}", self.price)]),
            ..Account::empty()
        };
        account.orders = data("time id remaining limit stop closes strategy", &[]);
        let mut books = read(&account);
        books.orders = orders
            .iter()
            .map(|order| achart_plugin_account_view::books::Order {
                name: named(order.name),
                remaining: Some(order.remaining),
                prices: Some(achart_plugin_account_view::books::Prices {
                    limit: order.limit,
                    stop: order.stop,
                }),
                closes: order.closes,
                ..achart_plugin_account_view::books::Order::default()
            })
            .collect();
        books
    }
}

fn named(name: Name) -> achart_plugin_account_view::books::Name {
    achart_plugin_account_view::books::Name {
        by_strategy: Some(name.strategy),
        time: name.time,
        id: Some(name.id),
    }
}

fn draft(side: Side, kind: Kind, (unit, amount): (Unit, &str), price: f64) -> Draft {
    Draft {
        side,
        kind,
        unit,
        texts: Texts {
            amount: amount.into(),
            price: price.to_string().as_str().into(),
            ..Texts::default()
        },
        exits: Exits::default(),
    }
}

/// Why a copy of `desk` refuses or cuts an order of `kind` for `size`, if it does.
fn refusal(
    desk: &Desk,
    side: Side,
    (kind, price): (Kind, Option<f64>),
    amount: f64,
) -> Option<Reason> {
    let mut desk = Desk {
        paper: desk.paper.clone(),
        ..*desk
    };
    let row = desk.row(99, if side == Side::Buy { amount } else { -amount });
    let row = match kind {
        Kind::Market => row,
        Kind::Limit => Row {
            limit: price,
            ..row
        },
        Kind::Stop => Row { stop: price, ..row },
    };
    let mut told = desk.place(row).into_iter();
    let told = told.find(|(name, _)| name.id == 99);
    told.map(|(_, reason)| reason)
}

/// A desk that may have claimed some cash already, and a kind of order with its price.
fn desk_with_cash(dice: &mut Dice) -> (Desk, Kind, f64) {
    let mut desk = Desk::new(dice);
    let kind = dice.one_of(&[Kind::Market, Kind::Limit, Kind::Stop]);
    let price = match kind {
        Kind::Market => desk.price,
        Kind::Limit => desk.steps_of_price(dice.one_of(&[0.5, 0.9, 1.0, 1.1, 3.0])),
        Kind::Stop => {
            let above = desk.steps_of_price(dice.one_of(&[1.0, 1.01, 1.5, 7.0]));
            above + exact(1, desk.decimals.0)
        }
    };
    if dice.below(2) == 0 {
        let row = Row {
            limit: Some(desk.price),
            ..desk.row(0, desk.smallest)
        };
        desk.trade(Vec::new(), vec![row]);
    }
    (desk, kind, price)
}

#[test]
fn a_buy_with_all_the_cash_is_taken_and_a_little_more_is_not() {
    let mut taken = BTreeMap::new();
    for seed in 0..2_500 {
        let (desk, kind, price) = desk_with_cash(&mut Dice(seed));
        let books = desk.books();
        let sums = sums(
            &draft(Side::Buy, kind, (Unit::Percent, "100"), price),
            &books,
        );
        let refused = |size: f64| refusal(&desk, Side::Buy, (kind, sums.price), size);
        // One step, or some where the cash has more digits than an `f64` holds.
        let cash = books.standing.unwrap().free_cash.unwrap();
        let digits = format!("{cash:.0}").len() + usize::from(desk.decimals.0 + desk.decimals.1);
        let more = if digits < 15 { 1 } else { 12 };
        if let Some(field) = sums.stops_at() {
            let why = wrong(&sums, field);
            let is_none = ["Minimum", "No price"]
                .iter()
                .any(|word| why.starts_with(word));
            assert!(is_none, "{seed}: {why} {sums:?}");
            let least = desk.steps_more(desk.smallest, more - 1);
            assert!(refused(least).is_some(), "{seed}: {sums:?}");
            continue;
        }
        let size = sums.size.unwrap();
        assert_eq!(refused(size), None, "{seed}: {sums:?}");
        let more = refused(desk.steps_more(size, more));
        let is_refused = matches!(
            more,
            Some(Reason::NoCash | Reason::TooLarge | Reason::Invalid)
        );
        assert!(is_refused, "{seed}: more than all, {more:?} {sums:?}");
        *taken.entry(format!("{kind:?}")).or_insert(0) += 1;
    }
    assert!(taken.values().all(|&count| count > 200), "{taken:?}");
}

#[test]
fn a_stop_at_the_last_price_is_taken_and_trades_at_the_next() {
    for (side, quantity, left) in [(Side::Buy, 1.0, 3.0), (Side::Sell, -1.0, 1.0)] {
        let market = Market::new(1, 4, None).unwrap();
        let costs = Costs::new(0, 0).unwrap();
        let mut desk = Desk {
            paper: Paper::new(market, costs, 1_000.0).unwrap(),
            decimals: (1, 4),
            costs: (0, 0),
            smallest: 0.0001,
            price: 100.0,
            now: 0,
        };
        desk.trade(Vec::new(), Vec::new());
        desk.trade(Vec::new(), vec![desk.row(1, 2.0)]);
        desk.trade(Vec::new(), Vec::new());
        assert_eq!(desk.paper.standing().position.to_string(), "2");

        let draft = draft(side, Kind::Stop, (Unit::Coins, "1"), 100.0);
        let sums = sums(&draft, &desk.books());
        assert_eq!(sums.stops_at(), None, "{side:?}");
        assert_eq!(wrong(&sums, Field::Price), "Fills now", "{side:?}");
        let row = Row {
            stop: Some(100.0),
            ..desk.row(2, quantity)
        };
        assert_eq!(desk.place(row), [], "{side:?}");
        assert_eq!(desk.paper.open_orders().len(), 1);
        desk.trade(Vec::new(), Vec::new());
        assert_eq!(desk.paper.open_orders().len(), 0, "{side:?}");
        assert_eq!(desk.paper.standing().position.to_string(), left.to_string());
    }
}

#[test]
fn cash_that_an_f64_rounds_up_is_not_all_offered() {
    let market = Market::new(6, 8, None).unwrap();
    let costs = Costs::new(0, 1).unwrap();
    for ulps in 0..200 {
        let balance = (0..ulps).fold(412.705_283_543_252_73_f64, |cash, _| cash.next_up());
        let mut desk = Desk {
            paper: Paper::new(market, costs, balance).unwrap(),
            decimals: (6, 8),
            costs: (0, 1),
            smallest: 1e-8,
            price: 0.000_01,
            now: 0,
        };
        desk.trade(Vec::new(), Vec::new());
        let draft = draft(Side::Buy, Kind::Stop, (Unit::Percent, "100"), 0.000_038);
        let sums = sums(&draft, &desk.books());
        let order = (Kind::Stop, sums.price);
        let told = refusal(&desk, Side::Buy, order, sums.size.unwrap());
        assert_eq!(told, None, "{balance}: {sums:?}");
    }
}

/// Buys a little with a stop that the price has passed by the time it fills, so the stop waits to sell.
/// The price has to fall for that.
fn buy_past_its_stop(desk: &mut Desk, by_strategy: bool) {
    let (limit, stop) = (desk.steps_of_price(0.9), desk.steps_of_price(0.8));
    let price = desk.steps_of_price(0.7);
    if price >= stop || stop >= limit {
        return;
    }
    let row = Row {
        limit: Some(limit),
        stop_loss: Some(stop),
        ..desk.row(1, desk.steps_more(desk.smallest, 5))
    };
    if by_strategy {
        desk.trade(vec![row], Vec::new());
    } else {
        desk.trade(Vec::new(), vec![row]);
    }
    desk.price = price;
    desk.trade(Vec::new(), Vec::new());
}

/// A desk that holds coins, with sales by hand and of a strategy that rest.
fn desk_with_sales(dice: &mut Dice) -> Option<Desk> {
    let mut desk = Desk::new(dice);
    let books = desk.books();
    let buy = draft(Side::Buy, Kind::Market, (Unit::Percent, "60"), desk.price);
    let bought = sums(&buy, &books);
    if bought.stops_at().is_some() {
        return None;
    }
    // One in two comes with a stop.
    let stop = desk.steps_of_price(0.5);
    let row = Row {
        stop_loss: (dice.below(2) == 0 && stop < desk.price).then_some(stop),
        ..desk.row(1, bought.size?)
    };
    desk.trade(Vec::new(), vec![row]);
    desk.trade(Vec::new(), Vec::new());
    if dice.below(4) == 0 {
        buy_past_its_stop(&mut desk, dice.below(2) == 0);
    }
    let held = desk.paper.standing().position;
    for id in 2..dice.below(9) {
        let size = held * exact(1 + dice.below(100), 2);
        let row = desk.row(id, -size);
        let row = if dice.below(2) == 0 {
            Row {
                stop: Some(desk.steps_of_price(dice.one_of(&[0.4, 0.6]))),
                ..row
            }
        } else {
            Row {
                limit: Some(desk.steps_of_price(dice.one_of(&[1.5, 2.0]))),
                ..row
            }
        };
        let is_past = row.stop.is_some_and(|stop| stop >= desk.price)
            || row.limit.is_some_and(|limit| limit <= desk.price);
        if is_past {
            continue;
        }
        if dice.below(2) == 0 {
            desk.trade(vec![row], Vec::new());
        } else {
            desk.trade(Vec::new(), vec![row]);
        }
    }
    if dice.below(3) == 0 {
        // Another sale at the market, which waits for the next price as the one that is typed.
        let row = desk.row(50, -held * exact(1 + dice.below(60), 2));
        if dice.below(2) == 0 {
            desk.trade(vec![row], Vec::new());
        } else {
            desk.trade(Vec::new(), vec![row]);
        }
    }
    Some(desk)
}

/// How many stops and how many limits of each input rest, and what they cover together in steps.
fn resting(desk: &Desk) -> BTreeMap<(bool, Resting), (usize, i64)> {
    let mut groups = BTreeMap::new();
    for order in desk.paper.open_orders() {
        if order.remaining < 0.0 {
            let kind = if order.stop.is_some() {
                Resting::Stop
            } else {
                Resting::Limit
            };
            let group = groups.entry((order.name.strategy, kind)).or_insert((0, 0));
            *group = (group.0 + 1, group.1 + desk.steps_of(-order.remaining));
        }
    }
    groups
}

#[test]
fn a_sale_at_the_market_leaves_what_the_ticket_says() {
    let mut seen = [0; 5];
    for seed in 0..2_500 {
        let mut dice = Dice(seed);
        let Some(mut desk) = desk_with_sales(&mut dice) else {
            continue;
        };
        let amount = dice.one_of(&["100", "50", "33", "7", "90"]);
        let draft = draft(Side::Sell, Kind::Market, (Unit::Percent, amount), 0.0);
        let sums = sums(&draft, &desk.books());
        if sums.stops_at().is_some() {
            continue;
        }
        if sums.cuts.is_none() {
            seen[4] += 1;
            continue;
        }
        let before = resting(&desk);
        let row = desk.row(99, -sums.size.unwrap());
        let told = desk.place(row);
        assert!(
            told.iter().all(|(name, _)| name.id != 99),
            "{seed}: {told:?}"
        );
        desk.trade(Vec::new(), Vec::new());
        let after = resting(&desk);
        for (group, was) in before {
            let is = after.get(&group).copied().unwrap_or_default();
            let mut cuts = sums.cuts.iter().flatten();
            let cut = cuts.find(|cut| (cut.by_strategy, cut.kind) == group);
            let Some(cut) = cut else {
                assert_eq!(is, was, "{seed}: it says nothing of {group:?}");
                continue;
            };
            assert_eq!(cut.before, was.0, "{seed}");
            assert!(
                cut.after.is_none_or(|count| count == is.0),
                "{seed}: {cut:?} {is:?}"
            );
            assert!(
                cut.size.is_none_or(|size| desk.steps_of(size) == is.1),
                "{seed}: {cut:?} {is:?}"
            );
            seen[0] += usize::from(is.0 == 0);
            seen[1] += usize::from(is.0 > 0 && cut.after.is_some());
            seen[2] += usize::from(cut.after.is_none());
            seen[3] += usize::from(cut.size.is_none());
        }
    }
    // Most often it is sure, and the sum nearly always.
    let [ended, sure, unsure, without_sum, unknown] = seen;
    assert!(
        ended > 200 && sure > 200 && unsure > 20 && unknown > 200,
        "{seen:?}"
    );
    assert!(without_sum < unsure / 2, "{seen:?}");
}

#[test]
fn a_sale_can_have_what_the_ticket_offers_and_no_more() {
    let mut seen = [0; 3];
    for seed in 0..2_000 {
        let mut dice = Dice(seed);
        let Some(desk) = desk_with_sales(&mut dice) else {
            continue;
        };
        let (kind, share) =
            dice.one_of(&[(Kind::Limit, 1.5), (Kind::Stop, 0.5), (Kind::Market, 1.0)]);
        let price = desk.steps_of_price(share);
        let draft = draft(Side::Sell, kind, (Unit::Percent, "100"), price);
        let sums = sums(&draft, &desk.books());
        let refused = |size: f64| refusal(&desk, Side::Sell, (kind, Some(price)), size);
        if sums.stops_at().is_some() {
            let why = refused(desk.smallest);
            let is_refused = matches!(why, Some(Reason::NothingFree | Reason::TooSmall));
            assert!(is_refused, "{seed}: {why:?} {sums:?}");
            seen[0] += 1;
            continue;
        }
        let size = sums.size.unwrap();
        // From 2^52 steps on the next one can be the same `f64`. The broker may read that and cut the one
        // step off again.
        let is_sure = desk.steps_of(size) < 1 << 52;
        let (told, more) = (refused(size), if is_sure { 1 } else { 3 });
        let is_taken = told.is_none() || (!is_sure && told == Some(Reason::CutToFree));
        assert!(is_taken, "{seed}: {told:?} {sums:?}");
        let over = refused(desk.steps_more(size, more));
        assert_eq!(over, Some(Reason::CutToFree), "{seed}");
        seen[if kind == Kind::Market { 2 } else { 1 }] += 1;
    }
    assert!(seen.iter().all(|&count| count > 150), "{seen:?}");
}
