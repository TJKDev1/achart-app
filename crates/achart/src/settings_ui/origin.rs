//! The card a changed value's dot opens: where the value was set, what it covers, Reset, and the
//! charts it can be moved to (`docs/SETTINGS.md` §6).

use achart_core::{ChartId, Setting};
use achart_desktop::{Host, LayerTarget, Subject, TargetScope, Variant};
use achart_draw::{Paint, Rect};
use achart_host::settings_schema::{Field, FieldKind};
use achart_host::{FormEntry, Source};
use achart_ui::Card;

use super::EditTarget;
use super::catalog::{
    ALL_CHARTS, defaults_label, format_setting, layer_field_value, layer_reset, named_stack_labels,
    own_place,
};
use super::pages::{rules_on, your_defaults};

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
    let moves = rules_on(host, chart, plugin).into_iter().map(|to| Move {
        from: your_defaults(plugin),
        to,
        field: field.name.clone(),
        value: entry.value.clone(),
    });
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
        moves: moves.collect(),
    })
}

/// Where the value `entry` shows on the page of `subject` was set, or `None` if it's the default.
/// The page changes the layer at `target` of the subject's `stack`. It can move to a rule for
/// `chart`.
pub(super) fn of_subject(
    host: &Host,
    (chart, subject): (Option<ChartId>, Subject),
    (stack, target): (&[LayerTarget], usize),
    entry: &FormEntry<'_>,
) -> Option<Origin> {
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
    let moves = moves_from(layer, field, chart, host)
        .into_iter()
        .filter(|to| {
            // Another value in between would cover it on this chart.
            let place = stack
                .iter()
                .position(|below| below.scope == TargetScope::Defaults && below.variant == *to);
            place.is_some_and(|place| {
                !setters
                    .iter()
                    .any(|&setter| place < setter && setter < index)
            })
        })
        .map(|to| Move {
            from: layer.clone(),
            to,
            field: field.name.clone(),
            value: value.clone(),
        });
    let moves = moves.collect();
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

/// Which of your defaults a value of `field` set in `layer` can move to: for all charts if it is
/// set on this one, and the rules for `chart` unless it is in one already.
fn moves_from(
    layer: &LayerTarget,
    field: &Field,
    chart: Option<ChartId>,
    host: &Host,
) -> Vec<Variant> {
    let everywhere = match layer.scope {
        // A line's column is one of what it draws, which other lines don't have.
        TargetScope::Series(_) if matches!(field.kind, FieldKind::Column { .. }) => {
            return Vec::new();
        }
        TargetScope::Chart(_) | TargetScope::Node(_) | TargetScope::Series(_) => true,
        TargetScope::Workspace => false,
        TargetScope::Defaults if layer.variant == Variant::All => false,
        TargetScope::Defaults | TargetScope::Window(_) | TargetScope::Preset(..) => {
            return Vec::new();
        }
    };
    let mut places = Vec::new();
    if everywhere {
        places.push(Variant::All);
    }
    places.extend(rules_on(host, chart, &layer.plugin));
    places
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
    use super::*;

    #[test]
    fn a_symbol_keeps_its_capitals() {
        assert_eq!(set_for(ALL_CHARTS), "Set for all charts");
        assert_eq!(set_for("BTC 1h charts"), "Set for BTC 1h charts");
        assert_eq!(lower_first("This chart, BTC"), "this chart, BTC");
        assert_eq!(lower_first(""), "");
    }
}
