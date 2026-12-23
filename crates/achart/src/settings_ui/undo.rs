//! Single-step Undo/Redo for app setting edits, which live outside the workspace graph
//! (`docs/SETTINGS.md` §6, §12).

use achart_core::Setting;
use achart_desktop::{
    MODE_SETTING, OVERLAYS_SETTING, Preferences, PreferencesError, THEME_SETTING,
};
use achart_host::settings_schema::{StaticSettingsSchema, ToSchema, same_setting};

use crate::toast::Walk;

/// Before and after values for one app setting edit, so Undo and Redo can swap between them.
///
/// Edits of a plugin's defaults go through [`Host::set_your_defaults`](achart_desktop::Host),
/// whose step in the graph's history takes the file back with it (engine ADR 0062), so only the
/// app's own settings, which no plugin owns, need this.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PrefSnapshot {
    /// What the toast called the edit, such as "Dark mode".
    pub(crate) label: String,
    pub(crate) field: String,
    pub(crate) before: Setting,
    pub(crate) after: Setting,
}

/// The most recent app setting edit made through Settings, undoable until a newer graph edit
/// advances the graph's revision.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PrefUndo {
    snapshot: PrefSnapshot,
    /// Whether the edit has been undone (ready to redo) or is applied (ready to undo).
    undone: bool,
    /// Graph revision when the preference edit ran; a newer graph edit supersedes this entry.
    revision: u64,
}

impl PrefUndo {
    /// Records a newly applied preference change at graph `revision`.
    #[must_use]
    pub(crate) fn new(snapshot: PrefSnapshot, revision: u64) -> Self {
        Self {
            snapshot,
            undone: false,
            revision,
        }
    }

    /// Stays the edit to undo although the graph's revision went from `from` to `to`, by changes
    /// that aren't a step to undo.
    pub(crate) fn follow(&mut self, from: u64, to: u64) {
        if self.revision == from {
            self.revision = to;
        }
    }

    /// What the toast called the edit.
    pub(crate) fn label(&self) -> &str {
        &self.snapshot.label
    }

    /// Whether `walk` should act on this preference edit instead of the workspace graph.
    #[must_use]
    pub(crate) fn applies_to(&self, walk: Walk, revision: u64) -> bool {
        self.revision == revision
            && match walk {
                Walk::Undo => !self.undone,
                Walk::Redo => self.undone,
            }
    }

    /// Restores the `before` or `after` value in `preferences` and returns the changed field's
    /// name so the caller can refresh theme or shell live.
    ///
    /// # Errors
    ///
    /// Propagates [`PreferencesError`] if writing `preferences.toml` fails.
    pub(crate) fn apply(
        &mut self,
        preferences: &mut Preferences,
        walk: Walk,
    ) -> Result<String, PreferencesError> {
        let PrefSnapshot {
            field,
            before,
            after,
            ..
        } = &self.snapshot;
        let target = match walk {
            Walk::Undo => before,
            Walk::Redo => after,
        };
        write_app_setting(preferences, field, target)?;
        self.undone = walk == Walk::Undo;
        Ok(field.clone())
    }
}

/// Writes `value` for `field` in [`crate::SETTINGS`], resetting it out of `preferences.toml` when
/// it matches the field's default. Migrating a legacy theme writes all three appearance
/// fields together, including defaults, so the file never holds a partial migration.
pub(crate) fn write_app_setting(
    preferences: &mut Preferences,
    field: &str,
    value: &Setting,
) -> Result<(), PreferencesError> {
    // Old theme names encoded the mode and sometimes an overlay. Split them in one
    // write so a new theme keeps that mode and an explicit System choice takes effect.
    if matches!(field, THEME_SETTING | MODE_SETTING | OVERLAYS_SETTING) {
        let appearance = StaticSettingsSchema::new(&[crate::APPEARANCE_GROUP]).to_schema();
        let saved = preferences.app(&appearance);
        let current = super::appearance::current(&saved);
        if saved.str(THEME_SETTING).ok() != Some(current.theme.as_str()) {
            return preferences
                .set_app(&appearance, current.write(saved).with(field, value.clone()));
        }
    }
    let schema = crate::SETTINGS.to_schema();
    if schema
        .field(field)
        .is_some_and(|spec| same_setting(value, &spec.default_value()))
    {
        preferences.reset_app_value(field)
    } else {
        preferences.set_app_value(&schema, field, value.clone())
    }
}
