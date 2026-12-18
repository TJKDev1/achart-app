//! Single-step Undo/Redo for preference edits that live outside the workspace graph
//! (`docs/SETTINGS.md` §6, §12).

use achart_core::{Setting, Settings};
use achart_desktop::{Host, Preferences, PreferencesError};
use achart_host::settings_schema::{ToSchema, same_setting};

use super::catalog::plugin_schema;
use crate::toast::Walk;

/// Before and after values for one preference edit so Undo and Redo can swap between them.
///
/// App edits store a single field because [`Preferences::set_app_value`] updates one key at a
/// time; plugin default edits store the whole [`Settings`] because [`Preferences::set_plugin`]
/// validates and writes the plugin's full table.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum PrefSnapshot {
    App {
        field: String,
        before: Setting,
        after: Setting,
    },
    Plugin {
        plugin: String,
        before: Settings,
        after: Settings,
    },
}

/// The most recent preference edit made through Settings, undoable until a newer graph edit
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

    /// Whether `walk` should act on this preference edit instead of the workspace graph.
    #[must_use]
    pub(crate) fn applies_to(&self, walk: Walk, revision: u64) -> bool {
        self.revision == revision
            && match walk {
                Walk::Undo => !self.undone,
                Walk::Redo => self.undone,
            }
    }

    /// Restores the `before` or `after` state in `preferences` and returns the changed app field
    /// name (if it was an app setting) so the caller can refresh theme or shell live.
    ///
    /// # Errors
    ///
    /// Propagates [`PreferencesError`] if writing `preferences.toml` fails.
    pub(crate) fn apply(
        &mut self,
        host: &Host,
        preferences: &mut Preferences,
        walk: Walk,
    ) -> Result<Option<String>, PreferencesError> {
        let app_field = match &self.snapshot {
            PrefSnapshot::App {
                field,
                before,
                after,
            } => {
                let target = match walk {
                    Walk::Undo => before,
                    Walk::Redo => after,
                };
                write_app_setting(preferences, field, target)?;
                Some(field.clone())
            }
            PrefSnapshot::Plugin {
                plugin,
                before,
                after,
            } => {
                let target = match walk {
                    Walk::Undo => before,
                    Walk::Redo => after,
                };
                if let Some(schema) = plugin_schema(host, plugin) {
                    preferences.set_plugin(plugin, schema, target.clone())?;
                }
                None
            }
        };
        self.undone = walk == Walk::Undo;
        Ok(app_field)
    }
}

/// Writes `value` for `field` in [`crate::SETTINGS`], resetting it out of `preferences.toml` when
/// it matches the field's default so `preferences.toml` stays clean.
pub(crate) fn write_app_setting(
    preferences: &mut Preferences,
    field: &str,
    value: &Setting,
) -> Result<(), PreferencesError> {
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
