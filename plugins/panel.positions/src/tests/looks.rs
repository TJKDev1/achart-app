//! Where the texts and the marks stand, and what goes where there is too little room.

use achart_sdk::draw::text::{Measure, Metrics, Run};
use achart_sdk::draw::theme::{LengthToken, WeightToken};

use super::made::LIVE;
use super::*;

fn near(one: f32, other: f32) -> bool {
    (one - other).abs() < 0.01
}

/// Where the text `text` starts and ends on the panel, for letters 5.5 px wide.
fn span(panel: &mut Positions, size: &View, text: &str) -> (f32, f32) {
    let drawn = texts(&view(panel, size).commands);
    let found = drawn.iter().find(|drawn| drawn.text == text);
    let found = found.unwrap_or_else(|| panic!("{text} in {drawn:?}"));
    let letters = u16::try_from(text.chars().count()).unwrap();
    (found.at.x, found.at.x + 5.5 * f32::from(letters))
}

#[test]
fn the_tabs_stand_as_in_the_design() {
    let mut panel = panel(Tab::Positions, &Account::paper(), &LIVE);
    let commands = view(&mut panel, &VIEW).commands;
    // The name and the count, 10 px of room at each side and what stands between them.
    let ground = shape(&commands, ColorToken::SelectedOption).unwrap();
    assert!(near(ground.x, 8.0) && near(ground.y, 4.0) && near(ground.height, 24.0));
    assert!(near(ground.width, 12.0 * 6.0 + 20.0), "{ground:?}");
    let edge = shape(&commands, ColorToken::SelectedOptionEdge).unwrap();
    assert!(near(edge.x, 8.0) && near(edge.width, ground.width));
    // The line is 1 px thick, and its inside is round with 1 px less than its outside.
    assert!(has_corner(
        &commands,
        ColorToken::SelectedOptionEdge,
        Point::new(10.0, 5.0)
    ));
    assert!(!has_corner(
        &commands,
        ColorToken::SelectedOptionEdge,
        Point::new(8.0, 5.0)
    ));
    let drawn = texts(&commands);
    let of = |text: &str| drawn.iter().find(|drawn| drawn.text == text).unwrap();
    let name = of("Positions");
    // Centred: the space before the count is 6 px where the widgets keep 12.
    assert!(near(name.at.x, 8.0 + (92.0 - 66.0) / 2.0), "{name:?}");
    assert!(near(name.at.y, 16.0 + 3.0), "{name:?}");
    assert_eq!(name.color, ColorToken::SelectedOptionText.into());
    assert_eq!(name.weight, Weight::Token(WeightToken::Selected));
    let count = of("1");
    assert!(near(count.at.x, name.at.x + 54.0 + 6.0), "{count:?}");
    assert_eq!(count.color, ColorToken::TextMuted.into());
    let orders = of("Orders");
    assert_eq!(orders.weight, Weight::Token(WeightToken::Text));
    // Two pixels lie between two tabs.
    assert!(
        near(orders.at.x, 100.0 + 2.0 + (74.0 - 48.0) / 2.0),
        "{orders:?}"
    );

    let mut lengths = Lengths::base();
    lengths.set_length(LengthToken::SelectedOptionUnderlineWidth, 2.0);
    let commands = panel.view(&VIEW, &lengths, &HalfEm).unwrap().commands;
    let line = shape(&commands, ColorToken::SelectedOptionUnderline).unwrap();
    let foot = Rect {
        x: 8.0,
        y: 26.0,
        width: 92.0,
        height: 2.0,
    };
    assert_eq!(line, foot);
    assert_eq!(shape(&commands, ColorToken::SelectedOption), None);
}

/// Whether a triangle that `commands` fill with `token` has a corner at `point`.
fn has_corner(commands: &[Command], token: ColorToken, point: Point) -> bool {
    commands.iter().any(|command| match command {
        Command::FillTriangles { color, triangles } => {
            let mut corners = triangles.iter().flatten();
            let is_here = |corner: &Point| near(corner.x, point.x) && near(corner.y, point.y);
            *color == token.into() && corners.any(is_here)
        }
        Command::Clip { commands, .. } => has_corner(commands, token, point),
        Command::FillRects { .. }
        | Command::Segments { .. }
        | Command::Polyline { .. }
        | Command::StrokeRects { .. }
        | Command::Text { .. }
        | Command::Shadow { .. } => false,
    })
}

