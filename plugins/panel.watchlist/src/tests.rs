use std::cell::Cell;
use std::rc::Rc;

use achart_host_wasmtime::testing::topics::{SymbolChange, TopicMessage};
use achart_host_wasmtime::testing::{TestHost, TestPanel, plugin_panel_in};
use achart_sdk::core::{
    Change, Column, ColumnValues, Context, Dataset, Input, Node, Rng, Timestamp,
};
use achart_sdk::draw::input::{
    Button, Input as Event, Key as KeyName, KeyEvent, KeyState, Modifiers, NamedKey, PointerAction,
    PointerEvent,
};
use achart_sdk::draw::text::{Boundary, Measure, Metrics, Run};
use achart_sdk::draw::theme::{ColorToken, LengthToken, Lengths};
use achart_sdk::draw::{Command, Paint, Point, Rect};
use achart_sdk::panel::{Event as PanelEvent, Handled, View, Viewed};
use achart_sdk::{Panel, Settings, SettingsCodec as _};

use super::{
    ACTIVE_TOPIC, EDIT_TOPIC, ID, ROWS, Row, Watchlist, ports, read_rows, rows_that_fit, watchlist,
};

/// Fuel for each request and message, far more than any of them takes.
const FUEL: u64 = 1_000_000_000;
const DAY: i64 = 24 * 60 * 60 * 1_000_000_000;

/// Measures every character as half the size wide, as a fixed-width font would.
pub(crate) struct HalfEm;

impl Measure for HalfEm {
    fn measure(&self, run: &Run<'_>) -> Metrics {
        let width = run.size / 2.0;
        let mut x = 0.0;
        let mut boundaries = Vec::new();
        for (offset, _) in run.content.char_indices() {
            boundaries.push(Boundary { offset, x });
            x += width;
        }
        boundaries.push(Boundary {
            offset: run.content.len(),
            x,
        });
        Metrics {
            advance: x,
            ascent: run.size * 0.75,
            descent: run.size * 0.25,
            boundaries,
        }
    }
}

fn settings(rows: &str) -> Settings {
    Settings::new().with(ROWS, rows)
}

/// The height of a row and of the button.
fn row_height() -> f32 {
    Lengths::base().length(LengthToken::ControlHeight)
}

/// A point on row `index`, inside the focus ring's room at the top.
fn on_row(index: u8) -> Point {
    Point::new(20.0, row_height() * (f32::from(index) + 0.5))
}

/// A point on the button below `rows` rows.
fn on_button(rows: u8) -> Point {
    let gap = Lengths::base().length(LengthToken::SmallSpace);
    Point::new(20.0, row_height() * (f32::from(rows) + 0.5) + gap)
}

const VIEW: View = View {
    width: 320.0,
    height: 400.0,
    step: 1,
    focused: true,
};

fn pointer(action: PointerAction, point: Point) -> PanelEvent {
    PanelEvent::Input(Event::Pointer(PointerEvent {
        action,
        point,
        modifiers: Modifiers::NONE,
    }))
}

fn key(name: NamedKey, state: KeyState) -> PanelEvent {
    PanelEvent::Input(Event::Key(KeyEvent {
        key: KeyName::Named(name),
        unmodified: KeyName::Named(name),
        state,
        modifiers: Modifiers::NONE,
    }))
}

/// Daily bars with `closes`.
fn bars(closes: &[f64]) -> Dataset {
    let times = (0_i64..).take(closes.len()).map(|day| Timestamp(day * DAY));
    Dataset::new(
        vec![
            Column::new("time", ColumnValues::Timestamp(times.collect())),
            Column::new("close", ColumnValues::F64(closes.to_vec())),
        ],
        Some("time"),
    )
    .unwrap()
}

