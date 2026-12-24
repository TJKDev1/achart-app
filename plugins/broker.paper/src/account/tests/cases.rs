//! The engine's table of what must come of stops and targets (engine ADR 0105), which its backtest
//! runs too. The account has code of its own, so the two check each other.

use achart_trading::exit_cases::{
    self, Case, Dated, Fill, Lives, Name, Order, Resting, Scope, Then, cases,
};
use achart_trading::reason::{FLAT, NOTHING_FREE};

use super::live;
use crate::account::{Account, Answer, Step};
use crate::{Bar, Costs, Market, Row, Time, UNTIL_CANCELLED};

/// The table counts steps. Each has a bar and one without prices after it, whose arrival ends the
/// orders of the first.
const fn bar_time(step: i64) -> Time {
    10 * step
}

const fn row_time(step: i64, dated: Dated) -> Time {
    match dated {
        Dated::BetweenBars => bar_time(step) - 5,
        Dated::AtTheLastBar => bar_time(step - 1),
    }
}

fn name(order: crate::Name) -> Name {
    Name {
        step: step_of(order.time),
        id: order.id,
    }
}

const fn step_of(time: Time) -> i64 {
    (time + 10).div_euclid(10)
}

fn row(step: i64, dated: Dated, asked: exit_cases::Row) -> Row {
    let time = |step| row_time(step, dated);
    let order = |id, order: Order| Row {
        time: time(step),
        id: Some(id),
        quantity: Some(order.size),
        limit: order.limit,
        stop: order.stop,
        until: match order.lives {
            Lives::Unsaid => None,
            Lives::Until(step) => Some(bar_time(step) + 1),
            Lives::UntilCancelled => Some(UNTIL_CANCELLED),
        },
        closes: order.closes,
        stop_loss: order.stop_loss,
        ..Row::default()
    };
    match asked {
        exit_cases::Row::Place(id, asked) => order(id, asked),
        exit_cases::Row::Replace(name, asked) => Row {
            replaces: Some(time(name.step)),
            ..order(name.id, asked)
        },
        exit_cases::Row::Cancel(name) => Row {
            time: time(step),
            id: Some(name.id),
            cancels: Some(time(name.step)),
            ..Row::default()
        },
    }
}

/// The bar of `step` and the one without prices after it.
fn bars(step: i64, then: Then) -> [Bar; 2] {
    let time = bar_time(step);
    let bar = match then {
        Then::Bar(bar) => super::bar(time, [bar.open, bar.high, bar.low, bar.close]),
        Then::BarWithoutPrices => bare(time),
        Then::Fills(_) => panic!("an order here fills whole"),
    };
    [bar, bare(time + 1)]
}

fn bare(time: Time) -> Bar {
    Bar {
        time,
        ..Bar::default()
    }
}

/// An account with a price, which holds nothing.
fn new_account() -> Account {
    // Steps of a tenth and a hundredth, as no market here has the table's 0.5 and 0.25. No case has a
    // price or a size between those.
    let market = Market::new(1, 2, None).unwrap();
    let mut account = Account::new(market, Costs::new(0, 0).unwrap(), 1e6).unwrap();
    // The bar on which the strategy decides what step 0 has.
    account.step(&Step {
        now: bar_time(-1),
        ..live([super::tick(bar_time(-1), 100.0), bare(bar_time(-1) + 1)])
    });
    account
}

/// Lets `account` go through `step`, the one at `index`.
fn play(
    account: &mut Account,
    (index, step): (i64, &exit_cases::Step),
    dated: Dated,
) -> Vec<Answer> {
    let rows = |rows: &[exit_cases::Row]| -> Vec<Row> {
        rows.iter().map(|&asked| row(index, dated, asked)).collect()
    };
    // A strategy's rows come with the bar they are for, and a row by hand after those before it.
    let mut taken = Step {
        now: bar_time(index) - 5,
        strategy_rows: rows(step.rows),
        hand_rows: rows(step.by_hand),
        ..Step::default()
    };
    let mut answers = Vec::new();
    if !step.by_hand.is_empty() {
        answers = account.step(&std::mem::take(&mut taken));
    }
    answers.extend(account.step(&Step {
        now: bar_time(index) + 1,
        strategy_rows: taken.strategy_rows,
        ..live(bars(index, step.then))
    }));
    answers
}

