//! The card a changed value's dot opens: where the value was set, what it covers, and Reset
//! (`docs/SETTINGS.md` §6).

use achart_core::Setting;
use achart_desktop::{Host, LayerTarget, Subject, TargetScope};
use achart_draw::{Paint, Rect};
use achart_host::settings_schema::{Field, FieldKind};
use achart_host::{FormEntry, Source};
use achart_ui::Card;

use super::EditTarget;
use super::catalog::{
    ALL_CHARTS, format_setting, layer_field_value, layer_reset, named_stack_labels, own_place,
};

/// An open card.
#[derive(Debug)]
pub(super) struct OriginCard {
    /// The field whose dot opened it.
    pub(super) field: String,
    /// Where the dot is, in the window.
    pub(super) anchor: Rect,
    pub(super) card: Card,
}

impl OriginCard {
    pub(super) fn new(field: String, anchor: Rect) -> Self {
        Self {
            field,
            anchor,
            card: Card::new(),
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
/// `None` if it's the default.
pub(super) fn of_defaults(plugin: &str, entry: &FormEntry<'_>) -> Option<Origin> {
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
    })
}

/// Where the value `entry` shows on the page of `subject` was set, or `None` if it's the default.
/// The page changes the layer at `target` of the subject's `stack`.
pub(super) fn of_subject(
    host: &Host,
    subject: Subject,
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
    })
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
