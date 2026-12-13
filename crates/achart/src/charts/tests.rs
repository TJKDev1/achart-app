use achart_chart::ChartView;
use achart_core::{ChartId, NodeId, Owner, Settings};
use achart_desktop::{EntryError, Host, Preferences, WindowKey, Windows};
use achart_host::SettingsCodec as _;
use achart_host::catalog::{Entry, EntryKind, TimeUnit, Timeframe};

use super::{
    NotOpened, Picked, close_of, graph_window, open, remove_graph_window, shown_source, source_of,
    your_defaults,
};
use crate::bundled::SAMPLE_SOURCE;
use crate::test_support::{CATALOG_ID, empty_folder, host_with_catalog};
use crate::workspace;

/// A host with the sample source and the catalog test plugin, the sample's node, and one
/// window of one chart, which plots the sample.
struct Setup {
    host: Host,
    sample: NodeId,
    windows: Windows,
    key: WindowKey,
    chart: ChartId,
    preferences: Preferences,
}

fn setup(name: &str) -> Setup {
    let folder = empty_folder(name);
    let mut host = host_with_catalog(&folder);
    let preferences = Preferences::empty(folder.join("preferences.toml"));
    let sample = workspace::add_sample(&mut host, &preferences).unwrap();
    let mut windows = Windows::new(host.bus());
    let key = windows.open(
        ChartView::new(vec![close_of(sample)]),
        workspace::new_chart(),
    );
    let chart = windows.window(key).unwrap().focus().unwrap();
    Setup {
        host,
        sample,
        windows,
        key,
        chart,
        preferences,
    }
}

/// The entry for `symbol` as the catalog test plugin lists it.
fn entry(symbol: &str) -> Entry {
    let minutes = |count: u32| Timeframe {
        count,
        unit: TimeUnit::Minutes,
        settings: Settings::new().with("minutes", i64::from(count)),
    };
    Entry {
        id: symbol.into(),
        title: format!("{symbol}/USD"),
        detail: "Test exchange".into(),
        kind: EntryKind::Symbol(symbol.into()),
        settings: Settings::new().with("symbol", symbol),
        timeframes: vec![minutes(1), minutes(5)],
    }
}

impl Setup {
    fn picked(&self, entry: Entry, timeframe: Option<usize>) -> Picked {
        Picked {
            plugin: CATALOG_ID.into(),
            entry,
            timeframe,
            window: self.key,
            chart: self.chart,
        }
    }

    fn open(&mut self, picked: &Picked) -> Result<(), NotOpened> {
        open(
            &mut self.host,
            &mut self.windows,
            &self.preferences,
            picked,
            self.sample,
        )
    }

    /// The source the chart shows, if not the sample.
    fn shown(&self) -> Option<NodeId> {
        shown_source(
            self.host.graph(),
            &self.windows.saved(),
            self.key,
            self.chart,
        )
    }

    fn symbol(&self) -> Option<String> {
        let layout = self.windows.window(self.key)?.layout()?;
        layout.chart(self.chart)?.symbol.clone()
    }

    fn settings(&self, node: NodeId) -> Settings {
        Settings::decode(&self.host.graph().description(node).unwrap().settings).unwrap()
    }

    /// The view the chart draws, as its debug text, since a view shows nothing else.
    fn view(&self) -> String {
        let view = self.windows.window(self.key).unwrap().view(self.chart);
        format!("{view:?}")
    }
}

fn view_of(source: NodeId) -> String {
    format!("{:?}", Some(&ChartView::new(vec![close_of(source)])))
}

#[test]
fn an_entry_gives_a_chart_with_no_source_one_and_one_undo_takes_it_back() {
    let mut setup = setup("charts-add");
    assert_eq!(setup.shown(), None, "a new chart shows the sample");
    let picked = setup.picked(entry("SYM042"), Some(1));
    setup.open(&picked).unwrap();

    let graph = setup.host.graph();
    let window = graph_window(setup.key);
    assert!(graph.has_window(window), "the window is the graph's too");
    let (graph_chart, state) = graph.charts().next().unwrap();
    assert_eq!(state.window, window);
    assert_eq!(
        (state.symbol.as_str(), state.timeframe.as_str()),
        ("SYM042", "5m"),
        "the entry's symbol and the chosen timeframe"
    );
    let node = source_of(graph, graph_chart).unwrap();
    assert_eq!(graph.owner(node), Some(Owner::Chart(graph_chart)));
    assert_eq!(graph.description(node).unwrap().kind, CATALOG_ID);
    let settings = setup.settings(node);
    assert_eq!(settings.get("symbol"), Some(&"SYM042".into()));
    assert_eq!(settings.get("minutes"), Some(&5_i64.into()));
    assert_eq!(setup.shown(), Some(node), "the chart shows the new source");
    assert_eq!(setup.view(), view_of(node), "and plots its closes");
    assert_eq!(setup.symbol().as_deref(), Some("SYM042"));
    assert!(
        graph.description(setup.sample).is_some(),
        "the sample stays for the other charts"
    );

    let _step = setup.host.undo().unwrap();
    let graph = setup.host.graph();
    assert!(
        graph.description(node).is_none(),
        "one undo removes the source"
    );
    assert_eq!(graph.charts().count(), 0, "and the chart");
    assert!(!graph.has_window(window), "and the window");
}

