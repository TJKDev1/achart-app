//! Rules checked on every bundled plugin's settings schema.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use achart_host::settings_schema::{
    Field, FieldKind, Group, GroupRole, Importance, SettingsSchema,
};

use crate::config::PluginExceptions;

/// Maximum primary fields a plugin may declare (the quick panel shows the primary view).
pub(crate) const MAX_PRIMARY_FIELDS: usize = 6;

/// Maximum words in a group, field, choice or preset label (`docs/DESIGN-SYSTEM.md` §4).
pub(crate) const MAX_LABEL_WORDS: usize = 3;

/// Maximum words in a field's help tooltip (`docs/SETTINGS.md` §10).
pub(crate) const MAX_HELP_WORDS: usize = 16;

/// Maximum slider steps allowed before a numeric field must declare an explicit slider range.
pub(crate) const MAX_IMPLICIT_SLIDER_STEPS: u32 = 1000;

/// Engine terms (singular; plurals with `-s` are matched too) forbidden in labels and help.
const FORBIDDEN_TERMS: &[&str] = &[
    "layer", "scope", "target", "override", "variant", "node", "schema",
];

/// Trader and technical abbreviations allowed to stay uppercase in sentence-case labels.
const ALLOWED_ACRONYMS: &[&str] = &[
    "ADX", "AI", "API", "ATR", "AVWAP", "BTC", "CCI", "CSV", "EMA", "ETH", "HTTP", "ID", "JSON",
    "MACD", "OHLC", "OS", "RSI", "SL", "SMA", "SSE", "TA", "TOML", "TP", "UI", "URL", "USD", "UTC",
    "VRVP", "VWAP", "WASM", "WMA", "WS",
];

/// Articles ignored when checking whether help text merely repeats its label.
const ARTICLES: &[&str] = &["a", "an", "the"];

/// One settings-schema rule violation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Violation {
    /// Plugin id (or file path when reading failed).
    pub(crate) plugin: String,
    /// Field name, or `None` for plugin-level or group-level rules.
    pub(crate) field: Option<String>,
    /// Short explanation of what failed.
    pub(crate) message: String,
}

impl fmt::Display for Violation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.field {
            Some(field) => write!(f, "{}: {}: {}", self.plugin, field, self.message),
            None => write!(f, "{}: {}", self.plugin, self.message),
        }
    }
}

/// Returns each rule `schema` breaks, plus any `exceptions` entry no field uses.
pub(crate) fn lint_schema(
    plugin: &str,
    schema: &SettingsSchema,
    exceptions: &PluginExceptions,
) -> Vec<Violation> {
    let mut pass = LintPass {
        plugin,
        exceptions,
        total_fields: 0,
        primary_fields: 0,
        seen_group_labels: BTreeSet::new(),
        seen_field_labels: BTreeMap::new(),
        seen_preset_labels: BTreeMap::new(),
        numeric_without_unit: BTreeSet::new(),
        primary_style_fields: BTreeSet::new(),
        violations: Vec::new(),
    };
    for group in &schema.groups {
        pass.check_group(group);
    }
    for preset in &schema.presets {
        pass.check_label(None, "preset label", &preset.label);
        pass.check_unique_preset_label(&preset.name, &preset.label);
    }
    pass.check_primary_count();
    pass.check_unused_exceptions();
    pass.violations
}

/// State accumulated across one schema's groups, fields and presets.
struct LintPass<'a> {
    /// Plugin id attached to every emitted violation.
    plugin: &'a str,
    /// Per-plugin exceptions from `schema-lint.toml`.
    exceptions: &'a PluginExceptions,
    /// Total fields seen across all groups.
    total_fields: usize,
    /// Fields marked `Importance::Primary`.
    primary_fields: usize,
    /// Lowercased group labels seen so far, to catch duplicate group headings.
    seen_group_labels: BTreeSet<String>,
    /// Lowercased field label -> first field name that used it.
    seen_field_labels: BTreeMap<String, String>,
    /// Lowercased preset label -> first preset name that used it.
    seen_preset_labels: BTreeMap<String, String>,
    /// Numeric fields seen with no unit. A `unitless` entry absent from this set is stale.
    numeric_without_unit: BTreeSet<String>,
    /// Style fields marked primary. A `primary_style` entry absent from this set is stale.
    primary_style_fields: BTreeSet<String>,
    /// Violations gathered during the pass.
    violations: Vec<Violation>,
}

