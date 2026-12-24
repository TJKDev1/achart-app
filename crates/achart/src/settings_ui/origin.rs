//! The card a changed value's dot opens: where the value was set, what it covers, Reset, and the
//! charts it can be moved to (`docs/SETTINGS.md` §6).

use std::collections::BTreeSet;

use achart_core::{ChartId, Owner, Setting, Settings};
use achart_desktop::{FormWithoutNode, Host, LayerTarget, Subject, TargetScope, Variant};
use achart_draw::text::Measure;
use achart_draw::theme::{LengthToken, Lengths, Theme};
use achart_draw::{Command, Paint, Rect};
use achart_host::settings_schema::{Field, FieldKind};
use achart_host::{FormEntry, LayerValues, Resolved, Source, View};
use achart_ui::{Card, CardPlace};

use super::EditTarget;
use super::catalog::{
    ALL_CHARTS, APP_PLACE, changed_value, defaults_label, format_setting, layer_field_value,
    layer_reset, named_stack_labels, own_place,
};
use super::layout::card_rule;
use super::pages::{rules_on, your_defaults};
use super::views::{first_action, origin_tree};

/// An open card.
#[derive(Debug)]
pub(super) struct OriginCard {
    /// The field whose dot opened it.
    pub(super) field: String,
    /// Where the dot is, in the window.
    pub(super) anchor: Rect,
    pub(super) card: Card,
    /// Whether a key opened it, which gives its first action the focus once it is drawn.
    pub(super) by_key: bool,
}

impl OriginCard {
    pub(super) fn new(field: String, anchor: Rect, by_key: bool) -> Self {
        Self {
            field,
            anchor,
            card: Card::new(),
            by_key,
        }
    }

    /// Draws the card, which says `origin`, inside `room`, with a line across it before its
    /// actions if it has any.
    pub(super) fn draw(
        &mut self,
        origin: &Origin,
        room: Rect,
        theme: &Theme,
        (lengths, measure): (&Lengths, &dyn Measure),
    ) -> Vec<Command> {
        let first = first_action(origin);
        if std::mem::take(&mut self.by_key) {
            self.card.ui_mut().set_focus(first);
        }
        let place = CardPlace {
            anchor: under_row(self.anchor, lengths),
            room,
        };
        let tree = origin_tree(origin);
        let frame = self.card.view(&tree, place, lengths, measure);
        let first = first.and_then(|key| self.card.ui_mut().rect_of(&tree, key, lengths, measure));
        // The engine's card has no line past its padding, and says where its widgets start only in
        // the first clip among its commands, which holds them.
        let widgets = frame.commands.iter().find_map(|command| {
            let Command::Clip { offset, .. } = command else {
                return None;
            };
            Some(offset.y)
        });
        let line = widgets.zip(first).map(|(top, first)| {
            let above = lengths.length(LengthToken::SmallSpace);
            card_rule(theme, frame.rect, (top + first.y - above).round())
        });
        let mut commands = frame.commands;
        commands.extend(line.into_iter().flatten());
        commands
    }
}

/// Where the card of the dot in `dot` opens from: beside the dot, and as tall as its row, so the
/// card is under the setting's name and leaves the whole row in sight.
fn under_row(dot: Rect, lengths: &Lengths) -> Rect {
    let small = lengths.length(LengthToken::SmallSpace);
    let height = lengths.length(LengthToken::ControlHeight) + 2.0 * small;
    Rect {
        x: dot.x + dot.width + small,
        y: dot.y + (dot.height - height) / 2.0,
        width: 0.0,
        height,
    }
}

/// What a card says about a value a layer set.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Origin {
    /// Where it was set, such as "Set for all charts".
    pub(crate) set: String,
    /// The value, the next one it covers unless that is the default, and the default.
    pub(crate) values: Vec<OriginValue>,
    /// What Reset takes the value away from, or `None` if a preset set it.
    pub(crate) reset: Option<EditTarget>,
    /// The places it can go instead, from the most charts to the fewest.
    pub(crate) moves: Vec<Move>,
}

