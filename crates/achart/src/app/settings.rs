//! Settings screen wiring in [`AChart`]: opening Quick and Full modes, routing input and IME
//! text, applying live preference and graph-layer edits, and walking preference undo/redo.

use std::convert::Infallible;

use achart_core::{ChartId, Setting, Settings};
use achart_desktop::{
    ChartWindow, Host, LayerTarget, LogicalSize, MODE_SETTING, OVERLAYS_SETTING, Owner,
    SHELL_SETTING, THEME_SETTING, TargetScope, Variant, WindowKey,
};
use achart_draw::input::{Input, TextEvent};
use achart_draw::theme::Mode;
use achart_host::settings_schema::{Field, FieldKind, SettingsSchema, ToSchema};

use super::palette::series_style;
use super::{AChart, REDO, UNDO};
use crate::charts;
use crate::preferences;
use crate::report;
use crate::settings_ui::appearance::{self, AppChoices};
use crate::settings_ui::catalog::{chart_reset_plan, format_setting, plugin_schema};
use crate::settings_ui::pages::reset_name;
use crate::settings_ui::undo::{PrefSnapshot, PrefUndo, write_app_setting};
use crate::settings_ui::{
    Action as SettingsAction, Change, EditTarget, Move, SettingsEnv, SettingsUi, SubjectOpen,
};
use crate::shell;
use crate::toast::Walk;

struct FieldEdit<'a> {
    field: &'a str,
    change: Change,
}

impl AChart {
    /// The open Settings screen if it is hosted in `window`.
    pub(super) fn settings_for(&self, window: WindowKey) -> Option<&SettingsUi> {
        self.settings
            .as_ref()
            .filter(|settings| settings.window == window)
    }

    /// Whether the Settings screen is open in `window`.
    pub(super) fn settings_in(&self, window: WindowKey) -> bool {
        self.settings_for(window).is_some()
    }

    /// Opens the full Settings screen in `window`, closing any open source picker first.
    pub(crate) fn open_settings_full(&mut self, host: &mut Host, window: WindowKey) -> bool {
        self.close_picker(host);
        self.app_choices = AppChoices::read(host, &self.theme_files);
        let chart = self.windows.window(window).and_then(ChartWindow::focus);
        self.settings = Some(SettingsUi::open_full(window, chart));
        true
    }

    /// Opens Full Settings in `window` on your defaults for `plugin`.
    pub(crate) fn open_settings_plugin(
        &mut self,
        host: &mut Host,
        window: WindowKey,
        plugin: &str,
    ) -> bool {
        self.close_picker(host);
        self.app_choices = AppChoices::read(host, &self.theme_files);
        let chart = self.windows.window(window).and_then(ChartWindow::focus);
        self.settings = Some(SettingsUi::open_plugin(window, chart, plugin));
        true
    }

    /// Opens Settings for `open.subject` at `open.target` in `open.view`
    /// (`ShellEffect::OpenSettings`).
    pub(crate) fn open_settings_node(&mut self, host: &mut Host, open: SubjectOpen) -> bool {
        self.close_picker(host);
        self.app_choices = AppChoices::read(host, &self.theme_files);
        let chart = self
            .windows
            .window(open.window)
            .and_then(ChartWindow::focus);
        self.settings = Some(SettingsUi::open_subject(open, chart));
        true
    }

    /// Routes input to the open Settings screen in `window` and carries out any live edits.
    pub(super) fn settings_input(
        &mut self,
        host: &mut Host,
        window: WindowKey,
        input: &Input,
        size: LogicalSize<u32>,
    ) -> bool {
        self.toasts.follow(self.content_revision(host));
        let Some(input) = self.past_toast(host, window, input, size) else {
            return true;
        };
        let input = input.as_ref();
        let outcome = {
            let env = SettingsEnv::new(host, &self.theme, &self.app_choices);
            let Some(settings) = &mut self.settings else {
                return false;
            };
            settings.input(env, input, size)
        };
        self.apply_settings_actions(host, window, outcome.actions);
        let walked = if let Input::Key(key) = input
            && !outcome.used
            && let Some(command) = self.keymap.command_for(key)
            && command.owner == Owner::App
        {
            match command.command.as_str() {
                UNDO => self.walk(host, window, Walk::Undo),
                REDO => self.walk(host, window, Walk::Redo),
                _ => false,
            }
        } else {
            false
        };
        let toast = self.toasts.take_changed();
        outcome.redraw || walked || toast
    }

