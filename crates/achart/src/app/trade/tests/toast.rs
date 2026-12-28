//! Where a toast stands beside the panels for trading.

use achart_desktop::{Host, LogicalSize, MultiWindowApp as _, WindowKey};
use achart_draw::input::{Button, Input, Modifiers, PointerAction, PointerEvent};
use achart_draw::{Command, Point, Rect};

use super::{MODE, TICKET, run, started};
use crate::app::AChart;
use crate::test_support::{empty_folder, find_text_origin};

const POSITIONS: &str = "toggle-positions";
/// A small window, in which no panel for trading has room, and larger ones.
const SIZES: [LogicalSize<u32>; 5] = [
    LogicalSize::new(700, 420),
    LogicalSize::new(840, 800),
    LogicalSize::new(1000, 700),
    LogicalSize::new(1200, 800),
    LogicalSize::new(2560, 1440),
];

/// The area of the charts, and those of the panels.
fn areas(drawn: &[Command], size: LogicalSize<u32>) -> (Rect, Vec<Rect>) {
    let mut charts = None;
    let mut panels = Vec::new();
    for command in drawn {
        let Command::Clip { offset, rect, .. } = command else {
            continue;
        };
        if (offset.x, offset.y) != (0.0, 0.0) {
            panels.push(Rect {
                x: offset.x,
                y: offset.y,
                ..*rect
            });
        } else if f64::from(rect.height) < f64::from(size.height) {
            charts = charts.or(Some(*rect));
        }
    }
    (charts.expect("the charts"), panels)
}

/// The toast, which is drawn last.
fn toast(drawn: &[Command]) -> Rect {
    let mut shadows = drawn.iter().rev().filter_map(|command| match command {
        Command::Shadow { rect, .. } => Some(*rect),
        Command::Clip { .. }
        | Command::FillRects { .. }
        | Command::FillTriangles { .. }
        | Command::Segments { .. }
        | Command::Polyline { .. }
        | Command::StrokeRects { .. }
        | Command::Text { .. } => None,
    });
    shadows.next().expect("a toast")
}

fn overlap(a: Rect, b: Rect) -> bool {
    a.x < b.x + b.width && b.x < a.x + a.width && a.y < b.y + b.height && b.y < a.y + a.height
}

/// Draws `window` with a toast, checks where that stands, and returns how many panels show.
fn check(app: &mut AChart, host: &mut Host, window: WindowKey, size: LogicalSize<u32>) -> usize {
    let revision = app.content_revision(host);
    app.toasts.edited(window, "Edited", revision);
    let drawn = app.draw(host, window, size).unwrap();
    let (charts, panels) = areas(&drawn, size);
    let toast = toast(&drawn);
    // The chart's dates are 24 high, and the toast keeps 16 to them.
    let foot = charts.y + charts.height - 24.0 - 16.0;
    let middle = charts.x + charts.width / 2.0;
    assert!((toast.y + toast.height - foot).abs() <= 0.5, "{size:?}");
    assert!(
        (toast.x + toast.width / 2.0 - middle).abs() <= 0.5,
        "{size:?}"
    );
    for panel in &panels {
        assert!(!overlap(toast, *panel), "{size:?}: {toast:?} on {panel:?}");
    }
    panels.len()
}

#[test]
fn a_toast_stands_on_the_chart_and_never_on_a_panel() {
    let (mut app, mut host, window) = started(&empty_folder("trade-toast"));
    let mut shown = Vec::new();
    for size in SIZES {
        app.draw(&mut host, window, size).unwrap();
        for command in [MODE, TICKET, POSITIONS, TICKET, POSITIONS, MODE] {
            run(&mut app, &mut host, window, command);
            shown.push(check(&mut app, &mut host, window, size));
        }
    }
    assert_eq!(shown[18..24], [3, 2, 1, 2, 3, 1], "panels at 1200 by 800");
}

#[test]
fn a_press_on_the_toasts_button_works_where_it_stands_in_trade() {
    let (mut app, mut host, window) = started(&empty_folder("trade-toast-press"));
    let size = LogicalSize::new(1200, 800);
    app.draw(&mut host, window, size).unwrap();
    run(&mut app, &mut host, window, MODE);
    assert_eq!(check(&mut app, &mut host, window, size), 3);
    let drawn = app.draw(&mut host, window, size).unwrap();
    let undo = find_text_origin(&drawn, "Undo").expect("the toast's button");
    let press = Input::Pointer(PointerEvent {
        action: PointerAction::Pressed(Button::Primary),
        point: Point::new(undo.x + 1.0, undo.y - 2.0),
        modifiers: Modifiers::NONE,
    });
    app.input(&mut host, window, &press, size).unwrap();
    let drawn = app.draw(&mut host, window, size).unwrap();
    assert!(find_text_origin(&drawn, "Redo").is_some());
}

/// The charts that one shown alone hides keep the area they had, under the positions here.
#[test]
fn a_toast_goes_by_the_chart_that_is_shown_alone() {
    let (mut app, mut host, window) = started(&empty_folder("trade-toast-alone"));
    let size = LogicalSize::new(1200, 800);
    app.draw(&mut host, window, size).unwrap();
    run(&mut app, &mut host, window, "split-below");
    check(&mut app, &mut host, window, size);
    let drawn = app.draw(&mut host, window, size).unwrap();
    let tab = find_text_origin(&drawn, "All").expect("the tab of all charts");
    // The first chart's tab is just right of it.
    let press = |x: f32| {
        Input::Pointer(PointerEvent {
            action: PointerAction::Pressed(Button::Primary),
            point: Point::new(tab.x + x, tab.y - 2.0),
            modifiers: Modifiers::NONE,
        })
    };
    app.input(&mut host, window, &press(50.0), size).unwrap();
    check(&mut app, &mut host, window, size);
    run(&mut app, &mut host, window, MODE);
    assert_eq!(check(&mut app, &mut host, window, size), 3);
    run(&mut app, &mut host, window, "show-all-charts");
    assert_eq!(check(&mut app, &mut host, window, size), 3);
}
