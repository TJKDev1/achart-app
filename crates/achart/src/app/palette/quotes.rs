//! The prices the palette's symbol rows show: each from the bars an open chart already holds.
//!
//! A quote reads the graph alone. It asks no catalog and no source, and so sends nothing
//! anywhere: a symbol no chart shows has no quote (engine ADR 0075's amendment for #708).

use achart_core::{ChartId, Column, ColumnValues, Graph, OutputPort};
use achart_host::catalog::EntryKind;
use achart_palette::{CatalogEntry, QuoteTrend, SymbolQuote};

use crate::charts::candles_of;
use crate::numbers::{self, Trend};

/// The bars' column a quote reads: the close.
const CLOSE: &str = "close";

/// A chart's latest price: the source plugin and symbol it shows, with the last two closes of
/// its bars and the decimals their column shows, or `None` if it fixes no number of them.
#[derive(Debug, PartialEq)]
struct ChartPrice {
    plugin: String,
    symbol: String,
    last: f64,
    previous: f64,
    decimals: Option<u8>,
}

/// The quotes of `entries` that a chart of the graph shows: the same source and symbol.
pub(super) fn quotes_for(graph: &Graph, entries: &[CatalogEntry]) -> Vec<SymbolQuote> {
    let prices = chart_prices(graph);
    entries
        .iter()
        .filter_map(|listed| {
            let EntryKind::Symbol(symbol) = &listed.entry.kind else {
                return None;
            };
            let price = prices
                .iter()
                .find(|price| price.plugin == listed.plugin_id && price.symbol == *symbol)?;
            Some(quote(price, &listed.plugin_id, &listed.entry.id))
        })
        .collect()
}

/// The latest price of each of the graph's charts whose candles read a source's bars with at
/// least two closes.
fn chart_prices(graph: &Graph) -> Vec<ChartPrice> {
    graph
        .charts()
        .filter_map(|(chart, state)| {
            let port = source_bars(graph, chart)?;
            let plugin = graph.description(port.node)?.kind.clone();
            let close = graph.output(port)?.column(CLOSE)?;
            let (last, previous) = last_two(close)?;
            Some(ChartPrice {
                plugin,
                symbol: state.symbol.clone(),
                last,
                previous,
                decimals: close.meta.precision.fixed_decimals(),
            })
        })
        .collect()
}

/// The output the candles of `chart` read, if it's a source's: a node with no inputs, whose
/// symbol is the chart's.
fn source_bars(graph: &Graph, chart: ChartId) -> Option<OutputPort> {
    let (_, candles) = candles_of(graph, chart)?;
    let port = *candles.inputs.first()?;
    graph
        .inputs(port.node)
        .is_some_and(<[_]>::is_empty)
        .then_some(port)
}

/// The last two finite values of `close` that rows hold, the last first.
fn last_two(close: &Column) -> Option<(f64, f64)> {
    let ColumnValues::F64(values) = &close.values else {
        return None;
    };
    let mut valid = (0..values.len())
        .rev()
        .filter(|&row| close.is_valid(row))
        .filter_map(|row| values.get(row).copied())
        .filter(|value| value.is_finite());
    Some((valid.next()?, valid.next()?))
}

/// The quote of the entry `entry_id` of `plugin` at `price`, with the change from the close before.
/// One from 0 has no percentage, so its change is empty.
fn quote(price: &ChartPrice, plugin: &str, entry_id: &str) -> SymbolQuote {
    let (change, trend) = if price.previous == 0.0 {
        (String::new(), Trend::Flat)
    } else {
        numbers::change((price.last - price.previous) / price.previous.abs() * 100.0)
    };
    SymbolQuote {
        plugin_id: plugin.to_owned(),
        entry_id: entry_id.to_owned(),
        price: numbers::price(price.last, price.decimals),
        change,
        trend: match trend {
            Trend::Up => QuoteTrend::Up,
            Trend::Down => QuoteTrend::Down,
            Trend::Flat => QuoteTrend::Flat,
        },
    }
}

#[cfg(test)]
mod tests;