#[test]
fn the_focus_ring_is_a_line_inside_its_place() {
    let mut panel = panel(Tab::Orders, &Account::paper(), &LIVE);
    key(&mut panel, NamedKey::Tab);
    key(&mut panel, NamedKey::Tab);
    let commands = view(&mut panel, &VIEW).commands;
    let has = |x, y| has_corner(&commands, ColorToken::Focus, Point::new(x, y));
    assert!(has(2.0, 34.0) && has(2.0, 54.0));
}

#[test]
fn the_columns_share_the_width_and_numbers_end_at_the_right() {
    let mut panel = panel(Tab::Orders, &Account::paper(), &LIVE);
    let mut span = |text: &str| span(&mut panel, &VIEW, text);
    assert!(near(span("Symbol").0, 14.0) && near(span("BTC/USD").0, 14.0));
    assert!(near(span("P/L").1, 1100.0) && near(span("\u{2212}$212.68").1, 1100.0));
    assert!(near(span("Side").0, span("Sell").0) && near(span("Type").0, span("Stop").0));
    assert!(near(span("Price").1, span("94,400.0").1));
    // What is left goes to every column alike: nine of them, as wide as their widest text.
    let widths = [7_u8, 4, 5, 6, 6, 8, 9, 10, 8].map(|letters| f32::from(letters) * 5.5);
    let spare = (1108.0 - 14.0 - 8.0 - 8.0 * 16.0 - widths.iter().sum::<f32>()) / 9.0;
    let second = 14.0 + widths[0] + spare + 16.0;
    assert!(near(span("Side").0, second), "{:?} {second}", span("Side"));
    let fourth = second + widths[1] + widths[2] + widths[3] + 3.0 * spare + 32.0;
    assert!(near(span("Size").1, fourth), "{:?} {fourth}", span("Size"));

    let commands = view(&mut panel, &VIEW).commands;
    let text = texts(&commands)
        .into_iter()
        .find(|drawn| drawn.text == "Sell");
    assert!(near(text.unwrap().at.y, 56.0 + 15.0 + 2.75));
    let Some(Command::Clip { rect, commands, .. }) = commands.last() else {
        panic!("{commands:?}");
    };
    let below = Rect {
        x: 0.0,
        y: 56.0,
        width: 1108.0,
        height: 105.0,
    };
    assert_eq!(*rect, below);
    let rules = commands.iter().find_map(|command| {
        let Command::Segments { segments, .. } = command else {
            return None;
        };
        Some(segments.clone())
    });
    let rule = |y| [Point::new(0.0, y), Point::new(1108.0, y)];
    assert_eq!(rules, Some(vec![rule(56.0), rule(86.0)]));
}

/// Checks which titles `tab` shows as it gets narrower: each step's in just the room for it, whose
/// widest texts have so many letters, and the next step's in any less. In less than the last one's
/// there is no table.
fn check_steps(tab: Tab, steps: &[(&[u8], &str)]) {
    let account = Account::paper();
    let titles = |width: f32| {
        let mut panel = panel(tab, &account, &LIVE);
        let rows = shown(&mut panel, &View { width, ..VIEW });
        rows.get(1).cloned().unwrap_or_default()
    };
    let widths = steps.iter().map(|(letters, _)| {
        // 16 px between two columns, 14 before the first and 8 after the last.
        let gaps = letters.iter().skip(1).map(|_| 16.0);
        let widths = letters.iter().map(|&letters| 5.5 * f32::from(letters));
        widths.chain(gaps).sum::<f32>() + 22.0
    });
    let widths: Vec<f32> = widths.collect();
    let next = steps.iter().skip(1).map(|(_, seen)| *seen).chain([""]);
    for ((width, (_, seen)), next) in widths.iter().zip(steps).zip(next) {
        assert_eq!(titles(*width), *seen, "in {width}");
        assert_eq!(titles(width - 0.5), next, "below {width}");
    }
}

