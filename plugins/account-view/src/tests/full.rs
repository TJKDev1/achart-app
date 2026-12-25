//! The fullest account a panel may get, with long names and long numbers, for the tests of what its
//! messages cost.

use std::rc::Rc;

use achart_host_wasmtime::testing::{TestHost, TestPanel, plugin_panel_in};
use achart_sdk::core::{Dataset, Licence};
use achart_sdk::panel::{AppData, Event, View, Viewed};
use achart_sdk::{Settings, SettingsCodec as _};

use super::half_em::HalfEm;
use super::made::{Account, FILLS, data, market};

/// What a panel's dearest message may cost, a quarter of what the app gives each. On the window's
/// thread that is about a fiftieth of a second.
pub(crate) const MOST_FUEL: u64 = 25_000_000;

/// The fills that the paper account's store keeps.
const FILLED: usize = 2_048;
const RESTING: usize = 250;
/// How many letters an exchange's message about an order has, and how many of them a panel keeps.
const SHORT: usize = 75;
const LONG: usize = 200;
/// How much news the history keeps.
const HISTORY: usize = 500;
const STANDING: &str =
    "9/13:02 1234567.12345678 95060.1234 234567.12345678 36342123.18 31540123.21";

/// An account with all of it, whose orders filled within hours.
pub(crate) fn full() -> Account {
    filled(|row| format!("8/{:02}:{:02}", row / 120, row / 2 % 60))
}

/// The same with all of its fills at one time.
pub(crate) fn full_at_once() -> Account {
    filled(|_| "8/09:00".to_owned())
}

/// The same with a history that is full of messages as long as a panel shows them. More of them cost too
/// much to read: the SDK checks each letter of a column's texts.
pub(crate) fn full_of_messages() -> Account {
    let rows = (0..HISTORY).map(|row| {
        let message = message(row, LONG);
        format!(
            "9/{:02}:{:02} 8/00:00 {row} 0 0 {row}.12345678 - 9{row:04}.1234 - exchange {message}",
            row / 60,
            row % 60
        )
    });
    let rows: Vec<_> = rows.collect();
    Account {
        hand_fills: table(FILLS, &rows),
        ..full()
    }
}

/// The same with fills at the times that `time` says.
fn filled(time: impl Fn(usize) -> String) -> Account {
    let orders = (0..RESTING).map(|id| {
        let (hour, minute) = (id / 60, id % 60);
        let of = if id % 2 == 0 { "-" } else { "8/01:00" };
        format!(
            "8/{hour:02}:{minute:02} {id} -{id}.12345678 12.{id:03}4567 9{id:03}.1234 9{id:03}.5678 yes {of}"
        )
    });
    let fills = (0..FILLED).map(|row| {
        let time = time(row);
        // An order fills in part, after it was cut, and then whole. The last ones still rest.
        let rests = row % 2 == 0 || row + RESTING >= FILLED;
        let id = if rests { row } else { row - 1 };
        let left = if rests { "1.23456789" } else { "0" };
        let price = if row % 4 < 2 {
            "-".to_owned()
        } else {
            format!("9{row:04}.1234")
        };
        let message = message(row, SHORT);
        format!(
            "{time} 8/00:00 {id} {row}.12345678 {left} 9{row:04}.12345678 {price} \
             9{row:04}.1234 9{row:04}.5678 cut-to-free {message}"
        )
    });
    let [orders, fills] = [orders.collect::<Vec<_>>(), fills.collect()];
    let paper = Account::paper();
    Account {
        positions: data("time position average free cash free_cash", &[STANDING]),
        orders: table("time id remaining filled limit stop closes of", &orders),
        hand_fills: table(FILLS, &fills),
        ..paper
    }
}

fn table(names: &str, rows: &[String]) -> Dataset {
    data(names, &rows.iter().map(String::as_str).collect::<Vec<_>>())
}