/// Updates `node` with a reset to `feeds` on its ports.
fn update(node: &mut dyn Node, now: i64, feeds: &[Dataset]) {
    let changes: Vec<Vec<Change>> = feeds
        .iter()
        .map(|feed| vec![Change::Reset(feed.clone())])
        .collect();
    let inputs: Vec<Input<'_>> = feeds
        .iter()
        .zip(&changes)
        .map(|(dataset, changes)| Input { dataset, changes })
        .collect();
    let mut rng = Rng::new(1);
    let mut context = Context::new(Timestamp(now), &mut rng, now == 0);
    let outputs = node.update(&mut context, &inputs).unwrap();
    assert!(outputs.is_empty(), "a watchlist has no outputs");
}

/// A native panel on `rows`, with prices on its ports.
fn native(rows: &str, feeds: &[Dataset]) -> Watchlist {
    let mut panel = watchlist(&settings(rows)).unwrap();
    update(&mut panel, 0, feeds);
    panel
}

fn view(panel: &mut Watchlist, view: &View) -> Viewed {
    panel.view(view, &Lengths::base(), &HalfEm).unwrap()
}

fn send(panel: &mut Watchlist, event: &PanelEvent) -> Handled {
    let handled = panel.input(event, &Lengths::base(), &HalfEm).unwrap();
    let _viewed = view(panel, &VIEW);
    handled
}

/// A click of `button` at `point`.
fn click(panel: &mut Watchlist, button: Button, point: Point) {
    send(panel, &pointer(PointerAction::Pressed(button), point));
    send(panel, &pointer(PointerAction::Released(button), point));
}

/// The text of every command in `commands` with its colour and right end, inside clips too.
fn texts(commands: &[Command]) -> Vec<(String, Paint)> {
    commands
        .iter()
        .flat_map(|command| match command {
            Command::Text { content, color, .. } => vec![(content.clone(), *color)],
            Command::Clip { commands, .. } => texts(commands),
            Command::FillRects { .. }
            | Command::FillTriangles { .. }
            | Command::Segments { .. }
            | Command::Polyline { .. }
            | Command::StrokeRects { .. }
            | Command::Shadow { .. } => Vec::new(),
        })
        .collect()
}

fn words(viewed: &Viewed) -> Vec<String> {
    texts(&viewed.commands)
        .into_iter()
        .map(|(text, _)| text)
        .collect()
}

/// The rectangles `commands` fill with `token`, inside clips too.
fn fills(commands: &[Command], token: ColorToken) -> Vec<Rect> {
    commands
        .iter()
        .flat_map(|command| match command {
            Command::FillRects { color, rects } if *color == token.into() => rects.clone(),
            Command::Clip { commands, .. } => fills(commands, token),
            Command::FillRects { .. }
            | Command::Text { .. }
            | Command::FillTriangles { .. }
            | Command::Segments { .. }
            | Command::Polyline { .. }
            | Command::StrokeRects { .. }
            | Command::Shadow { .. } => Vec::new(),
        })
        .collect()
}

#[test]
fn the_rows_setting_gives_each_fed_row_the_next_port() {
    let row = |symbol: &str, port| Row {
        symbol: symbol.into(),
        port,
    };
    let rows = read_rows("+BTC/USD\n-AAPL\n+ETH/USD\nskipped\n-+odd");
    assert_eq!(
        rows,
        [
            row("BTC/USD", Some(0)),
            row("AAPL", None),
            row("ETH/USD", Some(1)),
            row("+odd", None),
        ]
    );
    assert_eq!(ports(&rows), 2, "one for each fed row");
    let panel = watchlist(&settings("+BTC/USD\n-AAPL")).unwrap();
    assert_eq!(panel.inputs().len(), 1, "the node's ports");
    let empty = watchlist(&Settings::new()).unwrap();
    assert!(empty.rows.is_empty(), "no rows before the app gives any");
    assert!(
        watchlist(&Settings::new().with(ROWS, 3_i64)).is_err(),
        "rows that aren't text"
    );
}

