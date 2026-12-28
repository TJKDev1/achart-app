use achart_chart::{Problem, SeriesInstances, SeriesProblem};
use achart_core::{
    AxisId, ChartId, ChartState, ColumnType, Graph, Owner, PaneId, Placement, SchemaMismatch,
    Series, SeriesId, Timestamp, WindowId,
};
use achart_desktop::WindowKey;
use achart_draw::theme::{LengthToken, Mode, Theme};
use achart_draw::{Command, Rect};
use achart_series::Unfit;

use super::{Notices, label};
use crate::bundled::{CANDLES, LINE, VOLUME};
use crate::foot::Foot;
use crate::picker::NOTICE_FOR;
use crate::test_support::{HalfEm, panel_of};

fn problem(series: SeriesId, kind: Problem) -> SeriesProblem {
    SeriesProblem { series, kind }
}

/// The foot of a window of 800 by 600, `above` pixels up.
fn foot(theme: &Theme, above: f32) -> Foot<'_> {
    Foot {
        theme,
        area: Rect {
            x: 0.0,
            y: 0.0,
            width: 800.0,
            height: 600.0 - above,
        },
        avoid: &[],
        measure: &HalfEm,
    }
}

/// The text `notices` draw in `window`.
fn shown(notices: &Notices, window: WindowKey) -> Option<String> {
    let theme = Theme::new(Mode::Dark);
    notices
        .draw(window, foot(&theme, 0.0))
        .into_iter()
        .find_map(|command| {
            let Command::Text { content, .. } = command else {
                return None;
            };
            Some(content)
        })
}

/// A graph of windows 1 and 2, a chart in each, and candles on window 2's chart.
fn graph() -> (Graph, SeriesId) {
    graph_of(CANDLES)
}

/// A graph of windows 1 and 2, a chart in each, and a series of `kind` on window 2's chart.
fn graph_of(kind: &str) -> (Graph, SeriesId) {
    let mut graph = Graph::new();
    let mut charts = Vec::new();
    for window in [WindowId(1), WindowId(2)] {
        assert!(graph.add_window(window));
        let state = ChartState {
            symbol: String::new(),
            timeframe: String::new(),
            window,
        };
        charts.push(graph.add_chart(state).unwrap());
    }
    let chart: ChartId = charts[1];
    let series = Series {
        kind: kind.into(),
        settings: Vec::new(),
        settings_version: None,
        inputs: Vec::new(),
        owner: Some(Owner::Chart(chart)),
        placements: vec![Placement {
            chart,
            pane: PaneId(0),
            axis: AxisId(1),
        }],
    };
    let id = graph.add_series(series).unwrap();
    (graph, id)
}

/// What a series reports when its source's bars have no `open`.
fn unfit() -> Problem {
    Problem::Unfit(Unfit::Input {
        input: 0,
        mismatch: SchemaMismatch::MissingColumn {
            column: "open".into(),
        },
    })
}

#[test]
fn a_problem_shows_in_the_window_of_its_series_named_for_it() {
    let (graph, candles) = graph();
    let mut notices = Notices::default();
    let drawn = WindowKey(1);
    notices.add(
        &graph,
        drawn,
        &[problem(candles, Problem::Draw("x".into()))],
    );
    assert!(notices.take_changed(), "a window draws it");
    assert!(!notices.take_changed(), "once");
    assert_eq!(
        shown(&notices, WindowKey(2)).as_deref(),
        Some("Candles failed"),
        "in the window that shows the candles"
    );
    assert_eq!(shown(&notices, drawn), None, "not the one that drew");

    notices.add(
        &graph,
        drawn,
        &[problem(SeriesId(9), Problem::Draw("x".into()))],
    );
    assert_eq!(
        shown(&notices, drawn).as_deref(),
        Some("Series failed"),
        "a series that's gone shows where it was drawn"
    );
}

