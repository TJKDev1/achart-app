//! Tests of the room the top bar leaves for the host's marks of panels that aren't on show.

use achart_sdk::Shell as _;
use achart_sdk::core::WindowId;
use achart_sdk::draw::Point;
use achart_sdk::draw::theme::{LengthToken, Lengths};
use achart_sdk::shell::WindowView;

use super::top_bar::{crowded, find_node};
use super::{FixedMeasure, Recorded, Recorder, click, near, run_cmd};
use crate::Workstation;
use crate::chrome::{DARK_MODE_COMMAND, Fit, SETTINGS_COMMAND};
use crate::layout::text_width;
use crate::surface::{Env, view_strip};

/// Sizes that all differ, so no two parts of a mark can stand for each other.
fn odd_lengths() -> Lengths {
    let mut lengths = Lengths::base();
    lengths.set_length(LengthToken::TextSm, 10.0);
    lengths.set_length(LengthToken::SmallSpace, 5.0);
    lengths.set_length(LengthToken::FocusWidth, 3.0);
    lengths
}

/// The left and right edge of the top bar's control `name` in window pixels, and its middle.
fn control(
    shell: &mut Workstation<Recorder>,
    view: &WindowView,
    lengths: &Lengths,
    name: &str,
) -> (f32, f32, Point) {
    let (strip, metrics) = {
        let chrome = &shell.windows[&WindowId(0)];
        (chrome.geometry.top_bar, chrome.metrics)
    };
    let fit = Fit {
        width: strip.inner_width(metrics.ring),
        metrics: &metrics,
        measure: &FixedMeasure,
    };
    let tree = shell.top_tree(view, None, fit);
    let ui = &mut shell.windows.get_mut(&WindowId(0)).unwrap().top_ui;
    ui.set_semantic_tree(true);
    let env = Env {
        lengths,
        measure: &FixedMeasure,
    };
    let frame = view_strip(ui, &tree, strip, false, env);
    let found = find_node(&frame.semantic.expect("a semantic tree"), name)
        .unwrap_or_else(|| panic!("the bar has {name}"));
    let left = strip.origin.x + found.rect.x;
    let top = strip.origin.y + found.rect.y;
    let middle = Point::new(left + found.rect.width / 2.0, top + found.rect.height / 2.0);
    (left, left + found.rect.width, middle)
}

#[test]
fn the_controls_take_their_clicks_beside_the_marks_of_panels_not_on_show() {
    let lengths = odd_lengths();
    // A mark: 5 before the dot, a dot of 5, 5 between, the title and 5 after it. Then 5 more.
    let mark = |title: &str| 25.0 + text_width(title, 10.0, &FixedMeasure);
    for width in [1440.0, 900.0, 560.0] {
        for titles in [vec!["Watchlist"], vec!["Watchlist", "Alerts"]] {
            let (mut view, installed) = crowded();
            view.width = width;
            view.content.width = width;
            view.panels.truncate(titles.len());
            let mut shell: Workstation<Recorder> = Workstation::default();
            shell.installed(installed).unwrap();
            shell.state.show_panels = false;
            shell.view(&view, &lengths, &FixedMeasure).unwrap();

            let marks: f32 = titles.iter().map(|title| mark(title)).sum();
            let (_, end, settings) = control(&mut shell, &view, &lengths, "Settings");
            let free = width - marks - 5.0;
            assert!(
                (free - 1.0..=free + 0.01).contains(&end),
                "Settings ends at {end} and not {free}, {width} wide with {titles:?}"
            );
            let (_, _, mode) = control(&mut shell, &view, &lengths, "Dark mode");
            for (at, command) in [(settings, SETTINGS_COMMAND), (mode, DARK_MODE_COMMAND)] {
                shell.actions.calls.clear();
                click(&mut shell, at, &lengths);
                assert!(
                    matches!(
                        shell.actions.calls.last(),
                        Some(Recorded::RunCommand { id, .. }) if id == command
                    ),
                    "{command}, {width} wide with {titles:?}: {:?}",
                    shell.actions.calls
                );
            }
            let (_, _, layout) = control(&mut shell, &view, &lengths, "Layout");
            click(&mut shell, layout, &lengths);
            let opened = shell.windows[&WindowId(0)].top_popover;
            assert!(opened.is_some(), "{width} wide with {titles:?}");
        }
    }
}

#[test]
fn the_room_for_a_mark_goes_when_its_panel_shows() {
    let lengths = odd_lengths();
    let (mut view, installed) = crowded();
    let mut shell: Workstation<Recorder> = Workstation::default();
    shell.installed(installed).unwrap();
    let end = |shell: &mut Workstation<Recorder>, view: &WindowView| {
        shell.view(view, &lengths, &FixedMeasure).unwrap();
        control(shell, view, &lengths, "Settings").1
    };
    let mark = |title: &str| 25.0 + text_width(title, 10.0, &FixedMeasure);

    let behind = view.width - mark("Alerts") - 5.0;
    let found = end(&mut shell, &view);
    assert!((found - behind).abs() <= 1.0, "one is behind the other");
    // The host writes a panel that has no title yet by its plugin.
    view.panels[1].title = String::new();
    let untitled = view.width - mark("panel.alerts") - 5.0;
    let found = end(&mut shell, &view);
    assert!(
        (found - untitled).abs() <= 1.0,
        "{found} and not {untitled}"
    );

    view.panels.truncate(1);
    let shown = end(&mut shell, &view);
    run_cmd(&mut shell, "toggle-panels").unwrap();
    assert!(end(&mut shell, &view) < shown - 25.0);
    run_cmd(&mut shell, "toggle-panels").unwrap();
    assert!(near(end(&mut shell, &view), shown), "the dock is back");
    view.panels.clear();
    assert!(near(end(&mut shell, &view), shown), "no panel, no mark");
}
