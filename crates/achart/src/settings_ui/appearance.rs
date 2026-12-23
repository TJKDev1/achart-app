//! The app form shows themes by name and switches. Preferences keep the engine's theme name and
//! ordered list, so a bundled choice can coexist with the user's own files.

use achart_core::{Setting, Settings};
use achart_desktop::{
    Appearance, Host, MAX_OVERLAYS, OVERLAYS_SETTING, Preferences, SHELL_SETTING, THEME_SETTING,
    ThemeFiles, ThemeOrigin,
};
use achart_host::settings_schema::{
    Choice, Field, FieldKind, SettingsSchema, StaticField, StaticGroup, StaticSettingsSchema,
    ToSchema,
};

use super::catalog::{changed_value, display_name, humanize_id};
use crate::bundled::{DEFAULT_THEME, SHELL_DEFAULT};

const THEMES: [(&str, &str); 7] = [
    (DEFAULT_THEME, "AChart"),
    ("graphite", "Graphite"),
    ("stone", "Stone"),
    ("swiss", "Swiss"),
    ("print", "Print"),
    ("low-light", "Low light"),
    ("terminal", "Terminal"),
];

const OVERLAYS: [StaticField; 3] = [
    StaticField::bool("clear-signal", "Clear signal", false)
        .with_help("Colour-blind palette: blue up, orange down"),
    StaticField::bool("red-up", "Red up", false).with_help("Swap up and down colours"),
    StaticField::bool("projector", "Projector", false)
        .with_keywords(&["preset"])
        .with_help("Preset for higher contrast and larger text"),
];

const APPEARANCE: [StaticField; 2] = {
    let [theme, _, mode] = crate::APPEARANCE_FIELDS;
    [mode, theme]
};

const STACK: [StaticField; 4] = [
    OVERLAYS[0],
    OVERLAYS[1],
    OVERLAYS[2],
    StaticField::text(OVERLAYS_SETTING, "Overlay order", "")
        .with_help("File names separated by spaces, lowest first"),
];

const PICKERS: StaticSettingsSchema = StaticSettingsSchema::new(&[
    StaticGroup::inputs("Appearance", &APPEARANCE),
    StaticGroup::inputs("Adjustments", &STACK),
    crate::removal::GROUP,
    crate::shell::GROUP,
]);

/// What the app's settings can be set to that depends on this computer: the user's own themes
/// and the installed shells. Reading them opens files, so [`AChart`](crate::app::AChart) keeps
/// them from when Settings or the command palette opened.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct AppChoices {
    /// The names of the theme files in the user's folder, less the overlays, which lie on a
    /// theme rather than being one.
    themes: Vec<String>,
    /// The id and name of each installed shell.
    shells: Vec<(String, String)>,
}

impl AppChoices {
    pub(crate) fn read(host: &Host, files: &ThemeFiles) -> Self {
        let listed = files.list().themes.into_iter().filter(|listed| {
            listed.origin == ThemeOrigin::User
                && listed.file.as_ref().is_ok_and(|file| file.base.is_some())
        });
        Self {
            themes: listed.map(|listed| listed.name).collect(),
            ..Self::without_files(host)
        }
    }

    /// The choices less the user's own themes, which naming a saved value doesn't need.
    pub(super) fn without_files(host: &Host) -> Self {
        let shells = host.installed_shells().into_iter().map(|id| {
            let name = display_name(host, &id);
            (id, name)
        });
        Self {
            themes: Vec::new(),
            shells: shells.collect(),
        }
    }

    /// The bundled themes, the user's own, and `theme` if it is neither, such as one whose file
    /// was deleted.
    fn theme_options(&self, theme: &str) -> Vec<Choice> {
        let mut options: Vec<_> = THEMES.map(|(value, label)| choice(value, label)).into();
        let own = self.themes.iter().map(String::as_str);
        for name in own.chain([theme]) {
            if !options.iter().any(|option| option.value == name) {
                options.push(choice(name, &humanize_id(name)));
            }
        }
        options
    }

    /// The installed shells with the default first, `shell` if it isn't one of them, such as one
    /// the user removed, and None for plain windows.
    fn shell_options(&self, shell: &str) -> Vec<Choice> {
        let installed = self.shells.iter().filter(|(id, _)| id != SHELL_DEFAULT);
        let installed = installed.map(|(id, name)| choice(id, name));
        let mut options = vec![choice(SHELL_DEFAULT, "Workstation")];
        options.extend(installed);
        if !shell.is_empty() && !options.iter().any(|option| option.value == shell) {
            options.push(choice(shell, &humanize_id(shell)));
        }
        options.push(choice("", "None"));
        options
    }
}

fn choice(value: &str, label: &str) -> Choice {
    Choice {
        value: value.into(),
        label: label.into(),
    }
}