#[test]
fn a_positions_columns_go_down_to_its_profit() {
    check_steps(
        Tab::Positions,
        &[
            (
                &[7, 6, 8, 8, 10, 8, 6, 8, 6],
                "Symbol | Size | Average | Last | Value | P/L | Stop | Target",
            ),
            (
                &[7, 6, 8, 8, 8, 6, 8, 6],
                "Symbol | Size | Average | Last | P/L | Stop | Target",
            ),
            (
                &[7, 6, 8, 8, 8, 8, 6],
                "Symbol | Size | Average | Last | P/L | Stop | Target",
            ),
            (
                &[7, 6, 8, 8, 8, 6],
                "Symbol | Size | Average | P/L | Stop | Target",
            ),
            (&[6, 8, 8, 8, 6], "Size | Average | P/L | Stop | Target"),
            (&[6, 8, 8, 6], "Size | P/L | Stop | Target"),
            (&[6, 8, 8], "Size | P/L | Stop"),
            (&[6, 8], "Size | P/L"),
            (&[8], "P/L"),
        ],
    );
}

#[test]
fn an_orders_columns_go_down_to_its_profit() {
    check_steps(
        Tab::Orders,
        &[
            (
                &[7, 4, 5, 6, 6, 8, 9, 10, 8],
                "Symbol | Side | Type | Size | Filled | Price | From last | Value | P/L",
            ),
            (
                &[7, 4, 5, 6, 6, 8, 9, 8],
                "Symbol | Side | Type | Size | Filled | Price | From last | P/L",
            ),
            (
                &[7, 4, 5, 6, 6, 8, 8],
                "Symbol | Side | Type | Size | Filled | Price | P/L",
            ),
            (
                &[4, 5, 6, 6, 8, 8],
                "Side | Type | Size | Filled | Price | P/L",
            ),
            (&[4, 5, 6, 8, 8], "Side | Type | Size | Price | P/L"),
            (&[4, 6, 8, 8], "Side | Size | Price | P/L"),
            (&[6, 8, 8], "Size | Price | P/L"),
            (&[8, 8], "Price | P/L"),
            (&[8], "P/L"),
        ],
    );
}

#[test]
fn the_historys_columns_go_down_to_the_result() {
    check_steps(
        Tab::History,
        &[
            (
                &[11, 7, 4, 6, 6, 8, 10, 9],
                "Time | Symbol | Side | Type | Size | Price | Value | Result",
            ),
            (
                &[11, 7, 4, 6, 6, 8, 9],
                "Time | Symbol | Side | Type | Size | Price | Result",
            ),
            (
                &[11, 7, 4, 6, 8, 9],
                "Time | Symbol | Side | Size | Price | Result",
            ),
            (&[11, 4, 6, 8, 9], "Time | Side | Size | Price | Result"),
            (&[4, 6, 8, 9], "Side | Size | Price | Result"),
            (&[6, 8, 9], "Size | Price | Result"),
            (&[8, 9], "Price | Result"),
            (&[9], "Result"),
        ],
    );
}

#[test]
fn the_balances_columns_go_down_to_what_is_free() {
    check_steps(
        Tab::Balances,
        &[
            (
                &[5, 9, 9, 9, 10],
                "Asset | Total | In orders | Free | Value",
            ),
            (&[5, 9, 9, 9], "Asset | Total | In orders | Free"),
            (&[5, 9, 9], "Asset | Total | Free"),
            (&[5, 9], "Asset | Free"),
            (&[9], "Free"),
        ],
    );
}

