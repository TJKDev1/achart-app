//! What a draft comes to on an account, and what is wrong with it.

use std::cmp::Ordering;

use achart_plugin_account_view::books::{Books, Name, Order};
use achart_plugin_account_view::market::Market;
use achart_plugin_account_view::numbers::{is_zero, money, number, with_sign};
use achart_plugin_account_view::typed::Typed;

use crate::cash::Till;
use crate::steps::MOST;
use crate::{Cut, Draft, Field, Kind, Side, Step, Unit, cuts, sellable};

/// How far from the last price a price is before it gets a word of warning, as a share.
const FAR: f64 = 0.1;

/// The account and the market that a draft is for.
#[derive(Clone, Copy, Debug)]
pub struct On<'a> {
    /// What the broker says.
    pub books: &'a Books,
    /// What the app says.
    pub market: &'a Market,
    /// The most a buy may be worth, if the user set that.
    pub most_value: Option<f64>,
    /// The time and the id of the draft's own order, while the ticket still shows the one it sent. It
    /// doesn't count against itself.
    pub own: Option<(i64, i64)>,
}

/// The orders whose outcome nobody knows and that no row of the broker's is about.
pub(crate) fn unlisted<'a>(
    books: &'a Books,
    market: &'a Market,
) -> impl Iterator<Item = Order> + 'a {
    let unknown = market.unknown.iter().copied();
    unknown.filter(|order| !books.mentions(order.name))
}

impl On<'_> {
    /// The orders that count as if they had gone through, whoever placed them.
    fn unlisted(&self) -> Vec<Order> {
        let is_own = |name: Name| self.own.is_some_and(|own| name.is(Name::by_hand(own)));
        unlisted(self.books, self.market)
            .filter(|order| !is_own(order.name))
            .collect()
    }

    /// The orders that rest, and with `is_unknown` those that the broker doesn't list.
    fn orders(&self) -> Vec<Order> {
        self.books.orders_with(&self.unlisted())
    }

    /// The steps of its prices and of its sizes.
    #[must_use]
    pub fn steps(&self) -> (Step, Step) {
        let terms = self.books.terms;
        (Step::new(terms.price_step), Step::new(terms.size_step))
    }
}

/// What is wrong with a field.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Problem {
    /// Nothing is typed yet. No order goes without it, but it is no mistake.
    Missing(&'static str),
    /// No order goes with this.
    Wrong(String),
    /// The order can go, and may do what the user didn't mean.
    Odd(String),
}

/// A stop or a target of an order.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Exit {
    /// Its price.
    pub price: Option<f64>,
    /// How far that is from the entry, in percent.
    pub distance: Option<f64>,
    /// What it brings after both fees, below 0 for a loss.
    pub gain: Option<f64>,
}

/// What a draft comes to. What can't be told is missing.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sums {
    /// The price it counts with. At the market that is the last one, on the step below as the broker
    /// counts it.
    pub price: Option<f64>,
    /// How far that is from the last price, in percent.
    pub distance: Option<f64>,
    /// How many coins it trades, on the market's step.
    pub size: Option<f64>,
    /// What they are worth at its price.
    pub value: Option<f64>,
    /// The fee on that.
    pub fee: Option<f64>,
    /// What a buy costs or a sale brings in, with the fee.
    pub total: Option<f64>,
    /// What a buy costs if it gets the worst price the broker counts with. The cash has to pay this.
    pub worst: Option<f64>,
    /// The most there is for it: cash for a buy, and coins for a sale.
    pub free: Option<f64>,
    /// How much of that it takes, in percent.
    pub share: Option<f64>,
    /// What a sale brings against what the coins cost, after both fees.
    pub result: Option<f64>,
    /// The stop it carries, if it does.
    pub stop: Option<Exit>,
    /// The target it carries, if it does.
    pub target: Option<Exit>,
    /// What a sale leaves of the orders it makes smaller, in the order in which they give way: none if
    /// all stay as they are, and `None` if some may change and nobody knows which.
    pub cuts: Option<Vec<Cut>>,
    problems: [Option<Problem>; Field::ALL.len()],
}

