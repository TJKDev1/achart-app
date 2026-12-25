use std::path::Path;

use achart_core::{
    Change, ColumnSpec, ColumnType, Context, Drawing, DrawingPlacement, Input, Node,
    NodeDescription, NodeError, Owner, Schema, Series, WindowId,
};
use achart_desktop::{BundledRow, BundledState, ConfirmLevel, Host};
use achart_host::manifest::{Manifest, Role};
use achart_host::settings_schema::ToSchema;

use super::{Subject, Usage, bundled_rows, confirm, count, effects, kind, name_of};
use crate::app::tests::app;
use crate::broker;
use crate::bundled::{
    self, CANDLES, KRAKEN_SOURCE, LINE, PAPER_BROKER, SAMPLE_SOURCE, SHELL_DEFAULT,
};
use crate::charts::{candles_of, open_window, show_bars};
use crate::preferences;
use crate::removal::{CONFIRM, add_removed};
use crate::test_support::{
    PROVIDER_ID, add_kraken, add_plugin_node, bundled_folder, empty_folder, empty_host, full_app,
    load_paper, provider_wasm, user_wasm,
};
use crate::workspace;

fn manifest(id: &str, role: Role) -> Manifest {
    Manifest {
        id: id.into(),
        version: "1.0.0".into(),
        roles: vec![role],
        permissions: Vec::new(),
        name: None,
        icon: None,
        ..Manifest::BLANK
    }
}

/// The lines for a plugin called "X", required or not, that the workspace uses as `usage` says.
fn lines(role: Role, required: bool, usage: Usage) -> Vec<String> {
    effects(Subject {
        name: "X",
        manifest: &manifest("test.x", role),
        required,
        usage,
        needed_by: &[],
        searched: false,
    })
}

fn charts(charts: usize, emptied: usize, all_charts: usize) -> Usage {
    Usage {
        all_charts,
        charts,
        emptied,
        ..Usage::default()
    }
}

fn shell() -> Usage {
    Usage {
        shell: true,
        ..Usage::default()
    }
}

fn windows(windows: usize) -> Usage {
    Usage {
        windows,
        ..Usage::default()
    }
}

#[test]
fn the_lines_say_what_stops_working() {
    let candles = |usage| lines(Role::Series, true, usage);
    let new = "New charts draw no bars";
    assert_eq!(candles(charts(4, 4, 4)), ["Bars leave all 4 charts", new]);
    assert_eq!(candles(charts(2, 2, 4)), ["Bars leave 2 charts", new]);
    assert_eq!(candles(charts(1, 1, 1)), ["Bars leave 1 chart", new]);
    assert_eq!(candles(charts(0, 0, 0)), [new]);

    let source = |usage| lines(Role::Compute, false, usage);
    assert_eq!(source(charts(1, 1, 3)), ["1 chart goes empty"]);
    assert_eq!(source(charts(2, 2, 3)), ["2 charts go empty"]);
    let some = ["1 chart goes empty", "X leaves 2 charts"];
    assert_eq!(source(charts(3, 1, 3)), some);
    assert_eq!(source(charts(1, 0, 3)), ["X leaves 1 chart"]);
    assert_eq!(source(charts(0, 0, 3)), ["Not used"]);

    assert_eq!(
        lines(Role::Panel, false, windows(2)),
        ["X leaves 2 windows"]
    );
    let drawn = |drawings| Usage {
        drawings,
        ..Usage::default()
    };
    assert_eq!(lines(Role::Tool, false, drawn(1)), ["1 drawing hides"]);
    assert_eq!(lines(Role::Tool, false, drawn(3)), ["3 drawings hide"]);
    assert_eq!(drawn(3).words(), "3 drawings");
    assert!(drawn(1).is_used());
    let chrome = [
        "Top bar, tabs and panels go",
        "Price readout and status bar go",
    ];
    assert_eq!(lines(Role::Shell, true, shell()), chrome);
    assert_eq!(lines(Role::Shell, true, Usage::default()), ["Not used"]);

    let needed = effects(Subject {
        name: "X",
        manifest: &manifest("src.x", Role::Compute),
        required: false,
        usage: charts(1, 1, 1),
        needed_by: &["Feed".into()],
        searched: true,
    });
    let all = [
        "Feed stops working",
        "1 chart goes empty",
        "X leaves search",
    ];
    assert_eq!(needed, all, "what matters most first");
}