/// Moves a value to your defaults: those for all charts, or for a symbol, with or without a
/// timeframe. The layer it was set in no longer holds it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Move {
    pub(crate) from: LayerTarget,
    /// Which of your defaults get it.
    pub(crate) to: Variant,
    pub(crate) field: String,
    pub(crate) value: Setting,
}

impl Move {
    /// What the card calls it, such as "Use on all charts" or "Only BTC 1h charts".
    pub(super) fn label(&self) -> String {
        match &self.to {
            Variant::All => format!("Use on {}", lower_first(ALL_CHARTS)),
            Variant::Symbol(_) | Variant::Timeframe(_) | Variant::Both { .. } => {
                format!("Only {}", defaults_label(&self.to))
            }
        }
    }

    /// What its toast says, such as "Now on all charts" or "Now only BTC 1h charts".
    pub(crate) fn toast(&self) -> String {
        match &self.to {
            Variant::All => format!("Now on {}", lower_first(ALL_CHARTS)),
            Variant::Symbol(_) | Variant::Timeframe(_) | Variant::Both { .. } => {
                format!("Now only {}", defaults_label(&self.to))
            }
        }
    }
}

/// One value in a card.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct OriginValue {
    pub(crate) label: String,
    pub(crate) text: String,
    /// The colour a colour field's value is.
    pub(crate) paint: Option<Paint>,
}

impl OriginValue {
    fn new(label: impl Into<String>, field: &Field, value: &Setting) -> Self {
        let paint = match (&field.kind, value) {
            (FieldKind::Colour { .. }, Setting::Str(text)) => Paint::from_setting(text),
            _ => None,
        };
        Self {
            label: label.into(),
            text: format_setting(field, value),
            paint,
        }
    }
}

/// The layers a card reads a value from: those of a stack, from the bottom, and what they set.
struct Layers<'a> {
    stack: &'a [LayerTarget],
    resolved: &'a Resolved,
}

impl Layers<'_> {
    /// Where your defaults for `variant` are among the layers, or `None` if nothing here reads them.
    fn place_of(&self, variant: &Variant) -> Option<usize> {
        self.stack
            .iter()
            .position(|layer| layer.scope == TargetScope::Defaults && layer.variant == *variant)
    }

    /// Whether a value of `field` can go from the layer at `from` to your defaults for `to`, as far
    /// as this chart goes: it reads the place, and no layer between the two holds a value, which
    /// would cover the moved one. Your default for all charts may be there already and is replaced,
    /// as "Use on all charts" says. What the rules of your defaults lose is for [`Rules`].
    fn can_move(&self, field: &Field, from: usize, to: &Variant) -> bool {
        if self.stack.get(from).is_some_and(is_yours_for_all) {
            return self.can_narrow(field, to);
        }
        let mut setters = self.resolved.setters(&field.name).iter().copied();
        self.place_of(to)
            .is_some_and(|place| !setters.any(|setter| place < setter && setter < from))
    }

    /// As [`can_move`](Self::can_move), for your default for all charts and the rule `to`. A rule
    /// that holds a value for this chart already takes its place.
    fn can_narrow(&self, field: &Field, to: &Variant) -> bool {
        let mut setters = self.resolved.setters(&field.name).iter().copied();
        self.place_of(to).is_some() && !setters.any(|setter| self.is_rule(setter))
    }

    fn is_rule(&self, index: usize) -> bool {
        self.stack.get(index).is_some_and(|layer| {
            layer.scope == TargetScope::Defaults && layer.variant != Variant::All
        })
    }
}

/// Your defaults for a plugin that hold a value of one field, in the two places a move writes: the
/// preferences file and this workspace's copy of it. They differ once another workspace changed the
/// file.
struct Rules {
    /// The defaults for all charts, one from each place that has one.
    for_all: Vec<Setting>,
    /// The rules with a value, in either place.
    held: Vec<Variant>,
}