#[test]
fn volume_is_silent_only_about_a_missing_volume_column() {
    let unfit_input = |mismatch| Problem::Unfit(Unfit::Input { input: 0, mismatch });
    let missing = || {
        unfit_input(SchemaMismatch::MissingColumn {
            column: "volume".into(),
        })
    };
    let (graph, volume) = graph_of(VOLUME);
    let mut notices = Notices::default();
    let failed = Problem::Draw("x".into());
    notices.add(&graph, WindowKey(1), &[problem(volume, missing())]);
    assert_eq!(shown(&notices, WindowKey(2)), None, "no bars, no error");
    assert!(!notices.take_changed());

    // The problems after one that doesn't count still show.
    let both = [problem(volume, missing()), problem(volume, failed)];
    notices.add(&graph, WindowKey(1), &both);
    assert_eq!(
        shown(&notices, WindowKey(2)).as_deref(),
        Some("Volume failed")
    );

    let whole_numbers = unfit_input(SchemaMismatch::ColumnType {
        column: "volume".into(),
        expected: ColumnType::F64,
        found: ColumnType::I64,
    });
    for (case, kind) in [
        ("volume of the wrong type", whole_numbers),
        ("no open", unfit()),
    ] {
        let mut notices = Notices::default();
        notices.add(&graph, WindowKey(1), &[problem(volume, kind)]);
        assert_eq!(
            shown(&notices, WindowKey(2)).as_deref(),
            Some("Data doesn't fit"),
            "{case}"
        );
    }

    let (graph, candles) = graph_of(CANDLES);
    let mut notices = Notices::default();
    notices.add(&graph, WindowKey(1), &[problem(candles, missing())]);
    assert!(notices.shows(WindowKey(2)), "only volume may lack volume");
}

#[test]
fn a_line_problem_names_the_line() {
    let (graph, line) = graph_of(LINE);
    let mut notices = Notices::default();
    notices.add(
        &graph,
        WindowKey(1),
        &[problem(line, Problem::Bind("x".into()))],
    );
    assert_eq!(
        shown(&notices, WindowKey(2)).as_deref(),
        Some("Line failed")
    );
}

#[test]
fn a_passing_problem_shows_until_five_seconds_pass() {
    let (graph, candles) = graph();
    let series = SeriesInstances::new();
    let mut notices = Notices::default();
    let window = WindowKey(2);
    let problems = [
        problem(candles, Problem::Draw("x".into())),
        problem(candles, Problem::OverBudget { ticks: 3 }),
    ];
    notices.add(&graph, window, &problems);
    assert_eq!(
        shown(&notices, window).as_deref(),
        Some("Candles slow"),
        "the last"
    );
    let _ = notices.take_changed();

    notices.step(Timestamp(100), &graph, &series);
    notices.step(Timestamp(100 + NOTICE_FOR - 1), &graph, &series);
    assert!(
        !notices.take_changed(),
        "the clock starts at the first step"
    );
    assert!(shown(&notices, window).is_some());
    notices.step(Timestamp(100 + NOTICE_FOR), &graph, &series);
    assert!(notices.take_changed(), "the window draws without it");
    assert_eq!(shown(&notices, window), None);
}

#[test]
fn a_lasting_problem_stays_until_its_series_binds_or_goes() {
    let (mut graph, candles) = graph();
    let series = SeriesInstances::new();
    let mut notices = Notices::default();
    let window = WindowKey(2);
    notices.add(&graph, window, &[problem(candles, unfit())]);
    let _ = notices.take_changed();
    for at in [0, NOTICE_FOR, 10 * NOTICE_FOR] {
        notices.step(Timestamp(at), &graph, &series);
    }
    assert_eq!(
        shown(&notices, window).as_deref(),
        Some("Data doesn't fit"),
        "the series never bound"
    );
    assert!(!notices.take_changed());

    graph.remove_series(candles);
    notices.step(Timestamp(11 * NOTICE_FOR), &graph, &series);
    assert!(notices.take_changed());
    assert_eq!(shown(&notices, window), None, "the series went");
}