    /// Routes IME text to the open Settings screen in `window`.
    pub(super) fn settings_text(
        &mut self,
        host: &mut Host,
        window: WindowKey,
        event: &TextEvent,
    ) -> bool {
        let outcome = {
            let env = SettingsEnv::new(host, &self.theme, &self.app_choices);
            let Some(settings) = &mut self.settings else {
                return false;
            };
            settings.text(env, event)
        };
        self.apply_settings_actions(host, window, outcome.actions);
        outcome.redraw
    }

    /// Undoes or redoes a pending app setting edit, which is outside the workspace graph, when it
    /// applies at `revision`, returning `true` if handled.
    pub(super) fn try_walk_preferences(
        &mut self,
        host: &mut Host,
        window: WindowKey,
        walk: Walk,
        revision: u64,
    ) -> bool {
        let Some(undo) = self
            .pref_undo
            .as_mut()
            .filter(|undo| undo.applies_to(walk, revision))
        else {
            return false;
        };
        let label = undo.label().to_owned();
        match preferences::of_mut(host).and_then(|preferences| undo.apply(preferences, walk)) {
            Ok(field) => {
                self.refresh_after_app_edit(host, &field);
                self.toasts.walked(window, walk, Some(&label), revision);
            }
            Err(error) => {
                report(&format!("couldn't {}: {error}", walk.verb()));
                self.toasts.failed(window, walk, revision);
            }
        }
        true
    }

    /// Applies every live [`SettingsAction`] emitted by [`SettingsUi`].
    pub(crate) fn apply_settings_actions(
        &mut self,
        host: &mut Host,
        window: WindowKey,
        actions: Vec<SettingsAction>,
    ) {
        for action in actions {
            self.apply_settings_action(host, window, action);
        }
    }

    fn apply_settings_action(
        &mut self,
        host: &mut Host,
        window: WindowKey,
        action: SettingsAction,
    ) {
        match action {
            SettingsAction::Close => self.settings = None,
            SettingsAction::Edit { target, change } => match target {
                EditTarget::App { field } => self.apply_app_edit(
                    host,
                    window,
                    &FieldEdit {
                        field: &field,
                        change,
                    },
                    None,
                ),
                EditTarget::Plugin { plugin, field } => self.apply_plugin_edit(
                    host,
                    window,
                    &plugin,
                    &FieldEdit {
                        field: &field,
                        change,
                    },
                ),
                EditTarget::Layer { target, field } => self.apply_layer_edit(
                    host,
                    window,
                    &target,
                    &FieldEdit {
                        field: &field,
                        change,
                    },
                ),
            },
            SettingsAction::Move(moved) => self.move_value(host, window, &moved),
            SettingsAction::ResetChart(chart) => self.reset_chart_settings(host, window, chart),
            SettingsAction::ResetLayer(target) => self.reset_page(host, window, &target),
        }
    }

    /// Sets the app setting `edit` names live, with an Undo toast that reads `toast`, or what
    /// the edit did to the setting without one.
    fn apply_app_edit(
        &mut self,
        host: &mut Host,
        window: WindowKey,
        edit: &FieldEdit<'_>,
        toast: Option<&str>,
    ) {
        let (schema, values) = appearance::app_fields(preferences::of(host), &self.app_choices);
        let Some(spec) = schema.field(edit.field) else {
            return;
        };
        let field = appearance::stored_field(edit.field);
        let Some(before) = values.get(field).cloned() else {
            return;
        };
        let value = match &edit.change {
            Change::Set(value) => value.clone(),
            Change::Reset => spec.default_value(),
        };
        let Some(after) = appearance::stored_value(edit.field, value, &values) else {
            return;
        };
        if before == after {
            return;
        }
        if let Err(error) = preferences::of_mut(host)
            .and_then(|preferences| write_app_setting(preferences, field, &after))
        {
            report(&format!("couldn't save `{field}`: {error}"));
            return;
        }
        self.refresh_after_app_edit(host, field);
        let revision = self.content_revision(host);
        let label = match (toast, &edit.change) {
            (Some(toast), _) => toast.to_owned(),
            (None, Change::Set(value)) if edit.field == MODE_SETTING => {
                format!("{} mode", format_setting(spec, value))
            }
            (None, _) => toast_label(&edit.change, spec),
        };
        self.pref_undo = Some(PrefUndo::new(
            PrefSnapshot {
                label: label.clone(),
                field: field.to_owned(),
                before,
                after,
            },
            revision,
        ));
        self.toasts.edited(window, label, revision);
    }

