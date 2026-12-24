//! Tests of which chart the bar and the status bar speak of, and of the tabs that show it.

use achart_sdk::Shell as _;
use achart_sdk::core::{ChartId, WindowId};
use achart_sdk::draw::input::{Button, PointerAction};
use achart_sdk::draw::text::{Measure, Metrics, Run};
use achart_sdk::draw::theme::{ColorToken, LengthToken, Lengths, WeightToken};
use achart_sdk::draw::{Command, Paint, Point, Weight};
use achart_sdk::shell::{ChartSource, Installed, Item, KeyboardTarget, ShellInput, WindowView};

use super::details::text_origins;
use super::top_bar::{bar_paints, colors};
use super::{
    FixedMeasure, Recorded, Recorder, click, pointer_event, run_cmd, sample_chart, sample_view,
    send, two_chart_view,
};
use crate::Workstation;
use crate::chrome::{Message, Tab};
use crate::layout::ui_run;
use crate::state::LayoutState;

const WINDOW: WindowId = WindowId(0);
const FIRST: KeyboardTarget = KeyboardTarget::Chart(ChartId(1));
const SECOND: KeyboardTarget = KeyboardTarget::Chart(ChartId(2));

/// `two_chart_view` with the keyboard at `keyboard`.
fn two(keyboard: KeyboardTarget) -> WindowView {
    WindowView {
        keyboard,
        ..two_chart_view()
    }
}

fn show(shell: &mut Workstation<Recorder>, view: &WindowView) {
    shell.view(view, &Lengths::base(), &FixedMeasure).unwrap();
}

/// The chart a press on a timeframe in window `window` changes.
fn changed(shell: &mut Workstation<Recorder>, window: u64) -> ChartId {
    shell.apply_message(WindowId(window), Message::SetTimeframe("4h".into()));
    let Some(Recorded::SetTimeframe(chart, _)) = shell.actions.calls.last() else {
        panic!("a timeframe set: {:?}", shell.actions.calls);
    };
    *chart
}

#[test]
fn the_bar_acts_on_the_chart_pressed_last() {
    let mut shell: Workstation<Recorder> = Workstation::default();
    show(&mut shell, &two(KeyboardTarget::Shell));
    assert_eq!(changed(&mut shell, 0), ChartId(1), "none pressed yet");
    // A menu, a panel and the shell's own search field take the keyboard, not the bar's chart.
    for keyboard in [
        SECOND,
        KeyboardTarget::Shell,
        KeyboardTarget::Panel(11),
        KeyboardTarget::Shell,
    ] {
        show(&mut shell, &two(keyboard));
        assert_eq!(changed(&mut shell, 0), ChartId(2), "with {keyboard:?}");
    }
    show(&mut shell, &two(FIRST));
    assert_eq!(changed(&mut shell, 0), ChartId(1));
}

#[test]
fn everything_in_the_bar_and_the_status_bar_is_the_active_charts() {
    let mut view = two(SECOND);
    view.charts[0].source = Some(ChartSource {
        name: "Sample".into(),
        connection: None,
    });
    view.charts[1].source = Some(ChartSource {
        name: "Kraken".into(),
        connection: None,
    });
    let mut shell: Workstation<Recorder> = Workstation::default();
    show(&mut shell, &view);
    let chart = shell.state.active_chart(&view).unwrap();
    assert_eq!(chart.symbol, "ETHUSDT");
    let foot = shell.windows[&WINDOW].geometry.status.unwrap();
    let viewed = shell.view(&view, &Lengths::base(), &FixedMeasure).unwrap();
    let Some(Item::Drawing { commands, .. }) = viewed.items.first() else {
        panic!("the strips");
    };
    let drawn = text_origins(commands);
    let in_foot = drawn.iter().filter(|(_, at)| at.y > foot.y);
    let in_foot: Vec<&str> = in_foot.map(|(text, _)| *text).collect();
    assert!(in_foot.contains(&"Kraken"), "the status bar: {in_foot:?}");
    assert!(!in_foot.contains(&"Sample"), "{in_foot:?}");
    let found = bar_paints(view, Installed::default());
    assert_eq!(colors(&found, "ETHUSDT").len(), 2, "the symbol and its tab");
    assert_eq!(colors(&found, "BTCUSDT").len(), 1, "its tab alone");
    assert_eq!(colors(&found, "Kraken").len(), 1);
    assert_eq!(colors(&found, "Sample").len(), 0);
}

#[test]
fn each_window_has_an_active_chart_of_its_own() {
    let mut shell: Workstation<Recorder> = Workstation::default();
    show(&mut shell, &two(SECOND));
    let charts = vec![
        sample_chart(3, "SOLUSDT", "1h", None),
        sample_chart(4, "XRPUSDT", "1h", None),
    ];
    let other = sample_view(1, charts, Vec::new(), KeyboardTarget::Chart(ChartId(3)));
    show(&mut shell, &other);
    assert_eq!(changed(&mut shell, 0), ChartId(2));
    assert_eq!(changed(&mut shell, 1), ChartId(3));
}