impl Sums {
    /// What `draft` comes to on the account `on`.
    #[must_use]
    pub fn of(draft: &Draft, on: On<'_>) -> Self {
        let work = Work { draft, on };
        let mut sums = Self {
            cuts: Some(Vec::new()),
            ..Self::default()
        };
        work.price(&mut sums);
        work.free(&mut sums);
        work.size(&mut sums);
        work.costs(&mut sums);
        work.check_amount(&mut sums);
        if draft.side == Side::Sell {
            work.sale(&mut sums);
        } else {
            sums.stop = draft.exits.stop.then(|| work.exit(Field::Stop, &mut sums));
            sums.target = draft
                .exits
                .target
                .then(|| work.exit(Field::Target, &mut sums));
            work.check_exits(&mut sums);
        }
        sums
    }

    /// What is wrong with `field`.
    #[must_use]
    pub fn problem(&self, field: Field) -> Option<&Problem> {
        self.problems.get(field as usize)?.as_ref()
    }

    /// The first field that keeps the order from going.
    #[must_use]
    pub fn stops_at(&self) -> Option<Field> {
        Field::ALL.into_iter().find(|&field| {
            let problem = self.problem(field);
            problem.is_some_and(|problem| !matches!(problem, Problem::Odd(_)))
        })
    }

    /// Notes `problem`, unless something that is worse is wrong with `field` already.
    pub(crate) fn say(&mut self, field: Field, problem: Problem) {
        if let Some(place) = self.problems.get_mut(field as usize)
            && (place.is_none() || !matches!(problem, Problem::Odd(_)))
        {
            *place = Some(problem);
        }
    }

    fn wrong(&mut self, field: Field, what: impl Into<String>) {
        self.say(field, Problem::Wrong(what.into()));
    }
}

/// Works out the sums of a draft.
#[derive(Clone, Copy)]
struct Work<'a> {
    draft: &'a Draft,
    on: On<'a>,
}