    /// Switches the mode to light if the theme is dark now, and to dark otherwise, as a live
    /// edit of the mode setting with an Undo toast that names the new mode, and says whether
    /// the windows draw again. A mode the system shows too is saved as `system`, so the app
    /// follows the system again from then on.
    pub(crate) fn toggle_mode(&mut self, host: &mut Host, window: WindowKey) -> bool {
        let (next, value, label) = match self.theme.mode() {
            Mode::Dark => (Mode::Light, "light", "Light mode"),
            Mode::Light => (Mode::Dark, "dark", "Dark mode"),
        };
        let value = if next == self.system_mode {
            "system"
        } else {
            value
        };
        self.apply_app_edit(
            host,
            window,
            &FieldEdit {
                field: MODE_SETTING,
                change: Change::Set(Setting::Str(value.into())),
            },
            Some(label),
        );
        self.sync_toggles(host);
        true
    }

    /// Rebuilds the active theme stack or swaps the running shell after an app setting changes.
    fn refresh_after_app_edit(&mut self, host: &mut Host, field: &str) {
        if matches!(field, THEME_SETTING | OVERLAYS_SETTING | MODE_SETTING) {
            self.appearance = self
                .theme_files
                .appearance(&preferences::of(host).app(&crate::SETTINGS.to_schema()));
            self.rebuild_theme();
        } else if field == SHELL_SETTING {
            shell::start(host, &self.theme, &self.keymap);
        }
    }

    /// Sets one of your defaults for `plugin` in the preferences file and the workspace's copy
    /// as one step of the graph's history, which Undo walks with the file (engine ADR 0062).
    fn apply_plugin_edit(
        &mut self,
        host: &mut Host,
        window: WindowKey,
        plugin: &str,
        edit: &FieldEdit<'_>,
    ) {
        let field = plugin_schema(host, plugin).and_then(|schema| schema.field(edit.field));
        let Some(label) = field.map(|field| toast_label(&edit.change, field)) else {
            return;
        };
        let value = match &edit.change {
            Change::Set(value) => Some(value.clone()),
            Change::Reset => None,
        };
        let before = self.content_revision(host);
        host.graph_mut().begin_group_with_label(label.as_str());
        let made = edit_and_feed(host, |host| {
            host.set_your_defaults(plugin, &Variant::All, &[(edit.field, value)])
        });
        host.graph_mut().end_group();
        if let Err(error) = made {
            report(&format!("couldn't save `{plugin}` defaults: {error}"));
            return;
        }
        self.edited_graph(host, window, before, label);
    }

    fn apply_layer_edit(
        &mut self,
        host: &mut Host,
        window: WindowKey,
        target: &LayerTarget,
        edit: &FieldEdit<'_>,
    ) {
        let field = plugin_schema(host, &target.plugin).and_then(|schema| schema.field(edit.field));
        let label = field.map_or_else(
            || edit.field.to_owned(),
            |field| toast_label(&edit.change, field),
        );
        let next = match &edit.change {
            Change::Set(value) => Some(value.clone()),
            Change::Reset => None,
        };
        let before = self.content_revision(host);
        host.graph_mut().begin_group_with_label(label.as_str());
        let made = edit_and_feed(host, |host| set_in_layer(host, target, edit.field, next));
        host.graph_mut().end_group();
        if let Err(error) = made {
            report(&format!("couldn't update `{}`: {error}", edit.field));
            return;
        }
        self.edited_graph(host, window, before, label);
    }