#[test]
fn a_bar_shows_how_much_has_filled_until_its_turn_to_go() {
    let mut account = Account::paper();
    account.orders = data(ORDERS, &["9/13:03 2 0.03 0.02 95800 - - -"]);
    let mut panel = panel(Tab::Orders, &account, &LIVE);
    let bar = |panel: &mut Positions, width: f32| {
        let commands = view(panel, &View { width, ..VIEW }).commands;
        let Some(Command::Clip { commands, .. }) = commands.last() else {
            panic!("{commands:?}");
        };
        shape(commands, ColorToken::Divider).zip(shape(commands, ColorToken::Text))
    };
    let (whole, filled) = bar(&mut panel, 1108.0).unwrap();
    let text = span(&mut panel, &VIEW, "0.0200").0;
    // 44 by 4 px for a text of 12, and here it has 11.
    let scale = 11.0 / 12.0;
    assert!(near(whole.width, 44.0 * scale) && near(whole.height, 4.0 * scale));
    assert!(near(whole.x + whole.width + 4.0, text), "{whole:?} {text}");
    assert!(near(whole.y + whole.height / 2.0, 56.0 + 15.0), "{whole:?}");
    assert!(near(filled.width, whole.width * 0.4) && near(filled.x, whole.x));
    // On a lit row the empty part has a colour that shows there.
    send(&mut panel, pointer(PointerAction::Moved, 500.0, 60.0));
    let commands = view(&mut panel, &VIEW).commands;
    assert_eq!(shape(&commands, ColorToken::Border), Some(whole));
    send(&mut panel, pointer(PointerAction::Left, 500.0, 60.0));
    let titles = |panel: &mut Positions, width| shown(panel, &View { width, ..VIEW })[1].clone();
    // The value and the distance go before it.
    let letters = 7.0 + 4.0 + 5.0 + 6.0 + 6.0 + 8.0 + 3.0;
    let least = 5.5 * letters + 6.0 * 16.0 + 22.0 + 44.0 * scale + 4.0;
    assert!(bar(&mut panel, least + 0.1).is_some());
    assert!(!titles(&mut panel, least + 0.1).contains("From last"));
    assert!(bar(&mut panel, least - 0.1).is_none());
    assert!(titles(&mut panel, least - 0.1).contains("Filled"));
}

#[test]
fn what_follows_a_result_takes_the_spare_room_and_is_cut_where_it_has_none() {
    let mut account = Account::paper();
    account.hand_fills = data(
        FILLS,
        &[
            "7/16:28 7 1 0 0 0.25 - - - no-cash Try_once_more",
            "8/09:15 8 1 -0.042 0 -0.05 94512.3 - - cut-to-free -",
            "8/09:16 8 2 0.01 0.04 0.05 94512.3 - - - -",
        ],
    );
    let mut panel = panel(Tab::History, &account, &LIVE);
    // The results of the three, the newest first, in the table's room and `letters` more.
    let full = 5.5 * (11.0 + 7.0 + 4.0 + 6.0 + 6.0 + 8.0 + 9.0 + 13.0) + 7.0 * 16.0 + 22.0;
    let mut results = |letters: f32| {
        let width = full + 5.5 * letters;
        let rows = shown(&mut panel, &View { width, ..VIEW }).split_off(2);
        let results = rows
            .iter()
            .map(|row| row.split(" | ").skip(7).collect::<String>());
        <[String; 3]>::try_from(results.collect::<Vec<_>>()).unwrap()
    };
    let whole = [
        "Partly filled · of 0.0500",
        "Filled · Cut to holdings, of 0.0500",
        "Refused · Too little cash · Try once more",
    ];
    assert_eq!(results(60.0), whole);
    // The longest has 41 letters, and the column 13 without more.
    assert_eq!(results(28.0), whole);
    let less = results(27.0);
    assert_eq!(less[2], "Refused · Too little cash · Try once mo\u{2026}");
    assert_eq!(results(22.0)[1], whole[1], "with its 35");
    assert_eq!(
        results(21.0)[1],
        "Filled · Cut to holdings",
        "the size goes whole"
    );
    assert_eq!(results(12.0)[0], whole[0], "with its 25");
    assert_eq!(
        results(11.0)[..2],
        ["Partly filled", "Filled · Cut to holdings"]
    );
    assert_eq!(results(10.0)[1], "Filled · Cut to holdin\u{2026}");
    let least = [
        "Partly filled",
        "Filled · Cut\u{2026}",
        "Refused · To\u{2026}",
    ];
    assert_eq!(results(0.0), least);
}