#[test]
fn the_apps_passing_notice_comes_before_a_problem_and_goes_after_five_seconds() {
    let (graph, candles) = graph();
    let series = SeriesInstances::new();
    let mut notices = Notices::default();
    let window = WindowKey(2);
    notices.show_passing(window, "Passing");
    assert!(notices.take_changed(), "the window draws it");
    notices.add(&graph, window, &[problem(candles, unfit())]);
    assert_eq!(
        shown(&notices, window).as_deref(),
        Some("Passing"),
        "a problem doesn't hide it"
    );
    let _ = notices.take_changed();
    for at in [0, NOTICE_FOR - 1] {
        notices.step(Timestamp(at), &graph, &series);
    }
    assert!(
        !notices.take_changed(),
        "the clock starts at the first step"
    );
    notices.step(Timestamp(NOTICE_FOR), &graph, &series);
    assert!(notices.take_changed(), "it went");
    assert_eq!(
        shown(&notices, window).as_deref(),
        Some("Data doesn't fit"),
        "the problem shows once it went"
    );
    notices.show_passing(WindowKey(1), "Closed");
    notices.close(WindowKey(1));
    assert_eq!(
        shown(&notices, WindowKey(1)),
        None,
        "a closed window drops it"
    );
}

#[test]
fn a_standing_notice_shows_in_every_window_and_comes_back_after_a_problem() {
    let (mut graph, candles) = graph();
    let series = SeriesInstances::new();
    let mut notices = Notices::default();
    notices.show_standing("Standing");
    assert!(notices.take_changed(), "the windows draw it");
    for window in [WindowKey(1), WindowKey(2), WindowKey(9)] {
        assert_eq!(shown(&notices, window).as_deref(), Some("Standing"));
        assert!(notices.shows(window), "{window:?}");
    }

    notices.add(&graph, WindowKey(2), &[problem(candles, unfit())]);
    assert_eq!(
        shown(&notices, WindowKey(2)).as_deref(),
        Some("Data doesn't fit"),
        "a problem takes its window"
    );
    assert_eq!(shown(&notices, WindowKey(1)).as_deref(), Some("Standing"));
    graph.remove_series(candles);
    notices.step(Timestamp(100 * NOTICE_FOR), &graph, &series);
    assert_eq!(
        shown(&notices, WindowKey(2)).as_deref(),
        Some("Standing"),
        "back once the problem cleared"
    );
    notices.close(WindowKey(2));
    assert_eq!(
        shown(&notices, WindowKey(3)).as_deref(),
        Some("Standing"),
        "a new window shows it too"
    );
}

#[test]
fn no_problems_change_nothing_and_a_closed_window_drops_its_notice() {
    let mut notices = Notices::default();
    notices.add(&Graph::new(), WindowKey(1), &[]);
    assert!(!notices.take_changed());
    notices.add(
        &Graph::new(),
        WindowKey(1),
        &[problem(SeriesId(4), Problem::Draw("x".into()))],
    );
    notices.close(WindowKey(1));
    assert_eq!(shown(&notices, WindowKey(1)), None);
}

#[test]
fn every_label_is_a_few_words() {
    let problems = [
        Problem::UnknownKind("chart.bars".into()),
        Problem::Start("trap".into()),
        Problem::Bind("no column".into()),
        unfit(),
        Problem::Feed("trap".into()),
        Problem::Draw("trap".into()),
        Problem::OverBudget { ticks: 3 },
    ];
    let labels: Vec<String> = problems
        .iter()
        .map(|problem| label(problem, "Candles"))
        .collect();
    assert_eq!(
        labels,
        [
            "Candles missing",
            "Candles didn't start",
            "Candles failed",
            "Data doesn't fit",
            "Candles failed",
            "Candles failed",
            "Candles slow",
        ]
    );
    for label in labels {
        assert!(label.split(' ').count() <= 3, "{label} is a few words");
    }
}

