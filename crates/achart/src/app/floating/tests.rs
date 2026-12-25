use achart_desktop::{LogicalSize, MultiWindowApp as _};
use achart_draw::Rect;
use achart_view::{Area, Span};

use super::{around, is_as_large, rect};
use crate::app::tests::app_with_shell;
use crate::test_support::empty_folder;

fn area(x: (f64, f64), y: (f64, f64)) -> Area {
    Area {
        x: Span::new(x.0, x.1),
        y: Span::new(y.0, y.1),
    }
}

#[test]
fn areas_join_to_the_smallest_around_them() {
    let left = area((51.25, 300.5), (40.0, 443.75));
    let right = area((300.5, 652.75), (91.5, 401.0));
    let both = area((51.25, 652.75), (40.0, 443.75));
    assert_eq!(around(left, right), both);
    assert_eq!(around(right, left), both);
    let drawn = Rect {
        x: 51.25,
        y: 40.0,
        width: 601.5,
        height: 403.75,
    };
    assert_eq!(rect(both), drawn);
}

#[test]
fn areas_are_as_large_within_half_a_pixel() {
    let one = area((51.25, 300.5), (40.0, 443.75));
    let is_as = |x: (f64, f64), y: (f64, f64)| is_as_large(one, area(x, y));
    assert!(is_as((1.0, 250.5), (0.0, 403.5)), "wherever it is");
    assert!(!is_as((1.0, 250.75), (0.0, 403.75)), "half a pixel wider");
    assert!(!is_as((1.0, 250.25), (0.0, 403.25)), "half a pixel lower");
}

#[test]
fn a_toast_has_the_whole_window_without_a_chart_and_over_the_manager() {
    let (mut app, mut host) = app_with_shell(&empty_folder("toast-window"));
    let window = app.windows.keys()[0];
    let size = LogicalSize::new(800, 600);
    let status = app.status_bar_height(&host, window);
    let whole = |area: Rect| {
        (area.x, area.y, area.width) == (0.0, 0.0, 800.0)
            && (area.height - (600.0 - status)).abs() < 0.001
    };
    assert!(whole(app.toast_area(&host, window, size)), "none drawn yet");
    app.draw(&mut host, window, size).unwrap();
    let charts = app.toast_area(&host, window, size);
    assert!(charts.y > 0.0, "under the top bar");
    assert!((charts.y + charts.height - (600.0 - status - 24.0)).abs() < 0.001);

    let revision = app.content_revision(&host);
    app.toasts.copy_failed(window, revision);
    assert!(whole(app.toast_area(&host, window, size)));
}