#[test]
fn a_closed_chart_leaves_the_first_one_active() {
    let mut shell: Workstation<Recorder> = Workstation::default();
    show(&mut shell, &two(SECOND));
    shell.apply_message(WINDOW, Message::CloseChart);
    // The menu that closed the chart gives the keyboard back before the next View.
    shell.release_keyboard(WINDOW);
    assert_eq!(
        shell.actions.calls,
        [
            Recorded::RemoveChart(ChartId(2)),
            Recorded::KeyboardTarget(WINDOW, FIRST),
        ]
    );

    let mut one = two(KeyboardTarget::Shell);
    one.charts.truncate(1);
    show(&mut shell, &one);
    assert_eq!(changed(&mut shell, 0), ChartId(1));
    // An undo brings the chart back, and the host's keyboard stays with the first.
    show(&mut shell, &two(KeyboardTarget::Shell));
    assert_eq!(changed(&mut shell, 0), ChartId(1));
}

#[test]
fn a_chart_moved_away_or_its_window_closed_isnt_remembered() {
    let mut shell: Workstation<Recorder> = Workstation::default();
    show(&mut shell, &two(SECOND));
    shell.apply_message(WINDOW, Message::MoveChartTo(WindowId(1)));
    assert_eq!(
        changed(&mut shell, 0),
        ChartId(1),
        "the chart is in window 1"
    );

    let charts = vec![sample_chart(3, "SOLUSDT", "1h", None)];
    let other = sample_view(1, charts, Vec::new(), KeyboardTarget::Chart(ChartId(3)));
    show(&mut shell, &other);
    assert_eq!(shell.state.last_chart.len(), 2);
    shell.actions.fail_move_chart = true;
    shell.apply_message(WINDOW, Message::MoveChartTo(WindowId(1)));
    assert_eq!(shell.state.last_chart.len(), 1, "window 1 has closed");
    assert_eq!(changed(&mut shell, 0), ChartId(1), "and the chart stayed");
}

#[test]
fn a_charts_tab_gives_it_the_keyboard() {
    let mut shell: Workstation<Recorder> = Workstation::default();
    show(&mut shell, &two(FIRST));
    shell.apply_message(WINDOW, Message::SelectTab(Tab::Chart(1)));
    assert_eq!(
        shell.actions.calls,
        [Recorded::KeyboardTarget(WINDOW, SECOND)],
        "so that Indicators and the palette act on it too"
    );
    show(&mut shell, &two(SECOND));
    shell.apply_message(WINDOW, Message::SelectTab(Tab::All));
    assert_eq!(changed(&mut shell, 0), ChartId(2), "it was looked at last");
}

#[test]
fn a_reopened_window_starts_at_its_first_chart_or_its_chosen_tab() {
    let mut shell: Workstation<Recorder> = Workstation::default();
    show(&mut shell, &two(SECOND));
    let reopened = |shell: &Workstation<Recorder>| {
        let state = LayoutState::decode(&shell.save().unwrap()).unwrap();
        Workstation::with_actions(state, Recorder::default())
    };
    // The host gives the keyboard of a window it opens to the first chart.
    let mut all = reopened(&shell);
    show(&mut all, &two(FIRST));
    let point = Point::new(600.0, 400.0);
    let press = || pointer_event(PointerAction::Pressed(Button::Primary), point);
    send(&mut all, press(), &Lengths::base());
    assert_eq!(all.actions.calls, []);
    assert_eq!(changed(&mut all, 0), ChartId(1));

    shell.apply_message(WINDOW, Message::SelectTab(Tab::Chart(1)));
    let mut tab = reopened(&shell);
    show(&mut tab, &two(FIRST));
    send(
        &mut tab,
        pointer_event(PointerAction::Moved, point),
        &Lengths::base(),
    );
    assert_eq!(tab.actions.calls, [], "the host refuses calls then");
    send(&mut tab, press(), &Lengths::base());
    assert_eq!(
        tab.actions.calls,
        [Recorded::KeyboardTarget(WINDOW, SECOND)]
    );
}

