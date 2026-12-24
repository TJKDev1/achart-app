//! Loading a chart's bars in the timeframe the user picked in the shell.
//!
//! The engine only names a chart's timeframe when a shell sets it: which setting of a source picks
//! the length of its bars is up to the source. Here that is the choice setting that answers to
//! "timeframe" ([`charts::timeframe_field`]), as in both of the app's own sources.

use achart_core::{ChartId, NodeId, Owner, Setting, Settings};
use achart_desktop::{
    EntryError, Host, LayerTarget, Subject, TargetScope, Variant, WindowKey, Windows,
};
use achart_host::catalog::{Entry, EntryKind, Timeframe};
use achart_host::manifest::valid_id;
use achart_host::settings_schema::{FieldKind, GroupRole};
use achart_host::{Command, LayerValues};

use super::{AChart, settings, walk_once};
use crate::charts::{self, Bars, NotOpened, Picked, count_and_unit};
use crate::report;
use crate::settings_ui::catalog::plugin_schema;
use crate::toast::Walk;

/// The prefix of the commands that tell the shell which timeframes each source has. The source's
/// plugin and the timeframe follow it, as in `chart.timeframe.src.kraken.4h`, and the title is the
/// source's name, which is all a shell knows of a chart's source.
///
/// Nobody runs them: the View has no such list, and this can go once it does (achartengine#1050). Until
/// then:
///
/// - a timeframe whose name no command's id can hold is left out, such as a month as `1M`;
/// - `60m` and `1h` are two timeframes if a source has both, though their bars are the same;
/// - another shell that lists every command it gets lists these too, and running one does nothing.
const TIMEFRAME_COMMAND: &str = "chart.timeframe.";
/// The command that says the app lists its sources' timeframes, also when no source has any. Without
/// it a shell offers timeframes of its own.
const LISTS_TIMEFRAMES: &str = "chart.timeframe";

/// [`LISTS_TIMEFRAMES`] and a command for each timeframe of each loaded source ([`TIMEFRAME_COMMAND`]),
/// for the shell alone.
pub(super) fn timeframe_commands(host: &Host) -> Vec<Command> {
    let sources = host.settings_schemas().filter_map(|(plugin, schema)| {
        let field = schema.fields().find(|field| charts::is_timeframe(field))?;
        let FieldKind::Choice { options, .. } = &field.kind else {
            return None;
        };
        Some((plugin, options))
    });
    let listed = sources.flat_map(|(plugin, options)| {
        // The name the View gives a chart's source, which is the plugin's id if it declares none.
        let manifest = host.manifest(plugin);
        let name = manifest.map_or(plugin, |manifest| manifest.display_name());
        options.iter().filter_map(move |option| {
            let id = format!("{TIMEFRAME_COMMAND}{plugin}.{}", option.value);
            valid_id(&id).then(|| Command::new(id, name))
        })
    });
    std::iter::once(Command::new(LISTS_TIMEFRAMES, "Timeframes"))
        .chain(listed)
        .collect()
}

impl AChart {
    /// Loads the bars of `chart` in the timeframe the host just named it by, or takes the name back
    /// with a notice if its source has no such bars. The windows draw again either way.
    ///
    /// It takes back the host's latest step, so it counts on that step being the name's. A shell that
    /// sets two timeframes in one event would have the second taken back for the first. No shell does,
    /// and once engine #1050 lands the host asks before it names.
    pub(super) fn retime(&mut self, host: &mut Host, window: WindowKey, chart: ChartId) -> bool {
        let Some(named) = host.graph().chart(chart).map(|it| it.timeframe.clone()) else {
            return false;
        };
        // Taken back first, so that the name and the bars are one step to undo. While the chart still
        // has the name nothing may load: that would pass for a new symbol, which its link group follows.
        let taken_back = walk_once(host, Walk::Undo).map_err(|error| {
            NotOpened::Graph(format!("the timeframe's name can't be taken back: {error}"))
        });
        let loaded = taken_back.and_then(|_| {
            let chart = (window, chart);
            load(host, &mut self.windows, &self.bars, chart, &named)
        });
        if let Err(error) = loaded {
            report(&format!("couldn't show {named}: {error}"));
            self.notices.show_passing(window, error.label());
        }
        // Whatever failed, the chart never says another timeframe than its bars have.
        charts::tidy_names(host);
        true
    }
}