#[test]
fn each_row_shows_its_price_and_change_and_a_dash_without_one() {
    let mut panel = native(
        "+UP\n-NONE\n+DOWN\n+WAIT",
        &[bars(&[100.0, 101.5]), bars(&[2_000.0, 1_900.0]), bars(&[])],
    );
    let viewed = view(&mut panel, &VIEW);
    assert_eq!(viewed.title, "Watchlist");
    let drawn = texts(&viewed.commands);
    let color = |text: &str| {
        let found = drawn.iter().find(|(content, _)| content == text);
        found.unwrap_or_else(|| panic!("{text} in {drawn:?}")).1
    };
    assert_eq!(color("101.5"), ColorToken::Text.into());
    assert_eq!(color("+1.50%"), ColorToken::UpText.into());
    assert_eq!(color("1,900"), ColorToken::Text.into());
    assert_eq!(color("\u{2212}5.00%"), ColorToken::DownText.into());
    assert_eq!(color("\u{2013}"), ColorToken::TextMuted.into());
    let dashes = drawn.iter().filter(|(text, _)| text == "\u{2013}").count();
    assert_eq!(
        dashes, 2,
        "the row without a source and the one still empty"
    );
    assert!(words(&viewed).contains(&"Add symbol".to_owned()));
}

#[test]
fn a_click_marks_the_row_and_the_mark_stays_through_an_update() {
    let mut panel = native("+A\n+B", &[bars(&[1.0]), bars(&[2.0])]);
    let first = view(&mut panel, &VIEW);
    assert_eq!(
        fills(&first.commands, ColorToken::SelectedRow).len(),
        0,
        "nothing marked yet"
    );
    click(&mut panel, Button::Primary, on_row(1));
    assert_eq!(panel.active.as_deref(), Some("B"));
    update(&mut panel, 1, &[bars(&[1.0]), bars(&[3.0])]);
    let viewed = view(&mut panel, &VIEW);
    let marked = fills(&viewed.commands, ColorToken::SelectedRow);
    assert_eq!(marked.len(), 1, "one row");
    assert!(
        (marked[0].y..marked[0].y + marked[0].height).contains(&on_row(1).y),
        "the clicked one"
    );
    let price = texts(&viewed.commands)
        .into_iter()
        .find(|(text, _)| text == "3");
    assert_eq!(
        price.unwrap().1,
        ColorToken::SelectedRowText.into(),
        "in the marked row's colour"
    );
}

#[test]
fn a_secondary_click_offers_to_remove_the_row_under_it() {
    let mut panel = native("+A\n+B\n-C", &[bars(&[1.0]), bars(&[2.0])]);
    let _first = view(&mut panel, &VIEW);
    click(&mut panel, Button::Secondary, on_row(2));
    assert_eq!(panel.menu_symbol.as_deref(), Some("C"));
    let popover = view(&mut panel, &VIEW).popover.expect("the menu is open");
    let labels: Vec<_> = texts(&popover.commands)
        .into_iter()
        .map(|(text, _)| text)
        .collect();
    assert_eq!(labels, ["Remove"]);
    assert_eq!(panel.active, None, "a secondary click opens no symbol");
    let below = Point::new(20.0, VIEW.height - 5.0);
    click(&mut panel, Button::Secondary, below);
    assert_eq!(panel.menu_symbol, None, "no row there");
    assert!(view(&mut panel, &VIEW).popover.is_none(), "so no menu");
}