/// The same app fields and values for Settings, Search and the command palette.
pub(crate) fn app_fields(
    preferences: &Preferences,
    choices: &AppChoices,
) -> (SettingsSchema, Settings) {
    let saved = preferences.app(&crate::SETTINGS.to_schema());
    let appearance = current(&saved);
    let shell = saved.str(SHELL_SETTING).unwrap_or(SHELL_DEFAULT);
    let mut schema = PICKERS.to_schema();
    for field in schema.groups.iter_mut().flat_map(|group| &mut group.fields) {
        let (default, options) = match field.name.as_str() {
            THEME_SETTING => (DEFAULT_THEME, choices.theme_options(&appearance.theme)),
            SHELL_SETTING => (SHELL_DEFAULT, choices.shell_options(shell)),
            _ => continue,
        };
        let names = options.iter().map(|option| option.label.clone());
        field.keywords.extend(names);
        field.kind = FieldKind::Choice {
            default: default.into(),
            options,
        };
    }
    let mut values = appearance.write(saved);
    for overlay in OVERLAYS {
        let enabled = appearance.overlays.iter().any(|name| name == overlay.name);
        values = values.with(overlay.name, enabled);
    }
    (schema, values)
}

/// The fields of `schema` that the Appearance page and Search show, set to `values`. The rest
/// stay in the command palette: the overlays' order, which the switches set, and the shell while
/// it is the default and the only one, since plain windows are rarely what a user wants there.
pub(super) fn shown_fields(mut schema: SettingsSchema, values: &Settings) -> SettingsSchema {
    for group in &mut schema.groups {
        group.fields.retain(|field| match field.name.as_str() {
            SHELL_SETTING => has_other_shells(field) || changed_value(field, values).is_some(),
            name => name != OVERLAYS_SETTING,
        });
    }
    schema.groups.retain(|group| !group.fields.is_empty());
    schema
}

/// Whether the shell setting `field` offers more than the default shell and None.
fn has_other_shells(field: &Field) -> bool {
    matches!(&field.kind, FieldKind::Choice { options, .. } if options.len() > 2)
}

/// The overlays in `saved` as Changed lists them: each switch that is on, by its label, and the
/// names of the user's own.
pub(super) fn overlays_on(saved: &Settings) -> (Vec<StaticField>, Vec<String>) {
    let on = current(saved).overlays;
    let is_on = |field: &StaticField| on.iter().any(|name| name == field.name);
    let switches = OVERLAYS.into_iter().filter(is_on).collect();
    let own = on.iter().filter(|name| !is_switch(name)).cloned();
    (switches, own.collect())
}

/// Resolve legacy mode names the same way as the bundled theme directory at startup.
pub(crate) fn current(saved: &Settings) -> Appearance {
    let mut appearance = Appearance::from_settings(saved);
    if appearance.theme == "default" {
        DEFAULT_THEME.clone_into(&mut appearance.theme);
    }
    appearance
}

/// Translate display controls to a single edit of the underlying preference.
pub(crate) fn stored_value(field: &str, value: Setting, saved: &Settings) -> Option<Setting> {
    if field == OVERLAYS_SETTING {
        let Setting::Str(text) = value else {
            return None;
        };
        let names: Vec<_> = text.split_whitespace().collect();
        // Clearing the order is a reset of the user's own overlays: a switch has its own.
        if names.is_empty() {
            let mut on = current(saved).overlays;
            on.retain(|name| is_switch(name));
            return Some(Setting::Str(on.join(" ")));
        }
        return Some(Setting::Str(names.join(" ")));
    }
    if !is_switch(field) {
        return Some(value);
    }
    let Setting::Bool(enabled) = value else {
        return None;
    };
    let mut names = current(saved).overlays;
    if enabled {
        if names.len() >= MAX_OVERLAYS || names.iter().any(|name| name == field) {
            return None;
        }
        names.push(field.to_owned());
    } else {
        names.retain(|name| name != field);
    }
    Some(Setting::Str(names.join(" ")))
}

fn is_switch(field: &str) -> bool {
    OVERLAYS.iter().any(|overlay| overlay.name == field)
}

pub(crate) fn stored_field(field: &str) -> &str {
    if is_switch(field) {
        OVERLAYS_SETTING
    } else {
        field
    }
}

#[cfg(test)]
mod tests {
    use super::{AppChoices, Preferences, SHELL_SETTING, app_fields, shown_fields};

    #[test]
    fn the_shell_shows_once_a_second_one_is_installed() {
        let preferences = Preferences::empty(std::path::Path::new("unsaved"));
        let shown = |ids: &[&str]| {
            let shells = ids.iter().map(|&id| (id.to_owned(), id.to_owned()));
            let choices = AppChoices {
                shells: shells.collect(),
                ..AppChoices::default()
            };
            let (schema, values) = app_fields(&preferences, &choices);
            shown_fields(schema, &values).field(SHELL_SETTING).is_some()
        };
        assert!(!shown(&["shell.default"]));
        assert!(shown(&["shell.default", "shell.focus"]));
    }
}
