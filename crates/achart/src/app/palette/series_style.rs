//! The colour and the line style of the series an Add draws a plugin's columns with.
//!
//! The rule: a new line takes the series colour (`color.series-1` to `-8`) that the fewest other
//! series in its pane use, the first of those, with the dash the theme pairs with it. So two
//! averages over one price look apart, and an RSI in a pane of its own starts with the first again
//! (`docs/DESIGN-SYSTEM.md` §3). The engine's add gives every
//! line the same defaults (TJKDev1/achartengine#847), so the app sets both as the series' own
//! values, in the add's undo step.

use achart_core::{ChartId, ColumnType, PaneId, SeriesId, Setting, Settings};
use achart_desktop::{Host, LayerTarget, StackError, TargetScope, Variant};
use achart_host::SettingsCodec as _;

use crate::bundled::{LINE, OSCILLATOR};
use crate::report;

/// How many series colours a theme has.
const COLOURS: usize = 8;
/// The colour a line starts with, which is `color.series-1`.
const DEFAULT_COLOUR: &str = "{color.line}";
/// The line style a line starts with, which pairs with [`DEFAULT_COLOUR`].
const DEFAULT_DASH: &str = "{dash.series-1}";

/// Whether a series of `kind` draws an added plugin's column as a line.
pub(crate) fn is_line(kind: &str) -> bool {
    matches!(kind, LINE | OSCILLATOR)
}

/// Gives each of `added`, new series on `chart`, its colour and dash. One that isn't the line's
/// default stays, since the user chose it for every line. A failure is reported: the line still
/// draws, in the line's own colour.
pub(super) fn style(host: &mut Host, chart: ChartId, added: &[SeriesId]) {
    for (index, &id) in added.iter().enumerate() {
        // The lines after this one have no colour of their own yet.
        let uncoloured = added.get(index..).unwrap_or_default();
        let number = next_colour(&colours_beside(host, chart, id, uncoloured));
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
        let line = graph.series(id).filter(|series| is_line(&series.kind));
        let output = line.and_then(|line| line.inputs.first());
        output
            .and_then(|output| graph.inputs(output.node))
            .is_some_and(|inputs| !inputs.is_empty())
    });
    lines
}

/// An added line and the column it draws.
#[derive(Debug)]
pub(crate) struct LineColumn {
    line: SeriesId,
    column: String,
}

/// The column each added line on `chart` draws, to record before an edit that may take it.
pub(crate) fn columns_on(host: &Host, chart: ChartId) -> Vec<LineColumn> {
    added_lines(host, chart)
        .into_iter()
        .filter_map(|line| {
            let column = setting_of(host, line, "column")?;
            Some(LineColumn { line, column })
        })
        .collect()
}

/// Points each of `lines` whose column its node doesn't give, as after a reset of the column the
/// add set, at the one it drew before, or at the node's first if that is gone too.
pub(crate) fn keep_columns(host: &mut Host, lines: &[LineColumn]) {
    for LineColumn { line, column } in lines {
        let given = columns_given(host, *line);
        let reads = setting_of(host, *line, "column");
        if reads.is_some_and(|reads| given.contains(&reads)) {
            continue;
        }
        let kept = given.iter().find(|given| *given == column);
        if let Some(column) = kept.or_else(|| given.first())
            && let Err(error) = set(host, *line, "column", column.clone())
        {
            report(&format!("couldn't keep the column of {line}: {error}"));
        }
    }
}

/// The columns a line can draw of what the node of `line` gives.
fn columns_given(host: &Host, line: SeriesId) -> Vec<String> {
    let graph = host.graph();
    let output = graph.series(line).and_then(|line| line.inputs.first());
    let schema = output.and_then(|&output| graph.output_schema(output));
    schema
        .into_iter()
        .flat_map(|schema| &schema.columns)
        .filter(|column| column.column_type == ColumnType::F64)
        .map(|column| column.name.clone())
        .collect()
}

/// Gives the added lines on `chart` their colours again, after a reset took them.
pub(crate) fn restyle(host: &mut Host, chart: ChartId) {
    let lines = added_lines(host, chart);
    style(host, chart, &lines);
}

/// Whether `color` and `line_style`, a series' own values, are a pair that [`style`] gives an
/// added line, rather than ones the user chose.
pub(crate) fn is_given_pair(color: &str, line_style: &str) -> bool {
    (2..=COLOURS).any(|number| {
        color == format!("{{color.series-{number}}}")
            && line_style == format!("{{dash.series-{number}}}")
    })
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

/// The numbers of the series colours that the series in a pane of `chart` with `line`, other than
/// `except`, use.
fn colours_beside(host: &Host, chart: ChartId, line: SeriesId, except: &[SeriesId]) -> Vec<usize> {
    let panes = panes_of(host, chart, line);
    series_on(host, chart)
        .into_iter()
        .filter(|id| !except.contains(id))
        .filter(|&id| {
            panes_of(host, chart, id)
                .iter()
                .any(|pane| panes.contains(pane))
        })
        .filter_map(|id| colour_number(&setting_of(host, id, "color")?))
        .collect()
}

/// The panes of `chart` that show the series `id`.
fn panes_of(host: &Host, chart: ChartId, id: SeriesId) -> Vec<PaneId> {
    let series = host.graph().series(id);
    let placements = series.into_iter().flat_map(|series| &series.placements);
    placements
        .filter(|at| at.chart == chart)
        .map(|at| at.pane)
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
