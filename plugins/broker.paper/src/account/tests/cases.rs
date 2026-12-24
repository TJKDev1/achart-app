//! The engine's table of what must come of stops and targets (engine ADR 0105), which its backtest
//! runs too. The account has code of its own, so the two check each other.

use achart_trading::exit_cases::{
    self, Case, Dated, Fill, Lives, Name, Order, Resting, Scope, Then, cases,
};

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
        Then::Fills(_) => unreachable!("an order here fills whole"),
    };
    [bar, bare(time + 1)]
}

fn bare(time: Time) -> Bar {
    Bar {
        time,
        ..Bar::default()
    }
}

/// What differs from the table in `case`.
fn differences(case: &Case) -> Vec<String> {
    // Steps of a tenth and a hundredth, as no market here has the table's 0.5 and 0.25. No case has a
    // price or a size between those.
    let market = Market::new(1, 2, None).unwrap();
    let mut account = Account::new(market, Costs::new(0, 0).unwrap(), 1e6).unwrap();
    // The bar on which the strategy decides what step 0 has.
    account.step(&Step {
        now: bar_time(-1),
        ..live([super::tick(bar_time(-1), 100.0), bare(bar_time(-1) + 1)])
    });
    let mut wrong = Vec::new();
    for (index, step) in (0..).zip(case.steps) {
        let rows = |rows: &[exit_cases::Row]| -> Vec<Row> {
            rows.iter()
                .map(|&asked| row(index, case.dated, asked))
                .collect()
        };
        let mut answers = account.step(&Step {
            now: bar_time(index) - 5,
            strategy_rows: rows(step.rows),
            hand_rows: rows(step.by_hand),
            ..Step::default()
        });
        answers.extend(account.step(&Step {
            now: bar_time(index) + 1,
            ..live(bars(index, step.then))
        }));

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
        let (mut fills, mut ends) = (step.fills.to_vec(), step.ended.to_vec());
        for fills in [&mut fills, &mut filled] {
            fills.sort_by_key(|fill| fill.name);
        }
        for ends in [&mut ends, &mut ended] {
            ends.sort_by_key(|&(name, _)| name);
        }
        resting.sort_by_key(|order| order.name);
        let position = account.standing().position;
        let mut check = |what: &str, is: String, should: String| {
            if is != should {
                wrong.push(format!(
                    "{} | step {index} | {what}\n   is     {is}\n   should {should}",
                    case.name
                ));
            }
        };
        check("filled", format!("{filled:?}"), format!("{fills:?}"));
        check("ended", format!("{ended:?}"), format!("{ends:?}"));
        check(
            "resting",
            format!("{resting:?}"),
            format!("{:?}", step.resting),
        );
        check(
            "position",
            format!("{position}"),
            format!("{}", step.position),
        );
        if !wrong.is_empty() {
            break;
        }
    }
    wrong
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
    println!("{run} run, {skipped} skipped, {} wrong", wrong.len());
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