#[test]
fn a_secondary_click_on_the_open_menu_keeps_the_row_it_is_for() {
    let mut panel = native("+A\n+B\n-C\n-D", &[bars(&[1.0]), bars(&[2.0])]);
    let _first = view(&mut panel, &VIEW);
    let press = |panel: &mut Watchlist, point| {
        // Without a View between the events, as a quick user gives the host no time for one.
        let event = pointer(PointerAction::Pressed(Button::Secondary), point);
        panel.input(&event, &Lengths::base(), &HalfEm).unwrap()
    };
    press(&mut panel, on_row(1));
    let menu = panel.menu.expect("the menu is open");
    let item = Point::new(menu.x + menu.width / 2.0, menu.y + menu.height - 1.0);
    assert_eq!(
        panel.symbol_at(item).as_deref(),
        Some("C"),
        "over the next row"
    );
    assert!(press(&mut panel, item).used);
    assert_eq!(panel.menu_symbol.as_deref(), Some("B"));
    assert_eq!(panel.menu, Some(menu), "and it stays where it was");

    let elsewhere = Point::new(200.0, on_row(3).y);
    press(&mut panel, elsewhere);
    assert_eq!((panel.menu, panel.menu_symbol.as_deref()), (None, None));
    press(&mut panel, elsewhere);
    assert_eq!(
        panel.menu_symbol.as_deref(),
        Some("D"),
        "then another row's"
    );
    assert!(panel.menu.is_some());
    send(&mut panel, &key(NamedKey::Escape, KeyState::Pressed));
    assert_eq!((panel.menu, panel.menu_symbol.as_deref()), (None, None));
}

#[test]
fn the_arrows_move_the_mark_and_enter_opens_it() {
    let mut panel = native("+A\n+B\n-C", &[bars(&[1.0]), bars(&[2.0])]);
    let _first = view(&mut panel, &VIEW);
    let down = key(NamedKey::ArrowDown, KeyState::Repeated);
    let enter = key(NamedKey::Enter, KeyState::Pressed);
    assert!(!send(&mut panel, &enter).used, "the list isn't focused");
    click(&mut panel, Button::Primary, on_row(0));
    send(&mut panel, &down);
    send(&mut panel, &down);
    assert_eq!(panel.marked(), Some(2));
    assert_eq!(
        panel.active.as_deref(),
        Some("A"),
        "nothing opened on the way"
    );
    let viewed = view(&mut panel, &VIEW);
    let marked = fills(&viewed.commands, ColorToken::SelectedRow);
    assert!((marked[0].y..marked[0].y + marked[0].height).contains(&on_row(2).y));
    assert!(send(&mut panel, &enter).used);
    assert_eq!(panel.active.as_deref(), Some("C"));
    assert_eq!(panel.mark, None);

    send(&mut panel, &key(NamedKey::ArrowUp, KeyState::Pressed));
    assert_eq!(panel.marked(), Some(1));
    click(&mut panel, Button::Primary, on_row(0));
    assert_eq!(panel.marked(), Some(0), "a click takes the mark along");
}

#[test]
fn an_old_price_is_muted_and_the_changes_say_how_far_back_they_look() {
    let mut panel = native("+A\n+B", &[bars(&[1.0, 2.0]), bars(&[4.0, 3.0])]);
    let mut drawn = |now, width| {
        let feeds = [bars(&[1.0, 2.0]), bars(&[4.0, 3.0])];
        update(&mut panel, now, &feeds);
        texts(&view(&mut panel, &View { width, ..VIEW }).commands)
    };
    let has = |drawn: &[(String, Paint)], text: &str, color: ColorToken| {
        drawn.contains(&(text.to_owned(), color.into()))
    };
    let live = drawn(3 * DAY, 320.0);
    assert!(has(&live, "2", ColorToken::Text), "{live:?}");
    assert!(has(&live, "24h", ColorToken::TextMuted), "{live:?}");
    let old = drawn(4 * DAY, 320.0);
    assert!(has(&old, "2", ColorToken::TextMuted), "{old:?}");
    assert!(has(&old, "+100.00%", ColorToken::TextMuted), "{old:?}");
    let narrow = drawn(3 * DAY, 80.0);
    assert!(
        !narrow.iter().any(|(text, _)| text == "24h"),
        "no change column to explain: {narrow:?}"
    );
}