impl Work<'_> {
    fn is_buy(&self) -> bool {
        self.draft.side == Side::Buy
    }

    fn read(&self, field: Field) -> Typed {
        self.draft.read(field, &self.on.market.quote)
    }

    /// `price`, unless it is under one step or has more of them than a price can have.
    fn if_price(&self, price: f64) -> Option<f64> {
        let step = self.on.steps().0;
        let count = step.at(price).count(price);
        let is_price = count.is_some_and(|count| (1..=MOST).contains(&count));
        is_price.then_some(price)
    }

    /// The price in `field`, or `None` with what is wrong with it.
    fn typed_price(&self, field: Field, sums: &mut Sums) -> Option<f64> {
        let typed = self.read(field);
        // On its step, as it is once the user leaves the field.
        let price = typed
            .above_0()
            .map(|typed| self.on.steps().0.nearest(typed));
        let price = price.and_then(|price| self.if_price(price));
        if typed == Typed::Empty {
            sums.say(field, Problem::Missing("Enter price"));
        } else if price.is_none() {
            sums.wrong(field, "Not a price");
        }
        price
    }

    fn price(&self, sums: &mut Sums) {
        let last = self.on.books.last;
        if self.draft.kind == Kind::Market {
            let last = last.map(|last| self.on.steps().0.down(last));
            sums.price = last.and_then(|last| self.if_price(last));
            if sums.price.is_none() {
                sums.wrong(Field::Price, "No price");
            }
            return;
        }
        sums.price = self.typed_price(Field::Price, sums);
        let Some((price, last)) = sums.price.zip(last) else {
            return;
        };
        let distance = (price / last - 1.0) * 100.0;
        sums.distance = Some(distance);
        match (self.draft.kind, self.draft.side) {
            (Kind::Stop, Side::Buy) if price < last => sums.wrong(Field::Price, "Below market"),
            (Kind::Stop, Side::Sell) if price > last => sums.wrong(Field::Price, "Above market"),
            _ if self.fills_now(price) => {
                sums.say(Field::Price, Problem::Odd("Fills now".to_owned()));
            }
            _ if (price - last).abs() > FAR * last => {
                let far = with_sign(distance, format!("{}%", number(distance, 0)));
                sums.say(Field::Price, Problem::Odd(format!("{far} from last")));
            }
            _ => {}
        }
    }

    /// Whether an order at `price` trades at the next price if that is the last one again, instead of
    /// resting: a limit that allows it, or a stop that it reaches. A stop does so at exactly its own
    /// price, on both sides, as at the paper account. One that is past it is a mistake.
    fn fills_now(&self, price: f64) -> bool {
        self.on
            .books
            .last
            .is_some_and(|last| match (self.draft.kind, self.draft.side) {
                (Kind::Market, _) => false,
                (Kind::Limit, Side::Buy) | (Kind::Stop, Side::Sell) => price >= last,
                (Kind::Limit, Side::Sell) | (Kind::Stop, Side::Buy) => price <= last,
            })
    }

    fn free(&self, sums: &mut Sums) {
        sums.free = if self.is_buy() {
            let standing = self.on.books.standing;
            let cash = standing.and_then(|standing| standing.free_cash);
            let buys = self.unlisted_cost();
            cash.zip(buys)
                .map(|(cash, buys)| (cash - buys).max(cash.min(0.0)))
        } else {
            let free = sellable(self.draft.kind, self.on.books, &self.on.orders());
            free.map(|free| self.on.steps().1.down(free))
        };
    }

    /// What the buys cost at the worst whose outcome nobody knows and that the broker doesn't list, or
    /// `None` if one of them is at a price that isn't known.
    fn unlisted_cost(&self) -> Option<f64> {
        let mut cost = 0.0;
        for order in self.on.unlisted() {
            let size = order.remaining?;
            if size <= 0.0 {
                continue;
            }
            let prices = order.prices?;
            let last = || self.on.books.last.map(|last| self.on.steps().0.down(last));
            let price = prices.limit.or(prices.stop).or_else(last)?;
            let till = self.till(price, size)?;
            cost += till.worst_cost(price, prices.limit.is_some(), size)?;
        }
        Some(cost)
    }

    /// The fee of an order at `price`: a limit that rests makes a price, and any other takes one.
    fn fee_share(&self, price: f64) -> Option<f64> {
        let terms = self.on.books.terms;
        if self.draft.kind == Kind::Limit && !self.fills_now(price) {
            terms.maker_fee.or(terms.taker_fee)
        } else {
            terms.taker_fee
        }
    }

    /// The market's steps, for a buy of about `size` at `price`, and what the broker adds to it.
    fn till(&self, price: f64, size: f64) -> Option<Till> {
        let terms = self.on.books.terms;
        let (of_price, of_size) = self.on.steps();
        let steps = (of_price.at(price), of_size.at(size));
        let share = |share: Option<f64>| share.unwrap_or_default();
        Till::new(steps, share(terms.taker_fee), share(terms.slippage))
    }

    /// How many steps of coins a buy may have, so that what is held then is a size that can be.
    fn room(&self) -> i128 {
        let step = self.on.steps().1;
        if !step.is_known() {
            return MOST;
        }
        let books = self.on.books;
        let orders = self.on.orders();
        let coming = orders.iter().filter_map(|order| order.remaining);
        let held = books.standing.map(|standing| standing.position);
        let sizes = coming.chain(held).filter(|&size| size >= 0.0);
        let steps = sizes.filter_map(|size| step.count(step.up(size)));
        MOST - steps.sum::<i128>()
    }

    fn has_limit(&self) -> bool {
        self.draft.kind == Kind::Limit
    }

    fn size(&self, sums: &mut Sums) {
        let typed = match self.read(Field::Amount) {
            Typed::Number(typed) => typed,
            Typed::Empty => return sums.say(Field::Amount, Problem::Missing("Enter size")),
            Typed::Wrong => return sums.wrong(Field::Amount, "Not a number"),
        };
        let step = self.on.steps().1;
        // Divided first, so that 100% is all of it.
        let part = sums.free.map(|free| free * (typed / 100.0));
        sums.size = match self.draft.unit {
            Unit::Coins => Some(step.down(typed)),
            Unit::Money => sums.price.map(|price| step.down(typed / price)),
            Unit::Percent if self.is_buy() => {
                let known = sums.price.zip(part).zip(self.on.books.terms.taker_fee);
                known.and_then(|((price, cash), _)| {
                    let till = self.till(price, cash / price)?;
                    till.affordable(price, self.has_limit(), (cash, self.room()))
                })
            }
            Unit::Percent => part.map(|part| step.down(part)),
        };
        // Without a price it is that field's fault.
        if sums.size.is_none() && sums.price.is_some() {
            sums.wrong(Field::Amount, "Not known");
        }
    }

    fn costs(&self, sums: &mut Sums) {
        let Some((price, size)) = sums.price.zip(sums.size) else {
            return;
        };
        let value = price * size;
        sums.value = Some(value);
        sums.fee = self.fee_share(price).map(|share| value * share);
        let sign = if self.is_buy() { 1.0 } else { -1.0 };
        sums.total = sums.fee.map(|fee| value + sign * fee);
        let taken = if self.is_buy() {
            let taker = self.on.books.terms.taker_fee;
            let till = taker.and_then(|_| self.till(price, size));
            sums.worst = till.and_then(|till| till.worst_cost(price, self.has_limit(), size));
            sums.worst
        } else {
            Some(size)
        };
        // Of nothing there is no share.
        let free = sums.free.filter(|&free| free > 0.0);
        sums.share = taken.zip(free).map(|(taken, free)| taken / free * 100.0);
    }

    /// Says what is wrong with the size, the worst last.
    fn check_amount(&self, sums: &mut Sums) {
        let Some(size) = sums.size else {
            return;
        };
        let terms = self.on.books.terms;
        let (quote, base) = (&self.on.market.quote, &self.on.market.base);
        let step = self.on.steps().1;
        let least = self.least();
        let typed = self.read(Field::Amount);
        let value_is = |than: Ordering, limit: Option<f64>| {
            let known = sums.price.zip(limit);
            known.is_some_and(|(price, limit)| {
                let till = self.till(price, size);
                till.and_then(|till| till.compare((price, size), limit)) == Some(than)
            })
        };
        let is_nothing = !self.is_buy() && sums.free == Some(0.0);
        let problem = if is_nothing {
            let holds = |held: f64| held > 0.0;
            let standing = self.on.books.standing;
            let is_held = standing.is_some_and(|standing| holds(standing.position));
            let why = if is_held {
                "All held by orders"
            } else {
                "Nothing to sell"
            };
            why.to_owned()
        } else if self.draft.unit == Unit::Percent
            && matches!(typed, Typed::Number(typed) if typed > 100.0)
        {
            "Over 100%".to_owned()
        } else if self.is_buy() && self.is_too_large(size.max(least)) {
            "Too large".to_owned()
        } else if size == 0.0 && terms.min_size.is_none() && !step.is_known() {
            "Not a size".to_owned()
        } else if size < least {
            format!("Minimum {} {base}", step.write_size(least))
        } else if value_is(Ordering::Less, terms.min_value) {
            let least = terms.min_value.unwrap_or_default();
            format!("Minimum {}", money(least, quote))
        } else if self.is_buy() && value_is(Ordering::Greater, self.on.most_value) {
            let most = money(self.on.most_value.unwrap_or_default(), quote);
            // A round one without its cents, as the user typed it.
            format!("Over {} max", most.trim_end_matches(".00"))
        } else if self.is_buy() && sums.free.is_none() {
            // Nobody can say whether the cash pays for it. A sale still goes where the free coins aren't
            // known: the user can always get out, and the broker cuts or refuses what is too much.
            "Not known".to_owned()
        } else if self.is_buy() && self.is_unpaid(sums) {
            format!("Over free {}", money(sums.free.unwrap_or_default(), quote))
        } else if !self.is_buy() && sums.free.is_some_and(|free| size > free) {
            let free = step.write_size(sums.free.unwrap_or_default());
            if self.draft.kind == Kind::Market {
                format!("Over {free} max")
            } else {
                format!("Over free {free}")
            }
        } else {
            return;
        };
        sums.wrong(Field::Amount, problem);
    }

    /// The smallest order: a step at least.
    fn least(&self) -> f64 {
        let step = self.on.steps().1;
        let least = self.on.books.terms.min_size.unwrap_or_default();
        step.up(least).max(step.size())
    }

    /// Whether the account can't hold `size` more coins.
    fn is_too_large(&self, size: f64) -> bool {
        let step = self.on.steps().1.at(size);
        step.count(size).is_none_or(|count| count > self.room())
    }

    /// Whether the cash doesn't pay for a buy at the worst. Without a fee, its value alone counts.
    fn is_unpaid(&self, sums: &Sums) -> bool {
        let Some(((price, size), cash)) = sums.price.zip(sums.size).zip(sums.free) else {
            return false;
        };
        let till = self.till(price, size);
        let pays = till.and_then(|till| till.pays(price, self.has_limit(), (size, cash)));
        pays != Some(true)
    }

    fn sale(&self, sums: &mut Sums) {
        let average = self.on.books.standing.and_then(|standing| standing.average);
        let taker = self.on.books.terms.taker_fee;
        let bought = sums.size.zip(average).zip(taker);
        let bought = bought.map(|((size, average), fee)| size * average * (1.0 + fee));
        sums.result = sums.total.zip(bought).map(|(brings, cost)| brings - cost);
        if let Some(size) = sums.size {
            sums.cuts = cuts(
                (self.draft.kind, size),
                self.least(),
                self.on.books,
                &self.on.orders(),
            );
        }
    }

    /// Says so if the order carries more exits than the broker takes with one. Without a word from the
    /// broker that is one.
    fn check_exits(&self, sums: &mut Sums) {
        let most = self.on.books.terms.exits.unwrap_or(1);
        let exits = self.draft.exits;
        if most < 1 {
            for (field, is_on) in [(Field::Stop, exits.stop), (Field::Target, exits.target)] {
                if is_on {
                    sums.wrong(field, "No exits");
                }
            }
        } else if most == 1 && exits.stop && exits.target {
            sums.wrong(Field::Target, "Only one exit");
        }
    }

    /// The exit whose price is in `field`, on the right side of the entry.
    fn exit(&self, field: Field, sums: &mut Sums) -> Exit {
        let price = self.typed_price(field, sums);
        let Some((exit, entry)) = price.zip(sums.price) else {
            return Exit {
                price,
                ..Exit::default()
            };
        };
        let is_stop = field == Field::Stop;
        if is_stop && exit >= entry {
            sums.wrong(field, "Above entry");
        } else if !is_stop && exit <= entry {
            sums.wrong(field, "Below entry");
        }
        let terms = self.on.books.terms;
        // A target rests as a limit, and a stop takes the price it finds.
        let maker = terms.maker_fee.or(terms.taker_fee).filter(|_| !is_stop);
        let fee = maker.or(terms.taker_fee);
        let known = sums.size.zip(sums.fee).zip(fee);
        let gain =
            known.map(|((size, paid), fee)| (exit - entry) * size - paid - exit * size * fee);
        Exit {
            price,
            distance: Some((exit / entry - 1.0) * 100.0),
            gain,
        }
    }
}

/// Whether `gain` shows as nothing, so that it is neither a gain nor a loss.
#[must_use]
pub fn is_nothing(gain: f64, quote: &str) -> bool {
    is_zero(&money(gain, quote))
}
