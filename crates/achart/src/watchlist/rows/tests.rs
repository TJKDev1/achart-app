use std::path::Path;

use achart_core::{Licence, LicenceRule, NodeError, Timestamp};
use achart_desktop::{
    Appearance, BundledThemes, ConnectionState, Host, ModeSetting, QuotesStatus, ThemeFiles,
    ThemeOptions, ThemeStack,
};
use achart_draw::theme::{ColorToken, Mode, Theme, ThemeFile};
use achart_draw::{Color, Paint};
use achart_host::quotes::{Quote, QuoteChange, QuoteSince};

use super::{PANEL_STEP, ROWS, change_of, data, lost_connection, old_price_ink, over};
use crate::test_support::{
    CATALOG_ID, SECOND_CATALOG_ID, empty_folder, host_with_catalog, second_catalog_wasm,
};
use crate::watchlist::tests::entry;
use crate::watchlist::{ListedSymbol, add, symbols};

/// A host that lists `list` and quoted it, stepped once.
fn quoted(list: &[&str]) -> Host {
    let mut host = host_with_catalog(&empty_folder("watchlist-rows"));
    for symbol in list {
        let plugin = if *symbol == "GONE" {
            "test.gone"
        } else {
            CATALOG_ID
        };
        add(&mut host, plugin, &entry(symbol)).unwrap();
    }
    let list = symbols(&host);
    host.set_quoted_entries(list.iter().map(ListedSymbol::quoted_as));
    host.step(Timestamp(0)).unwrap();
    host
}

fn rows(host: &Host, active: &str) -> (Vec<String>, Licence) {
    let ink = Color::rgb(0x4a, 0x55, 0x07);
    let (data, licence) = data(host, &symbols(host), active, ink);
    assert_eq!(data.name, ROWS);
    let text = String::from_utf8(data.data).unwrap();
    (text.lines().map(str::to_owned).collect(), licence)
}

#[test]
fn each_row_holds_its_price_and_change_or_nothing() {
    let host = quoted(&["SYM012", "SYM001", "SYM007", "SYM008", "GONE"]);
    let (rows, licence) = rows(&host, "SYM001");
    assert_eq!(
        rows,
        [
            "uh\tSYM012\t112.5\t+1.35%\t\t",
            "adh\tSYM001\t101.5\t\u{2212}1.46%\t\t",
            "\tSYM007\t\t\t\t",
            "\tSYM008\t\t\t\t",
            "\tGONE\t\t\t\t",
        ],
        "one unknown, one without an answer and one without its plugin"
    );
    assert_eq!(licence.redistribute, LicenceRule::Forbidden, "the feed's");
    let none = quoted(&["GONE"]);
    assert_eq!(self::rows(&none, "").1, Licence::default(), "no price");
}

#[test]
fn old_prices_say_what_became_of_the_connection() {
    let host = quoted(&["SYM012", "SYM009"]);
    let row = |active: &str| rows(&host, active).0.remove(0);
    let old = "uh\tSYM012\t112.5\t+1.35%\tReconnecting\t";
    assert_eq!(row(""), old);
    let charted = format!("a{old}#4a5507");
    assert_eq!(row("SYM012"), charted, "with the colour of its old price");
}

#[test]
fn a_lost_source_leaves_the_rows_of_another_as_they_are() {
    let mut host = host_with_catalog(&empty_folder("watchlist-two-sources"));
    host.load_plugin(&second_catalog_wasm(), &[]).unwrap();
    // SYM009 takes the connection of its source with it.
    for (plugin, symbol) in [
        (CATALOG_ID, "SYM012"),
        (SECOND_CATALOG_ID, "SYM001"),
        (CATALOG_ID, "SYM009"),
    ] {
        add(&mut host, plugin, &entry(symbol)).unwrap();
    }
    let list = symbols(&host);
    host.set_quoted_entries(list.iter().map(ListedSymbol::quoted_as));
    host.step(Timestamp(0)).unwrap();
    let (rows, _) = rows(&host, "");
    assert_eq!(rows[0], "uh\tSYM012\t112.5\t+1.35%\tReconnecting\t");
    assert_eq!(rows[1], "dh\tSYM001\t101.5\t\u{2212}1.46%\t\t");
}