    /// Moves a value from the layer that holds it to your defaults, as one undo step with a toast.
    /// If part of it fails, everything stays as it was, the steps to undo and redo included.
    fn move_value(&mut self, host: &mut Host, window: WindowKey, moved: &Move) {
        let Move {
            from,
            to,
            field,
            value,
        } = moved;
        // `set_your_defaults` takes a name the plugin doesn't have.
        let known = plugin_schema(host, &from.plugin).and_then(|schema| schema.field(field));
        let Some(label) = known.map(|field| toast_label(&Change::Set(value.clone()), field)) else {
            return;
        };
        let target = LayerTarget {
            plugin: from.plugin.clone(),
            scope: TargetScope::Defaults,
            variant: to.clone(),
        };
        let in_file = in_preferences(host, &target, field);
        let before = self.content_revision(host);
        host.graph_mut().begin_group_with_label(label);
        let made = edit_and_feed(host, |host| {
            set_in_layer(host, &target, field, Some(value.clone()))?;
            set_in_layer(host, from, field, None).inspect_err(|_| {
                // Taking the group back doesn't take back the preferences file. If it is what
                // failed, it keeps the value it has now.
                if let Err(error) = set_in_layer(host, &target, field, in_file) {
                    report(&format!("couldn't put `{field}` back: {error}"));
                }
            })
        });
        if let Err(error) = made {
            report(&format!("couldn't move `{field}`: {error}"));
            charts::abandon(host, &mut self.windows);
            let after = self.content_revision(host);
            if let Some(undo) = &mut self.pref_undo {
                undo.follow(before, after);
            }
            return;
        }
        host.graph_mut().end_group();
        if let Some(settings) = &mut self.settings {
            settings.follow_move(host, moved);
        }
        self.edited_graph(host, window, before, moved.toast());
    }

    /// Shows the Undo toast `label` for a live edit that the graph's history took as a step,
    /// which it did only if its revision moved on from `before`. An edit to the value already
    /// set makes no step, so it shows nothing and an app setting edit stays the one to undo.
    fn edited_graph(&mut self, host: &Host, window: WindowKey, before: u64, label: String) {
        let revision = self.content_revision(host);
        if revision == before {
            return;
        }
        // This edit is a step of the graph's history now, so an older app setting edit can't
        // be undone past it.
        self.pref_undo = None;
        self.toasts.edited(window, label, revision);
    }

    /// Removes every value in the layer `target`, which a page changes, as one undo step.
    fn reset_page(&mut self, host: &mut Host, window: WindowKey, target: &LayerTarget) {
        let before = self.content_revision(host);
        let label = format!("{} reset", reset_name(host, target));
        host.graph_mut().begin_group_with_label(label.as_str());
        let reset = edit_and_feed(host, |host| reset_layer(host, target));
        if let TargetScope::Series(series) = target.scope {
            let owner = host.graph().series(series).and_then(|series| series.owner);
            if let Some(achart_core::Owner::Chart(chart)) = owner {
                series_style::restyle(host, chart);
            }
        }
        host.graph_mut().end_group();
        if let Err(error) = reset {
            report(&format!("couldn't reset {target}: {error}"));
            return;
        }
        self.edited_graph(host, window, before, label);
    }

    /// Removes every chart, object and applicable symbol/timeframe layer on `chart` in a single
    /// labeled undo group (`docs/SETTINGS.md` §6). The lines of added plugins keep reading their
    /// columns and get their colours again, which tell them apart.
    fn reset_chart_settings(&mut self, host: &mut Host, window: WindowKey, chart: ChartId) {
        let plan = chart_reset_plan(host, chart);
        if plan.targets.is_empty() {
            return;
        }
        let mut any = false;
        host.graph_mut().begin_group_with_label("Chart reset");
        let Ok(()) = edit_and_feed(host, |host| {
            for target in &plan.targets {
                match reset_layer(host, target) {
                    Ok(()) => any = true,
                    Err(error) => report(&format!("couldn't reset {target}: {error}")),
                }
            }
            Ok::<(), Infallible>(())
        });
        series_style::restyle(host, chart);
        host.graph_mut().end_group();
        if any {
            self.pref_undo = None;
            let label = if plan.shared_rules.is_empty() {
                "Chart reset".to_owned()
            } else {
                format!("Chart reset · also {}", plan.shared_rules.join(", "))
            };
            let revision = self.content_revision(host);
            self.toasts.edited(window, label, revision);
        }
    }
}

/// The value of `field` that the preferences file holds in your defaults for the variant of
/// `target`. The workspace's copy may hold another.
fn in_preferences(host: &Host, target: &LayerTarget, field: &str) -> Option<Setting> {
    let file = charts::your_defaults(host, &target.plugin);
    let values = if target.variant == Variant::All {
        Some(&file.values)
    } else {
        let mut rules = file.variants.iter();
        rules
            .find(|(rule, _)| *rule == target.variant)
            .map(|(_, values)| values)
    };
    values?.get(field).cloned()
}

