//! Loading a chart's bars in the timeframe the user picked in the shell.
//!
//! The engine only names a chart's timeframe when a shell sets it: which setting of a source picks
//! the length of its bars is up to the source. Here that is the choice setting that answers to
//! "timeframe" ([`charts::timeframe_field`]), as in both of the app's own sources.

use achart_core::{ChartId, Setting, Settings};
use achart_desktop::{EntryError, Host, LayerTarget, TargetScope, Variant, WindowKey, Windows};
use achart_host::LayerValues;
use achart_host::catalog::{Entry, EntryKind, TimeUnit, Timeframe};
use achart_host::settings_schema::GroupRole;

use super::{AChart, settings, walk_once};
use crate::charts::{self, Bars, NotOpened, Picked};
use crate::report;
use crate::settings_ui::catalog::plugin_schema;
use crate::toast::Walk;

impl AChart {
    /// Loads the bars of `chart` in the timeframe the host just named it by, or takes the name back
    /// with a notice if its source has no such bars. The windows draw again either way.
    pub(super) fn retime(&mut self, host: &mut Host, window: WindowKey, chart: ChartId) -> bool {
        let Some(named) = host.graph().chart(chart).map(|it| it.timeframe.clone()) else {
            return false;
        };
        // Taken back first, so that the name and the bars are one step to undo.
        if let Err(error) = walk_once(host, Walk::Undo) {
            report(&format!("couldn't change the timeframe: {error}"));
            return true;
        }
        if let Err(error) = load(host, &mut self.windows, &self.bars, (window, chart), &named) {
            report(&format!("couldn't show {named}: {error}"));
            self.notices.show_passing(window, error.label());
        }
        true
    }
}

/// Loads the source that `chart` draws in `timeframe` and names the chart by it, in one undo step.
///
/// A source with a catalog opens as one of its entries does, so a chart that shares it gets one of
/// its own. Any other source changes for every chart that draws it, and [`settings::edit_and_feed`]
/// names each.
fn load(
    host: &mut Host,
    windows: &mut Windows,
    bars: &Bars,
    (window, chart): (WindowKey, ChartId),
    timeframe: &str,
) -> Result<(), NotOpened> {
    let source = charts::bars_of(host.graph(), chart).ok_or(NotOpened::NoTimeframe)?;
    let source = source.node;
    let (plugin, field) = charts::timeframe_field(host, source).ok_or(NotOpened::NoTimeframe)?;
    let value = Setting::from(timeframe);
    if field.check(Some(&value)).is_err() {
        return Err(NotOpened::NoTimeframe);
    }
    let target = LayerTarget {
        plugin: plugin.to_owned(),
        scope: TargetScope::Node(source),
        variant: Variant::All,
    };
    let field = field.name.clone();
    let entry =
        entry_in(host, &target, chart, (timeframe, &field)).ok_or(NotOpened::NoTimeframe)?;
    let picked = Picked {
        plugin: target.plugin.clone(),
        entry,
        timeframe: Some(0),
        window,
        chart,
    };
    match charts::open(host, windows, bars, &picked, &[]) {
        Err(NotOpened::Entry(EntryError::NoCatalog(_))) => {}
        opened => return opened.map(|_stays| ()),
    }
    host.graph_mut().begin_group_with_label("Timeframe changed");
    let made = settings::edit_and_feed(host, |host| {
        host.set_layer_value(&target, &field, Some(value))
            .map_err(|error| error.to_string())
    });
    host.graph_mut().end_group();
    made.map_err(NotOpened::Graph)
}

/// What `chart` shows of the source `target` as an entry of its catalog, in the one timeframe that
/// `field` names `timeframe`. `None` if that isn't how a chart names one, such as `4h`.
fn entry_in(
    host: &Host,
    target: &LayerTarget,
    chart: ChartId,
    (timeframe, field): (&str, &str),
) -> Option<Entry> {
    let (count, unit) = count_and_unit(timeframe)?;
    let own = match host.settings_layer(target) {
        Ok(Some(LayerValues::Applied(values))) => values,
        _ => Settings::new(),
    };
    // An entry holds only inputs, and the source keeps the rest.
    let groups = plugin_schema(host, &target.plugin)?.groups.iter();
    let settings = groups
        .filter(|group| group.role == GroupRole::Inputs)
        .flat_map(|group| &group.fields)
        .filter_map(|field| Some((&field.name, own.get(&field.name)?)))
        .fold(Settings::new(), |kept, (name, value)| {
            kept.with(name, value.clone())
        });
    let symbol = host.graph().chart(chart)?.symbol.clone();
    Some(Entry {
        id: target.plugin.clone(),
        title: target.plugin.clone(),
        detail: String::new(),
        kind: if symbol.is_empty() {
            EntryKind::Metric
        } else {
            EntryKind::Symbol(symbol)
        },
        settings,
        timeframes: vec![Timeframe {
            count,
            unit,
            settings: Settings::new().with(field, timeframe),
        }],
    })
}

/// What `timeframe` says as a chart names it ([`Timeframe::chart_timeframe`]).
fn count_and_unit(timeframe: &str) -> Option<(u32, TimeUnit)> {
    let (at, unit) = timeframe.char_indices().last()?;
    let unit = match unit {
        't' => TimeUnit::Ticks,
        's' => TimeUnit::Seconds,
        'm' => TimeUnit::Minutes,
        'h' => TimeUnit::Hours,
        'd' => TimeUnit::Days,
        'w' => TimeUnit::Weeks,
        'M' => TimeUnit::Months,
        _ => return None,
    };
    let count = timeframe.get(..at)?.parse().ok()?;
    (count > 0).then_some((count, unit))
}

#[cfg(test)]
mod tests;
