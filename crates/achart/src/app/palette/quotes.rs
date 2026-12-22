//! The prices the palette's symbol rows show: each from the bars an open chart already holds.
//!
//! A quote reads the graph alone. It asks no catalog and no source, and so sends nothing
//! anywhere: a symbol no chart shows has no quote (engine ADR 0075's amendment for #708).

use achart_core::{ChartId, Column, ColumnValues, Graph, OutputPort};
use achart_host::catalog::EntryKind;
use achart_palette::{CatalogEntry, QuoteTrend, SymbolQuote};

use crate::charts::candles_of;

/// The bars' column a quote reads: the close.
const CLOSE: &str = "close";
/// The decimals of a change in percent: `+2.14%`.
const PERCENT_DECIMALS: usize = 2;

/// A chart's latest price: the source plugin and symbol it shows, with the last two closes of
/// its bars and the decimals their column shows, or `None` for as many as each needs.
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

/// The quote of the entry `entry_id` of `plugin` at `price`.
fn quote(price: &ChartPrice, plugin: &str, entry_id: &str) -> SymbolQuote {
    let (change, trend) = change(price.last, price.previous);
    SymbolQuote {
        plugin_id: plugin.to_owned(),
        entry_id: entry_id.to_owned(),
        price: grouped(price.last, price.decimals),
        change,
        trend,
    }
}

/// The change from `previous` to `last` in percent, as `+2.14%` or `−0.31%`, with which way it
/// went. A previous close of 0 has no percentage, so the change shows empty.
fn change(last: f64, previous: f64) -> (String, QuoteTrend) {
    let trend = if last > previous {
        QuoteTrend::Up
    } else if last < previous {
        QuoteTrend::Down
    } else {
        QuoteTrend::Flat
    };
    if previous == 0.0 {
        return (String::new(), trend);
    }
    let percent = (last / previous - 1.0) * 100.0;
    let sign = if trend == QuoteTrend::Down {
        '\u{2212}'
    } else {
        '+'
    };
    (
        format!("{sign}{:.PERCENT_DECIMALS$}%", percent.abs()),
        trend,
    )
}

/// `value` with `decimals` decimals, or as many as it needs, and its thousands grouped by
/// commas: `67,412.50`. A negative value starts with a minus sign.
fn grouped(value: f64, decimals: Option<u8>) -> String {
    let text = match decimals {
        Some(decimals) => format!("{:.*}", usize::from(decimals), value.abs()),
        None => format!("{}", value.abs()),
    };
    let (whole, fraction) = text
        .split_once('.')
        .map_or((text.as_str(), None), |(whole, fraction)| {
            (whole, Some(fraction))
        });
    let mut out = String::new();
    if value.is_sign_negative() && text.bytes().any(|byte| (b'1'..=b'9').contains(&byte)) {
        out.push('\u{2212}');
    }
    for (index, digit) in whole.chars().enumerate() {
        if index > 0 && (whole.len() - index) % 3 == 0 {
            out.push(',');
        }
        out.push(digit);
    }
    if let Some(fraction) = fraction {
        out.push('.');
        out.push_str(fraction);
    }
    out
}

#[cfg(test)]
mod tests;