#[test]
fn what_follows_a_result_stands_behind_it_and_ends_the_column() {
    let mut account = Account::paper();
    account.hand_fills = data(
        FILLS,
        &[
            "7/16:28 7 1 0 0 0.25 - - - no-cash -",
            "8/09:15 8 1 -0.042 0 -0.05 94512.3 - - cut-to-free -",
        ],
    );
    let mut panel = panel(Tab::History, &account, &LIVE);
    let detail = " · Cut to holdings, of 0.0500";
    // What the longest leaves goes to the eight columns alike.
    let widths = 5.5 * (11.0 + 7.0 + 4.0 + 6.0 + 6.0 + 8.0 + 9.0 + 35.0);
    let spare = (1108.0 - widths - 7.0 * 16.0 - 22.0) / 8.0;
    let symbol = 14.0 + 5.5 * 11.0 + spare + 16.0;
    let seen = span(&mut panel, &VIEW, "Symbol").0;
    assert!(near(seen, symbol), "{seen} {symbol}");
    let after = span(&mut panel, &VIEW, detail);
    assert!(near(after.1, 1100.0), "{after:?}");
    let filled = span(&mut panel, &VIEW, "Filled");
    assert!(near(filled.1, after.0), "{filled:?} {after:?}");
    let color = |panel: &mut Positions, text: &str| find(panel, text).color;
    assert_eq!(color(&mut panel, detail), ColorToken::TextMuted.into());
    assert_eq!(color(&mut panel, "Refused"), ColorToken::DownText.into());
    assert_eq!(color(&mut panel, "Sell"), ColorToken::DownText.into());
    assert_eq!(color(&mut panel, "Buy"), ColorToken::UpText.into());
    assert_eq!(color(&mut panel, "Filled"), ColorToken::Text.into());
}

#[test]
fn an_unknown_order_stands_out() {
    let lines = [LIVE[0], "unknown|1765285320000000000|9|0.05|95800"];
    let mut panel = panel(Tab::Orders, &Account::paper(), &lines);
    let unknown = find(&mut panel, "Unknown");
    assert_eq!(unknown.color, ColorToken::Warning.into());
    assert_eq!(unknown.weight, Weight::Token(WeightToken::Strong));
    let price = find(&mut panel, "95,800.0");
    assert_eq!(price.weight, Weight::Token(WeightToken::Text));
}

#[test]
fn a_view_measures_only_what_the_last_one_didnt() {
    /// Counts what it measures, for the fonts of this generation.
    struct Counted(std::cell::Cell<usize>, u64);
    impl Measure for Counted {
        fn measure(&self, run: &Run<'_>) -> Metrics {
            self.0.set(self.0.get() + 1);
            HalfEm.measure(run)
        }

        fn generation(&self) -> u64 {
            self.1
        }
    }
    let count = |panel: &mut Positions, generation, lengths: &Lengths| {
        let measure = Counted(std::cell::Cell::new(0), generation);
        panel.view(&VIEW, lengths, &measure).unwrap();
        measure.0.get()
    };
    let new = || {
        let mut panel = Positions::new();
        panel.app_data(&market(&LIVE)).unwrap();
        Account::paper().give(&mut panel);
        panel.tab = Tab::History;
        panel
    };
    let base = Lengths::base();
    let mut large = Lengths::base();
    large.set_length(LengthToken::TextSm, 14.0);
    let all = count(&mut new(), 1, &base);
    let mut panel = new();
    assert_eq!(count(&mut panel, 1, &base), all);
    assert_eq!(count(&mut panel, 1, &base), 0);
    assert_eq!(count(&mut panel, 2, &base), all, "other fonts");
    assert_eq!(count(&mut panel, 2, &large), all, "another size");

    let sizes = panel.measured.borrow().count();
    panel.tab = Tab::Balances;
    panel.table = None;
    count(&mut panel, 2, &large);
    assert!(
        panel.measured.borrow().count() < sizes,
        "the old ones are gone"
    );
}