#[test]
fn the_app_has_a_reopened_window_give_its_lone_chart_the_keyboard() {
    let claimed = |tab: Tab, keyboard: KeyboardTarget| {
        let mut shell: Workstation<Recorder> = Workstation::default();
        show(&mut shell, &two(FIRST));
        shell.apply_message(WINDOW, Message::SelectTab(tab));
        let state = LayoutState::decode(&shell.save().unwrap()).unwrap();
        let mut reopened = Workstation::with_actions(state, Recorder::default());
        show(&mut reopened, &two(keyboard));
        for _ in 0..2 {
            run_cmd(&mut reopened, "claim-keyboard").unwrap();
        }
        reopened.actions.calls
    };
    let second = Recorded::KeyboardTarget(WINDOW, SECOND);
    assert_eq!(claimed(Tab::Chart(1), FIRST), [second], "once");
    assert_eq!(claimed(Tab::Chart(1), SECOND), [], "it has it");
    assert_eq!(claimed(Tab::Chart(0), FIRST), [], "so has this one");
    assert_eq!(claimed(Tab::All, FIRST), []);
    for typing in [KeyboardTarget::Shell, KeyboardTarget::Panel(11)] {
        assert_eq!(claimed(Tab::Chart(1), typing), [], "it stays in {typing:?}");
    }
}

#[test]
fn a_charts_menu_makes_it_the_active_one() {
    let mut shell: Workstation<Recorder> = Workstation::default();
    show(&mut shell, &two(FIRST));
    let mut open = |view: &WindowView, chart: u64| {
        show(&mut shell, view);
        let press = ShellInput {
            window: WINDOW,
            event: pointer_event(
                PointerAction::Pressed(Button::Secondary),
                Point::new(600.0, 400.0),
            ),
            chart: Some(ChartId(chart)),
        };
        shell.actions.calls.clear();
        shell
            .input(&press, &Lengths::base(), &FixedMeasure)
            .unwrap();
        let calls = std::mem::take(&mut shell.actions.calls);
        show(&mut shell, &two(KeyboardTarget::Shell));
        (calls, changed(&mut shell, 0))
    };
    let to = |target| Recorded::KeyboardTarget(WINDOW, target);
    assert_eq!(
        open(&two(FIRST), 2),
        (vec![to(SECOND), to(KeyboardTarget::Shell)], ChartId(2))
    );
    assert_eq!(
        open(&two(KeyboardTarget::Shell), 1),
        (vec![to(KeyboardTarget::Shell)], ChartId(1)),
        "with another menu open: giving the keyboard away would close the new one"
    );
}

#[test]
fn the_active_charts_tab_is_bright_while_all_is_chosen() {
    let mut view = two(KeyboardTarget::Chart(ChartId(3)));
    view.panels.clear();
    for (id, symbol) in [(3, "SOLUSDT"), (4, "XRPUSDT")] {
        view.charts.push(sample_chart(id, symbol, "1h", None));
    }
    let found = bar_paints(view.clone(), Installed::default());
    let muted = Paint::Token(ColorToken::TextMuted);
    let bright = Paint::Token(ColorToken::Text);
    for symbol in ["BTCUSDT", "ETHUSDT", "XRPUSDT"] {
        assert_eq!(colors(&found, symbol), [muted], "{symbol}");
    }
    assert_eq!(
        colors(&found, "SOLUSDT"),
        [bright, bright],
        "the symbol and the tab"
    );

    // Each of the others in turn, whatever stands before it.
    for (id, symbol) in [(1, "BTCUSDT"), (2, "ETHUSDT"), (4, "XRPUSDT")] {
        view.keyboard = KeyboardTarget::Chart(ChartId(id));
        let found = bar_paints(view.clone(), Installed::default());
        assert_eq!(colors(&found, symbol), [bright, bright], "{symbol}");
        assert_eq!(colors(&found, "SOLUSDT"), [muted]);
    }
}

/// Measures as [`FixedMeasure`], but the heavier weights a tenth wider.
struct Weighted;

impl Measure for Weighted {
    fn measure(&self, run: &Run<'_>) -> Metrics {
        let mut metrics = FixedMeasure.measure(run);
        if run.weight != Weight::Token(WeightToken::Text) {
            metrics.advance *= 1.1;
        }
        metrics
    }
}

/// What the bar of `view` says at `width`, each text with its place and weight.
fn bar_texts(view: &WindowView, width: f32) -> Vec<(String, Point, Weight)> {
    fn walk(commands: &[Command], by: Point, out: &mut Vec<(String, Point, Weight)>) {
        for command in commands {
            match command {
                Command::Text {
                    content,
                    origin,
                    weight,
                    ..
                } => out.push((
                    content.clone(),
                    Point::new(origin.x + by.x, origin.y + by.y),
                    *weight,
                )),
                Command::Clip {
                    offset, commands, ..
                } => {
                    walk(commands, Point::new(offset.x + by.x, offset.y + by.y), out);
                }
                Command::FillRects { .. }
                | Command::Shadow { .. }
                | Command::FillTriangles { .. }
                | Command::Segments { .. }
                | Command::Polyline { .. }
                | Command::StrokeRects { .. } => {}
            }
        }
    }
    let mut view = view.clone();
    view.width = width;
    view.content.width = width;
    view.panels.clear();
    let mut shell: Workstation<Recorder> = Workstation::default();
    let viewed = shell.view(&view, &Lengths::base(), &Weighted).unwrap();
    let Some(Item::Drawing { commands, .. }) = viewed.items.first() else {
        panic!("the strips");
    };
    let mut texts = Vec::new();
    walk(commands, Point::new(0.0, 0.0), &mut texts);
    let below = shell.windows[&WINDOW].geometry.top_bar.rect.height;
    texts.retain(|(_, at, _)| at.y < below);
    texts
}