impl Rules {
    /// The rules of `plugin` that hold a value of `field`. The engine lists those of the file but
    /// not those of the copy, so of the copy these are the rules for a timeframe that the file or an
    /// open chart names. What the copy holds for this chart is in its [`Layers`].
    fn of(host: &Host, plugin: &str, field: &str) -> Self {
        let file = crate::charts::your_defaults(host, plugin);
        let in_file = file.variants.iter();
        let mut held: Vec<Variant> = in_file
            .filter(|(_, values)| values.get(field).is_some())
            .map(|(rule, _)| rule.clone())
            .collect();
        let shown = host.graph().charts().map(|(_, chart)| &chart.timeframe);
        let named = file.variants.iter().filter_map(|(rule, _)| match rule {
            Variant::Timeframe(timeframe) => Some(timeframe),
            Variant::All | Variant::Symbol(_) | Variant::Both { .. } => None,
        });
        let timeframes: BTreeSet<&String> = shown.chain(named).collect();
        let in_copy = timeframes
            .into_iter()
            .filter(|timeframe| !timeframe.is_empty());
        held.extend(in_copy.cloned().map(Variant::Timeframe).filter(|rule| {
            let layer = LayerTarget {
                variant: rule.clone(),
                ..your_defaults(plugin)
            };
            value_in(host, &layer, field).is_some()
        }));
        let in_file = file.values.get(field).cloned();
        let for_all = in_file.into_iter();
        Self {
            for_all: for_all
                .chain(value_in(host, &your_defaults(plugin), field))
                .collect(),
            held,
        }
    }

    /// Whether a value of a chart can go to `to` without replacing the value of a rule, or taking
    /// charts from one that the move doesn't name: a rule for a symbol goes before every rule for a
    /// timeframe. "Only BTC 1h charts" does name the charts it takes from a rule for either.
    fn let_in(&self, to: &Variant) -> bool {
        !self.held.iter().any(|rule| {
            rule == to || matches!((rule, to), (Variant::Timeframe(_), Variant::Symbol(_)))
        })
    }

    /// As [`let_in`](Self::let_in), for `value`, your default for all charts, which the rule `to`
    /// gets. The move takes the default out of both places, so neither may have another, and no
    /// rule may show on the charts of `to` in its place.
    fn let_narrow(&self, value: &Setting, to: &Variant) -> bool {
        let is_the_only = self.for_all.iter().all(|own| own == value);
        let shows_there = |rule: &Variant| {
            let Variant::Both { symbol, timeframe } = to else {
                return false;
            };
            *rule == Variant::Symbol(symbol.clone())
                || *rule == Variant::Timeframe(timeframe.clone())
        };
        is_the_only && self.let_in(to) && !self.held.iter().any(shows_there)
    }
}

/// The value the layer `target` holds for `field`.
fn value_in(host: &Host, target: &LayerTarget, field: &str) -> Option<Setting> {
    match host.settings_layer(target) {
        Ok(Some(LayerValues::Applied(values))) => values.get(field).cloned(),
        Ok(Some(LayerValues::Newer(_) | LayerValues::Unreadable) | None) | Err(_) => None,
    }
}

/// Whether `layer` is your defaults for all charts.
fn is_yours_for_all(layer: &LayerTarget) -> bool {
    layer.scope == TargetScope::Defaults && layer.variant == Variant::All
}

/// Where the value `entry` shows on the page of `plugin`'s values for every chart was set, or
/// `None` if it's the default. It can move to a rule for `chart`.
pub(super) fn of_defaults(
    host: &Host,
    chart: Option<ChartId>,
    plugin: &str,
    entry: &FormEntry<'_>,
) -> Option<Origin> {
    if !entry.own {
        return None;
    }
    let field = entry.field;
    Some(Origin {
        set: set_for(ALL_CHARTS),
        values: vec![
            OriginValue::new("Value", field, &entry.value),
            OriginValue::new("Default", field, &field.default_value()),
        ],
        reset: Some(EditTarget::Plugin {
            plugin: plugin.to_owned(),
            field: field.name.clone(),
        }),
        moves: chart.map_or_else(Vec::new, |chart| {
            narrowed(host, chart, plugin, field, &entry.value)
        }),
    })
}

