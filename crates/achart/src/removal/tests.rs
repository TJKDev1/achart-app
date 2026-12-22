use std::fs;
use std::path::Path;

use achart_chart::{Problem, SeriesProblem};
use achart_core::SeriesId;
use achart_desktop::{Host, Preferences};
use achart_host::settings_schema::ToSchema;

use super::{
    REMOVED_COMMAND, REMOVED_SETTING, add_removed, drop_removed, is_removal, load, load_by_id,
    mark_command, module_of, removed_ids, restore_commands,
};
use crate::bundled::{self, CANDLES, KRAKEN_SOURCE, LINE, SAMPLE_SOURCE, SHELL_DEFAULT};
use crate::test_support::{bundled_folder, empty_folder, empty_host, hand_empty_preferences};
use crate::{SETTINGS, preferences};

/// A host whose preferences, in `folder`, hold the removal of each of `ids`.
fn host_without(folder: &Path, ids: &[&str]) -> Host {
    let mut host = empty_host(folder);
    hand_empty_preferences(&mut host, folder);
    for id in ids {
        add_removed(preferences::of_mut(&mut host).unwrap(), id).unwrap();
    }
    host
}

/// The ids and titles of the commands that restore what `host` lacks.
fn restores(host: &Host) -> Vec<(String, String)> {
    restore_commands(host)
        .map(|command| (command.id, command.title))
        .collect()
}

#[test]
fn the_list_of_removed_plugins_is_saved_and_keeps_unknown_ids() {
    let folder = empty_folder("removed-list");
    let path = folder.join("preferences.toml");
    let mut saved = Preferences::empty(&path);
    assert!(removed_ids(&saved).is_empty());
    for id in [LINE, "ind.later", LINE] {
        add_removed(&mut saved, id).unwrap();
    }
    let mut again = Preferences::open(&path).unwrap();
    assert_eq!(removed_ids(&again), ["ind.later", LINE], "each once");
    drop_removed(&mut again, LINE).unwrap();
    assert_eq!(removed_ids(&again), ["ind.later"]);
    drop_removed(&mut again, "ind.later").unwrap();
    assert!(removed_ids(&again).is_empty());
    let text = fs::read_to_string(&path).unwrap();
    assert!(
        !text.contains(REMOVED_SETTING),
        "an empty list isn't kept: {text}"
    );
    assert!(
        SETTINGS.to_schema().field(REMOVED_SETTING).is_none(),
        "no settings page shows ids"
    );
}

#[test]
fn a_repeated_id_in_the_file_counts_once() {
    let folder = empty_folder("removed-repeated");
    let path = folder.join("preferences.toml");
    fs::write(
        &path,
        "version = 1\n\n[app]\n\"plugins.removed\" = \"chart.line  chart.line\"\n",
    )
    .unwrap();
    assert_eq!(removed_ids(&Preferences::open(&path).unwrap()), [LINE]);
}

#[test]
fn the_start_leaves_out_the_removed_plugins_and_knows_their_names() {
    let folder = empty_folder("removed-start");
    let modules = bundled_folder(&folder);
    let table = bundled::table();
    let mut host = host_without(&folder, &[CANDLES, SHELL_DEFAULT, "ind.later"]);
    let loaded = load(&mut host, &modules, &table);
    assert!(loaded.problems.is_empty(), "{:?}", loaded.problems);
    assert!(loaded.missing(&table).is_empty(), "the app starts");
    assert!(
        loaded.series_schema(CANDLES).is_some(),
        "a new chart's candles need it"
    );
    for id in [CANDLES, SHELL_DEFAULT] {
        assert!(host.manifest(id).is_none(), "{id} isn't loaded");
    }
    for id in [SAMPLE_SOURCE, KRAKEN_SOURCE, LINE] {
        assert!(host.manifest(id).is_some(), "{id} is");
    }
    assert_eq!(
        host.removed_plugins().values().collect::<Vec<_>>(),
        ["Candles", "Workstation"]
    );

    let schema = load_by_id(&mut host, &modules, &table, CANDLES).unwrap();
    assert!(schema.is_some());
    assert!(host.manifest(CANDLES).is_some(), "back");
}

#[test]
fn a_removed_required_plugin_still_needs_its_module() {
    let folder = empty_folder("removed-no-module");
    let modules = bundled_folder(&folder);
    fs::remove_file(modules.join("chart.candles.wasm")).unwrap();
    let table = bundled::table();
    let mut host = host_without(&folder, &[CANDLES]);
    let loaded = load(&mut host, &modules, &table);
    assert_eq!(loaded.missing(&table), [CANDLES]);
    let error = load_by_id(&mut host, &modules, &table, CANDLES).unwrap_err();
    assert!(error.contains("no module of chart.candles"), "{error}");
}

#[test]
fn a_module_is_found_by_its_id_whatever_its_name() {
    let folder = empty_folder("removed-module-name");
    let modules = bundled_folder(&folder);
    fs::rename(modules.join("chart.line.wasm"), modules.join("0.wasm")).unwrap();
    fs::write(modules.join("00.wasm"), b"not a module").unwrap();
    let (path, manifest) = module_of(&modules, LINE).unwrap();
    assert_eq!(path, modules.join("0.wasm"));
    assert_eq!(manifest.display_name(), "Line");
    let missing = module_of(&folder.join("none"), LINE).unwrap_err();
    assert!(missing.contains("couldn't list"), "{missing}");
}

#[test]
fn the_commands_restore_each_and_mark_only_required_ones() {
    let folder = empty_folder("removed-commands");
    let modules = bundled_folder(&folder);
    let table = bundled::table();
    let mut host = host_without(&folder, &[LINE]);
    load(&mut host, &modules, &table);
    let line = (
        "plugins.restore.chart.line".to_owned(),
        "Restore Line".to_owned(),
    );
    assert_eq!(restores(&host), std::slice::from_ref(&line));
    assert_eq!(mark_command(&host, &table), None, "Line isn't required");

    host.unload_plugin_keeping(CANDLES).unwrap();
    let mark = mark_command(&host, &table).unwrap();
    assert_eq!(
        (mark.id.as_str(), mark.title.as_str()),
        (REMOVED_COMMAND, "Candles removed")
    );
    host.unload_plugin_keeping(SHELL_DEFAULT).unwrap();
    assert_eq!(mark_command(&host, &table).unwrap().title, "2 removed");
    assert_eq!(restores(&host).len(), 3);

    for id in [CANDLES, SHELL_DEFAULT, LINE] {
        load_by_id(&mut host, &modules, &table, id).unwrap();
    }
    assert!(restores(&host).is_empty());
    assert_eq!(mark_command(&host, &table), None);
}

#[test]
fn only_a_removed_kind_needs_no_notice() {
    let folder = empty_folder("removed-problem");
    let modules = bundled_folder(&folder);
    let mut host = host_without(&folder, &[LINE]);
    load(&mut host, &modules, &bundled::table());
    let problem = |kind| SeriesProblem {
        series: SeriesId(0),
        kind,
    };
    assert!(is_removal(
        &host,
        &problem(Problem::UnknownKind(LINE.into()))
    ));
    let other = problem(Problem::UnknownKind("chart.other".into()));
    assert!(!is_removal(&host, &other), "one the app never had");
    assert!(!is_removal(&host, &problem(Problem::Draw("failed".into()))));
}
