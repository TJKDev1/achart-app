//! What the app's data says of the account, and what that lets the user do.

use achart_plugin_account_view::market::{self as markets, Broker};
use achart_sdk::panel::AppData;

use super::made::{LIVE, market};
use super::screen::{REAL, account as data};
use crate::Kind;
use crate::account::{self, ACCOUNT, Account, Before, Edge, Gate, NewOrder, Note, Press};
use crate::order::Answer;

fn read(lines: &[&str]) -> Result<Option<Account>, String> {
    let read = account::read(&data(lines))?;
    Ok(read.map(|(account, _)| account))
}

fn the_account(lines: &[&str]) -> Account {
    read(lines).unwrap().unwrap()
}

#[test]
fn the_apps_data_says_which_account_it_is() {
    let lines = [
        "live",
        "account|kraken|more",
        "broker|Kraken",
        "new|thing",
        "locked",
        "closed|Opens 06:00 UTC",
        "last|Last 0:42 ago",
        "most|250.5",
        "new-order|5|7|Asked 0:12 ago",
    ];
    let whole = Account {
        name: "kraken".to_owned(),
        is_live: true,
        broker: "Kraken".to_owned(),
        is_locked: true,
        closed: Some("Opens 06:00 UTC".to_owned()),
        last: "Last 0:42 ago".to_owned(),
        most_value: Some(250.5),
        new_order: Some(NewOrder {
            beside: (5, 7),
            asked: "Asked 0:12 ago".to_owned(),
        }),
    };
    assert_eq!(read(&lines), Ok(Some(whole)));
    let least = Account {
        name: "p".to_owned(),
        ..Account::default()
    };
    assert_eq!(read(&["account|p", "paper"]), Ok(Some(least)));
    let other = AppData {
        name: "ticket.account.2".into(),
        data: vec![0xff],
    };
    assert_eq!(account::read(&other), Ok(None));
}

#[test]
fn an_account_that_isnt_sure_is_refused() {
    let wrong: [&[&str]; 6] = [
        &["paper"],
        &["account", "paper"],
        &["account|kraken"],
        &["account|kraken", "live", "most"],
        &["account|kraken", "live", "most|many"],
        &["account|kraken", "live", "most|inf"],
    ];
    for lines in wrong {
        assert!(read(lines).is_err(), "{lines:?}");
    }
    let no_text = AppData {
        name: ACCOUNT.into(),
        data: vec![0xff],
    };
    assert!(account::read(&no_text).is_err());
}

fn note(edge: Edge, head: &str, more: &str) -> Note {
    Note {
        edge,
        head: head.to_owned(),
        more: more.to_owned(),
    }
}

/// What an order of `kind` may do where the app says `app` of the account and `lines` of the market.
fn gate(app: &[&str], lines: &[&str], order: Option<&Answer>, kind: Kind) -> Gate {
    let broker = markets::read(&market(lines)).unwrap().unwrap();
    let account = the_account(app);
    let before = Before {
        answer: order.cloned(),
        new_order: account.new_order.as_ref(),
        other: None,
    };
    Gate::of(&broker, Some(&account), &before, kind)
}

#[test]
fn without_an_open_account_there_is_no_button() {
    let account = the_account(&REAL);
    let nothing = Before::default();
    let sending = Before {
        answer: Some(Answer::Sending),
        ..Before::default()
    };
    let unknown = [
        Gate::of(&Broker::Missing, None, &nothing, Kind::Limit),
        Gate::of(&Broker::Unknown, Some(&account), &nothing, Kind::Limit),
    ];
    for gate in unknown {
        assert_eq!((gate.note, gate.press), (None, Press::Gone));
        assert!(!gate.is_form_open);
    }
    let brokers = [
        (Broker::Missing, note(Edge::Quiet, "No broker", "")),
        (
            Broker::KeyNeeded,
            note(Edge::Warning, "Key needed", "Kraken"),
        ),
        (Broker::Loading, note(Edge::Quiet, "Loading", "")),
        (
            Broker::Unreadable,
            note(Edge::Quiet, "Account unreadable", ""),
        ),
        (Broker::InUse, note(Edge::Quiet, "Account in use", "")),
    ];
    let locked = the_account(&["account|k", "live", "broker|Kraken", "locked"]);
    for (broker, note) in brokers {
        let gate = Gate::of(&broker, Some(&account), &sending, Kind::Limit);
        assert_eq!(gate.note, Some(note));
        assert_eq!((gate.press, gate.is_form_open), (Press::Gone, false));
        let gate = Gate::of(&broker, Some(&locked), &nothing, Kind::Limit);
        let is_there = broker != Broker::Missing;
        assert_eq!(gate.note.unwrap().head == "Locked", is_there);
    }
    let locked = gate(
        &["account|k", "live", "locked", "closed|Opens 06:00 UTC"],
        &LIVE,
        Some(&Answer::Unknown),
        Kind::Limit,
    );
    assert_eq!(locked.note, Some(note(Edge::Quiet, "Locked", "")));
    assert_eq!((locked.press, locked.is_form_open), (Press::Gone, false));
}