impl LintPass<'_> {
    fn push(&mut self, field: Option<&str>, message: impl Into<String>) {
        self.violations.push(Violation {
            plugin: self.plugin.to_owned(),
            field: field.map(str::to_owned),
            message: message.into(),
        });
    }

    fn check_group(&mut self, group: &Group) {
        self.check_label(None, "group label", &group.label);
        let normalized = group.label.trim().to_lowercase();
        if !self.seen_group_labels.insert(normalized) {
            self.push(None, format!("duplicate group label {:?}", group.label));
        }
        let group_fields: BTreeSet<&str> = group
            .fields
            .iter()
            .map(|field| field.name.as_str())
            .collect();
        for field in &group.fields {
            self.total_fields += 1;
            if field.importance == Importance::Primary {
                self.primary_fields += 1;
            }
            self.check_field(group.role, &group_fields, field);
        }
    }

    fn check_field(&mut self, role: GroupRole, group_fields: &BTreeSet<&str>, field: &Field) {
        self.check_label(Some(&field.name), "label", &field.label);
        self.check_unique_field_label(field);
        self.check_help(field);
        self.check_when_group(group_fields, field);
        self.check_style_primary(role, field);
        self.check_kind(field);
    }

    fn check_primary_count(&mut self) {
        if self.total_fields == 0 {
            return;
        }
        if self.primary_fields == 0 {
            self.push(None, "plugin has fields but no primary field");
        } else if self.primary_fields > MAX_PRIMARY_FIELDS {
            let count = self.primary_fields;
            self.push(
                None,
                format!("plugin has {count} primary fields; at most {MAX_PRIMARY_FIELDS} allowed"),
            );
        }
    }

    fn check_unique_field_label(&mut self, field: &Field) {
        let normalized = field.label.trim().to_lowercase();
        if let Some(previous) = self.seen_field_labels.get(&normalized).cloned() {
            self.push(
                Some(&field.name),
                format!(
                    "duplicate label {:?} (already used by `{previous}`)",
                    field.label
                ),
            );
        } else {
            self.seen_field_labels
                .insert(normalized, field.name.clone());
        }
    }

    fn check_unique_preset_label(&mut self, name: &str, label: &str) {
        let normalized = label.trim().to_lowercase();
        if let Some(previous) = self.seen_preset_labels.get(&normalized).cloned() {
            self.push(
                None,
                format!("duplicate preset label {label:?} (already used by `{previous}`)"),
            );
        } else {
            self.seen_preset_labels.insert(normalized, name.to_owned());
        }
    }

    fn check_help(&mut self, field: &Field) {
        let help = field.help.trim();
        if help.is_empty() {
            return;
        }
        let words = help.split_whitespace().count();
        if words > MAX_HELP_WORDS {
            self.push(
                Some(&field.name),
                format!("help has {words} words; keep it to {MAX_HELP_WORDS} or fewer"),
            );
        }
        if help_repeats_label(&field.label, help) {
            self.push(
                Some(&field.name),
                format!("help {help:?} repeats label {:?}", field.label),
            );
        }
        if let Some(term) = forbidden_term(help) {
            self.push(
                Some(&field.name),
                format!("help uses forbidden engine term `{term}`"),
            );
        }
    }

    fn check_when_group(&mut self, group_fields: &BTreeSet<&str>, field: &Field) {
        let Some(when) = &field.when else {
            return;
        };
        if !group_fields.contains(when.field.as_str()) {
            self.push(
                Some(&field.name),
                format!(
                    "`when` references `{}` from another group; keep dependent fields in one group",
                    when.field
                ),
            );
        }
    }

    fn check_style_primary(&mut self, role: GroupRole, field: &Field) {
        if role != GroupRole::Style || field.importance != Importance::Primary {
            return;
        }
        self.primary_style_fields.insert(field.name.clone());
        if !self.exceptions.primary_style.contains(&field.name) {
            self.push(
                Some(&field.name),
                "style field is primary; demote it or allow it in `primary_style`",
            );
        }
    }

    fn check_kind(&mut self, field: &Field) {
        match &field.kind {
            FieldKind::Int {
                min,
                max,
                step,
                slider,
                unit,
                ..
            } => {
                self.check_unit(field, unit);
                if slider.is_none() {
                    self.check_int_range(&field.name, *min, *max, *step);
                }
            }
            FieldKind::F64 {
                min,
                max,
                step,
                slider,
                unit,
                ..
            } => {
                self.check_unit(field, unit);
                if slider.is_none() {
                    self.check_f64_range(&field.name, *min, *max, *step);
                }
            }
            FieldKind::Choice { options, .. } => {
                let mut seen_choices = BTreeSet::new();
                for option in options {
                    self.check_label(Some(&field.name), "choice label", &option.label);
                    let normalized = option.label.trim().to_lowercase();
                    if !seen_choices.insert(normalized) {
                        self.push(
                            Some(&field.name),
                            format!("duplicate choice label {:?}", option.label),
                        );
                    }
                }
            }
            FieldKind::Bool { .. }
            | FieldKind::Text { .. }
            | FieldKind::Colour { .. }
            | FieldKind::LineStyle { .. }
            | FieldKind::Column { .. } => {}
        }
    }

    fn check_int_range(&mut self, field: &str, min: i64, max: i64, step: u64) {
        if step == 0 {
            self.push(Some(field), "step must be positive or add a slider range");
            return;
        }
        let span = i128::from(max).abs_diff(i128::from(min));
        if span / u128::from(step) > u128::from(MAX_IMPLICIT_SLIDER_STEPS) {
            self.push(
                Some(field),
                format!(
                    "range {min}..={max} (step {step}) spans more than \
                     {MAX_IMPLICIT_SLIDER_STEPS} steps; add a slider range"
                ),
            );
        }
    }

    fn check_f64_range(&mut self, field: &str, min: f64, max: f64, step: f64) {
        if !min.is_finite() || !max.is_finite() {
            self.push(
                Some(field),
                format!("range {min}..={max} is not finite; add a slider range"),
            );
            return;
        }
        if !step.is_finite() || step <= 0.0 {
            self.push(Some(field), "step must be positive or add a slider range");
            return;
        }
        if (max - min).abs() / step > f64::from(MAX_IMPLICIT_SLIDER_STEPS) {
            self.push(
                Some(field),
                format!(
                    "range {min}..={max} (step {step}) spans more than \
                     {MAX_IMPLICIT_SLIDER_STEPS} steps; add a slider range"
                ),
            );
        }
    }

    fn check_unit(&mut self, field: &Field, unit: &str) {
        if !unit.trim().is_empty() {
            return;
        }
        self.numeric_without_unit.insert(field.name.clone());
        if !self.exceptions.unitless.contains(&field.name) {
            self.push(
                Some(&field.name),
                "numeric field has no unit; add `.with_unit(...)` or list it in `unitless`",
            );
        }
    }

    fn check_unused_exceptions(&mut self) {
        let unitless = self.exceptions.unitless.clone();
        let seen_unitless = self.numeric_without_unit.clone();
        self.report_unused(
            &unitless,
            &seen_unitless,
            "unused `unitless` exception (field missing, non-numeric, or has a unit)",
        );
        let primary_style = self.exceptions.primary_style.clone();
        let seen_style = self.primary_style_fields.clone();
        self.report_unused(
            &primary_style,
            &seen_style,
            "unused `primary_style` exception (field missing or not a primary style field)",
        );
    }

    fn report_unused(&mut self, listed: &BTreeSet<String>, used: &BTreeSet<String>, message: &str) {
        for field in listed {
            if !used.contains(field) {
                self.push(Some(field), message);
            }
        }
    }

    fn check_label(&mut self, field: Option<&str>, what: &str, label: &str) {
        let words: Vec<&str> = label.split_whitespace().collect();
        let count = words.len();
        if count == 0 || count > MAX_LABEL_WORDS {
            self.push(
                field,
                format!("{what} {label:?} has {count} words; use 1 to {MAX_LABEL_WORDS}"),
            );
        }
        if !is_sentence_case(&words) {
            self.push(field, format!("{what} {label:?} is not sentence case"));
        }
        if let Some(term) = forbidden_term(label) {
            self.push(
                field,
                format!("{what} {label:?} uses forbidden engine term `{term}`"),
            );
        }
    }
}