#[test]
fn usage_reads_in_a_few_words() {
    assert_eq!(charts(0, 0, 2).words(), "Not used");
    assert_eq!(charts(1, 0, 2).words(), "1 chart");
    assert_eq!(count(2, "chart"), "2 charts");
    assert_eq!(windows(1).words(), "1 window");
    assert_eq!(shell().words(), "All windows");
    assert!(!charts(0, 0, 2).is_used());
    assert!(charts(1, 0, 2).is_used() && shell().is_used() && windows(1).is_used());
}

#[test]
fn the_setting_never_drops_a_required_plugins_typed_name() {
    for setting in ["always", "risk", "required", ""] {
        for breaks in [true, false] {
            assert_eq!(confirm(setting, true, breaks), ConfirmLevel::TypeName);
        }
    }
    let other = |setting| [true, false].map(|breaks| confirm(setting, false, breaks));
    assert_eq!(other("always"), [ConfirmLevel::Ask, ConfirmLevel::Ask]);
    assert_eq!(other("risk"), [ConfirmLevel::Ask, ConfirmLevel::None]);
    assert_eq!(other("required"), [ConfirmLevel::None, ConfirmLevel::None]);
}

#[test]
fn a_kind_comes_from_the_role_and_then_the_id() {
    let kinds = [
        ("shell.x", Role::Shell, "Layout"),
        ("chart.x", Role::Series, "Series"),
        ("tool.x", Role::Tool, "Tool"),
        ("panel.x", Role::Panel, "Panel"),
        ("src.x", Role::Compute, "Data"),
        ("ind.x", Role::Compute, "Indicator"),
        ("svc.x", Role::Compute, "Service"),
    ];
    for (id, role, expected) in kinds {
        assert_eq!(kind(&manifest(id, role)), expected, "{id}");
    }
    let feed = manifest("src.big-feed", Role::Compute);
    assert_eq!(name_of(&feed), "Big feed", "never an id");
}

fn rows(host: &Host, folder: &Path) -> Vec<BundledRow> {
    bundled_rows(host, folder, &bundled::table(), None)
}

fn row<'a>(rows: &'a [BundledRow], id: &str) -> &'a BundledRow {
    rows.iter().find(|row| row.id == id).unwrap()
}

#[test]
fn each_row_says_how_the_workspace_uses_its_plugin() {
    let folder = empty_folder("rows-usage");
    let (mut app, mut host, _) = full_app(&folder);
    let sample = workspace::sample_node(&host).unwrap();
    open_window(&mut host, &mut app.windows, &app.bars, sample).unwrap();
    let listed = rows(&host, &folder.join("bundled"));
    let brief: Vec<_> = listed
        .iter()
        .map(|row| {
            let words = [&row.name, &row.kind, &row.usage, &row.effects[0]];
            (words.map(String::as_str).join(", "), row.confirm)
        })
        .collect();
    let expected = [
        (
            "Sample, Data, 2 charts, 2 charts go empty",
            ConfirmLevel::Ask,
        ),
        (
            "Kraken, Data, Not used, Kraken leaves search",
            ConfirmLevel::None,
        ),
        (
            "Candles, Series, 2 charts, Bars leave all 2 charts",
            ConfirmLevel::TypeName,
        ),
        (
            "Line, Series, Not used, New lines draw nothing",
            ConfirmLevel::None,
        ),
        ("Volume, Series, Not used, Not used", ConfirmLevel::None),
        (
            "Oscillator, Series, Not used, New RSI has no levels",
            ConfirmLevel::None,
        ),
        (
            "Moving average, Indicator, Not used, Not used",
            ConfirmLevel::None,
        ),
        ("RSI, Indicator, Not used, Not used", ConfirmLevel::None),
        (
            "Workstation, Layout, All windows, Top bar, tabs and panels go",
            ConfirmLevel::TypeName,
        ),
        ("Trend line, Tool, Not used, Not used", ConfirmLevel::None),
        (
            "Watchlist, Panel, 1 window, Watchlist leaves 1 window",
            ConfirmLevel::Ask,
        ),
    ];
    assert_eq!(
        brief,
        expected.map(|(words, confirm)| (words.to_owned(), confirm))
    );
    assert!(listed.iter().all(|row| row.state == BundledState::Loaded));
    assert_eq!(row(&listed, KRAKEN_SOURCE).granted.len(), 2);

    preferences::of_mut(&mut host)
        .unwrap()
        .set_app_value(&crate::SETTINGS.to_schema(), CONFIRM, "always")
        .unwrap();
    assert_eq!(row(&rows(&host, &folder), LINE).confirm, ConfirmLevel::Ask);
}