#[test]
fn a_market_that_isnt_live_says_what_can_go() {
    let of = |app: &[&str], lines: &[&str], kind| {
        let gate = gate(app, lines, None, kind);
        assert!(gate.is_form_open);
        (gate.note, gate.press)
    };
    let closed = ["account|k", "live", "closed|Opens 06:00 UTC", "last|Old"];
    let old = ["account|k", "live", "last|Last 0:42 ago"];
    let is_closed = note(Edge::Warning, "Market closed", "Opens 06:00 UTC");
    let is_old = note(Edge::Warning, "No live price", "Last 0:42 ago");
    for kind in [Kind::Market, Kind::Limit, Kind::Stop] {
        assert_eq!(of(&REAL, &LIVE, kind), (None, Press::Open));
        let shut = (Some(is_closed.clone()), Press::Shut);
        assert_eq!(of(&closed, &LIVE, kind), shut);
        assert_eq!(of(&closed, &LIVE[..1], kind), shut);
        let press = if kind == Kind::Market {
            Press::Shut
        } else {
            Press::Open
        };
        assert_eq!(of(&old, &LIVE[..1], kind), (Some(is_old.clone()), press));
    }
}

#[test]
fn what_became_of_the_last_order_comes_first() {
    let why = || "Too late".to_owned();
    let of = |app: &[&str], answer: &Answer| {
        // The price isn't live either.
        let gate = gate(app, &LIVE[..1], Some(answer), Kind::Limit);
        (gate.note, gate.press, gate.is_form_open)
    };
    let paper: &[&str] = &["account|p", "paper", "broker|Kraken"];
    let danger = |head: &str| {
        let note = note(Edge::Danger, head, "Too late");
        (Some(note), Press::Open, true)
    };
    assert_eq!(of(&REAL, &Answer::Refused(why())), danger("Kraken refused"));
    assert_eq!(of(paper, &Answer::Refused(why())), danger("Paper refused"));
    assert_eq!(of(paper, &Answer::Ended(why())), danger("Order ended"));
    assert_eq!(of(paper, &Answer::NotSent(why())), danger("Not sent"));
    let unknown = |more: &str| {
        let note = note(Edge::Warning, "Outcome unknown", more);
        (Some(note), Press::Gone, false)
    };
    let asks = unknown("Asking Kraken \u{b7} nothing sent again");
    assert_eq!(of(&REAL, &Answer::Unknown), asks);
    let checks = unknown("Checking \u{b7} nothing sent again");
    assert_eq!(of(paper, &Answer::Unknown), checks);
    // The app says when another order may start.
    let next = |app: &[&str], line: &str| {
        let app: Vec<&str> = app.iter().copied().chain([line]).collect();
        of(&app, &Answer::Unknown)
    };
    let starts = |more: &str| {
        let note = note(Edge::Warning, "Outcome unknown", more);
        (Some(note), Press::NewOrder, false)
    };
    let quiet = starts("No answer \u{b7} nothing sent again");
    assert_eq!(next(paper, "new-order|5|7"), quiet);
    let asked = starts("Asked 0:12 ago \u{b7} no answer");
    assert_eq!(next(&REAL, "new-order|5|7|Asked 0:12 ago"), asked);
    for nameless in ["new-order", "new-order|5", "new-order|soon|7"] {
        let press = next(paper, nameless).1;
        assert_eq!(press, Press::Gone, "{nameless}");
    }
    assert_eq!(of(&REAL, &Answer::Sending), (None, Press::Sending, false));
    let old = note(Edge::Warning, "No live price", "");
    assert_eq!(of(&REAL, &Answer::Placed), (Some(old), Press::Open, true));
}