/// Sets `field` in the layer `target` to `value`, or takes it out with `None`. Your defaults, for
/// every chart or for a symbol or timeframe, are in the preferences file as well as the
/// workspace's copy.
fn set_in_layer(
    host: &mut Host,
    target: &LayerTarget,
    field: &str,
    value: Option<Setting>,
) -> Result<(), String> {
    if target.scope == TargetScope::Defaults {
        return host
            .set_your_defaults(&target.plugin, &target.variant, &[(field, value)])
            .map_err(|error| error.to_string());
    }
    host.set_layer_value(target, field, value)
        .map_err(|error| error.to_string())
}

/// Removes every value of the layer `target`, a rule of your defaults from the preferences file
/// too.
fn reset_layer(host: &mut Host, target: &LayerTarget) -> Result<(), String> {
    if target.scope != TargetScope::Defaults {
        return host
            .set_settings_layer(target, &Settings::new())
            .map_err(|error| error.to_string());
    }
    let schema = plugin_schema(host, &target.plugin).cloned();
    let names: Vec<String> = schema
        .iter()
        .flat_map(SettingsSchema::fields)
        .map(|field| field.name.clone())
        .collect();
    let edits: Vec<_> = names.iter().map(|name| (name.as_str(), None)).collect();
    host.set_your_defaults(&target.plugin, &target.variant, &edits)
        .map_err(|error| error.to_string())
}

/// Makes `edit` as one undo step, then feeds every chart's nodes that it left without an input
/// and points their lines at the columns they drew. A chart whose source now has bars of another
/// timeframe takes its name. An edit of a default can reach any chart.
pub(super) fn edit_and_feed<E>(
    host: &mut Host,
    edit: impl FnOnce(&mut Host) -> Result<(), E>,
) -> Result<(), E> {
    let charts: Vec<ChartId> = host.graph().charts().map(|(chart, _)| chart).collect();
    let lines: Vec<_> = charts
        .iter()
        .flat_map(|&chart| series_style::columns_on(host, chart))
        .collect();
    let timeframes: Vec<_> = charts
        .iter()
        .map(|&chart| charts::source_timeframe(host, chart))
        .collect();
    host.graph_mut().begin_group();
    let made = edit(host);
    if made.is_ok() {
        let changed: Vec<ChartId> = charts
            .iter()
            .zip(timeframes)
            .filter(|(chart, before)| charts::source_timeframe(host, **chart) != *before)
            .map(|(chart, _)| *chart)
            .collect();
        if let Err(error) = charts::name_timeframes(host, &changed) {
            report(&error);
        }
        for chart in charts {
            charts::feed_readers(host, chart, None);
        }
        series_style::keep_columns(host, &lines);
    }
    host.graph_mut().end_group();
    made
}

/// What an edit of `field` did, such as `Length 21 bars` or `Red up on`.
fn toast_label(change: &Change, field: &Field) -> String {
    let value = match change {
        Change::Set(value) => format_setting(field, value),
        Change::Reset => return format!("Reset {}", field.label),
    };
    if matches!(field.kind, FieldKind::Bool { .. }) {
        format!("{} {}", field.label, value.to_lowercase())
    } else {
        format!("{} {value}", field.label)
    }
}

#[cfg(test)]
mod tests {
    use achart_core::Setting;

    use super::{Change, toast_label};
    use crate::settings_ui::appearance::{AppChoices, app_fields};

    #[test]
    fn a_toast_says_the_new_value() {
        let preferences = achart_desktop::Preferences::empty(std::path::Path::new("unsaved"));
        let (schema, _) = app_fields(&preferences, &AppChoices::default());
        let label = |field: &str, value: Setting| {
            toast_label(&Change::Set(value), schema.field(field).unwrap())
        };
        assert_eq!(label("theme", Setting::Str("stone".into())), "Theme Stone");
        assert_eq!(label("red-up", Setting::Bool(true)), "Red up on");
        let theme = schema.field("theme").unwrap();
        assert_eq!(toast_label(&Change::Reset, theme), "Reset Theme");
    }
}