#[test]
fn a_second_entry_loads_in_the_source_the_first_added() {
    let mut setup = setup("charts-again");
    setup.open(&setup.picked(entry("SYM001"), None)).unwrap();
    let node = setup.shown().unwrap();
    assert_eq!(
        setup.settings(node).get("minutes"),
        Some(&1_i64.into()),
        "no choice takes the first timeframe"
    );
    setup.open(&setup.picked(entry("SYM002"), Some(1))).unwrap();
    assert_eq!(setup.shown(), Some(node), "the same node");
    assert_eq!(setup.settings(node).get("symbol"), Some(&"SYM002".into()));
    assert_eq!(setup.host.graph().charts().count(), 1, "the same chart");
    assert_eq!(setup.symbol().as_deref(), Some("SYM002"));

    let _step = setup.host.undo().unwrap();
    assert_eq!(
        setup.settings(node).get("symbol"),
        Some(&"SYM001".into()),
        "one undo takes back the second entry only"
    );
}

#[test]
fn an_entry_that_fails_leaves_the_graph_as_it_was() {
    let mut setup = setup("charts-invalid");
    let mut bad = entry("SYM000");
    bad.settings = bad.settings.with("colour", "red");
    let error = setup.open(&setup.picked(bad, None)).unwrap_err();
    assert!(
        matches!(error, NotOpened::Entry(EntryError::Invalid(_))),
        "{error:?}"
    );
    assert_eq!(error.label(), "Invalid entry");
    let graph = setup.host.graph();
    assert!(
        !graph.has_window(graph_window(setup.key)),
        "the window it added is taken back"
    );
    assert_eq!(graph.charts().count(), 0);
    assert_eq!(setup.symbol(), None, "the layout's symbol stays");
}

#[test]
fn a_closed_chart_opens_nothing() {
    let mut setup = setup("charts-closed");
    let picked = setup.picked(entry("SYM000"), None);
    setup.windows.close(setup.key);
    let error = setup.open(&picked).unwrap_err();
    assert!(matches!(error, NotOpened::NoChart), "{error:?}");
    assert_eq!(error.label(), "Chart closed");
    assert_eq!(setup.host.graph().windows().count(), 0);
}

#[test]
fn removing_the_window_removes_its_sources() {
    let mut setup = setup("charts-remove");
    setup.open(&setup.picked(entry("SYM000"), None)).unwrap();
    let node = setup.shown().unwrap();
    remove_graph_window(setup.host.graph_mut(), setup.key);
    let graph = setup.host.graph();
    assert!(graph.description(node).is_none(), "the source stops");
    assert!(!graph.has_window(graph_window(setup.key)));
    assert!(graph.description(setup.sample).is_some());
}

#[test]
fn your_defaults_are_the_plugins_section_for_its_schema() {
    let setup = setup("charts-defaults");
    let (version, values) = your_defaults(&setup.host, &setup.preferences, CATALOG_ID);
    assert_eq!(version, 1);
    assert_eq!(values.get("symbol"), Some(&"SYM000".into()), "the default");
    assert_eq!(values.get("minutes"), Some(&1_i64.into()));
    let (version, values) = your_defaults(&setup.host, &setup.preferences, "no.such");
    assert_eq!(
        (version, values),
        (1, Settings::new()),
        "no plugin, no values"
    );
    let (_, sample) = your_defaults(&setup.host, &setup.preferences, SAMPLE_SOURCE);
    assert!(sample.get("interval").is_some(), "every plugin has its own");
}

#[test]
fn each_error_has_a_short_label() {
    let labels = [
        NotOpened::NoChart.label(),
        NotOpened::Graph(String::new()).label(),
        NotOpened::Entry(EntryError::NoSuchTimeframe(3)).label(),
        NotOpened::Entry(EntryError::NoCatalog(String::new())).label(),
        NotOpened::Entry(EntryError::NotASource(setup("charts-labels").sample)).label(),
    ];
    assert_eq!(
        labels,
        [
            "Chart closed",
            "Couldn't open",
            "No such timeframe",
            "Source not loaded",
            "Can't replace source",
        ]
    );
    for label in labels {
        assert!(label.split(' ').count() <= 3, "{label} is a few words");
    }
}

#[test]
fn each_error_says_what_went_wrong_in_full() {
    assert_eq!(NotOpened::NoChart.to_string(), "the chart closed");
    assert_eq!(
        NotOpened::Graph("no window".into()).to_string(),
        "no window"
    );
    let entry = NotOpened::Entry(EntryError::NoSuchTimeframe(3));
    assert_eq!(entry.to_string(), "the entry has no timeframe 3");
}

#[test]
fn after_an_undo_the_chart_follows_the_graph_again() {
    let mut setup = setup("charts-undo-follows");
    setup.open(&setup.picked(entry("SYM001"), None)).unwrap();
    let node = setup.shown().unwrap();
    setup.open(&setup.picked(entry("SYM002"), None)).unwrap();
    assert_eq!(setup.symbol().as_deref(), Some("SYM002"));

    let _step = setup.host.undo().unwrap();
    super::refresh_views(setup.host.graph(), &mut setup.windows, setup.sample);
    assert_eq!(
        setup.symbol().as_deref(),
        Some("SYM001"),
        "the layout's symbol"
    );
    assert_eq!(setup.view(), view_of(node), "the same source");

    let _step = setup.host.undo().unwrap();
    super::refresh_views(setup.host.graph(), &mut setup.windows, setup.sample);
    assert_eq!(setup.shown(), None);
    assert_eq!(setup.view(), view_of(setup.sample), "the sample again");
}