#[test]
fn a_chart_is_only_emptied_if_nothing_else_draws() {
    let folder = empty_folder("rows-emptied");
    let (app, mut host, _) = full_app(&folder);
    let window = app.windows.keys()[0];
    let chart = app.windows.window(window).unwrap().focus().unwrap();
    let (_, candles) = candles_of(host.graph(), chart).unwrap();
    let line = Series {
        kind: LINE.into(),
        ..candles.clone()
    };
    host.graph_mut().add_series(line).unwrap();
    let of = |host: &Host, id| {
        let usage = Usage::of(host, id);
        (usage.charts, usage.emptied)
    };
    assert_eq!(of(&host, CANDLES), (1, 0), "the line still draws");
    assert_eq!(of(&host, LINE), (1, 0));
    assert_eq!(of(&host, SAMPLE_SOURCE), (1, 1), "both read it");
    host.unload_plugin_keeping(LINE).unwrap();
    assert_eq!(of(&host, CANDLES), (1, 1), "the line is gone already");
    host.unload_plugin_keeping(CANDLES).unwrap();
    assert_eq!(of(&host, SAMPLE_SOURCE), (1, 0), "the chart is empty now");
}

#[test]
fn a_removed_plugin_keeps_its_row_and_says_if_it_wasnt_used() {
    let folder = empty_folder("rows-removed");
    let modules = bundled_folder(&folder);
    let (_app, mut host, _) = full_app(&folder);
    add_removed(preferences::of_mut(&mut host).unwrap(), LINE).unwrap();
    let running = rows(&host, &modules);
    assert_eq!(
        row(&running, LINE).state,
        BundledState::Removed,
        "one that runs until quit is removed too"
    );
    host.unload_plugin_keeping(LINE).unwrap();
    let listed = rows(&host, &modules);
    let line = row(&listed, LINE);
    let words = [&line.name, &line.kind, &line.usage].map(String::as_str);
    assert_eq!(words, ["Line", "Series", ""]);
    assert_eq!(line.state, BundledState::Removed);
    let unused = bundled_rows(&host, &modules, &bundled::table(), Some(LINE));
    assert_eq!(row(&unused, LINE).usage, "was not used");
    assert_eq!(row(&unused, SHELL_DEFAULT).usage, "All windows");

    host.unload_plugin_keeping(KRAKEN_SOURCE).unwrap();
    assert!(
        rows(&host, &modules)
            .iter()
            .all(|row| row.id != KRAKEN_SOURCE),
        "one that isn't loaded and wasn't removed isn't listed"
    );
}

#[test]
fn an_account_counts_for_its_broker_and_for_the_source_of_its_prices() {
    let folder = empty_folder("rows-accounts");
    let (app, mut host, window) = full_app(&folder);
    load_paper(&mut host);
    let chart = app.windows.window(window).unwrap().focus().unwrap();
    let kraken = add_kraken(&mut host);
    let layout = workspace::new_chart();
    show_bars(host.graph_mut(), &app.bars, chart, &layout, kraken).unwrap();
    host.set_chart_symbol(chart, "BTC/USD".into()).unwrap();
    broker::set_up(&mut host, chart).unwrap().unwrap();
    let broker = Usage::of(&host, PAPER_BROKER);
    assert_eq!((broker.accounts, broker.is_used()), (1, true));
    assert_eq!(broker.words(), "1 account");
    let said = |host: &Host| {
        let listed = rows(host, &folder);
        let row = row(&listed, KRAKEN_SOURCE);
        (row.usage.clone(), row.effects.clone(), row.confirm)
    };
    let effects = |all: &[&str]| all.iter().map(|&line| line.to_owned()).collect::<Vec<_>>();
    let both = effects(&[
        "1 chart goes empty",
        "1 paper account paused",
        "Kraken leaves search",
    ]);
    assert_eq!(said(&host), ("1 chart".to_owned(), both, ConfirmLevel::Ask));

    // The account goes on once the chart shows another source.
    let sample = add_plugin_node(&mut host, SAMPLE_SOURCE);
    show_bars(host.graph_mut(), &app.bars, chart, &layout, sample).unwrap();
    let alone = effects(&["1 paper account paused", "Kraken leaves search"]);
    let used = ("1 account".to_owned(), alone, ConfirmLevel::Ask);
    assert_eq!(said(&host), used);
}

