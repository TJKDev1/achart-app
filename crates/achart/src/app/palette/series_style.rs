//! The colour and the line style of the series an Add draws a plugin's columns with.
//!
//! The rule: a new line takes the series colour (`color.series-1` to `-8`) that the fewest other
//! series on its chart use, the first of those, with the dash the theme pairs with it. So two
//! averages on one chart look apart (`docs/DESIGN-SYSTEM.md` §3). The engine's add gives every
//! line the same defaults (TJKDev1/achartengine#847), so the app sets both as the series' own
//! values, in the add's undo step.

use achart_core::{ChartId, ColumnType, SeriesId, Setting, Settings};
use achart_desktop::{Host, LayerTarget, StackError, TargetScope, Variant};
use achart_host::SettingsCodec as _;

use crate::bundled::LINE;
use crate::report;

/// How many series colours a theme has.
const COLOURS: usize = 8;
/// The colour a line starts with, which is `color.series-1`.
const DEFAULT_COLOUR: &str = "{color.line}";
/// The line style a line starts with, which pairs with [`DEFAULT_COLOUR`].
const DEFAULT_DASH: &str = "{dash.series-1}";

/// Gives each of `added`, new series on `chart`, its colour and dash. One that isn't the line's
/// default stays, since the user chose it for every line. A failure is reported: the line still
/// draws, in the line's own colour.
pub(super) fn style(host: &mut Host, chart: ChartId, added: &[SeriesId]) {
    for (index, &id) in added.iter().enumerate() {
        // The lines after this one have no colour of their own yet.
        let uncoloured = added.get(index..).unwrap_or_default();
        let number = next_colour(&colours_on(host, chart, uncoloured));
        if let Err(error) = set_colour(host, id, number) {
            report(&format!("couldn't colour {id}: {error}"));
        }
    }
}

/// Gives the series `id` the series colour `number` and its dash.
fn set_colour(host: &mut Host, id: SeriesId, number: usize) -> Result<(), StackError> {
    // The line's defaults are the first colour already.
    if number == 1 {
        return Ok(());
    }
    for (field, default, token) in [
        (
            "color",
            DEFAULT_COLOUR,
            format!("{{color.series-{number}}}"),
        ),
        (
            "line_style",
            DEFAULT_DASH,
            format!("{{dash.series-{number}}}"),
        ),
    ] {
        if setting_of(host, id, field).as_deref() == Some(default) {
            set(host, id, field, token)?;
        }
    }
    Ok(())
}

/// The lines on `chart` that draw what a node works out, rather than a source's bars.
fn added_lines(host: &Host, chart: ChartId) -> Vec<SeriesId> {
    let graph = host.graph();
    let mut lines = series_on(host, chart);
    lines.retain(|&id| {
        let line = graph.series(id).filter(|series| series.kind == LINE);
        let output = line.and_then(|line| line.inputs.first());
        output
            .and_then(|output| graph.inputs(output.node))
            .is_some_and(|inputs| !inputs.is_empty())
    });
    lines
}

/// Points each added line on `chart` whose column its node doesn't give, as after a reset of the
/// column the add set, at the first one the node gives.
pub(crate) fn keep_columns(host: &mut Host, chart: ChartId) {
    for id in added_lines(host, chart) {
        let graph = host.graph();
        let output = graph.series(id).and_then(|line| line.inputs.first());
        let schema = output.and_then(|&output| graph.output_schema(output));
        let columns: Vec<String> = schema
            .into_iter()
            .flat_map(|schema| &schema.columns)
            .filter(|column| column.column_type == ColumnType::F64)
            .map(|column| column.name.clone())
            .collect();
        let reads = setting_of(host, id, "column");
        if let Some(first) = columns.first()
            && reads.is_none_or(|column| !columns.contains(&column))
            && let Err(error) = set(host, id, "column", first.clone())
        {
            report(&format!("couldn't keep the column of {id}: {error}"));
        }
    }
}

/// Gives the added lines on `chart` their colours again, after a reset took them.
pub(crate) fn restyle(host: &mut Host, chart: ChartId) {
    let lines = added_lines(host, chart);
    style(host, chart, &lines);
}

/// The series on `chart`, in order.
pub(super) fn series_on(host: &Host, chart: ChartId) -> Vec<SeriesId> {
    let graph = host.graph();
    graph
        .series_in_order()
        .filter(|(_, series)| series.placements.iter().any(|at| at.chart == chart))
        .map(|(id, _)| id)
        .collect()
}

/// The numbers of the series colours that the series on `chart` other than `except` use.
fn colours_on(host: &Host, chart: ChartId, except: &[SeriesId]) -> Vec<usize> {
    series_on(host, chart)
        .into_iter()
        .filter(|id| !except.contains(id))
        .filter_map(|id| colour_number(&setting_of(host, id, "color")?))
        .collect()
}

/// The number of the series colour `setting` names, or `None` if it names another colour.
fn colour_number(setting: &str) -> Option<usize> {
    if setting == DEFAULT_COLOUR {
        return Some(1);
    }
    let number = setting
        .strip_prefix("{color.series-")?
        .strip_suffix('}')?
        .parse()
        .ok()?;
    (1..=COLOURS).contains(&number).then_some(number)
}

/// The number of the colour that `used` holds the fewest times, the lowest of those.
fn next_colour(used: &[usize]) -> usize {
    (1..=COLOURS)
        .min_by_key(|number| used.iter().filter(|&other| other == number).count())
        .unwrap_or(1)
}

/// The text setting `field` of the series `id`, as it draws now.
fn setting_of(host: &Host, id: SeriesId, field: &str) -> Option<String> {
    let settings = Settings::decode(&host.graph().series(id)?.settings).ok()?;
    settings.str(field).ok().map(str::to_owned)
}

/// Sets `field` of the series `id` to `token`, as the series' own value.
fn set(host: &mut Host, id: SeriesId, field: &str, token: String) -> Result<(), StackError> {
    let Some(series) = host.graph().series(id) else {
        return Ok(());
    };
    let own = LayerTarget {
        plugin: series.kind.clone(),
        scope: TargetScope::Series(id),
        variant: Variant::All,
    };
    host.set_layer_value(&own, field, Some(Setting::Str(token)))
}

#[cfg(test)]
mod tests;