#[test]
fn the_focus_ring_shows_for_the_keyboard_and_not_after_a_click() {
    let rings = |viewed: &Viewed| {
        viewed
            .commands
            .iter()
            .filter(|command| {
                matches!(command, Command::StrokeRects { stroke, .. }
                    if stroke.color == ColorToken::Focus.into())
            })
            .count()
    };
    let mut panel = native("+A\n+B", &[bars(&[1.0]), bars(&[2.0])]);
    let _first = view(&mut panel, &VIEW);
    click(&mut panel, Button::Primary, on_row(0));
    assert_eq!(rings(&view(&mut panel, &VIEW)), 0, "after a click");
    send(&mut panel, &key(NamedKey::ArrowDown, KeyState::Pressed));
    assert_eq!(panel.marked(), Some(1), "the arrow moved on");
    assert_eq!(rings(&view(&mut panel, &VIEW)), 1, "after a key");
}

#[test]
fn a_narrow_panel_drops_the_change_and_then_cuts_the_symbol() {
    let mut panel = native("+LONGSYMBOL", &[bars(&[100.0, 101.0])]);
    let mut at = |width| {
        let viewed = view(&mut panel, &View { width, ..VIEW });
        words(&viewed)
    };
    assert!(at(320.0).contains(&"+1.00%".to_owned()), "room for all");
    let narrower = at(130.0);
    assert!(narrower.contains(&"LONGSYMBOL".to_owned()), "{narrower:?}");
    assert!(narrower.contains(&"101".to_owned()), "{narrower:?}");
    assert!(!narrower.contains(&"+1.00%".to_owned()), "{narrower:?}");
    let narrowest = at(80.0);
    assert!(narrowest.contains(&"101".to_owned()), "{narrowest:?}");
    assert!(
        narrowest
            .iter()
            .any(|text| text.starts_with("LON") && text.ends_with('\u{2026}')),
        "{narrowest:?}"
    );
}

#[test]
fn as_many_rows_show_as_fit_above_the_button() {
    let lengths = Lengths::base();
    let row = row_height();
    let used = row
        + lengths.length(LengthToken::SmallSpace)
        + 2.0 * lengths.length(LengthToken::FocusWidth);
    for (height, rows) in [
        (0.0, 1),
        (used + row, 1),
        (used + 2.0 * row - 1.0, 1),
        (used + 2.0 * row, 2),
        (used + 5.0 * row, 5),
    ] {
        assert_eq!(rows_that_fit(height, &lengths), rows, "{height} pixels");
    }
}

/// Counts the measures, each of which is a call to the host in the plugin.
#[derive(Default)]
struct Counting {
    measures: Cell<usize>,
    generation: Cell<u64>,
}

impl Measure for Counting {
    fn measure(&self, run: &Run<'_>) -> Metrics {
        self.measures.set(self.measures.get() + 1);
        HalfEm.measure(run)
    }

    fn generation(&self) -> u64 {
        self.generation.get()
    }
}

#[test]
fn a_view_measures_only_the_texts_that_changed() {
    let mut panel = native("+A\n+B", &[bars(&[1.0, 2.0]), bars(&[3.0, 4.5])]);
    let counting = Counting::default();
    let measures = |panel: &mut Watchlist| {
        counting.measures.set(0);
        panel.view(&VIEW, &Lengths::base(), &counting).unwrap();
        counting.measures.get()
    };
    assert!(measures(&mut panel) > 4, "the first View measures them all");
    assert_eq!(measures(&mut panel), 0, "the same texts again");
    update(&mut panel, 1, &[bars(&[1.0, 2.5]), bars(&[3.0, 4.5])]);
    assert_eq!(measures(&mut panel), 2, "a new price and its change");
    update(&mut panel, 2, &[bars(&[1.0, 2.0]), bars(&[3.0, 4.5])]);
    assert_eq!(measures(&mut panel), 2, "the old ones were forgotten");
    counting.generation.set(1);
    assert!(measures(&mut panel) > 4, "other fonts measure otherwise");
}