/// What the card says of the app's own setting `field`, whose saved ones are `values`, or `None` if
/// it isn't changed.
pub(super) fn of_app(field: &Field, values: &Settings) -> Option<Origin> {
    let value = changed_value(field, values)?;
    Some(Origin {
        set: set_for(APP_PLACE),
        values: vec![
            OriginValue::new("Value", field, value),
            OriginValue::new("Default", field, &field.default_value()),
        ],
        reset: Some(EditTarget::App {
            field: field.name.clone(),
        }),
        moves: Vec::new(),
    })
}

/// The moves of `value`, your default of `field` for all charts, to a rule for `chart`. The plugin
/// may have nothing on the chart, so the rules are those a new object of it would have there.
fn narrowed(
    host: &Host,
    chart: ChartId,
    plugin: &str,
    field: &Field,
    value: &Setting,
) -> Vec<Move> {
    let from = your_defaults(plugin);
    let saved = crate::charts::your_defaults(host, plugin);
    let request = FormWithoutNode {
        plugin,
        owner: Some(Owner::Chart(chart)),
        your_defaults: saved.as_your_defaults(),
        target: &from,
    };
    let Ok(form) = host.form_without_node(&request, View::Full, None) else {
        return Vec::new();
    };
    let layers = Layers {
        stack: &form.stack,
        resolved: &form.resolved,
    };
    let rules = Rules::of(host, plugin, &field.name);
    rules_on(host, Some(chart), plugin)
        .into_iter()
        .filter(|to| layers.can_narrow(field, to) && rules.let_narrow(value, to))
        .map(|to| Move {
            from: from.clone(),
            to,
            field: field.name.clone(),
            value: value.clone(),
        })
        .collect()
}

/// The page of an object, whose values a card is about.
#[derive(Clone, Copy)]
pub(super) struct ObjectPage<'a> {
    pub(super) host: &'a Host,
    /// The chart Settings is about, whose symbol and timeframe a value can narrow to.
    pub(super) chart: Option<ChartId>,
    pub(super) subject: Subject,
    /// The subject's layers, from the bottom.
    pub(super) stack: &'a [LayerTarget],
    /// The index in `stack` of the layer the page changes.
    pub(super) target: usize,
}

/// Where the value `entry` shows on `page` was set, or `None` if it's the default.
pub(super) fn of_subject(page: ObjectPage<'_>, entry: &FormEntry<'_>) -> Option<Origin> {
    let ObjectPage {
        host,
        subject,
        stack,
        target,
        ..
    } = page;
    let index = match entry.source {
        _ if entry.own => target,
        Source::Layer(index) => index,
        Source::Base => return None,
    };
    let layer = stack.get(index)?;
    let resolved = host.resolve_settings(subject).ok()?;
    let labels = named_stack_labels(host, stack);
    let field = entry.field;
    // A layer above may set the value the form shows, but the card is about this one's.
    let value = layer_field_value(&resolved, index, field);
    let mut values = vec![OriginValue::new("Value", field, &value)];
    let setters = resolved.setters(&field.name);
    if let Some(&below) = setters.iter().find(|&&setter| setter < index) {
        let label = labels.get(below).cloned().unwrap_or_default();
        let value = layer_field_value(&resolved, below, field);
        values.push(OriginValue::new(label, field, &value));
    }
    values.push(OriginValue::new("Default", field, &field.default_value()));
    let label = labels.get(index)?;
    let moves = moves_from(page, index, &resolved, (field, &value));
    Some(Origin {
        set: match layer.scope {
            TargetScope::Defaults => set_for(label),
            TargetScope::Preset(..) => format!("Set by {}", lower_first(label)),
            TargetScope::Workspace => format!("Set for this {}", lower_first(label)),
            TargetScope::Window(_)
            | TargetScope::Chart(_)
            | TargetScope::Node(_)
            | TargetScope::Series(_) => {
                // Called what the page's own switch calls it.
                let place = label.replacen("This item", own_place(host, subject), 1);
                format!("Set on {}", lower_first(&place))
            }
        },
        values,
        reset: layer_reset(layer, field),
        moves,
    })
}

