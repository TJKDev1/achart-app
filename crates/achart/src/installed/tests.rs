use std::fs;

use achart_desktop::{PermissionPrompt, PluginFile, PluginFolder};
use achart_host::manifest::Permission;

use super::{approved, folder_in, load};
use crate::bundled;
use crate::test_support::{
    FEED_ID, empty_folder, empty_host, feed_v2_wasm, feed_wasm, long_id_tool_wasm, sample_wasm,
    tool_and_node_feed_wasm, tool_feed_wasm,
};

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
fn an_installed_tool_loads_on_start_as_a_tool() {
    let folder = empty_folder("installed-tool");
    let installs = folder_in(&folder);
    install(&installs, tool_feed_wasm());
    let mut host = empty_host(&folder.join("workspace"));
    let loaded = load(&mut host, &installs, &bundled::table());
    assert_eq!(loaded.ids, [FEED_ID], "{:?}", loaded.problems);
    host.set_active_tool(Some(FEED_ID)).unwrap();
}

#[test]
fn an_installed_tool_the_app_cant_run_is_skipped_with_the_reason() {
    for (test, wasm, reason) in [
        ("long-id", long_id_tool_wasm(), "too long"),
        ("two-roles", tool_and_node_feed_wasm(), "another role"),
    ] {
        let folder = empty_folder(&format!("installed-tool-{test}"));
        let installs = folder_in(&folder);
        install(&installs, wasm);
        let mut host = empty_host(&folder.join("workspace"));
        let loaded = load(&mut host, &installs, &bundled::table());
        assert!(loaded.ids.is_empty(), "{test}");
        assert!(bundled::loaded_tools(&host).is_empty(), "{test}");
        assert!(host.manifest(FEED_ID).is_none(), "{test}: nor as a node");
        let [problem] = &loaded.problems[..] else {
            panic!("{test}: one problem: {:?}", loaded.problems);
        };
        assert!(problem.detail.contains(reason), "{}", problem.detail);
    }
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

#[test]
fn an_upgrade_that_asks_for_more_loads_with_the_old_grants() {
    let folder = empty_folder("installed-upgrade");
    let installs = folder_in(&folder);
    let old = PluginFile::from_wasm(feed_wasm()).unwrap();
    let mut prompt = PermissionPrompt::install(&old, installs.replaces(&old).unwrap(), None);
    prompt.approve();
    let approval = prompt.approval();
    // The new version installed with the answers the user gave the old one.
    let new = PluginFile::from_wasm(feed_v2_wasm()).unwrap();
    installs.install(&new, &approval).unwrap();

    let mut host = empty_host(&folder.join("workspace"));
    let loaded = load(&mut host, &installs, &[]);
    assert_eq!(loaded.ids, [FEED_ID], "loaded");
    assert_eq!(loaded.problems.len(), 1, "with a note to review it");
    let plugin = installs.plugin(FEED_ID).unwrap().unwrap();
    assert_eq!(approved(&plugin), approval.approved, "the old grants");
    assert_eq!(
        plugin.newly_asked(),
        [Permission::Notify],
        "and not the new ask"
    );
}

#[test]
fn a_module_swapped_after_approval_doesnt_load() {
    let folder = empty_folder("installed-swapped");
    let installs = folder_in(&folder);
    install(&installs, feed_wasm());
    fs::write(
        installs.folder().join(FEED_ID).join("plugin.wasm"),
        feed_v2_wasm(),
    )
    .unwrap();
    let mut host = empty_host(&folder.join("workspace"));
    let loaded = load(&mut host, &installs, &[]);
    assert!(loaded.ids.is_empty(), "not loaded");
    assert!(host.manifest(FEED_ID).is_none(), "not on the host");
    assert_eq!(loaded.problems.len(), 1, "reported");
}

#[test]
fn a_plugin_without_grants_doesnt_load() {
    let folder = empty_folder("installed-no-grants");
    let installs = folder_in(&folder);
    install(&installs, feed_wasm());
    fs::remove_file(installs.folder().join(FEED_ID).join("grants")).unwrap();
    let mut host = empty_host(&folder.join("workspace"));
    let loaded = load(&mut host, &installs, &[]);
    assert!(loaded.ids.is_empty(), "not loaded");
    assert!(
        host.bus().commands().is_empty(),
        "nothing of it joins the keymap"
    );
}
