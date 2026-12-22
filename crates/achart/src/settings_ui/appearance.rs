//! The app form shows named themes and switches. Preferences keep the engine's theme
//! name and ordered list so a bundled choice can coexist with the user's own files.

use achart_core::{Setting, Settings};
use achart_desktop::{Appearance, MAX_OVERLAYS, OVERLAYS_SETTING, Preferences, THEME_SETTING};
use achart_host::settings_schema::{
    Choice, FieldKind, SettingsSchema, StaticField, StaticGroup, StaticSettingsSchema, ToSchema,
};

use crate::bundled::DEFAULT_THEME;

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

const CUSTOM_THEME: &str = "custom-theme";

const APPEARANCE: [StaticField; 3] = {
    let [theme, _, mode] = crate::APPEARANCE_FIELDS;
    [
        theme,
        StaticField::text(CUSTOM_THEME, "Custom theme", "").with_help("Theme file name"),
        mode.with_help("Light or dark, or follow the system"),
    ]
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
    StaticGroup::inputs("Overlays", &STACK),
    crate::removal::GROUP,
    crate::shell::GROUP,
]);

/// The same app fields and values for Settings, Search, Changed and the command palette.
pub(crate) fn app_fields(preferences: &Preferences) -> (SettingsSchema, Settings) {
    let saved = preferences.app(&crate::SETTINGS.to_schema());
    let appearance = current(&saved);
    let custom = !THEMES.iter().any(|(name, _)| *name == appearance.theme);
    let mut schema = PICKERS.to_schema();
    if let Some(theme) = schema
        .groups
        .iter_mut()
        .flat_map(|group| &mut group.fields)
        .find(|field| field.name == THEME_SETTING)
    {
        let mut options: Vec<_> = THEMES
            .iter()
            .map(|&(value, label)| Choice {
                value: value.into(),
                label: label.into(),
            })
            .collect();
        if custom {
            options.push(Choice {
                value: appearance.theme.clone(),
                label: "Custom".into(),
            });
        }
        theme
            .keywords
            .extend(options.iter().map(|option| option.label.clone()));
        theme.kind = FieldKind::Choice {
            default: DEFAULT_THEME.into(),
            options,
        };
    }
    let values = appearance.write(saved);
    let mut values = values.with(
        CUSTOM_THEME,
        if custom {
            appearance.theme.as_str()
        } else {
            ""
        },
    );
    for overlay in OVERLAYS {
        let enabled = appearance.overlays.iter().any(|name| name == overlay.name);
        values = values.with(overlay.name, enabled);
    }
    (schema, values)
}

/// Resolve legacy mode names the same way as the bundled theme directory at startup.
pub(crate) fn current(saved: &Settings) -> Appearance {
    let mut appearance = Appearance::from_settings(saved);
    if appearance.theme == "default" {
        DEFAULT_THEME.clone_into(&mut appearance.theme);
    }
    appearance
}

pub(super) fn is_file_input(field: &str) -> bool {
    matches!(field, CUSTOM_THEME | OVERLAYS_SETTING)
}

/// Translate display controls to a single edit of the underlying preference.
pub(crate) fn stored_value(field: &str, value: Setting, saved: &Settings) -> Option<Setting> {
    if is_file_input(field) {
        let Setting::Str(text) = value else {
            return None;
        };
        if field == OVERLAYS_SETTING {
            return Some(Setting::Str(
                text.split_whitespace().collect::<Vec<_>>().join(" "),
            ));
        }
        let name = text.trim();
        return Some(Setting::Str(
            if name.is_empty() { DEFAULT_THEME } else { name }.to_owned(),
        ));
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
    if field == CUSTOM_THEME {
        THEME_SETTING
    } else if is_switch(field) {
        OVERLAYS_SETTING
    } else {
        field
    }
}