/// The moves of `value`, which the layer at `index` of `page`'s stack sets for `field`, to your
/// defaults.
fn moves_from(
    page: ObjectPage<'_>,
    index: usize,
    resolved: &Resolved,
    (field, value): (&Field, &Setting),
) -> Vec<Move> {
    let ObjectPage {
        host, chart, stack, ..
    } = page;
    let Some(layer) = stack.get(index) else {
        return Vec::new();
    };
    let layers = Layers { stack, resolved };
    let rules = Rules::of(host, &layer.plugin, &field.name);
    let is_let_in = |to: &Variant| {
        if is_yours_for_all(layer) {
            rules.let_narrow(value, to)
        } else {
            rules.let_in(to)
        }
    };
    places_for(layer, field, rules_on(host, chart, &layer.plugin))
        .into_iter()
        .filter(|to| layers.can_move(field, index, to) && is_let_in(to))
        .map(|to| Move {
            from: layer.clone(),
            to,
            field: field.name.clone(),
            value: value.clone(),
        })
        .collect()
}

/// Which of your defaults the card offers for a value of `field` set in `layer`, where `rules` are
/// those for the chart. A value of this chart can go to all charts or to a rule, and one for all
/// charts or for the workspace to a rule. The rest stay where they are:
///
/// - a line's column is one of what it draws, which other lines don't have;
/// - a rule is already as narrow as the card makes a value;
/// - a preset's value goes with its preset, and no screen sets a window's.
fn places_for(layer: &LayerTarget, field: &Field, rules: Vec<Variant>) -> Vec<Variant> {
    let is_column = matches!(field.kind, FieldKind::Column { .. });
    match layer.scope {
        TargetScope::Series(_) if is_column => Vec::new(),
        TargetScope::Chart(_) | TargetScope::Node(_) | TargetScope::Series(_) => {
            let everywhere = std::iter::once(Variant::All);
            everywhere.chain(rules).collect()
        }
        TargetScope::Defaults if layer.variant != Variant::All => Vec::new(),
        TargetScope::Defaults | TargetScope::Workspace => rules,
        TargetScope::Window(_) | TargetScope::Preset(..) => Vec::new(),
    }
}

/// "Set for" the charts `label` names: all of them, or those of a symbol or timeframe, whose name
/// keeps its capitals.
fn set_for(label: &str) -> String {
    if label == ALL_CHARTS {
        format!("Set for {}", lower_first(label))
    } else {
        format!("Set for {label}")
    }
}

/// `text` with a small first letter, to go on in a sentence.
fn lower_first(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_lowercase().chain(chars).collect()
    })
}

#[cfg(test)]
mod tests {
    use achart_draw::theme::{Mode, ThemeFile};

    use super::*;

    #[test]
    fn a_card_opens_from_the_end_of_the_dot_and_the_height_of_its_row() {
        // Sizes that no two sums or products share.
        let text = "space.small = 5\nsize.control = 31\n";
        let file = ThemeFile::parse("sizes", text).unwrap();
        let lengths = Lengths::from_theme(&file.theme(Mode::Dark).unwrap());
        let dot = Rect {
            x: 100.0,
            y: 200.0,
            width: 17.0,
            height: 19.0,
        };
        let expected = Rect {
            x: 122.0,
            y: 189.0,
            width: 0.0,
            height: 41.0,
        };
        assert_eq!(under_row(dot, &lengths), expected);
    }

    #[test]
    fn a_symbol_keeps_its_capitals() {
        assert_eq!(set_for(ALL_CHARTS), "Set for all charts");
        assert_eq!(set_for("BTC 1h charts"), "Set for BTC 1h charts");
        assert_eq!(lower_first("This chart, BTC"), "this chart, BTC");
        assert_eq!(lower_first(""), "");
    }
}