/// Loads the source that `chart` draws in `timeframe` and names the chart by it, in one undo step.
///
/// A source with a catalog opens as one of its entries does. Either way a chart that shares its
/// source gets one of its own first, so the others keep their bars.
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
    let target = own_layer(plugin, source);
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
    let made = own_source(host, windows, bars, (window, chart), &target).and_then(|source| {
        settings::edit_and_feed(host, |host| {
            host.set_layer_value(&own_layer(&target.plugin, source), &field, Some(value))
                .map_err(|error| error.to_string())
        })?;
        // A chart that had no name gets it, though its bars stay as they were.
        charts::name_timeframes(host, &[chart])
    });
    if let Err(error) = made {
        charts::try_abandon(host, windows)
            .map_err(|undo| NotOpened::Graph(format!("{error}, and its edits stay: {undo}")))?;
        return Err(NotOpened::Graph(error));
    }
    host.graph_mut().end_group();
    Ok(())
}

/// The settings that only `node` has, a node of `plugin`.
fn own_layer(plugin: &str, node: NodeId) -> LayerTarget {
    LayerTarget {
        plugin: plugin.to_owned(),
        scope: TargetScope::Node(node),
        variant: Variant::All,
    }
}

/// The source that `chart` alone draws: the one whose own settings are `shared`, or a copy of it if
/// another chart draws that too. If `chart` owned the shared one, the first of the others owns it from
/// then on. The engine does all this only for an entry of a catalog.
fn own_source(
    host: &mut Host,
    windows: &Windows,
    bars: &Bars,
    (window, chart): (WindowKey, ChartId),
    shared: &LayerTarget,
) -> Result<NodeId, String> {
    let before = charts::bars_of(host.graph(), chart).ok_or("the chart draws no bars")?;
    let source = before.node;
    let draws = |&other: &ChartId| {
        let drawn = charts::bars_of(host.graph(), other);
        other != chart && drawn.is_some_and(|bars| bars.node == source)
    };
    let other = host.graph().charts().map(|(other, _)| other).find(draws);
    let Some(other) = other else {
        return Ok(source);
    };
    let layout = windows
        .window(window)
        .and_then(|window| window.layout()?.chart(chart))
        .ok_or("the chart isn't in its window")?;
    let settings = host.graph().description(source);
    let settings = settings.map(|it| it.settings.clone()).unwrap_or_default();
    let yours = charts::your_defaults(host, &shared.plugin);
    let copy = host
        .add_node(&shared.plugin, settings, yours.as_your_defaults())
        .map_err(|error| error.to_string())?;
    host.set_owner(Subject::Node(copy), Some(Owner::Chart(chart)))
        .map_err(|error| error.to_string())?;
    if let Ok(Some(LayerValues::Applied(own))) = host.settings_layer(shared) {
        host.set_settings_layer(&own_layer(&shared.plugin, copy), &own)
            .map_err(|error| error.to_string())?;
    }
    charts::show_bars(host.graph_mut(), bars, chart, layout, copy)?;
    if host.graph().owner(source) == Some(Owner::Chart(chart)) {
        host.set_owner(Subject::Node(source), Some(Owner::Chart(other)))
            .map_err(|error| error.to_string())?;
    }
    charts::feed_readers(host, chart, Some(before));
    Ok(copy)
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
    // An entry holds only inputs. Opening it replaces the source's own settings, so the others, such
    // as how it looks, go back to their defaults. Neither of the app's sources has any others.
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

#[cfg(test)]
mod tests;
