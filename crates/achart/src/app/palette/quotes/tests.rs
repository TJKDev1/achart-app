use achart_core::{
    Change, Context, Input, Node, NodeDescription, NodeError, Schema, Settings, Timestamp, Validity,
};
use achart_host::catalog::Entry;
use achart_host::manifest::{Manifest, Role};

use super::*;
use crate::app::tests::app;
use crate::bundled::{SAMPLE_SOURCE, SAMPLE_SYMBOL};
use crate::test_support::empty_folder;

fn listed(plugin: &str, id: &str, kind: EntryKind) -> CatalogEntry {
    CatalogEntry {
        plugin_id: plugin.into(),
        plugin_name: plugin.into(),
        manifest: Manifest {
            id: plugin.into(),
            version: "1.0.0".into(),
            roles: vec![Role::Compute],
            permissions: Vec::new(),
            name: None,
            icon: None,
            ..Manifest::BLANK
        },
        bundled: true,
        installed_at: Timestamp(0),
        entry: Entry {
            id: id.into(),
            title: id.into(),
            detail: String::new(),
            kind,
            settings: Settings::new(),
            timeframes: Vec::new(),
        },
    }
}

#[test]
fn a_symbol_an_open_chart_shows_is_quoted_from_its_bars() {
    let folder = empty_folder("palette-quotes");
    let (_app, mut host) = app(&folder);
    host.step(Timestamp(1)).unwrap();
    let graph = host.graph();
    let prices = chart_prices(graph);
    let [price] = prices.as_slice() else {
        panic!("the sample chart's price: {prices:?}");
    };
    assert_eq!(
        (price.plugin.as_str(), price.symbol.as_str()),
        (SAMPLE_SOURCE, SAMPLE_SYMBOL)
    );
    let sample = |id: &str| listed(SAMPLE_SOURCE, id, EntryKind::Symbol(SAMPLE_SYMBOL.into()));
    let entries = [
        sample("sample"),
        listed(SAMPLE_SOURCE, "other", EntryKind::Symbol("OTHER".into())),
        listed(
            "src.other",
            "elsewhere",
            EntryKind::Symbol(SAMPLE_SYMBOL.into()),
        ),
        listed(SAMPLE_SOURCE, "file", EntryKind::File),
    ];
    let quotes = quotes_for(graph, &entries);
    assert_eq!(
        quotes,
        [quote(price, SAMPLE_SOURCE, "sample")],
        "only the chart's"
    );
    assert!(!quotes[0].price.is_empty());
}

#[test]
fn a_graph_without_charts_quotes_nothing() {
    let graph = Graph::new();
    let entries = [listed(
        SAMPLE_SOURCE,
        "sample",
        EntryKind::Symbol(SAMPLE_SYMBOL.into()),
    )];
    assert!(quotes_for(&graph, &entries).is_empty());
}

#[test]
fn a_quote_says_its_price_and_the_change_from_the_close_before() {
    let quoted = |last: f64, previous: f64| {
        let price = ChartPrice {
            plugin: "src.test".into(),
            symbol: "BTC".into(),
            last,
            previous,
            decimals: Some(2),
        };
        quote(&price, "src.test", "XBT")
    };
    assert_eq!(
        quoted(67_412.5, 66_000.0),
        SymbolQuote {
            plugin_id: "src.test".into(),
            entry_id: "XBT".into(),
            price: "67,412.50".into(),
            change: "+2.14%".into(),
            trend: QuoteTrend::Up,
        }
    );
    for (last, previous, change, trend) in [
        (50.0, 200.0, "\u{2212}75.00%", QuoteTrend::Down),
        (-1.0, -2.0, "+50.00%", QuoteTrend::Up),
        (100.0, 100.0, "0.00%", QuoteTrend::Flat),
        (5.0, 0.0, "", QuoteTrend::Flat),
    ] {
        let quote = quoted(last, previous);
        assert_eq!(
            (quote.change.as_str(), quote.trend),
            (change, trend),
            "{previous} to {last}"
        );
    }
}

#[test]
fn a_close_that_isnt_a_number_or_isnt_there_is_skipped() {
    let close = |values: Vec<f64>| Column::new(CLOSE, ColumnValues::F64(values));
    assert_eq!(last_two(&close(vec![1.0, 2.0, 3.0])), Some((3.0, 2.0)));
    assert_eq!(
        last_two(&close(vec![1.0, 2.0, f64::NAN])),
        Some((2.0, 1.0)),
        "a NaN last close"
    );
    assert_eq!(
        last_two(&close(vec![1.0, f64::INFINITY, 3.0])),
        Some((3.0, 1.0))
    );
    assert_eq!(last_two(&close(vec![3.0])), None, "one close has no change");
    let missing = Column::with_validity(
        CLOSE,
        ColumnValues::F64(vec![1.0, 2.0, 3.0]),
        Validity::from_bools([true, true, false]),
    );
    assert_eq!(last_two(&missing), Some((2.0, 1.0)), "a row with no close");
    assert_eq!(
        last_two(&Column::new(CLOSE, ColumnValues::I64(vec![1, 2]))),
        None,
        "not prices"
    );
}

/// A node that takes bars in and gives the same bars' shape out, and never changes them.
#[derive(Debug)]
struct Through(Schema);

impl Node for Through {
    fn inputs(&self) -> Vec<Schema> {
        vec![self.0.clone()]
    }

    fn outputs(&self) -> Vec<Schema> {
        vec![self.0.clone()]
    }

    fn update(
        &mut self,
        _: &mut Context<'_>,
        _: &[Input<'_>],
    ) -> Result<Vec<Vec<Change>>, NodeError> {
        Ok(vec![Vec::new()])
    }
}

#[test]
fn candles_that_read_a_node_with_inputs_get_no_quote() {
    let folder = empty_folder("palette-quotes-derived");
    let (app, mut host) = app(&folder);
    host.step(Timestamp(1)).unwrap();
    let chart = app
        .windows
        .window(app.windows.keys()[0])
        .unwrap()
        .focus()
        .unwrap();
    let source = source_bars(host.graph(), chart).expect("the sample's bars");
    assert_eq!(chart_prices(host.graph()).len(), 1);
    let schema = host.graph().output_schema(source).unwrap().clone();
    let description = NodeDescription {
        kind: "test.through".into(),
        settings: Vec::new(),
        settings_version: 0,
    };
    let graph = host.graph_mut();
    let through = graph.add_node(Box::new(Through(schema)), description);
    graph.connect(source, through.input(0)).unwrap();
    let (candles, series) = candles_of(graph, chart).unwrap();
    let mut derived = series.clone();
    derived.inputs = vec![through.output(0)];
    graph.set_series(candles, derived).unwrap();
    host.step(Timestamp(2)).unwrap();
    assert_eq!(source_bars(host.graph(), chart), None);
    assert!(chart_prices(host.graph()).is_empty());
}