#[test]
fn an_old_price_reads_on_the_charted_row_and_is_muted_in_every_theme() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/themes");
    let files = ThemeFiles::beside(Path::new("none/preferences.toml"), None)
        .with_bundled(BundledThemes::with_default(&folder, "achart"));
    let overlays = ["red-up", "clear-signal", "projector"];
    let names = std::fs::read_dir(&folder).unwrap().map(|file| {
        let path = file.unwrap().path();
        path.file_stem().unwrap().to_str().unwrap().to_owned()
    });
    let themes: Vec<String> = names.filter(|name| !overlays.contains(&&**name)).collect();
    assert!(themes.len() >= 7, "{themes:?}");
    for theme in &themes {
        for mode in [ModeSetting::Light, ModeSetting::Dark] {
            for overlay in [
                None,
                Some("red-up"),
                Some("clear-signal"),
                Some("projector"),
            ] {
                let appearance = Appearance {
                    theme: theme.clone(),
                    overlays: overlay.into_iter().map(str::to_owned).collect(),
                    mode,
                };
                let stack = ThemeStack::build(&appearance, &files, ThemeOptions::default());
                let theme = stack.theme();
                let paint = |token| theme.paint(Paint::Token(token), PANEL_STEP);
                let row = over(paint(ColorToken::SelectedRow), paint(ColorToken::Surface1));
                let (ink, text) = (old_price_ink(&theme), paint(ColorToken::SelectedRowText));
                let (old, live) = (ink.contrast(row), text.contrast(row));
                assert!(old >= 4.5, "{old} in {appearance:?}");
                assert!(old < live, "{old} and {live} in {appearance:?}");
            }
        }
    }
}

#[test]
fn an_old_price_keeps_the_rows_colour_where_no_muted_one_reads() {
    let faint = |row: &str, text: &str| {
        let file = format!(
            "color.selected-row = \"{row}\"\ncolor.selected-row-text = \"{text}\"\n\
             color.text-muted = \"{row}\"\n"
        );
        let file = ThemeFile::parse("test", &file).unwrap();
        old_price_ink(&Theme::from_layers(Mode::Dark, vec![file.layer]))
    };
    assert_eq!(faint("#000000", "#ffffff"), Color::rgb(178, 178, 178));
    assert_eq!(faint("#000000", "#808080"), Color::rgb(0x80, 0x80, 0x80));
}

#[test]
fn a_colour_blends_over_another_by_its_opacity() {
    let front = Color {
        a: 51,
        ..Color::rgb(255, 0, 100)
    };
    let back = Color::rgb(0, 255, 100);
    assert_eq!(over(front, back), Color::rgb(51, 204, 100));
    assert_eq!(over(Color::rgb(1, 2, 3), back), Color::rgb(1, 2, 3));
    let ink = Color {
        a: 128,
        ..Color::rgb(255, 255, 255)
    };
    assert_eq!(over(ink, Color::rgb(0, 0, 0)), Color::rgb(128, 128, 128));
}

#[test]
fn a_lost_connection_has_the_status_bars_word_for_it() {
    let failed = QuotesStatus::Failed {
        error: NodeError {
            message: "it trapped".into(),
        },
        retry_at: Timestamp(0),
    };
    let running = |state| QuotesStatus::Running(Some(state));
    for (status, word) in [
        (QuotesStatus::Running(None), ""),
        (running(ConnectionState::Connected), ""),
        (running(ConnectionState::Connecting), "Connecting"),
        (running(ConnectionState::Reconnecting), "Reconnecting"),
        (running(ConnectionState::Offline), "Offline"),
        (running(ConnectionState::Error), "Failed"),
        (QuotesStatus::Unsupported, "Offline"),
        (QuotesStatus::Idle, "Offline"),
        (failed, "Failed"),
    ] {
        assert_eq!(lost_connection(&status), word, "{status:?}");
    }
}

#[test]
fn a_change_has_the_letters_of_its_way_and_its_period() {
    let change = |amount: Option<f64>, since| {
        let quote = Quote {
            price: 100.0,
            decimals: 2,
            change: amount.map(|amount| QuoteChange { amount, since }),
            traded_at: None,
        };
        let mut letters = String::new();
        (change_of(&quote, &mut letters), letters)
    };
    let day = QuoteSince::DayBefore;
    for (amount, since, text, letters) in [
        (Some(20.0), day, "+25.00%", "uh"),
        (Some(-25.0), day, "\u{2212}20.00%", "dh"),
        (Some(0.0), day, "0.00%", "h"),
        (Some(20.0), QuoteSince::PreviousClose, "+25.00%", "u"),
        (None, day, "", ""),
        (Some(100.0), day, "", ""),
    ] {
        let wanted = (text.to_owned(), letters.to_owned());
        assert_eq!(change(amount, since), wanted, "{amount:?} {since:?}");
    }
}