/// What `step` should have ended. This account answers each row in turn, so it has said that a stop
/// rests by the time the next row sells everything. The stop then ends with the position, where a
/// broker that trades by whole bars refuses it.
fn ends_of(case: &Case, step: &exit_cases::Step) -> Vec<(Name, &'static str)> {
    let is_other = |word| case.scope == Scope::WholeBars && word == NOTHING_FREE;
    let ended = step.ended.iter();
    let ended = ended.map(|&(name, word)| (name, if is_other(word) { FLAT } else { word }));
    ended.collect()
}

/// What `account` did in a step and what it should have done, each with a word for it.
fn compared(
    case: &Case,
    step: &exit_cases::Step,
    (account, answers): (&Account, &[Answer]),
) -> [[String; 3]; 4] {
    let mut filled: Vec<Fill> = answers.iter().filter_map(fill).collect();
    let mut ended: Vec<(Name, &str)> = answers.iter().filter_map(end).collect();
    let resting = account.open_orders().into_iter().map(|order| Resting {
        name: name(order.name),
        size: order.remaining,
        limit: order.limit,
        stop: order.stop,
        of: order.of.map(step_of),
    });
    let mut resting: Vec<Resting> = resting.collect();
    let (mut fills, mut ends) = (step.fills.to_vec(), ends_of(case, step));
    for fills in [&mut fills, &mut filled] {
        fills.sort_by_key(|fill| fill.name);
    }
    for ends in [&mut ends, &mut ended] {
        ends.sort_by_key(|&(name, _)| name);
    }
    resting.sort_by_key(|order| order.name);
    let position = account.standing().position;
    [
        ["filled".into(), format!("{filled:?}"), format!("{fills:?}")],
        ["ended".into(), format!("{ended:?}"), format!("{ends:?}")],
        [
            "resting".into(),
            format!("{resting:?}"),
            format!("{:?}", step.resting),
        ],
        [
            "position".into(),
            format!("{position}"),
            format!("{}", step.position),
        ],
    ]
}

/// What differs from the table in the first step of `case` that does.
fn differences(case: &Case) -> Vec<String> {
    let mut account = new_account();
    for (index, step) in (0..).zip(case.steps) {
        let answers = play(&mut account, (index, step), case.dated);
        let wrong: Vec<_> = compared(case, step, (&account, &answers))
            .into_iter()
            .filter(|[_, is, should]| is != should)
            .map(|[what, is, should]| {
                let name = case.name;
                format!("{name} | step {index} | {what}\n   is     {is}\n   should {should}")
            })
            .collect();
        if !wrong.is_empty() {
            return wrong;
        }
    }
    Vec::new()
}

fn fill(answer: &Answer) -> Option<Fill> {
    Some(Fill {
        name: name(answer.name),
        size: answer.quantity,
        price: answer.price?,
    })
}

/// The end of an order without a fill, with its word.
fn end(answer: &Answer) -> Option<(Name, &'static str)> {
    let is_end = answer.price.is_none() && answer.is_last();
    Some((name(answer.name), answer.reason.filter(|_| is_end)?.word()))
}

/// Whether an order of `case` has a target, which this account doesn't know yet (#207).
fn has_target(case: &Case) -> bool {
    let rows = |step: &'static exit_cases::Step| step.rows.iter().chain(step.by_hand);
    case.steps.iter().flat_map(rows).any(|row| match row {
        exit_cases::Row::Place(_, order) | exit_cases::Row::Replace(_, order) => {
            order.take_profit.is_some()
        }
        exit_cases::Row::Cancel(_) => false,
    })
}

#[test]
fn the_account_does_what_the_table_says() {
    let (mut run, mut skipped, mut wrong) = (0, 0, Vec::new());
    for case in cases() {
        let is_for_paper = match case.scope {
            Scope::All | Scope::WholeBars => true,
            // A spot account never sells what it hasn't, and its orders fill whole.
            Scope::ShortPositions | Scope::PartialFills => false,
        };
        if !is_for_paper || has_target(case) {
            skipped += 1;
            continue;
        }
        run += 1;
        wrong.extend(differences(case));
    }
    assert!(run > 40, "only {run} cases, without {skipped}");
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