/// `two` with names of very different lengths.
fn unlike(keyboard: KeyboardTarget) -> WindowView {
    let mut view = two(keyboard);
    view.charts[0].symbol = "BTC/USD".into();
    view.charts[1].symbol = "LONGNAME/USD".into();
    for (chart, name) in view.charts.iter_mut().zip(["Sample", "A longer source"]) {
        chart.source = Some(ChartSource {
            name: name.into(),
            connection: None,
        });
        chart.timeframe = "1h".into();
    }
    view
}

#[test]
fn the_active_tab_is_strong_in_the_middle_of_its_place() {
    let strong = Weight::Token(WeightToken::Strong);
    let tab = |keyboard, name: &str| {
        let texts = bar_texts(&unlike(keyboard), 1_400.0);
        // The bar's name comes first, then the tab.
        texts.into_iter().rfind(|(text, ..)| text == name).unwrap()
    };
    for (name, active, other) in [("BTC/USD", FIRST, SECOND), ("LONGNAME/USD", SECOND, FIRST)] {
        let (_, on, weight) = tab(active, name);
        assert_eq!(weight, strong, "{name}");
        let (_, off, weight) = tab(other, name);
        assert_eq!(weight, Weight::Token(WeightToken::Text), "{name}");
        let size = Lengths::base().length(LengthToken::TextMd);
        let middle = |at: Point, weight| {
            let run = ui_run(name, size, weight);
            at.x + Weighted.measure(&run).advance / 2.0
        };
        let (on, off) = (middle(on, strong), middle(off, weight));
        assert!((on - off).abs() <= 0.5, "{name}: {on} and {off}");
    }
}

#[test]
fn nothing_in_the_bar_moves_when_another_chart_is_pressed() {
    let after_name = |keyboard, width| -> Vec<(String, f32)> {
        let texts = bar_texts(&unlike(keyboard), width);
        let from = texts.iter().position(|(text, ..)| text == "All").unwrap();
        let plain = texts[from..]
            .iter()
            .filter(|(text, ..)| !text.contains("/USD"));
        plain.map(|(text, at, _)| (text.clone(), at.x)).collect()
    };
    let wide = after_name(FIRST, 1_400.0);
    assert!(wide.len() > 5, "{wide:?}");
    assert_eq!(wide, after_name(SECOND, 1_400.0));

    // A window with room for the short name alone gives it that room, as with one chart.
    let has_source = |keyboard, width: u16| {
        let texts = bar_texts(&unlike(keyboard), f32::from(width));
        texts
            .iter()
            .any(|(text, ..)| text == "Sample" || text == "A longer source")
    };
    let needs = |keyboard| {
        (400..1_400)
            .find(|&width| has_source(keyboard, width))
            .unwrap()
    };
    let (short, long) = (needs(FIRST), needs(SECOND));
    assert!(short + 50 < long, "{short} and {long}");
    // The room stays down to the width that the long name needs, and not a pixel further.
    let at = |keyboard, width: u16| after_name(keyboard, f32::from(width));
    assert_eq!(at(FIRST, long), at(SECOND, long));
    let (_, kept) = &at(FIRST, long)[0];
    let (_, gone) = &at(FIRST, long - 1)[0];
    assert!(gone + 50.0 < *kept, "{gone} and {kept}");
}

#[test]
fn a_control_takes_its_click_behind_the_room_of_a_longer_name() {
    let view = unlike(FIRST);
    let mut shell: Workstation<Recorder> = Workstation::default();
    let lengths = Lengths::base();
    let viewed = shell.view(&view, &lengths, &FixedMeasure).unwrap();
    let Some(Item::Drawing { commands, .. }) = viewed.items.first() else {
        panic!("the strips");
    };
    let drawn = text_origins(commands);
    for (label, timeframe) in [("15m", "15m"), ("1D", "1d")] {
        let (_, at) = drawn.iter().find(|(text, _)| *text == label).unwrap();
        click(&mut shell, Point::new(at.x + 1.0, at.y - 2.0), &lengths);
        let set = Recorded::SetTimeframe(ChartId(1), timeframe.into());
        assert_eq!(shell.actions.calls.last(), Some(&set), "{label}");
    }
}
