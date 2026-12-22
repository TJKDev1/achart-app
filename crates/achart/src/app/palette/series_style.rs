//! The colour and the line style of the series an Add draws a plugin's columns with.
//!
//! Each new line takes the next of the theme's series colours, with the dash the theme pairs with
//! it, so two averages on one chart look apart (`docs/DESIGN-SYSTEM.md` §3). The engine's add
//! gives every line the series' defaults, so the app sets the two as the series' own values, in
//! the add's undo step.

use achart_core::{ChartId, SeriesId, Setting, Settings};
use achart_desktop::{Host, LayerTarget, StackError, TargetScope, Variant};
use achart_host::SettingsCodec as _;

/// How many series colours a theme has.
const COLOURS: usize = 8;
/// The settings a line starts with, `color.series-1` and its dash.
const DEFAULTS: [(&str, &str); 2] = [("color", "{color.line}"), ("line_style", "{dash.series-1}")];

/// Gives each of `added`, new series on `chart`, the series colour the fewest others there use,
/// the first of those. A colour or a line style that isn't the line's default stays, since the
/// user chose it for every line.
///
/// # Errors
///
/// If the host refuses an edit. The series before it keep their colours.
pub(super) fn style(host: &mut Host, chart: ChartId, added: &[SeriesId]) -> Result<(), StackError> {
    for &id in added {
        let number = next_colour(&colours_on(host, chart, id));
        // The line's defaults are the first colour already.
        if number == 1 {
            continue;
        }
        let tokens = [
            format!("{{color.series-{number}}}"),
            format!("{{dash.series-{number}}}"),
        ];
        for ((field, default), token) in DEFAULTS.into_iter().zip(tokens) {
            if setting_of(host, id, field).as_deref() == Some(default) {
                set(host, id, field, token)?;
            }
        }
    }
    Ok(())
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
fn colours_on(host: &Host, chart: ChartId, except: SeriesId) -> Vec<usize> {
    series_on(host, chart)
        .into_iter()
        .filter(|&id| id != except)
        .filter_map(|id| colour_number(&setting_of(host, id, "color")?))
        .collect()
}

/// The number of the series colour `setting` names, or `None` if it names another colour.
fn colour_number(setting: &str) -> Option<usize> {
    let (_, line) = DEFAULTS[0];
    if setting == line {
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