/// Whether `words` follow sentence case: first word capitalized (or starting with a digit),
/// later words lowercase, and uppercase abbreviations limited to [`ALLOWED_ACRONYMS`].
fn is_sentence_case(words: &[&str]) -> bool {
    let Some((first, rest)) = words.split_first() else {
        return false;
    };
    first_word_ok(first) && rest.iter().all(|word| later_word_ok(word))
}

/// Checks the first word of a sentence-case label.
fn first_word_ok(word: &str) -> bool {
    let token = trim_edges(word);
    let Some(first_char) = token.chars().next() else {
        return false;
    };
    if ALLOWED_ACRONYMS.contains(&token) {
        return true;
    }
    if first_char.is_ascii_digit() {
        return token.chars().all(|ch| !ch.is_uppercase());
    }
    first_char.is_uppercase() && token.chars().skip(1).all(|ch| !ch.is_uppercase())
}

/// Checks every word after the first in a sentence-case label.
fn later_word_ok(word: &str) -> bool {
    let token = trim_edges(word);
    // Standalone punctuation like `-` or `&` has no letters to check.
    token.is_empty()
        || ALLOWED_ACRONYMS.contains(&token)
        || token.chars().all(|ch| !ch.is_uppercase())
}

/// Trims non-alphanumeric punctuation from both ends of `word`.
fn trim_edges(word: &str) -> &str {
    word.trim_matches(|ch: char| !ch.is_alphanumeric())
}

/// Whether `help` merely repeats `label` (ignoring case, punctuation, and leading articles).
fn help_repeats_label(label: &str, help: &str) -> bool {
    let label_words = content_words(label);
    let help_words = content_words(help);
    !label_words.is_empty() && label_words == help_words
}

/// Lowercased words of `text` with punctuation trimmed and filler articles dropped.
fn content_words(text: &str) -> Vec<String> {
    text.split_whitespace()
        .map(|word| trim_edges(word).to_lowercase())
        .filter(|word| !word.is_empty() && !ARTICLES.contains(&word.as_str()))
        .collect()
}

/// Returns the first forbidden engine term in `text`, if any.
fn forbidden_term(text: &str) -> Option<&'static str> {
    for raw in text.split_whitespace() {
        for piece in raw.split(['-', '/', '_']) {
            let word = trim_edges(piece).to_lowercase();
            let stem = word.strip_suffix('s').unwrap_or(&word);
            if let Some(&term) = FORBIDDEN_TERMS.iter().find(|&&term| term == stem) {
                return Some(term);
            }
        }
    }
    None
}
