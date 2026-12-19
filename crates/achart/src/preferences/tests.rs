use achart_desktop::{MODE_SETTING, Preferences, PreferencesError};
use achart_host::settings_schema::ToSchema;

use super::{of, of_mut};
use crate::test_support::{empty_folder, empty_host};

#[test]
fn before_the_app_hands_them_over_there_are_none_to_change() {
    let folder = empty_folder("preferences-not-held");
    let mut host = empty_host(&folder);
    assert!(
        matches!(of_mut(&mut host), Err(PreferencesError::NotHeld)),
        "no preferences to change before the hand-over"
    );
}

#[test]
fn the_app_reads_and_changes_the_ones_the_host_holds() {
    let folder = empty_folder("preferences-held");
    let path = folder.join("preferences.toml");
    let mut host = empty_host(&folder);
    host.set_preferences(Preferences::empty(&path));
    assert_eq!(of(&host).path(), path, "the file the app handed over");
    let schema = crate::SETTINGS.to_schema();
    of_mut(&mut host)
        .unwrap()
        .set_app_value(&schema, MODE_SETTING, "light")
        .unwrap();
    assert_eq!(
        of(&host).app(&schema).str(MODE_SETTING),
        Ok("light"),
        "a change through of_mut reads back through of"
    );
    assert_eq!(
        Preferences::open(&path)
            .unwrap()
            .app(&schema)
            .str(MODE_SETTING),
        Ok("light"),
        "and reaches the file"
    );
}