#[test]
fn a_list_longer_than_the_panel_keeps_the_rows_a_click_hits() {
    let symbols: Vec<String> = (0..40).map(|index| format!("-S{index:02}")).collect();
    let mut panel = native(&symbols.join("\n"), &[]);
    let first = view(&mut panel, &VIEW);
    let shown = words(&first);
    assert!(shown.contains(&"S00".to_owned()) && !shown.contains(&"S39".to_owned()));
    assert!(shown.contains(&"Add symbol".to_owned()), "the button stays");
    click(&mut panel, Button::Primary, on_row(3));
    assert_eq!(panel.active.as_deref(), Some("S03"));
}

/// The wasm build on `rows`, viewed once so its input knows where its rows are.
fn plugin(host: &TestHost, rows: &str) -> TestPanel {
    let wasm = achart_host_wasmtime::build_plugin!().unwrap();
    let encoded = settings(rows).encode().unwrap();
    let mut panel = plugin_panel_in(host, &wasm, &encoded, FUEL, Rc::new(HalfEm)).unwrap();
    panel.panel.view(VIEW).unwrap();
    panel
}

fn click_plugin(panel: &mut TestPanel, button: Button, point: Point) {
    for action in [
        PointerAction::Pressed(button),
        PointerAction::Released(button),
    ] {
        panel.panel.input(pointer(action, point)).unwrap();
        panel.panel.view(VIEW).unwrap();
    }
}

#[test]
fn the_wasm_panel_tells_the_app_what_the_user_did() {
    let host = TestHost::default();
    let symbols = host.bus.listen(SymbolChange::TOPIC);
    let edits = host.bus.listen(EDIT_TOPIC);
    let mut panel = plugin(&host, "-BTC/USD\n-ETH/USD");
    click_plugin(&mut panel, Button::Primary, on_row(1));
    click_plugin(&mut panel, Button::Primary, on_button(2));
    panel
        .panel
        .input(pointer(PointerAction::Pressed(Button::Primary), on_row(0)))
        .unwrap();
    for name in [NamedKey::ArrowDown, NamedKey::Enter, NamedKey::Delete] {
        panel.panel.input(key(name, KeyState::Pressed)).unwrap();
    }
    let _unreached = host.bus.deliver();
    let clicked: Vec<SymbolChange> = symbols
        .take()
        .iter()
        .map(|delivered| SymbolChange::decode(&delivered.message).unwrap())
        .collect();
    let change = |symbol: &str| SymbolChange {
        source: ID.into(),
        group: None,
        symbol: symbol.into(),
    };
    assert_eq!(
        clicked,
        [change("ETH/USD"), change("BTC/USD"), change("ETH/USD")],
        "two clicks, then Enter on the row the arrow marked"
    );
    let asked: Vec<Vec<u8>> = edits.take().into_iter().map(|edit| edit.message).collect();
    assert_eq!(asked, [b"add".to_vec(), b"remove ETH/USD".to_vec()]);
}

#[test]
fn the_wasm_panel_marks_the_symbol_the_app_names() {
    let host = TestHost::default();
    let mut panel = plugin(&host, "-BTC/USD\n-ETH/USD");
    let mut marked = |symbol: &str| {
        host.bus
            .publish(ACTIVE_TOPIC, symbol.as_bytes().to_vec())
            .unwrap();
        let _unreached = host.bus.deliver();
        update(&mut panel.node, 1, &[]);
        let viewed = panel.panel.view(VIEW).unwrap();
        fills(&viewed.commands, ColorToken::SelectedRow)
    };
    let first = marked("ETH/USD");
    assert_eq!(first.len(), 1);
    assert!(first[0].y > row_height() / 2.0, "the second row");
    assert!(marked("AAPL").is_empty(), "a symbol that isn't listed");
}