/// What an exchange says about the order in `row`, in about so many `letters`. It says something else
/// about each, and some of it not in Latin letters.
fn message(row: usize, letters: usize) -> String {
    let words = if row.is_multiple_of(16) {
        "\u{4fdd}\u{8a3c}\u{91d1}\u{304c}\u{4e0d}\u{8db3}_"
    } else {
        "Insufficient_initial_margin_for_this_order_"
    };
    let own = format!("EOrder:{row}:");
    let all = own.chars().chain(words.chars().cycle());
    all.take(letters - row % 7).collect()
}

/// What the app says of its market, with orders whose outcome nobody knows.
pub(crate) fn long_names() -> Vec<String> {
    let mut lines = vec![
        "symbol|WRAPPEDSTAKEDCOIN/TETHERDOLLAR|WRAPPEDSTAKEDCOIN|TETHERDOLLAR".to_owned(),
        "connected".to_owned(),
        "offset|0|3600".to_owned(),
    ];
    // The clock changes twice a year.
    lines.extend((0..40).map(|half| {
        let offset = if half % 2 == 0 { 7_200 } else { 3_600 };
        format!("offset|{}|{offset}", 1_300_000_000 + half * 15_768_000)
    }));
    lines
}

/// The same as the app's data for a panel.
pub(crate) fn long_market() -> AppData {
    let lines = long_names();
    market(&lines.iter().map(String::as_str).collect::<Vec<_>>())
}

/// A built panel, and what each of its messages cost.
pub(crate) struct Metered {
    panel: TestPanel,
    pub(crate) size: View,
    costs: Vec<(u64, String)>,
}

impl Metered {
    /// The panel in the module `wasm`.
    pub(crate) fn new(wasm: &[u8], size: View) -> Self {
        let settings = Settings::new().encode().unwrap();
        let host = TestHost::default();
        // Enough for a message that costs too much to say how much it is.
        let fuel = 40 * MOST_FUEL;
        let panel = plugin_panel_in(&host, wasm, &settings, fuel, Rc::new(HalfEm));
        Self {
            panel: panel.unwrap(),
            size,
            costs: Vec::new(),
        }
    }

    /// Notes what the last message cost, which was `what`.
    fn note(&mut self, what: &str) {
        let meter = self.panel.link.meter();
        let update = meter.take().and_then(|usage| usage.fuel);
        let of_panel = meter.take_panel().unwrap_or_default();
        let of_panel = [of_panel.views, of_panel.inputs, of_panel.app_data];
        let fuel = of_panel.map(|usage| usage.fuel).into_iter().chain([update]);
        let fuel = fuel.flatten().sum();
        assert_ne!(fuel, 0, "{what}");
        self.costs.push((fuel, what.to_owned()));
    }

    pub(crate) fn give(&mut self, account: &Account, what: &str) {
        account.give(&mut self.panel.node);
        self.note(what);
    }

    pub(crate) fn tell(&mut self, data: AppData) {
        let name = data.name.clone();
        self.panel.panel.app_data(data, Licence::default()).unwrap();
        self.note(&name);
    }

    /// Draws the panel after `what` happened.
    pub(crate) fn look(&mut self, what: &str) -> Viewed {
        let viewed = self.panel.panel.view(self.size).unwrap();
        self.note(&format!("the View after {what}"));
        viewed
    }

    /// Hands `event` to the panel and draws it, as the host does.
    pub(crate) fn send(&mut self, event: Event, what: &str) -> Viewed {
        self.panel.panel.input(event).unwrap();
        self.note(what);
        self.look(what)
    }

    /// Fails if a message cost more than [`MOST_FUEL`].
    pub(crate) fn assert_cheap(mut self) {
        self.costs.sort_by(|one, other| other.cmp(one));
        let dearest = &self.costs[..9];
        assert!(dearest[0].0 < MOST_FUEL, "{dearest:#?}");
    }
}