#[test]
fn a_plugin_another_needs_names_it_and_asks() {
    let folder = empty_folder("rows-needed");
    let mut host = empty_host(&folder);
    host.load_plugin(&provider_wasm(), &[]).unwrap();
    let table = [bundled::Bundled {
        id: PROVIDER_ID,
        grants: Vec::new(),
        required: false,
    }];
    let alone = bundled_rows(&host, &folder, &table, None);
    assert_eq!(alone[0].confirm, ConfirmLevel::None);
    host.load_plugin(&user_wasm(), &[]).unwrap();
    let needed = bundled_rows(&host, &folder, &table, None);
    assert_eq!(needed[0].confirm, ConfirmLevel::Ask);
    assert_eq!(needed[0].effects, ["User stops working"]);
}

/// A node that gives closes and, if it `reads`, takes closes too, as an indicator does.
#[derive(Debug)]
struct Closes {
    reads: bool,
}

fn closes() -> Schema {
    Schema {
        columns: vec![ColumnSpec::new("close", ColumnType::F64)],
        key: None,
        tags: Vec::new(),
    }
}

impl Node for Closes {
    fn inputs(&self) -> Vec<Schema> {
        self.reads.then(closes).into_iter().collect()
    }

    fn outputs(&self) -> Vec<Schema> {
        vec![closes()]
    }

    fn update(
        &mut self,
        _: &mut Context<'_>,
        _: &[Input<'_>],
    ) -> Result<Vec<Vec<Change>>, NodeError> {
        Ok(vec![Vec::new()])
    }
}

fn node(kind: &str) -> NodeDescription {
    NodeDescription {
        kind: kind.into(),
        settings: Vec::new(),
        settings_version: 1,
    }
}

#[test]
fn a_source_counts_through_an_indicator_that_reads_it() {
    let folder = empty_folder("rows-upstream");
    let (app, mut host) = app(&folder);
    let window = app.windows.keys()[0];
    let chart = app.windows.window(window).unwrap().focus().unwrap();
    let (id, candles) = candles_of(host.graph(), chart).unwrap();
    let candles = candles.clone();
    let graph = host.graph_mut();
    let [feed, average, after] = [
        ("src.feed", false),
        ("ind.average", true),
        ("ind.after", true),
    ]
    .map(|(kind, reads)| graph.add_node(Box::new(Closes { reads }), node(kind)));
    graph.connect(feed.output(0), average.input(0)).unwrap();
    graph.connect(average.output(0), after.input(0)).unwrap();
    let inputs = vec![average.output(0)];
    graph.set_series(id, Series { inputs, ..candles }).unwrap();
    let emptied = |id| Usage::of(&host, id).emptied;
    assert_eq!(emptied("src.feed"), 1);
    assert_eq!(emptied("ind.average"), 1);
    assert_eq!(Usage::of(&host, "ind.after"), charts(0, 0, 1), "downstream");
}

#[test]
fn panels_drawings_and_undrawn_nodes_count_as_use() {
    let folder = empty_folder("rows-owned");
    let (mut app, mut host) = app(&folder);
    let window = app.windows.keys()[0];
    let chart = app.windows.window(window).unwrap().focus().unwrap();
    let sample = workspace::sample_node(&host).unwrap();
    open_window(&mut host, &mut app.windows, &app.bars, sample).unwrap();
    let graph = host.graph_mut();
    let layout = app.windows.window(window).unwrap().layout().unwrap();
    let pane = layout.chart(chart).unwrap().panes.panes()[0].id;
    graph
        .add_drawing(Drawing {
            tool: "tool.line".into(),
            state: Vec::new(),
            placement: DrawingPlacement {
                chart,
                pane,
                axis: None,
            },
        })
        .unwrap();
    for (kind, owner) in [
        ("ind.hidden", Owner::Chart(chart)),
        ("panel.list", Owner::Window(WindowId(0))),
    ] {
        let closes = Closes { reads: false };
        graph
            .add_owned(Box::new(closes), node(kind), owner)
            .unwrap();
    }
    let drawings = Usage {
        drawings: 1,
        ..charts(0, 0, 2)
    };
    assert_eq!(Usage::of(&host, "tool.line"), drawings);
    assert_eq!(Usage::of(&host, "ind.hidden"), charts(1, 0, 2));
    let panel = Usage {
        windows: 1,
        ..charts(0, 0, 2)
    };
    assert_eq!(Usage::of(&host, "panel.list"), panel);
    assert_eq!(Usage::of(&host, "tool.other"), charts(0, 0, 2));
}
