use achart_core::{Graph, LayerScope, NodeId, Setting, Settings, SettingsLayer};
use achart_host::{MAX_LAYER_BYTES, SettingsCodec as _};

use super::{Item, LAYER, List, VERSION, fits_a_layer, read, write};
use crate::watchlist::tests::entry;
use crate::watchlist::{Listed, NotAdded};

fn listed(symbol: &str) -> Item {
    Item::Listed(Listed::new("src.kraken", &entry(symbol)).unwrap())
}

/// The settings the graph's layer holds.
fn kept(graph: &Graph) -> Settings {
    Settings::decode(&graph.layer(LAYER).unwrap().values).unwrap()
}

/// A graph whose layer of `version` holds `values`.
fn holding(version: u32, values: Vec<u8>) -> Graph {
    let mut graph = Graph::new();
    let layer = SettingsLayer {
        scope: LayerScope::Workspace,
        version,
        values,
    };
    graph.set_layer(LAYER.to_vec(), layer).unwrap();
    graph
}

#[test]
fn a_list_reads_back_in_order() {
    let mut graph = Graph::new();
    assert_eq!(read(&graph), Ok(List::default()), "none yet");
    let list = List {
        items: ["B", "A", "C"].map(listed).into(),
        dropped: [(NodeId::from_index(9), "src.gone".to_owned())].into(),
        ..List::default()
    };
    write(&mut graph, &list).unwrap();
    assert_eq!(read(&graph), Ok(list));
    let kept = kept(&graph);
    assert_eq!(kept.str("001.symbol"), Ok("A"), "in plain fields");
    assert_eq!(kept.str("dropped.9"), Ok("src.gone"));
}

#[test]
fn what_doesnt_read_is_written_back_as_it_was() {
    let mut graph = Graph::new();
    let list = List {
        items: ["A", "B", "A"].map(listed).into(),
        ..List::default()
    };
    write(&mut graph, &list).unwrap();
    let values = kept(&graph)
        .with("001.symbol", 7_i64)
        .with("001.feed", 3_i64)
        .with("001.future", "x")
        .with("dropped.x", "odd")
        .with("dropped.4", 4_i64)
        .with("12.symbol", "short")
        .with("sort", "price");
    let mut graph = holding(VERSION, values.encode().unwrap());
    let mut list = read(&graph).unwrap();
    let symbols: Vec<_> = list.symbols().map(Listed::symbol).collect();
    assert_eq!(
        symbols,
        ["A"],
        "the damaged one and the repeat aren't shown"
    );
    assert_eq!(list.items.len(), 3);
    write(&mut graph, &list).unwrap();
    assert_eq!(kept(&graph), values, "all of it is still there");

    list.items.push(listed("C"));
    assert!(list.take("A").is_some());
    write(&mut graph, &list).unwrap();
    let kept = kept(&graph);
    assert_eq!(
        kept.get("000.symbol"),
        Some(&Setting::Int(7)),
        "moved up whole"
    );
    assert_eq!(kept.str("000.future"), Ok("x"));
    assert_eq!(kept.str("001.symbol"), Ok("A"), "the repeat reads now");
    assert_eq!(kept.str("002.symbol"), Ok("C"));
    assert_eq!(kept.str("sort"), Ok("price"));
}

#[test]
fn a_newer_or_damaged_list_reads_as_neither_empty_nor_full() {
    let empty = Settings::new().encode().unwrap();
    assert!(read(&holding(VERSION, empty.clone())).is_ok());
    assert_eq!(
        read(&holding(VERSION + 1, empty)),
        Err(NotAdded::Unreadable)
    );
    let damaged = holding(VERSION, b"not settings".to_vec());
    assert_eq!(read(&damaged), Err(NotAdded::Unreadable));
}

#[test]
fn a_list_too_large_for_a_layer_is_full() {
    assert!(
        fits_a_layer(MAX_LAYER_BYTES),
        "the largest the engine reads"
    );
    assert!(!fits_a_layer(MAX_LAYER_BYTES + 1), "one byte more");
    let mut graph = Graph::new();
    let mut wide = entry("A");
    wide.title = "x".repeat(MAX_LAYER_BYTES);
    let list = List {
        items: vec![Item::Listed(Listed::new("src.kraken", &wide).unwrap())],
        ..List::default()
    };
    assert_eq!(write(&mut graph, &list), Err(NotAdded::Full));
    assert!(graph.layer(LAYER).is_none(), "nothing kept");
}