#[test]
fn the_notice_sits_centred_above_the_windows_foot_around_its_label() {
    let mut notices = Notices::default();
    let window = WindowKey(1);
    notices.add(
        &Graph::new(),
        window,
        &[problem(SeriesId(4), Problem::Draw("x".into()))],
    );
    let theme = Theme::new(Mode::Dark);
    let commands = notices.draw(window, foot(&theme, 0.0));
    let [
        Command::Shadow { rect, .. },
        Command::FillTriangles { .. },
        Command::Polyline { .. },
        Command::Text { origin, .. },
    ] = &commands[..]
    else {
        panic!("a panel and the label: {commands:?}");
    };
    // Text is 12 high in the base theme, so a character is 6 wide, and the padding is 16.
    let checks = [
        (
            rect.width,
            13.0 * 6.0 + 2.0 * 16.0,
            "around \"Series failed\"",
        ),
        (rect.height, 40.0, "as high as a toast"),
        (rect.x + rect.width / 2.0, 400.0, "centred"),
        (rect.y + rect.height, 600.0 - 16.0, "above the foot"),
        (origin.x, rect.x + 16.0, "the label inside the padding"),
        (origin.y, rect.y + 14.0 + 12.0 * 0.8, "a line in the middle"),
    ];
    for (got, want, what) in checks {
        assert!((got - want).abs() < 0.01, "{what}: {got} for {want}");
    }
}

#[test]
fn a_notice_until_taken_down_outlasts_time_and_passing_notices() {
    let (graph, candles) = graph();
    let series = SeriesInstances::new();
    let mut notices = Notices::default();
    let window = WindowKey(2);
    notices.add(&graph, window, &[problem(candles, unfit())]);
    notices.show_until_taken_down(window, "Installing");
    assert!(notices.take_changed(), "the window draws it");
    assert_eq!(
        shown(&notices, window).as_deref(),
        Some("Installing"),
        "over a series problem"
    );
    for at in [0, NOTICE_FOR, 2 * NOTICE_FOR] {
        notices.step(Timestamp(at), &graph, &series);
    }
    assert_eq!(
        shown(&notices, window).as_deref(),
        Some("Installing"),
        "time doesn't take it down"
    );
    notices.show_passing(window, "Installed");
    assert_eq!(shown(&notices, window).as_deref(), Some("Installed"));
    for at in [3 * NOTICE_FOR, 4 * NOTICE_FOR] {
        notices.step(Timestamp(at), &graph, &series);
    }
    assert_eq!(
        shown(&notices, window).as_deref(),
        Some("Installing"),
        "back once the passing one went"
    );
}

#[test]
fn take_down_takes_only_the_notice_until_taken_down() {
    let mut notices = Notices::default();
    let window = WindowKey(2);
    notices.show_until_taken_down(window, "Installing");
    notices.show_passing(window, "Passing");
    let _ = notices.take_changed();
    notices.take_down(window);
    assert!(notices.take_changed(), "the window draws again");
    assert_eq!(
        shown(&notices, window).as_deref(),
        Some("Passing"),
        "an unrelated passing notice stays"
    );
    notices.take_down(window);
    assert!(!notices.take_changed(), "nothing to take down");

    notices.show_until_taken_down(WindowKey(1), "Installing");
    notices.close(WindowKey(1));
    assert_eq!(
        shown(&notices, WindowKey(1)),
        None,
        "a closed window drops it"
    );
}

#[test]
fn a_notice_rises_above_a_status_bar() {
    let mut notices = Notices::default();
    let window = WindowKey(1);
    notices.show_until_taken_down(window, "Installing");
    let theme = Theme::new(Mode::Dark);
    let commands = notices.draw(window, foot(&theme, 21.0));
    let panel = panel_of(&commands);
    let bottom = panel.y + panel.height;
    let want = 600.0 - theme.length(LengthToken::LargeSpace) - 21.0;
    assert!((bottom - want).abs() < 0.01, "{bottom} for {want}");
}

#[test]
fn a_long_notice_is_cut_inside_its_padding() {
    let theme = Theme::new(Mode::Dark);
    let commands = Notices::draw_label(&"word ".repeat(60), foot(&theme, 0.0));
    let panel = panel_of(&commands);
    let Some(Command::Text { content, .. }) = commands.last() else {
        panic!("the label last: {commands:?}");
    };
    assert!(content.ends_with('\u{2026}'), "{content}");
    #[expect(clippy::cast_precision_loss, reason = "about 100 characters")]
    let text = content.chars().count() as f32 * 6.0;
    // 640 at most, with 16 of padding on both sides.
    assert!((panel.width - text - 32.0).abs() < 0.01, "{panel:?}");
    assert!(panel.width <= 640.0 && panel.width > 620.0, "{panel:?}");
}
