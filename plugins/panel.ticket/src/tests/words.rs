//! What the ticket says, in each of its states.

use super::made::{LIVE, STANDING, data};
use super::screen::{PAPER, REAL, Screen};
use super::{holding, paper};
use crate::ticket::{EXIT, Now, UNIT};
use crate::words::{ButtonWords, Ink, Line, Words};
use crate::{Cut, Field, Kind, Resting, Side};

/// What there is to say of `screen`'s order, with the sums that `change` made of its own.
fn about<T>(
    screen: &Screen,
    change: impl FnOnce(&mut Now),
    say: impl FnOnce(crate::words::About<'_>) -> T,
) -> T {
    let mut now = screen.ticket.now();
    change(&mut now);
    say(screen.ticket.about(&now).unwrap())
}

fn as_it_is(_: &mut Now) {}

#[test]
fn a_buy_says_what_the_design_does() {
    let mut screen = Screen::with_buy();
    screen.press(EXIT.child(1));
    screen.fill(Field::Stop, "94700");
    let shown = [
        "Order | Free $31,540.21",
        "Buy | Sell",
        "Market | Limit | Stop",
        "Price | 95,400.0",
        "\u{2212}1.27% from last",
        "Size | 0.0500 | BTC | $ | %",
        "$4,770.00 \u{b7} 15.2%",
        "Exit | None | Stop | Target",
        "Stop | 94700",
        "\u{2212}$65.86 \u{b7} \u{2212}0.73%",
        "Fee | $11.93",
        "Cost | $4,781.93",
        "Paper buy 0.0500 BTC",
    ];
    assert_eq!(screen.shown(), shown);
}

#[test]
fn a_sale_says_what_it_makes_and_changes() {
    let mut screen = Screen::on_paper();
    screen.choose(Side::Sell, Kind::Market);
    screen.fill(Field::Amount, "0.15");
    let shown = [
        "Order | Max 0.2500 BTC",
        "Buy | Sell",
        "Market | Limit | Stop",
        "Price | 96,631.9",
        "Last price",
        "Size | 0.15 | BTC | $ | %",
        "$14,494.78 \u{b7} 60%",
        "Stop stays on 0.1000",
        "Fee | $57.98",
        "Receive | $14,436.81",
        "Result | +$120.77",
        "Paper sell 0.1500 BTC",
    ];
    assert_eq!(screen.shown(), shown);
    // A limit doesn't sell what the stop claims.
    screen.press(crate::ticket::KIND.child(1));
    assert_eq!(screen.shown()[0], "Order | Free 0.1000 BTC");
}

#[test]
fn a_state_without_an_order_says_why() {
    let of = |lines: &[&str], app: &[&str]| Screen::of(&paper(), lines, app).shown();
    let shown = [
        "Order | Free \u{2013}",
        "Buy | Sell",
        "Market | Limit | Stop",
        "Price | ",
        "Size | 0 | ",
        "Exit | None | Stop | Target",
        "No broker",
    ];
    assert_eq!(of(&["none"], &REAL), shown);
    assert_eq!(
        of(&[LIVE[0], "key-needed"], &REAL)[6..],
        ["Key needed", "Kraken"]
    );
    let closed = ["account|k", "live", "closed|Opens 06:00 UTC"];
    let last = of(&LIVE, &closed);
    let closed = [
        "Market closed",
        "Opens 06:00 UTC",
        "Review live buy\u{2026}",
    ];
    assert_eq!(last[last.len() - 3..], closed);
    // Before the app said which account it is, there is neither a note nor a button.
    let mut screen = Screen::on_paper();
    screen.ticket.account = None;
    screen.look();
    let shown = screen.shown();
    assert_eq!(shown.last().unwrap(), "Cost | \u{2013}");
}

#[test]
fn what_there_is_loses_its_name_before_its_number() {
    let texts = |screen: &Screen| about(screen, as_it_is, |about| about.free().texts);
    let mut screen = Screen::on_paper();
    assert_eq!(texts(&screen), ["Free $31,540.21", "$31,540.21"]);
    screen.choose(Side::Sell, Kind::Stop);
    let free = ["Free 0.1000 BTC", "Free 0.1000", "0.1000"];
    assert_eq!(texts(&screen), free);
    screen.choose(Side::Buy, Kind::Market);
    assert_eq!(texts(&screen)[0], "Free $31,540.21");
    let unknown = about(&screen, |now| now.sums.free = None, |about| about.free());
    assert_eq!(unknown.texts, ["Free \u{2013}"]);
}

#[test]
fn a_caption_keeps_a_whole_number_or_none() {
    let of = |screen: &Screen, field| about(screen, as_it_is, |about| about.caption(field));
    let words = |ink, texts: &[&str]| Words {
        texts: texts.iter().map(|&text| text.to_owned()).collect(),
        ink,
    };
    let mut screen = Screen::with_buy();
    let distance = ["\u{2212}1.27% from last", "\u{2212}1.27%"];
    assert_eq!(of(&screen, Field::Price), words(Ink::Muted, &distance));
    let sizes = [
        (1, ["0.0500 BTC \u{b7} 15.2%", "0.0500 BTC"]),
        (2, ["0.04998667 BTC \u{b7} $4,768.73", "0.04998667 BTC"]),
        (0, ["$4,768.73 \u{b7} 15.2%", "$4,768.73"]),
    ];
    for (unit, texts) in sizes {
        screen.press(UNIT.child(unit));
        assert_eq!(of(&screen, Field::Amount), words(Ink::Muted, &texts));
    }
    // It can go, and rarely is what the user meant.
    screen.fill(Field::Price, "120000");
    assert_eq!(of(&screen, Field::Price).ink, Ink::Warning);
    // It can't.
    screen.fill(Field::Amount, "9");
    let over = of(&screen, Field::Amount);
    assert_eq!(over.ink, Ink::Danger);
    assert_eq!(over.texts[1], "Over free");
    assert!(over.texts[0].starts_with("Over free $"), "{over:?}");
    // An empty one is no mistake until the user presses the button.
    screen.fill(Field::Amount, "");
    let empty = words(Ink::Muted, &["Enter size"]);
    assert_eq!(of(&screen, Field::Amount), empty);
    screen.press(crate::ticket::SEND);
    assert_eq!(of(&screen, Field::Amount).ink, Ink::Danger);
}

#[test]
fn a_price_nobody_knows_has_no_distance() {
    let screen = Screen::with_buy();
    let texts = about(
        &screen,
        |now| {
            now.sums.distance = None;
            now.sums.value = None;
        },
        |about| [Field::Price, Field::Amount].map(|field| about.caption(field).texts),
    );
    assert_eq!(texts, [vec![], vec!["15.2%".to_owned()]]);
}

#[test]
fn the_result_has_the_colour_of_its_sign() {
    let mut screen = Screen::on_paper();
    screen.choose(Side::Sell, Kind::Market);
    screen.fill(Field::Amount, "0.15");
    let result = |gain: Option<f64>| {
        let change = |now: &mut Now| now.sums.result = gain;
        let lines = about(&screen, change, |about| about.lines());
        let labels: Vec<_> = lines.iter().map(|line| line.label).collect();
        assert_eq!(labels, ["Fee", "Receive", "Result"]);
        let strong: Vec<_> = lines.iter().map(|line| line.is_strong).collect();
        assert_eq!(strong, [false, true, false]);
        let Line { value, ink, .. } = lines[2].clone();
        (value, ink)
    };
    assert_eq!(result(Some(120.774)), ("+$120.77".to_owned(), Ink::Up));
    assert_eq!(result(Some(-3.0)), ("\u{2212}$3.00".to_owned(), Ink::Down));
    assert_eq!(result(Some(-0.004)), ("$0.00".to_owned(), Ink::Text));
    assert_eq!(result(None), ("\u{2013}".to_owned(), Ink::Text));
}

#[test]
fn the_button_always_says_paper_and_the_side() {
    let words = |screen: &Screen| {
        about(screen, as_it_is, |about| {
            [false, true].map(|is_live| about.button(is_live))
        })
    };
    let mut screen = Screen::with_buy();
    let [on_paper, live] = words(&screen);
    assert_eq!(on_paper.name, "Paper buy");
    assert_eq!(on_paper.sizes, ["0.0500 BTC", "0.0500"]);
    assert_eq!(on_paper.line(), "Paper buy 0.0500 BTC");
    assert_eq!(live, ButtonWords::new("Review live buy\u{2026}"));
    screen.press(crate::ticket::SIDE.child(1));
    screen.fill(Field::Amount, "0");
    let [on_paper, live] = words(&screen);
    assert_eq!(on_paper, ButtonWords::new("Paper sell"));
    assert_eq!(on_paper.line(), "Paper sell");
    assert_eq!(live, ButtonWords::new("Review live sell\u{2026}"));
}

fn cut(kind: Resting, before: usize, after: impl Into<Option<usize>>, size: Option<f64>) -> Cut {
    Cut {
        kind,
        by_strategy: false,
        before,
        after: after.into(),
        size,
    }
}

/// What a sale that leaves `cuts` says of them.
fn changes(cuts: Vec<Cut>) -> Vec<String> {
    let mut screen = Screen::on_paper();
    screen.choose(Side::Sell, Kind::Market);
    let change = |now: &mut Now| now.sums.cuts = Some(cuts);
    about(&screen, change, |about| about.changes())
}

#[test]
fn a_sale_names_every_order_it_changes() {
    use Resting::{Limit, Stop, StopAndTarget, Target};
    let first = |cuts: Vec<Cut>| changes(cuts).swap_remove(0);
    let one = |before, after, size| first(vec![cut(Stop, before, after, size)]);
    assert_eq!(one(1, Some(1), Some(0.1)), "Stop stays on 0.1000");
    assert_eq!(one(1, Some(0), Some(0.0)), "Stop ends");
    assert_eq!(one(3, Some(2), Some(0.175)), "2 stops stay on 0.1750");
    assert_eq!(one(3, Some(0), Some(0.0)), "3 stops end");
    assert_eq!(one(3, None, Some(4.0)), "Stops stay on 4.0000");
    assert_eq!(one(2, Some(1), None), "Stop may change");
    assert_eq!(one(3, None, None), "Stops may change");
    let pair = |after, size| first(vec![cut(StopAndTarget, 1, after, size)]);
    assert_eq!(pair(Some(1), Some(0.1)), "Stop and target stay on 0.1000");
    assert_eq!(pair(Some(0), Some(0.0)), "Stop and target end");
    assert_eq!(pair(None, Some(0.1)), "Stops and targets stay on 0.1000");
    let pairs = first(vec![cut(StopAndTarget, 2, 2, Some(0.1))]);
    assert_eq!(pairs, "2 stops and targets stay on 0.1000");
    let target = first(vec![cut(Target, 1, 0, Some(0.0))]);
    assert_eq!(target, "Target ends");

    // Two orders in the order in which they give way, and from three on the stops first.
    let stop = || cut(Stop, 1, 1, Some(0.1));
    let two = first(vec![cut(Limit, 1, 0, Some(0.0)), stop()]);
    assert_eq!(two, "Limit ends \u{b7} Stop stays on 0.1000");
    let three = first(vec![cut(Limit, 2, 0, Some(0.0)), stop()]);
    assert_eq!(three, "Stop stays on 0.1000 \u{b7} 2 limits end");
    // Whoever placed them.
    let by_strategy = Cut {
        by_strategy: true,
        ..cut(Stop, 2, 1, Some(0.05))
    };
    let sum = first(vec![stop(), by_strategy]);
    assert_eq!(sum, "2 stops stay on 0.1500");
    let ends = |cut| Cut {
        after: Some(0),
        size: Some(0.0),
        ..cut
    };
    let both = first(vec![ends(stop()), ends(by_strategy)]);
    assert_eq!(both, "3 stops end");
    let half_known = Cut {
        after: None,
        size: None,
        ..by_strategy
    };
    assert_eq!(first(vec![stop(), half_known]), "Stops may change");
}

#[test]
fn a_line_without_room_says_less_and_never_half_a_number() {
    use Resting::{Limit, Stop, StopAndTarget, Target};
    let unknown = "Orders may change";
    assert_eq!(changes(Vec::new()), Vec::<String>::new());
    let pair = cut(StopAndTarget, 1, 1, Some(0.1));
    let limits = |count| cut(Limit, count, 0, Some(0.0));
    let with = |count| changes(vec![limits(count), pair]);
    let texts = [
        "Stop and target stay on 0.1000 \u{b7} 3 limits end",
        "Exits stay on 0.1000 \u{b7} 3 end",
        "Stop and target on 0.1000 \u{b7} 3 limits end",
        unknown,
    ];
    assert_eq!(with(3), texts);
    assert_eq!(with(1)[1], "Exits stay on 0.1000 \u{b7} 1 ends");
    assert_eq!(changes(vec![pair])[1], "Exits stay on 0.1000");
    let ended = cut(StopAndTarget, 1, 0, Some(0.0));
    assert_eq!(changes(vec![limits(2), ended])[1], "Exits end \u{b7} 2 end");
    let stops = cut(Stop, 2, 2, Some(0.1));
    let short = changes(vec![limits(3), stops]);
    assert_eq!(short[1], "2 stops stay on 0.1000 \u{b7} 3 end");
    assert_eq!(short[2], "2 stops on 0.1000 \u{b7} 3 limits end");
    // What another one keeps isn't left out.
    let target = cut(Target, 1, 1, Some(0.2));
    let texts = [
        "2 stops stay on 0.1000 \u{b7} Target stays on 0.2000",
        "2 stops on 0.1000 \u{b7} Target on 0.2000",
        unknown,
    ];
    assert_eq!(changes(vec![target, stops]), texts);

    let mut screen = Screen::on_paper();
    screen.choose(Side::Sell, Kind::Market);
    let none = about(&screen, |now| now.sums.cuts = None, |about| about.changes());
    assert_eq!(none, [unknown]);
}

#[test]
fn a_screen_reader_hears_what_is_on_show() {
    fn names(node: &achart_sdk::draw::semantic::Node, all: &mut Vec<String>) {
        if !node.name.is_empty() {
            all.push(node.name.clone());
        }
        for child in &node.children {
            names(child, all);
        }
    }
    let mut screen = Screen::on_paper();
    screen.choose(Side::Sell, Kind::Market);
    screen.fill(Field::Amount, "0.15");
    let closed = ["account|paper", "paper", "closed|Opens 06:00 UTC"];
    screen.tell_account(&closed);
    screen.look();
    let mut all = Vec::new();
    names(screen.ticket.seen.parts.root.as_ref().unwrap(), &mut all);
    let said = [
        "Side",
        "Buy",
        "Sell",
        "Type",
        "Market",
        "Limit",
        "Stop",
        "Price",
        "Last price",
        "Size",
        "$14,494.78 \u{b7} 60%",
        "Unit",
        "BTC",
        "$",
        "%",
        "Max 0.2500 BTC",
        "Stop stays on 0.1000",
        "Fee $57.98",
        "Receive $14,436.81",
        "Result +$120.77",
        "Market closed",
        "Opens 06:00 UTC",
        "Paper sell 0.1500 BTC",
    ];
    assert_eq!(all, said);
}

#[test]
fn a_currency_without_a_sign_keeps_its_name() {
    let mut other = holding("0 - 0 10 10");
    other.positions = data(STANDING, &["9/13:02 0 - 0 10 10"]);
    let lines = ["symbol|SOL/BTC|SOL|BTC", "connected"];
    let screen = Screen::of(&other, &lines, &PAPER);
    assert!(screen.shows("BTC") && screen.shows("SOL"));
    let free = about(&screen, as_it_is, |about| about.free().texts);
    assert_eq!(free, ["Free 10.00000000 BTC", "10.00000000 BTC"]);
}
