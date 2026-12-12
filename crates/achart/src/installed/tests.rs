use std::fs;

use achart_desktop::{PermissionPrompt, PluginFile, PluginFolder};
use achart_host::manifest::Permission;

use super::{approved, folder_in, load};
use crate::bundled;
use crate::test_support::{FEED_ID, empty_folder, empty_host, feed_wasm, sample_wasm};

/// Installs `wasm` in `installs` as if the user approved what the prompt starts with.
fn install(installs: &PluginFolder, wasm: Vec<u8>) {
    let file = PluginFile::from_wasm(wasm).unwrap();
    let mut prompt = PermissionPrompt::install(&file, installs.replaces(&file).unwrap(), None);
    prompt.approve();
    installs.install(&file, &prompt.approval()).unwrap();
}

#[test]
fn installed_plugins_load_on_start_with_their_stored_grants() {
    let folder = empty_folder("installed-load");
    let installs = folder_in(&folder);
    install(&installs, feed_wasm());
    let mut host = empty_host(&folder.join("workspace"));
    let loaded = load(&mut host, &installs, &bundled::table());
    assert_eq!(loaded.ids, [FEED_ID], "the feed loaded");
    assert!(loaded.problems.is_empty(), "{:?}", loaded.problems);
    let plugin = installs.plugin(FEED_ID).unwrap().unwrap();
    assert_eq!(
        approved(&plugin)[0],
        Permission::Net(vec!["api.example.com".into()]),
        "with what the user approved"
    );
}

#[test]
fn an_installed_plugin_cant_take_a_bundled_id() {
    let folder = empty_folder("installed-bundled");
    let installs = folder_in(&folder);
    install(&installs, sample_wasm());
    let mut host = empty_host(&folder.join("workspace"));
    let loaded = load(&mut host, &installs, &bundled::table());
    assert!(loaded.ids.is_empty(), "not loaded");
    assert_eq!(loaded.problems.len(), 1, "and reported");
}

#[test]
fn a_missing_folder_holds_no_plugins() {
    let folder = empty_folder("installed-none");
    let mut host = empty_host(&folder);
    let loaded = load(&mut host, &folder_in(&folder.join("missing")), &[]);
    assert!(loaded.ids.is_empty(), "nothing loaded");
    assert!(loaded.problems.is_empty(), "nothing wrong");
}

#[test]
fn a_damaged_install_is_skipped_and_reported() {
    let folder = empty_folder("installed-damaged");
    let installs = folder_in(&folder);
    install(&installs, feed_wasm());
    fs::write(installs.folder().join(FEED_ID).join("plugin.wasm"), b"x").unwrap();
    let mut host = empty_host(&folder.join("workspace"));
    let loaded = load(&mut host, &installs, &[]);
    assert!(loaded.ids.is_empty(), "not loaded");
    assert_eq!(loaded.problems.len(), 1, "reported");
}
