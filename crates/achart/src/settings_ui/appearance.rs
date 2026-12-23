//! The app form shows themes by name and switches. Preferences keep the engine's theme name and
//! ordered list, so a bundled choice can coexist with the user's own files.

use achart_core::{Setting, Settings};
use achart_desktop::{
    Appearance, Host, MAX_OVERLAYS, OVERLAYS_SETTING, Preferences, SHELL_SETTING, THEME_SETTING,
    ThemeFiles, ThemeOrigin,
};
use achart_host::settings_schema::{
    Choice, FieldKind, SettingsSchema, StaticField, StaticGroup, StaticSettingsSchema, ToSchema,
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

/// The shell's choices with one installed: that one and None.
const ONE_SHELL: usize = 2;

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

    /// The installed shells, `shell` if it isn't one, such as one the user removed, and None for
    /// plain windows.
    fn shell_options(&self, shell: &str) -> Vec<Choice> {
        let installed = self.shells.iter().map(|(id, name)| choice(id, name));
        let mut options: Vec<_> = installed.collect();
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
        group.fields.retain(|field| match &field.kind {
            FieldKind::Choice { options, .. } if field.name == SHELL_SETTING => {
                options.len() > ONE_SHELL || changed_value(field, values).is_some()
            }
            FieldKind::Bool { .. }
            | FieldKind::Int { .. }
            | FieldKind::F64 { .. }
            | FieldKind::Colour { .. }
            | FieldKind::Choice { .. }
            | FieldKind::LineStyle { .. }
            | FieldKind::Text { .. }
            | FieldKind::Column { .. } => field.name != OVERLAYS_SETTING,
        });
    }
    schema.groups.retain(|group| !group.fields.is_empty());
    schema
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
