use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::slice;

use achart_chart::ChartView;
use achart_core::{ChartId, ChartState, Owner, Settings, Timestamp, WindowId};
use achart_desktop::{
    App, Dialogs, FramePosition, FrameSize, Host, LayerTarget, MultiWindowApp, NewChart,
    PLUGINS_FOLDER, Preferences, SavedWindow, Subject, TargetScope, TrustMark, Variant,
    WORKSPACE_FILE, WindowFrame, WindowKey, Windows,
};
use achart_draw::Color;
use achart_draw::theme::ColorToken;
use achart_host::catalog::{Entry, EntryKind};
use achart_view::{Beside, ChartLayout, Direction, Place, Viewport};

use super::{
    Args, ICONS, Opening, Pick, add_recent, app, args, clean_up, host_with_preferences,
    load_plugins, load_plugins_and_bars, new_host, open_recent, open_theme, open_trust,
    open_windows, release_unsaved, remove_untouched, saver_for, start, start_notices,
    stores_before_open, theme_folder, unopened_message, window_icon, window_options,
    workspace_folder,
};
use crate::app::{AChart, Saver};
use crate::bundled::{self, CANDLES, SAMPLE_SOURCE, SAMPLE_SYMBOL, SHELL_DEFAULT};
use crate::charts::{self, Picked};
use crate::dialogs;
use crate::foot::Foot;
use crate::in_use::Access;
use crate::in_use::InUse;
use crate::installed;
use crate::picker::draw::Surface;
use crate::preferences;
use crate::recent::{RECENT_FILE, Recent};
use crate::test_support::{
    CATALOG_ID, HalfEm, add_plugin_node, bars, bars_with_volume, candles_wasm, catalog_wasm,
    empty_folder, empty_host, hand_empty_preferences, host_for, host_with_catalog,
    host_with_sample, redo, run_catalog, sample_wasm, shell_wasm, store_at, undo, volume_wasm,
};
use crate::trust::Trust;
use crate::trust_mark;
use crate::workspace::{self, Location, Started, Unopened};

#[test]
fn the_windows_open_with_the_apps_title_step_and_icon() {
    let options = window_options(achart_draw::theme::Theme::default());
    assert_eq!(options.title, app::TITLE);
    assert_eq!(options.step_every, crate::STEP_EVERY);
    assert!(options.icon.is_some(), "the brand mark");
}

#[test]
fn each_icon_is_square_rgba_of_its_side() {
    for (side, rgba) in ICONS {
        let pixels = usize::try_from(side * side).unwrap();
        assert_eq!(rgba.len(), pixels * 4, "four bytes a pixel at {side}");
    }
    // `with_rgba` replaces an image of a side the icon already has.
    let sides = ICONS.iter().map(|&(side, _)| side);
    assert!(
        sides.is_sorted_by(|a, b| a < b),
        "the smallest first, no side twice"
    );
    assert!(window_icon().is_ok(), "the system makes an icon of them");
}

#[test]
fn the_arguments_are_a_plugin_to_install_and_a_workspace() {
    let parse = |list: &[&str]| args(list.iter().map(OsString::from));
    assert_eq!(parse(&[]), Ok(Args::default()), "no arguments");
    assert_eq!(
        parse(&["--install", "feed.wasm"]),
        Ok(Args {
            install: Some(PathBuf::from("feed.wasm")),
            workspace: None
        }),
        "a file to install"
    );
    assert_eq!(
        parse(&["--workspace", "desk", "--install", "feed.wasm"]),
        Ok(Args {
            install: Some(PathBuf::from("feed.wasm")),
            workspace: Some(PathBuf::from("desk"))
        }),
        "both, in any order"
    );
    assert!(parse(&["--install"]).is_err(), "no file");
    assert!(parse(&["--workspace"]).is_err(), "no folder");
    assert!(parse(&["feed.wasm"]).is_err(), "no flag");
    assert!(
        parse(&["--install", "a.wasm", "b.wasm"]).is_err(),
        "two files"
    );
    assert!(
        parse(&["--workspace", "a", "--workspace", "b"]).is_err(),
        "two workspaces"
    );
}

fn claim_workspace(
    data: &Path,
    workspace: Option<PathBuf>,
    recent: &Recent,
) -> Result<super::Claimed, String> {
    super::claim_workspace(data, workspace, recent, &mut Vec::new())
}

/// The folders of `recent`, newest first.
fn folders(recent: &Recent) -> Vec<PathBuf> {
    recent
        .entries()
        .into_iter()
        .map(|entry| entry.folder)
        .collect()
}

#[test]
fn a_folder_whose_first_save_crashed_after_copying_stores_is_a_workspaces() {
    let root = empty_folder("workspace-arg-crashed");
    let numbered = root.join("stores-1");
    fs::create_dir_all(numbered.join("src.sample")).unwrap();
    fs::write(numbered.join("src.sample/store"), b"").unwrap();
    fs::write(numbered.join("in use"), b"").unwrap();
    fs::write(root.join(".workspace.lock"), b"").unwrap();
    assert_eq!(workspace_folder(&root), Ok(root.clone()));
    // A plugin had claimed the name of an account, and a write to its store was cut short.
    for claim in ["claim broker.paper main", "write broker.paper"] {
        fs::write(numbered.join(claim), b"").unwrap();
    }
    fs::create_dir(numbered.join("broker.paper")).unwrap();
    fs::write(numbered.join("broker.paper/store.partial.a1"), b"").unwrap();
    assert_eq!(workspace_folder(&root), Ok(root.clone()), "with a claim");
    for other in ["stores-one", "stores", "stores-+1", "stores-007"] {
        let other = root.join(other);
        fs::create_dir(&other).unwrap();
        assert!(
            workspace_folder(&root).is_err(),
            "{other:?} isn't one of ours"
        );
        fs::remove_dir(&other).unwrap();
    }
}

#[test]
fn a_workspace_folder_is_a_folder_or_a_new_one_where_one_could_go() {
    let root = empty_folder("workspace-arg");
    let empty = root.join("empty");
    fs::create_dir_all(empty.join(PLUGINS_FOLDER)).unwrap();
    fs::write(empty.join(".DS_Store"), b"").unwrap();
    assert_eq!(
        workspace_folder(&empty),
        Ok(empty.clone()),
        "a folder with nothing but a workspace's stores and the system's files"
    );
    let file = root.join("file");
    fs::write(&file, b"").unwrap();
    let error = workspace_folder(&root).unwrap_err();
    assert!(error.contains("holds other files"), "{error}");
    fs::remove_file(&file).unwrap();
    fs::remove_dir_all(&empty).unwrap();
    fs::write(root.join("workspace.json.partial"), b"{").unwrap();
    let store = root.join(PLUGINS_FOLDER).join("src.sample");
    fs::create_dir_all(&store).unwrap();
    fs::write(store.join("store"), b"").unwrap();
    fs::write(store.join("store.partial"), b"").unwrap();
    assert_eq!(
        workspace_folder(&root),
        Ok(root.clone()),
        "a crashed first save's files and a workspace's stores"
    );
    fs::write(store.join("index.js"), b"").unwrap();
    let error = workspace_folder(&root).unwrap_err();
    assert!(
        error.contains("holds other files"),
        "another tool's plugins: {error}"
    );
    fs::remove_file(store.join("index.js")).unwrap();
    fs::create_dir_all(root.join(PLUGINS_FOLDER).join("Not An Id")).unwrap();
    assert!(
        workspace_folder(&root).is_err(),
        "a folder not named after a plugin"
    );
    fs::remove_dir(root.join(PLUGINS_FOLDER).join("Not An Id")).unwrap();
    fs::write(&file, b"").unwrap();
    fs::write(root.join(WORKSPACE_FILE), b"{}").unwrap();
    assert_eq!(
        workspace_folder(&root),
        Ok(root.clone()),
        "a workspace among other files"
    );
    assert_eq!(
        workspace_folder(&root.join("new")),
        Ok(root.join("new")),
        "a new one in a folder that's there"
    );
    let error = workspace_folder(&file).unwrap_err();
    assert!(error.contains("isn't a folder"), "{error}");
    let error = workspace_folder(&root.join("typo/new")).unwrap_err();
    assert!(error.contains("nor the one"), "{error}");
    assert_eq!(
        workspace_folder(Path::new("new")),
        Ok(std::env::current_dir().unwrap().join("new")),
        "made absolute"
    );
}

#[test]
fn a_given_workspace_is_claimed_or_run_without_saving_if_another_run_has_it() {
    let data = empty_folder("claim-given");
    let recent = Recent::empty(data.join(RECENT_FILE));
    let given = data.join("given");
    let first = claim_workspace(&data, Some(given.clone()), &recent).unwrap();
    assert_eq!(first.folder, given);
    assert!(given.is_dir(), "made");
    assert!(first.in_use.is_some() && first.access == Access::Free);
    let second = claim_workspace(&data, Some(given.clone()), &recent).unwrap();
    assert_eq!(second.folder, given, "the folder it was given");
    assert!(
        second.in_use.is_none() && second.access == Access::Held,
        "held by the first run"
    );
    drop(first);
    let again = claim_workspace(&data, Some(given), &recent).unwrap();
    assert!(
        again.in_use.is_some() && again.access == Access::Free,
        "free once the first run ends"
    );
    assert!(claim_workspace(&data, Some(data.join("x/y")), &recent).is_err());
    // Where the file system can't lock, the run goes on without a lock and saves.
    let unlockable = empty_folder("claim-given-unlockable");
    fs::write(unlockable.join("locks"), b"").unwrap();
    let carried = claim_workspace(&unlockable, Some(data.join("given")), &recent).unwrap();
    assert!(carried.in_use.is_none() && carried.access == Access::Free);
}

#[test]
fn a_run_starts_in_the_newest_free_recent_workspace_or_a_free_default() {
    let data = empty_folder("claim-recent");
    let mut recent = Recent::empty(data.join(RECENT_FILE));
    let default = data.join("workspaces").join("default");
    let first = claim_workspace(&data, None, &recent).unwrap();
    assert_eq!(first.folder, default, "no recent workspace");
    assert!(default.is_dir(), "made");
    assert_eq!(first.pick, Pick::Chosen);
    let second = claim_workspace(&data, None, &recent).unwrap();
    assert_eq!(
        second.folder,
        data.join("workspaces").join("default 2"),
        "the first run has default"
    );
    assert!(second.in_use.is_some() && second.access == Access::Free);
    assert_eq!(second.pick, Pick::Fallback, "a new default 2");
    drop((first, second));

    let (a, b) = (data.join("a"), data.join("b"));
    for folder in [&a, &b] {
        fs::create_dir_all(folder).unwrap();
        workspace::write_empty(folder).unwrap();
    }
    let newer = data.join("newer");
    fs::create_dir_all(&newer).unwrap();
    fs::write(newer.join(WORKSPACE_FILE), br#"{"version": 4000000000}"#).unwrap();
    recent.add(&a).unwrap();
    recent.add(&data.join("gone")).unwrap();
    recent.add(&b).unwrap();
    recent.add(&newer).unwrap();
    let newest = claim_workspace(&data, None, &recent).unwrap();
    assert_eq!(
        newest.folder, b,
        "where the user was, past the one a newer app wrote"
    );
    assert!(
        InUse::take(&data, &newer).is_ok(),
        "nor holds the newer one's lock"
    );
    let next = claim_workspace(&data, None, &recent).unwrap();
    assert_eq!(next.folder, a, "skipping the one held and the one gone");
    let last = claim_workspace(&data, None, &recent).unwrap();
    assert_eq!(last.folder, default);
    assert!(
        !data.join("gone").exists(),
        "a gone workspace isn't made again"
    );

    let unlockable = empty_folder("claim-recent-unlockable");
    fs::write(unlockable.join("locks"), b"").unwrap();
    let carried = claim_workspace(&unlockable, None, &recent).unwrap();
    assert_eq!(carried.folder, b, "carries on without a lock");
    assert!(carried.in_use.is_none() && carried.access == Access::Free);
}

#[test]
fn a_fallback_run_the_user_only_looked_at_leaves_nothing_behind() {
    let data = empty_folder("claim-fallback");
    let workspaces = data.join("workspaces");
    let default = workspaces.join("default");
    fs::create_dir_all(&default).unwrap();
    let held = InUse::take(&data, &default).unwrap();
    let recent = open_recent(data.join(RECENT_FILE));
    let claimed = claim_workspace(&data, None, &recent).unwrap();
    assert_eq!(claimed.folder, workspaces.join("default 2"));
    assert_eq!(claimed.pick, Pick::Fallback);
    drop(claimed.in_use);
    {
        let (mut app, mut host) = AChart::picked_for_test(&claimed.folder, &data, Pick::Fallback);
        assert!(app.recent.entries().is_empty(), "not in the recent list");
        let window = app.windows.keys()[0];
        assert!(app.close_requested(&mut host, window).is_ok());
        assert!(app.recent.entries().is_empty(), "nor once it closed");
    }
    assert!(
        !claimed.folder.join(WORKSPACE_FILE).exists(),
        "closing saved nothing"
    );
    remove_untouched(&data, &claimed.folder).unwrap();
    drop(held);
    assert!(!claimed.folder.exists(), "default 2 is gone");

    let recent = open_recent(data.join(RECENT_FILE));
    let next = claim_workspace(&data, None, &recent).unwrap();
    assert_eq!(next.folder, default, "the next start is in default");
}

#[test]
fn a_fallback_run_whose_window_the_system_placed_leaves_nothing_behind() {
    let data = empty_folder("claim-fallback-frame");
    let folder = data.join("workspaces").join("default 2");
    {
        let (mut app, mut host) = AChart::picked_for_test(&folder, &data, Pick::Fallback);
        let window = app.windows.keys()[0];
        let placed = WindowFrame {
            size: Some(FrameSize {
                width: 1200,
                height: 800,
            }),
            position: Some(FramePosition { x: 80, y: 60 }),
            ..WindowFrame::NONE
        };
        app.frame_changed(window, placed);
        assert_eq!(app.frame(window), placed);
        assert!(app.close_requested(&mut host, window).is_ok());
    }
    assert!(
        !folder.join(WORKSPACE_FILE).exists(),
        "a window's place isn't a change"
    );
    remove_untouched(&data, &folder).unwrap();
    assert!(!folder.exists(), "default 2 is gone");
}

#[test]
fn a_fallback_runs_shell_state_from_its_start_isnt_a_change() {
    let data = empty_folder("claim-fallback-shell-start");
    let folder = data.join("workspaces").join("default 2");
    {
        let (mut app, mut host) = AChart::picked_for_test(&folder, &data, Pick::Fallback);
        let started = BTreeMap::from([(SHELL_DEFAULT.to_owned(), b"started".to_vec())]);
        host.set_shell_states(started);
        app.start_shell(&mut host);
        let window = app.windows.keys()[0];
        assert!(app.close_requested(&mut host, window).is_ok());
    }
    assert!(
        !folder.join(WORKSPACE_FILE).exists(),
        "the shell's own start isn't a change"
    );
    remove_untouched(&data, &folder).unwrap();
    assert!(!folder.exists(), "default 2 is gone");
}

#[test]
fn a_fallback_runs_shell_change_is_kept() {
    let data = empty_folder("claim-fallback-shell");
    let folder = data.join("workspaces").join("default 2");
    let (mut app, mut host) = AChart::picked_for_test(&folder, &data, Pick::Fallback);
    let split = BTreeMap::from([(SHELL_DEFAULT.to_owned(), b"split".to_vec())]);
    host.set_shell_states(split);
    let window = app.windows.keys()[0];
    assert!(app.close_requested(&mut host, window).is_ok());
    assert!(
        folder.join(WORKSPACE_FILE).is_file(),
        "a changed panel split is a change"
    );
}

#[test]
fn a_foreign_workspace_file_given_is_refused_and_left_as_it_is() {
    let data = empty_folder("claim-foreign");
    let repo = empty_folder("claim-foreign-repo");
    let nx = br#"{"version": 2, "projects": {"app": "apps/app"}}"#;
    fs::write(repo.join(WORKSPACE_FILE), nx).unwrap();
    fs::write(repo.join("package.json"), b"{}").unwrap();
    let plugins = repo.join(PLUGINS_FOLDER).join("eslint");
    fs::create_dir_all(&plugins).unwrap();
    fs::write(plugins.join("index.js"), b"module.exports = {}").unwrap();
    let before = files_under(&repo);
    let recent = Recent::empty(data.join(RECENT_FILE));
    let error = claim_workspace(&data, Some(repo.clone()), &recent).unwrap_err();
    assert!(error.contains("leaves the folder as it is"), "{error}");
    assert_eq!(files_under(&repo), before, "every file byte for byte");
}

#[test]
fn a_recent_workspace_that_doesnt_open_is_skipped_and_left_as_it_is() {
    let data = empty_folder("claim-skip");
    let mut recent = Recent::empty(data.join(RECENT_FILE));
    let good = data.join("good");
    fs::create_dir_all(&good).unwrap();
    workspace::write_empty(&good).unwrap();
    let damaged = data.join("damaged");
    fs::create_dir_all(&damaged).unwrap();
    fs::write(
        damaged.join(WORKSPACE_FILE),
        b"{\"version\": 7, \"nodes\": [",
    )
    .unwrap();
    let before = files_under(&damaged);
    recent.add(&good).unwrap();
    recent.add(&damaged).unwrap();
    let claimed = claim_workspace(&data, None, &recent).unwrap();
    assert_eq!(claimed.folder, good, "the next candidate");
    assert_eq!(files_under(&damaged), before, "the damaged one as it was");
}

#[cfg(unix)]
#[test]
fn a_named_workspace_that_cant_be_set_aside_is_skipped() {
    use std::os::unix::fs::PermissionsExt;
    let data = empty_folder("claim-stuck");
    let workspaces = data.join("workspaces");
    let default = workspaces.join("default");
    let broken = workspaces.join("broken");
    for folder in [&default, &broken] {
        fs::create_dir_all(folder).unwrap();
    }
    workspace::write_empty(&default).unwrap();
    fs::write(
        broken.join(WORKSPACE_FILE),
        b"{\"version\": 7, \"nodes\": [",
    )
    .unwrap();
    let mut recent = Recent::empty(data.join(RECENT_FILE));
    recent.add(&broken).unwrap();
    // A folder no rename can happen in, as on a read-only volume.
    fs::set_permissions(&workspaces, fs::Permissions::from_mode(0o555)).unwrap();
    let claimed = claim_workspace(&data, None, &recent);
    fs::set_permissions(&workspaces, fs::Permissions::from_mode(0o755)).unwrap();
    let claimed = claimed.unwrap();
    assert_eq!(claimed.folder, default, "the next candidate");
    assert!(broken.join(WORKSPACE_FILE).is_file(), "still in its place");
}

#[test]
fn a_damaged_named_workspace_is_set_aside_by_the_claim() {
    let data = empty_folder("claim-set-aside");
    let default = data.join("workspaces").join("default");
    fs::create_dir_all(&default).unwrap();
    fs::write(
        default.join(WORKSPACE_FILE),
        b"{\"version\": 7, \"nodes\": [",
    )
    .unwrap();
    let recent = Recent::empty(data.join(RECENT_FILE));
    let claimed = claim_workspace(&data, None, &recent).unwrap();
    assert_eq!(claimed.folder, default);
    assert!(matches!(claimed.set_aside, Some(Unopened::SetAside { .. })));
    assert!(
        default.is_dir() && !default.join(WORKSPACE_FILE).exists(),
        "empty again"
    );
    assert!(
        data.join("workspaces/default.damaged")
            .join(WORKSPACE_FILE)
            .is_file()
    );
}

/// Every file under `folder`, by its path inside it, with its bytes.
fn files_under(folder: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut files = BTreeMap::new();
    let mut folders = vec![folder.to_path_buf()];
    while let Some(next) = folders.pop() {
        for entry in fs::read_dir(&next).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                folders.push(path);
            } else {
                let inside = path.strip_prefix(folder).unwrap().to_path_buf();
                files.insert(inside, fs::read(&path).unwrap());
            }
        }
    }
    files
}

#[test]
fn a_fallback_folder_thats_gone_or_holds_something_isnt_an_error() {
    let data = empty_folder("remove-untouched-kept");
    let workspaces = data.join("workspaces");
    let gone = workspaces.join("default 2");
    assert!(remove_untouched(&data, &gone).is_ok(), "gone already");
    let themed = workspaces.join("default 3");
    fs::create_dir_all(&themed).unwrap();
    fs::write(themed.join("theme.toml"), b"").unwrap();
    assert!(remove_untouched(&data, &themed).is_ok(), "holds a theme");
    assert!(themed.exists(), "and stays");
}

/// Fills the stores folder of `workspace` as a plugin that claims a name does before it stores
/// anything.
fn claim_a_name(workspace: &Path) -> PathBuf {
    let plugins = workspace.join(PLUGINS_FOLDER);
    fs::create_dir_all(plugins.join("broker.paper")).unwrap();
    for file in ["in use", "claim broker.paper main", "write broker.paper"] {
        fs::write(plugins.join(file), b"").unwrap();
    }
    plugins
}

#[test]
fn a_fallback_folder_with_nothing_but_a_claim_goes_and_one_with_a_store_stays() {
    let data = empty_folder("remove-untouched-claims");
    let folder = data.join("workspaces").join("default 2");
    claim_a_name(&folder);
    assert_eq!(
        workspace_folder(&folder),
        Ok(folder.clone()),
        "as a crash leaves it"
    );
    let held = InUse::take(&data, &folder).unwrap();
    assert!(remove_untouched(&data, &folder).is_ok());
    assert!(folder.exists(), "another run has it open");
    drop(held);
    remove_untouched(&data, &folder).unwrap();
    assert!(!folder.exists(), "default 2 is gone");

    // What is stored stays, and so does what isn't ours, each with all that is beside it.
    for file in ["broker.paper/store", "index.js"] {
        let plugins = claim_a_name(&folder);
        fs::write(plugins.join(file), b"").unwrap();
        remove_untouched(&data, &folder).unwrap();
        for kept in [
            file,
            "in use",
            "claim broker.paper main",
            "write broker.paper",
        ] {
            assert!(plugins.join(kept).is_file(), "{kept} beside {file}");
        }
        fs::remove_dir_all(&folder).unwrap();
    }
}

#[cfg(unix)]
#[test]
fn a_fallback_folder_that_cant_be_deleted_is_an_error() {
    use std::os::unix::fs::PermissionsExt;
    let data = empty_folder("remove-untouched-refused");
    let workspaces = data.join("workspaces");
    let folder = workspaces.join("default 2");
    fs::create_dir_all(&folder).unwrap();
    fs::set_permissions(&workspaces, fs::Permissions::from_mode(0o500)).unwrap();
    let removed = remove_untouched(&data, &folder);
    fs::set_permissions(&workspaces, fs::Permissions::from_mode(0o700)).unwrap();
    assert!(removed.is_err(), "{removed:?}");
    assert!(folder.exists());
}

#[test]
fn the_clean_up_deletes_a_fallback_runs_untouched_folder() {
    let data = empty_folder("clean-up-fallback");
    let workspaces = data.join("workspaces");
    let folder = workspaces.join("default 2");
    fs::create_dir_all(&folder).unwrap();
    let opening = Opening {
        set_aside: None,
        folder: folder.clone(),
        access: Access::Free,
        location: Location::of(&workspaces, &folder),
        pick: Pick::Fallback,
    };
    clean_up(None, &opening, &data);
    assert!(!folder.exists(), "default 2 is gone");
}

#[test]
fn a_fallback_run_the_user_changed_is_kept() {
    let data = empty_folder("claim-fallback-kept");
    let folder = data.join("workspaces").join("default 2");
    let (mut app, mut host) = AChart::picked_for_test(&folder, &data, Pick::Fallback);
    let window = app.windows.keys()[0];
    let chart = app.windows.window(window).unwrap().focus().unwrap();
    app.windows
        .set_symbol(&mut host, window, chart, "BTC")
        .unwrap();
    assert!(app.close_requested(&mut host, window).is_ok());
    assert!(folder.join(WORKSPACE_FILE).is_file(), "saved");
    let listed: Vec<_> = app
        .recent
        .entries()
        .into_iter()
        .map(|entry| entry.folder)
        .collect();
    assert_eq!(listed, slice::from_ref(&folder), "and in the recent list");
    drop(app);
    remove_untouched(&data, &folder).unwrap();
    assert!(folder.exists(), "kept");
}

#[test]
fn the_start_puts_the_workspace_it_saves_to_first_in_the_recent_list() {
    let data = empty_folder("start-recent");
    let file = data.join(RECENT_FILE);
    let (a, b) = (data.join("a"), data.join("b"));
    let saver = Saver::unsaved(a.clone());
    let mut recent = open_recent(file.clone());
    add_recent(&mut recent, Some(&saver));
    assert_eq!(folders(&recent), slice::from_ref(&a));
    add_recent(
        &mut open_recent(file.clone()),
        Some(&Saver::unsaved(b.clone())),
    );
    let mut left_alone = open_recent(file.clone());
    add_recent(&mut left_alone, None);
    assert_eq!(
        folders(&left_alone),
        [b, a],
        "a run that saves nothing adds nothing"
    );
    assert_eq!(folders(&open_recent(file)).len(), 2);
    // A folder where the file should be can't be read, so the list starts again.
    let unreadable = data.join("unreadable");
    fs::create_dir_all(&unreadable).unwrap();
    let mut again = open_recent(unreadable);
    assert!(folders(&again).is_empty());
    add_recent(&mut again, Some(&saver));
    assert_eq!(folders(&again), [data.join("a")]);
}

#[test]
fn each_chord_parses_and_the_workspace_commands_come_unbound() {
    let commands = app::commands();
    let bound: Vec<&str> = commands
        .keybindings
        .iter()
        .map(|binding| binding.command.as_str())
        .collect();
    assert_eq!(
        bound,
        [
            app::PLUGINS,
            app::OPEN,
            app::SETTINGS_CMD,
            app::UNDO,
            app::REDO,
            app::PIN,
            app::PALETTE,
            app::PALETTE_COMMANDS,
            app::PALETTE_PIN,
            app::SHOW_WATCHLIST,
        ]
    );
    assert_eq!(
        commands.commands.len(),
        21,
        "eleven without a chord: three workspace commands, five palette scopes, the dark mode \
         switch and the watchlist's add and remove"
    );
}

#[test]
fn the_data_folder_is_the_one_the_environment_names() {
    let found = crate::this_systems_data_folder().unwrap();
    let name = found.file_name().unwrap().to_string_lossy().to_lowercase();
    assert_eq!(name, "achart");
}

#[test]
fn a_new_workspace_gets_one_window_of_the_samples_candles() {
    let folder = empty_folder("open-new");
    let mut host = host_with_sample(&folder);
    hand_empty_preferences(&mut host, &folder);
    let started = workspace::open(&mut host, &folder, Access::Free, Location::Named).unwrap();
    let (windows, as_saved) =
        open_windows(&mut host, &started, &bars(), &mut Dialogs::new()).unwrap();
    assert_eq!(windows.keys(), [WindowKey(0)]);
    assert!(!as_saved, "a new workspace was never saved");
    let chart = windows.window(WindowKey(0)).unwrap().focus().unwrap();
    let (_, candles) = charts::candles_of(host.graph(), chart).unwrap();
    assert_eq!(candles.inputs, [started.source.unwrap().output(0)]);
}

#[test]
fn every_saved_window_opens_again_and_charts_saved_without_series_get_candles() {
    let folder = empty_folder("open-windows");
    let mut host = host_with_sample(&folder);
    hand_empty_preferences(&mut host, &folder);
    let mut started = workspace::open(&mut host, &folder, Access::Free, Location::Named).unwrap();
    let mut zoomed = workspace::new_chart();
    zoomed.range =
        achart_view::ChartRange::Fixed(Viewport::new(Timestamp(10), Timestamp(20)).unwrap());
    let mut saved = Vec::new();
    for (key, chart) in [(2, workspace::new_chart()), (5, zoomed)] {
        let window = WindowId(key);
        let graph = host.graph_mut();
        assert!(graph.add_window(window));
        let state = ChartState {
            symbol: String::new(),
            timeframe: String::new(),
            window,
        };
        let id = graph.add_chart(state).unwrap();
        let layout = ChartLayout::single(id, chart);
        saved.push(SavedWindow::new(key, Some(layout), Vec::new()));
    }
    started.windows = saved;
    started.as_saved = true;
    let (windows, as_saved) = open_windows(
        &mut host,
        &started,
        &bars_with_volume(),
        &mut Dialogs::new(),
    )
    .unwrap();
    assert_eq!(
        windows.keys(),
        [WindowKey(2), WindowKey(5)],
        "each with its key"
    );
    assert_eq!(windows.saved(), started.windows, "and its charts' ranges");
    assert!(!as_saved, "the charts got candles since");
    let kinds: Vec<&str> = host
        .graph()
        .series_in_order()
        .map(|(_, series)| series.kind.as_str())
        .collect();
    assert_eq!(kinds, [CANDLES, CANDLES], "and no volume");
}

#[test]
fn a_reopened_workspace_draws_the_candles_of_the_source_an_entry_opened() {
    let folder = empty_folder("reopen-entry");
    let mut host = host_with_catalog(&folder);
    hand_empty_preferences(&mut host, &folder);
    let started = workspace::open(&mut host, &folder, Access::Free, Location::Named).unwrap();
    let bars = bars();
    let (mut windows, _) = open_windows(&mut host, &started, &bars, &mut Dialogs::new()).unwrap();
    let key = windows.keys()[0];
    let chart = windows.window(key).unwrap().focus().unwrap();
    let picked = Picked {
        plugin: CATALOG_ID.into(),
        entry: Entry {
            id: "SYM007".into(),
            title: "SYM007/USD".into(),
            detail: String::new(),
            kind: EntryKind::Symbol("SYM007".into()),
            settings: Settings::new().with("symbol", "SYM007"),
            timeframes: Vec::new(),
        },
        timeframe: None,
        window: key,
        chart,
    };
    charts::open(&mut host, &mut windows, &bars, &picked, &[]).unwrap();
    host.save_workspace(&folder, &windows.saved()).unwrap();

    let mut reopened = host_with_catalog(&folder);
    hand_empty_preferences(&mut reopened, &folder);
    let started = workspace::open(&mut reopened, &folder, Access::Free, Location::Named).unwrap();
    assert!(started.as_saved);
    let (mut windows, as_saved) =
        open_windows(&mut reopened, &started, &bars, &mut Dialogs::new()).unwrap();
    assert!(as_saved, "the candles were saved");
    let graph = reopened.graph();
    let shown = charts::source_of(graph, chart).unwrap();
    assert_eq!(graph.description(shown).unwrap().kind, CATALOG_ID);
    let (_, candles) = charts::candles_of(graph, chart).unwrap();
    assert_eq!(candles.inputs, [shown.output(0)], "its candles draw it");
    assert_eq!(graph.chart(chart).unwrap().symbol, "SYM007");

    // The history was saved too: one undo takes the entry back.
    undo(&mut reopened, &mut windows);
    let graph = reopened.graph();
    assert!(charts::source_of(graph, chart).is_none());
    let (_, candles) = charts::candles_of(graph, chart).unwrap();
    assert_eq!(
        candles.inputs,
        [started.source.unwrap().output(0)],
        "the sample's"
    );
}

#[test]
fn a_workspace_whose_chart_had_a_wrong_name_is_saved_again() {
    for (name, was_right) in [("4h", false), ("1h", true)] {
        let folder = empty_folder("reopen-misnamed");
        let mut host = host_with_sample(&folder);
        hand_empty_preferences(&mut host, &folder);
        let started = workspace::open(&mut host, &folder, Access::Free, Location::Named).unwrap();
        let (windows, _) = open_windows(&mut host, &started, &bars(), &mut Dialogs::new()).unwrap();
        let chart = windows.window(windows.keys()[0]).unwrap().focus().unwrap();
        host.set_chart_timeframe(chart, name.into()).unwrap();
        host.save_workspace(&folder, &windows.saved()).unwrap();

        let mut reopened = host_with_sample(&folder);
        hand_empty_preferences(&mut reopened, &folder);
        let started =
            workspace::open(&mut reopened, &folder, Access::Free, Location::Named).unwrap();
        let (_, as_saved) =
            open_windows(&mut reopened, &started, &bars(), &mut Dialogs::new()).unwrap();
        assert_eq!(reopened.graph().chart(chart).unwrap().timeframe, "1h");
        assert_eq!(as_saved, was_right, "saved as {name}");
    }
}

/// Two charts of the sample, the first with a node that can't start once the chart has `when`, open
/// again after `edit` gave them their names. Returns what each says it shows then, and whether the
/// workspace is as saved.
fn reopened_with_a_refused_name(
    test: &str,
    when: Variant,
    edit: impl Fn(&mut Host, ChartId),
) -> ([ChartState; 2], bool) {
    let folder = empty_folder(test);
    let (mut host, _) = host_for(&folder);
    hand_empty_preferences(&mut host, &folder);
    let started = workspace::open(&mut host, &folder, Access::Free, Location::Named).unwrap();
    let bars = bars();
    let (mut windows, _) = open_windows(&mut host, &started, &bars, &mut Dialogs::new()).unwrap();
    charts::open_window(&mut host, &mut windows, &bars, started.source).unwrap();
    let charts: Vec<ChartId> = host.graph().charts().map(|(chart, _)| chart).collect();
    let &[first, second] = charts.as_slice() else {
        panic!("a chart in each window");
    };
    for chart in [first, second] {
        edit(&mut host, chart);
    }
    let node = add_plugin_node(&mut host, CATALOG_ID);
    let owner = Some(Owner::Chart(first));
    host.set_owner(Subject::Node(node), owner).unwrap();
    let rule = LayerTarget {
        plugin: CATALOG_ID.into(),
        scope: TargetScope::Workspace,
        variant: when,
    };
    host.set_layer_value(&rule, "symbol", Some("FRAGILE".into()))
        .unwrap();
    host.save_workspace(&folder, &windows.saved()).unwrap();

    let (mut reopened, _) = host_for(&folder);
    hand_empty_preferences(&mut reopened, &folder);
    let started = workspace::open(&mut reopened, &folder, Access::Free, Location::Named).unwrap();
    let (_, as_saved) = open_windows(&mut reopened, &started, &bars, &mut Dialogs::new()).unwrap();
    let says = |chart| reopened.graph().chart(chart).unwrap().clone();
    ([says(first), says(second)], as_saved)
}

#[test]
fn a_workspace_opens_although_a_chart_cant_have_its_name() {
    let (charts, as_saved) = reopened_with_a_refused_name(
        "reopen-refused-timeframe",
        Variant::Timeframe("1h".into()),
        |host, chart| host.set_chart_timeframe(chart, "4h".into()).unwrap(),
    );
    let timeframes = charts.each_ref().map(|chart| chart.timeframe.as_str());
    assert_eq!(timeframes, ["", "1h"], "none rather than a wrong one");
    assert!(!as_saved);

    let (charts, as_saved) = reopened_with_a_refused_name(
        "reopen-refused-symbol",
        Variant::Symbol(SAMPLE_SYMBOL.into()),
        |host, chart| host.set_chart_symbol(chart, String::new()).unwrap(),
    );
    let symbols = charts.each_ref().map(|chart| chart.symbol.as_str());
    assert_eq!(symbols, ["", SAMPLE_SYMBOL]);
    assert!(!as_saved);
}

/// What `start` gives for the workspace in `folder` after `workspace.json` is set to `file`.
fn started_with(folder: &Path, file: &[u8]) -> (Started, Windows) {
    fs::write(folder.join(WORKSPACE_FILE), file).unwrap();
    let mut unsaved = folder.as_os_str().to_owned();
    unsaved.push(".unsaved");
    let mut host = host_with_sample(Path::new(&unsaved));
    hand_empty_preferences(&mut host, folder);
    let (started, windows, _) = start(
        &mut host,
        &mut Opening::chosen(folder, Location::Named),
        &bars(),
        &mut Dialogs::new(),
    )
    .unwrap();
    (started, windows)
}

/// The label of the notice `notices` draw in `window`, if any.
fn notice_in(notices: &crate::notice::Notices, window: WindowKey) -> Option<String> {
    let theme = achart_draw::theme::Theme::new(achart_draw::theme::Mode::Dark);
    let size = achart_desktop::LogicalSize::new(800, 600);
    notices
        .draw(
            window,
            Foot {
                surface: Surface {
                    theme: &theme,
                    size,
                },
                above: 0.0,
                measure: &HalfEm,
            },
        )
        .into_iter()
        .find_map(|command| {
            let achart_draw::Command::Text { content, .. } = command else {
                return None;
            };
            Some(content)
        })
}

#[test]
fn a_workspace_that_opens_has_no_message_or_notice() {
    let folder = empty_folder("opens-quietly");
    let mut host = host_with_sample(&folder);
    hand_empty_preferences(&mut host, &folder);
    let mut dialogs = Dialogs::new();
    let (started, windows, _) = start(
        &mut host,
        &mut Opening::chosen(&folder, Location::Named),
        &bars(),
        &mut dialogs,
    )
    .unwrap();
    assert!(!dialogs.is_open(), "no repair warning");
    assert_eq!(unopened_message(&started, &folder), None, "a new workspace");
    let window = windows.keys()[0];
    assert_eq!(notice_in(&start_notices(&started), window), None);
}

#[test]
fn a_damaged_workspace_says_where_it_went() {
    let folder = empty_folder("set-aside-message");
    let (started, windows) = started_with(&folder, b"\xFF");
    let message = unopened_message(&started, &folder).unwrap();
    assert!(
        message.starts_with(&format!(
            "couldn't open the workspace in {} (",
            folder.display()
        )),
        "{message}"
    );
    let mut to = folder.as_os_str().to_owned();
    to.push(".damaged");
    assert!(
        message.ends_with(&format!(
            "moved it to {} and started a new one",
            PathBuf::from(to).display()
        )),
        "{message}"
    );
    let mut dialogs = Dialogs::new();
    crate::report_unopened(&mut dialogs, &started, &folder);
    assert!(dialogs.is_open(), "the move needs acknowledgement");
    // A long path keeps both the warning and the name of the moved folder.
    let mut actual = Dialogs::new();
    let mut expected = Dialogs::new();
    dialogs::message(&mut actual, "folder\nname");
    expected.message("folder name").unwrap();
    let exact = "é".repeat(Dialogs::MAX_TEXT);
    dialogs::message(&mut actual, &exact);
    expected.message(exact).unwrap();
    let prefix = "a".repeat(120);
    let suffix = format!("{}.damaged.2", "é".repeat(109));
    dialogs::message(&mut actual, &format!("{prefix}/x{suffix}"));
    expected.message(format!("{prefix}…{suffix}")).unwrap();
    assert_eq!(actual, expected);
    check_startup_reports(dialogs);
    assert_eq!(notice_in(&start_notices(&started), windows.keys()[0]), None);
}

fn check_startup_reports(mut expected: Dialogs) {
    // Workspace and repair messages occupy the first two slots at startup.
    expected.message("History repaired").unwrap();
    let first = expected.clone();
    let mut reports = Vec::new();
    for index in 0..29 {
        let text = format!("Skipped plugin {index}");
        expected.message(&text).unwrap();
        reports.push(text);
    }
    let mut exact = first.clone();
    dialogs::startup_reports(&mut exact, &reports);
    assert_eq!(exact, expected, "no overflow message at the limit");
    reports.extend(["Extra one".to_owned(), "Extra two".to_owned()]);
    let mut overflow = first;
    dialogs::startup_reports(&mut overflow, &reports);
    expected.message("Other startup problems: 2").unwrap();
    assert_eq!(overflow, expected, "the last slot counts omitted problems");
}

#[test]
fn a_workspace_left_alone_says_the_run_saves_nothing() {
    let folder = empty_folder("left-alone-message");
    let (started, windows) = started_with(&folder, br#"{"version": 4000000000}"#);
    let message = unopened_message(&started, &folder).unwrap();
    let shown = folder.display();
    assert!(
        message.starts_with(&format!(
            "couldn't open the workspace in {shown} (workspace.json has format version"
        )),
        "{message}"
    );
    assert!(
        message.ends_with(&format!(
            "left it as it is, and this run saves nothing. To start a new workspace, quit, move \
             or delete {shown}, and start again"
        )),
        "{message}"
    );
    let notices = start_notices(&started);
    for window in [windows.keys()[0], WindowKey(windows.keys()[0].0 + 1)] {
        assert_eq!(
            notice_in(&notices, window).as_deref(),
            Some("Workspace not opened, not saving"),
            "every window, {window:?}"
        );
    }
}

#[test]
fn only_a_workspace_the_app_may_write_gets_a_saver() {
    let minutes = |count: i64| Timestamp(count * 60_000_000_000);
    // Whether the saver's first due autosave writes, with nothing changed since the start.
    let writes = |saver: &mut Saver, host: &mut Host, windows: &Windows| {
        saver.autosave(host, windows, minutes(0)).unwrap();
        saver.autosave(host, windows, minutes(5)).unwrap()
    };

    let folder = empty_folder("saver-for");
    let mut host = host_with_sample(&folder);
    hand_empty_preferences(&mut host, &folder);
    let (started, windows, as_saved) = start(
        &mut host,
        &mut Opening::chosen(&folder, Location::Named),
        &bars(),
        &mut Dialogs::new(),
    )
    .unwrap();
    let mut saver = saver_for(
        started,
        as_saved,
        &Opening::chosen(&folder, Location::Named),
        &mut host,
        &windows,
    )
    .unwrap();
    assert!(writes(&mut saver, &mut host, &windows), "a new workspace");

    let mut host = host_with_sample(&folder);
    hand_empty_preferences(&mut host, &folder);
    let (started, windows, as_saved) = start(
        &mut host,
        &mut Opening::chosen(&folder, Location::Named),
        &bars(),
        &mut Dialogs::new(),
    )
    .unwrap();
    let mut saver = saver_for(
        started,
        as_saved,
        &Opening::chosen(&folder, Location::Named),
        &mut host,
        &windows,
    )
    .unwrap();
    assert!(!writes(&mut saver, &mut host, &windows), "as saved");

    let left_alone = empty_folder("saver-for-left-alone");
    let (started, windows) = started_with(&left_alone, br#"{"version": 4000000000}"#);
    assert!(
        saver_for(
            started,
            false,
            &Opening::chosen(&left_alone, Location::Named),
            &mut host,
            &windows
        )
        .is_none(),
        "a workspace left alone"
    );
}

#[test]
fn a_new_workspace_after_a_damaged_one_saves_at_once_and_keeps_its_stores_there() {
    let folder = empty_folder("set-aside-saves");
    fs::write(folder.join(WORKSPACE_FILE), b"\xFF").unwrap();
    let (mut host, unsaved) = host_for(&folder);
    hand_empty_preferences(&mut host, &folder.join("app"));
    let (started, windows, as_saved) = start(
        &mut host,
        &mut Opening::chosen(&folder, Location::Named),
        &bars(),
        &mut Dialogs::new(),
    )
    .unwrap();
    let saver = saver_for(
        started,
        as_saved,
        &Opening::chosen(&folder, Location::Named),
        &mut host,
        &windows,
    );
    assert!(folder.join(WORKSPACE_FILE).is_file(), "saved at once");
    run_catalog(&mut host);
    let store = store_at(&folder.join("stores-1").join(CATALOG_ID).join("store"));
    assert_eq!(
        store.get("updates").map(String::as_str),
        Some("2"),
        "in the folder"
    );
    assert!(!unsaved.exists(), "not in the unsaved stores");
    assert!(saver.is_some(), "the new workspace saves");
}

#[test]
fn a_failed_save_after_a_damaged_one_leaves_the_saver_to_try_again() {
    let folder = empty_folder("set-aside-save-fails");
    let workspace = folder.join("workspace");
    fs::create_dir_all(&workspace).unwrap();
    fs::write(workspace.join(WORKSPACE_FILE), b"\xFF").unwrap();
    let (mut host, _) = host_for(&workspace);
    hand_empty_preferences(&mut host, &folder.join("app"));
    let (started, windows, as_saved) = start(
        &mut host,
        &mut Opening::chosen(&workspace, Location::Named),
        &bars(),
        &mut Dialogs::new(),
    )
    .unwrap();
    // A file where the new workspace's folder goes, so the save can't write it.
    fs::write(&workspace, b"").unwrap();
    let mut saver = saver_for(
        started,
        as_saved,
        &Opening::chosen(&workspace, Location::Named),
        &mut host,
        &windows,
    )
    .unwrap();
    fs::remove_file(&workspace).unwrap();
    saver.autosave(&mut host, &windows, Timestamp(0)).unwrap();
    let wrote = saver
        .autosave(&mut host, &windows, Timestamp(300_000_000_000))
        .unwrap();
    assert!(wrote, "the first autosave writes it");
}

fn bundled_themes_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .unwrap()
        .join("assets")
        .join("themes")
}

#[test]
fn a_run_that_leaves_its_workspace_alone_reads_none_of_its_theme() {
    // Not text, so a theme file the app reads is reported as left out.
    let unreadable = [0xFF, 0xFE];
    let opened = empty_folder("theme-opened");
    fs::write(opened.join("theme.toml"), unreadable).unwrap();
    // Beside its own `theme.toml`, which isn't there.
    let preferences = Preferences::empty(opened.join("app").join("preferences.toml"));
    let mut host = host_with_sample(&opened);
    host.set_preferences(preferences.clone());
    let (started, mut windows, _) = start(
        &mut host,
        &mut Opening::chosen(&opened, Location::Named),
        &bars(),
        &mut Dialogs::new(),
    )
    .unwrap();
    let bundled_themes = bundled_themes_dir();
    let opened_theme = open_theme(
        &preferences,
        &bundled_themes,
        theme_folder(&started, &opened),
        &mut windows,
    );
    assert_eq!(
        opened_theme.theme_files.workspace,
        Some(opened.join("theme.toml")),
        "a new one"
    );
    assert_eq!(
        opened_theme.problems.len(),
        1,
        "read it: {:?}",
        opened_theme.problems
    );

    let left_alone = empty_folder("theme-left-alone");
    let (started, mut windows) = started_with(&left_alone, br#"{"version": 4000000000}"#);
    fs::write(left_alone.join("theme.toml"), unreadable).unwrap();
    // Beside its own `theme.toml`, which isn't there.
    let preferences = Preferences::empty(left_alone.join("app").join("preferences.toml"));
    let left_theme = open_theme(
        &preferences,
        &bundled_themes,
        theme_folder(&started, &left_alone),
        &mut windows,
    );
    assert_eq!(
        left_theme.theme_files.workspace, None,
        "not that workspace's"
    );
    assert!(
        left_theme.problems.is_empty(),
        "didn't read it: {:?}",
        left_theme.problems
    );
}

#[test]
fn open_theme_defaults_to_bundled_achart() {
    let folder = empty_folder("bundled-achart-theme");
    let preferences = Preferences::empty(folder.join("preferences.toml"));
    let mut host = host_with_sample(&folder);
    host.set_preferences(preferences.clone());
    let (_, mut windows, _) = start(
        &mut host,
        &mut Opening::chosen(&folder, Location::Named),
        &bars(),
        &mut Dialogs::new(),
    )
    .unwrap();
    let opened = open_theme(
        &preferences,
        &bundled_themes_dir(),
        Some(&folder),
        &mut windows,
    );
    assert_eq!(opened.appearance.theme, bundled::DEFAULT_THEME);
    assert_eq!(opened.theme_files.default_theme(), bundled::DEFAULT_THEME);
    assert!(
        opened.problems.is_empty(),
        "no missing bundled files: {:?}",
        opened.problems
    );
    assert_eq!(
        opened.theme.color(ColorToken::Background),
        Color::rgb(0x09, 0x16, 0x19),
        "loads AChart's dark teal-cast canvas rather than the engine's built-in base"
    );
}

#[test]
fn open_theme_maps_legacy_default_preference_to_bundled_achart() {
    let folder = empty_folder("bundled-achart-legacy");
    let legacy_path = folder.join("preferences.toml");
    fs::write(
        &legacy_path,
        "[app]\ntheme = \"default\"\nmode = \"light\"\n",
    )
    .unwrap();
    let mut host = host_with_sample(&folder);
    host.set_preferences(Preferences::open(&legacy_path).unwrap());
    let (_, mut windows, _) = start(
        &mut host,
        &mut Opening::chosen(&folder, Location::Named),
        &bars(),
        &mut Dialogs::new(),
    )
    .unwrap();
    let opened = open_theme(
        preferences::of(&host),
        &bundled_themes_dir(),
        Some(&folder),
        &mut windows,
    );
    assert_eq!(opened.appearance.theme, bundled::DEFAULT_THEME);
    assert!(opened.problems.is_empty(), "{:?}", opened.problems);
    assert_eq!(
        opened.theme.color(ColorToken::Background),
        Color::rgb(0xF3, 0xF9, 0xFA),
        "loads AChart's light off-white canvas"
    );
}

#[test]
fn open_trust_runs_setup_when_trust_mark_is_missing_or_corrupt() {
    let folder = empty_folder("open-trust-setup");
    let installs = installed::folder_in(&folder);
    let mut host = empty_host(&folder);

    let missing = open_trust(
        &mut host,
        &folder,
        Trust::new(installs.clone(), bundled::table()),
        None,
    );
    assert!(missing.is_open(), "missing trust-mark.toml opens setup");
    assert!(host.trust_mark().is_none(), "host has no mark yet");

    fs::write(trust_mark::path_in(&folder), "not valid toml").unwrap();
    let corrupt = open_trust(
        &mut host,
        &folder,
        Trust::new(installs, bundled::table()),
        None,
    );
    assert!(corrupt.is_open(), "unreadable trust-mark.toml opens setup");
    assert!(host.trust_mark().is_none(), "corrupt mark isn't loaded");
}

#[test]
fn open_trust_loads_saved_mark_and_handles_install_argument() {
    let folder = empty_folder("open-trust-saved");
    let installs = installed::folder_in(&folder);
    let mut host = empty_host(&folder);
    let mark = TrustMark::new("◆", Color::rgb(11, 114, 133)).unwrap();
    trust_mark::save(&trust_mark::path_in(&folder), &mark).unwrap();

    let open = |host: &mut Host, install: Option<&Path>| {
        open_trust(
            host,
            &folder,
            Trust::new(installs.clone(), bundled::table()),
            install,
        )
    };
    assert!(
        !open(&mut host, None).is_open(),
        "no --install argument stays closed"
    );
    assert_eq!(host.trust_mark(), Some(&mark), "host receives saved mark");
    assert!(
        !open(&mut host, Some(&folder.join("missing.wasm"))).is_open(),
        "unreadable module reports and stays closed"
    );

    let plugin = folder.join("catalog.wasm");
    fs::write(&plugin, catalog_wasm()).unwrap();
    assert!(
        open(&mut host, Some(&plugin)).is_open(),
        "valid module opens the permission prompt"
    );
}

#[test]
fn releasing_the_unsaved_stores_deletes_their_folder_and_lock_file() {
    let data = empty_folder("release-unsaved");
    let (unsaved, _) = crate::unsaved::Unsaved::claim(&data, 5);
    let store = unsaved.folder().join("test.feed");
    fs::create_dir_all(&store).unwrap();
    fs::write(store.join("store"), b"unsaved").unwrap();
    release_unsaved(unsaved);
    let left: Vec<_> = fs::read_dir(data.join("unsaved"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert!(left.is_empty(), "{left:?}");
}

#[test]
fn only_a_workspace_with_a_file_claims_the_unsaved_stores() {
    let data = empty_folder("stores-before-open");
    let folder = data.join("workspaces").join("default");
    let (stores, unsaved) = stores_before_open(&data, &folder, Access::Free);
    assert_eq!(stores, folder.join(PLUGINS_FOLDER), "a new workspace");
    assert!(unsaved.is_none(), "no claim");
    assert!(!data.join("unsaved").exists(), "nothing made");

    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join(WORKSPACE_FILE), b"{}").unwrap();
    let (stores, unsaved) = stores_before_open(&data, &folder, Access::Free);
    let unsaved = unsaved.expect("a claim");
    assert_eq!(stores, unsaved.folder(), "the claimed folder");
    assert_eq!(stores, crate::unsaved::folder_of(&data, std::process::id()));
    release_unsaved(unsaved);
}

#[test]
fn a_start_that_changed_a_saved_workspace_saves_at_the_first_autosave() {
    let folder = empty_folder("saver-for-repaired");
    let mut host = host_with_sample(&folder);
    hand_empty_preferences(&mut host, &folder);
    let mut started = workspace::open(&mut host, &folder, Access::Free, Location::Named).unwrap();
    // A window whose chart has no candles, as charts were saved before they drew series.
    let window = WindowId(2);
    assert!(host.graph_mut().add_window(window));
    let state = ChartState {
        symbol: String::new(),
        timeframe: String::new(),
        window,
    };
    let chart = host.graph_mut().add_chart(state).unwrap();
    let layout = ChartLayout::single(chart, workspace::new_chart());
    started.windows = vec![SavedWindow::new(2, Some(layout), Vec::new())];
    host.save_workspace(&folder, &started.windows).unwrap();

    let mut host = host_with_sample(&folder);
    hand_empty_preferences(&mut host, &folder);
    let (started, windows, as_saved) = start(
        &mut host,
        &mut Opening::chosen(&folder, Location::Named),
        &bars(),
        &mut Dialogs::new(),
    )
    .unwrap();
    assert!(!as_saved, "the chart got candles");
    assert_eq!(windows.saved(), started.windows, "the windows are as saved");
    let mut saver = saver_for(
        started,
        as_saved,
        &Opening::chosen(&folder, Location::Named),
        &mut host,
        &windows,
    )
    .unwrap();
    saver.autosave(&mut host, &windows, Timestamp(0)).unwrap();
    let wrote = saver
        .autosave(&mut host, &windows, Timestamp(300_000_000_000))
        .unwrap();
    assert!(wrote, "the candles need saving");
}

#[test]
fn the_apps_host_keeps_a_plugins_store_in_the_folder_it_is_given() {
    let data = empty_folder("new-host");
    let stores = data.join("stores");
    let mut host = new_host(&data, &stores).unwrap();
    let storage = [achart_host::manifest::Permission::Storage];
    host.load_plugin(&catalog_wasm(), &storage).unwrap();
    run_catalog(&mut host);
    let store = store_at(&stores.join(CATALOG_ID).join("store"));
    assert_eq!(
        store.get("updates").map(String::as_str),
        Some("2"),
        "within the quota"
    );
}

#[test]
fn the_apps_host_starts_with_the_preferences_in_the_data_folder() {
    let data = empty_folder("host-preferences");
    let host = host_with_preferences(&data, &data.join("stores")).unwrap();
    assert_eq!(preferences::of(&host).path(), data.join("preferences.toml"));
}

#[test]
fn the_plugins_load_unless_a_required_one_is_missing() {
    let folder = empty_folder("load-plugins");
    let installs = installed::folder_in(&folder);
    let table = bundled::table();
    fs::write(folder.join("src.sample.wasm"), sample_wasm()).unwrap();
    let error = load_plugins(
        &mut empty_host(&folder),
        &folder,
        &installs,
        &table,
        &mut Vec::new(),
    )
    .unwrap_err();
    assert_eq!(
        error,
        "missing required plugins: chart.candles, shell.default"
    );

    check_failure_window(&error);

    fs::write(folder.join("chart.candles.wasm"), candles_wasm()).unwrap();
    fs::write(folder.join("shell.default.wasm"), shell_wasm()).unwrap();
    let loaded = load_plugins(
        &mut empty_host(&folder),
        &folder,
        &installs,
        &table,
        &mut Vec::new(),
    )
    .unwrap();
    assert_eq!(loaded.ids, [CANDLES, SHELL_DEFAULT, SAMPLE_SOURCE]);
    assert!(
        loaded.series_schema(CANDLES).is_some(),
        "with the candles' schema"
    );
}

fn check_failure_window(error: &str) {
    let (mut host, mut failure, _) = dialogs::failure_window(&[], error).unwrap();
    let size = achart_desktop::LogicalSize::new(1200, 800);
    assert!(
        failure.is_open(),
        "the launch error stays until acknowledged"
    );
    let drawn = failure.draw(&mut host, size).unwrap();
    assert!(crate::test_support::find_text_origin(&drawn, "OK").is_some());
    let enter = crate::test_support::named_key_press(achart_draw::input::NamedKey::Enter);
    assert!(failure.input(&mut host, &enter, size).unwrap());
    assert!(!failure.is_open(), "OK closes the last message");
}

#[test]
fn a_new_workspaces_chart_gets_volume_when_its_plugin_is_loaded() {
    let folder = empty_folder("load-bars");
    let plugins = folder.join("plugins");
    fs::create_dir_all(&plugins).unwrap();
    for (id, wasm) in [
        (SAMPLE_SOURCE, sample_wasm()),
        (CANDLES, candles_wasm()),
        (SHELL_DEFAULT, shell_wasm()),
    ] {
        fs::write(plugins.join(format!("{id}.wasm")), wasm).unwrap();
    }
    let loaded = || {
        let mut host = empty_host(&folder);
        hand_empty_preferences(&mut host, &folder);
        load_plugins_and_bars(
            &mut host,
            &folder.join("achart"),
            &installed::folder_in(&folder),
            &mut Vec::new(),
        )
        .unwrap()
    };
    assert_eq!(loaded(), bars(), "candles alone without the plugin");
    fs::write(plugins.join("chart.volume.wasm"), volume_wasm()).unwrap();
    assert_eq!(loaded(), bars_with_volume());
}

/// The workspace in `folder` opened as the app starts it, on a new host with the sample source
/// and the candles.
fn reopen(folder: &Path) -> (Host, Started, Windows) {
    let mut host = host_with_sample(folder);
    hand_empty_preferences(&mut host, folder);
    let (started, windows, _) = start(
        &mut host,
        &mut Opening::chosen(folder, Location::Named),
        &bars(),
        &mut Dialogs::new(),
    )
    .unwrap();
    (host, started, windows)
}

/// A chart that shows every bar, for a window or a split.
fn new_chart() -> NewChart {
    NewChart {
        view: ChartView::new(),
        chart: workspace::new_chart(),
        symbol: String::new(),
        timeframe: String::new(),
    }
}

/// The symbol of the graph's chart `chart`.
fn symbol(host: &Host, chart: ChartId) -> &str {
    &host.graph().chart(chart).unwrap().symbol
}

/// The charts the layout of `window` shows, in its order.
fn shown(windows: &Windows, window: WindowKey) -> Vec<ChartId> {
    let layout = windows.window(window).and_then(|window| window.layout());
    layout.map_or_else(Vec::new, |layout| {
        layout.charts().iter().map(|&(id, _)| id).collect()
    })
}

/// Saves a workspace that needs every repair at the next open: it has no sample source, its
/// charts have no candles, and window 1's chart is in no layout. Its history is four steps: the
/// open of window 0's chart, the add of window 1 and its chart, and two symbols on window 0's
/// chart, `BTC` then `ETH`. Returns window 0's chart and window 1's.
fn save_a_workspace_to_repair(folder: &Path) -> (ChartId, ChartId) {
    let mut host = host_with_sample(folder);
    let mut windows = Windows::new(host.bus());
    let (key, first) = windows.open(&mut host, new_chart()).unwrap();
    let graph = host.graph_mut();
    graph.begin_group();
    assert!(graph.add_window(WindowId(1)));
    let state = ChartState {
        symbol: String::new(),
        timeframe: String::new(),
        window: WindowId(1),
    };
    let unshown = graph.add_chart(state).unwrap();
    graph.end_group();
    for symbol in ["BTC", "ETH"] {
        windows.set_symbol(&mut host, key, first, symbol).unwrap();
    }
    host.save_workspace(folder, &windows.saved()).unwrap();
    (first, unshown)
}

#[test]
fn the_first_undo_after_a_repair_takes_back_the_last_saved_step() {
    let folder = empty_folder("repair-undo");
    let (first, unshown) = save_a_workspace_to_repair(&folder);
    let (mut host, started, mut windows) = reopen(&folder);
    assert!(!started.as_saved, "the repair changed the graph");
    assert_eq!(
        shown(&windows, WindowKey(1)),
        [unshown],
        "the chart adopted"
    );
    let candles = |host: &Host| {
        [first, unshown].map(|chart| charts::candles_of(host.graph(), chart).is_some())
    };
    assert_eq!(candles(&host), [true, true], "both charts got candles");

    undo(&mut host, &mut windows);
    assert_eq!(symbol(&host, first), "BTC", "the last saved step");
    assert_eq!(candles(&host), [true, true], "the repair stays");
    assert_eq!(workspace::sample_node(&host), started.source);
    assert_eq!(shown(&windows, WindowKey(1)), [unshown]);
    undo(&mut host, &mut windows);
    assert_eq!(symbol(&host, first), "");
    assert!(
        !host.graph().can_undo(),
        "the steps that added the charts the candles are on are gone"
    );

    redo(&mut host, &mut windows);
    redo(&mut host, &mut windows);
    assert_eq!(symbol(&host, first), "ETH");
    assert!(!host.graph().can_redo());
}

#[test]
fn a_saved_and_reopened_repair_undoes_the_same_steps() {
    let folder = empty_folder("repair-reopen");
    let (first, unshown) = save_a_workspace_to_repair(&folder);
    let (mut host, _, mut windows) = reopen(&folder);
    undo(&mut host, &mut windows);
    host.save_workspace(&folder, &windows.saved()).unwrap();

    let (mut host, started, mut windows) = reopen(&folder);
    assert!(started.as_saved, "nothing left to repair");
    assert_eq!(symbol(&host, first), "BTC");
    assert_eq!(shown(&windows, WindowKey(1)), [unshown]);
    undo(&mut host, &mut windows);
    assert_eq!(symbol(&host, first), "");
    assert!(!host.graph().can_undo(), "down to the same floor");
    redo(&mut host, &mut windows);
    redo(&mut host, &mut windows);
    assert_eq!(
        symbol(&host, first),
        "ETH",
        "and the step to redo was saved"
    );
    assert!(charts::candles_of(host.graph(), unshown).is_some());
}

#[test]
fn a_layout_step_of_a_window_that_adopted_a_chart_is_dropped() {
    let folder = empty_folder("repair-layout");
    let bars = bars();
    let mut host = host_with_sample(&folder);
    hand_empty_preferences(&mut host, &folder);
    let sample = workspace::add_sample(&mut host).unwrap();
    let mut windows = Windows::new(host.bus());
    let key = charts::open_window(&mut host, &mut windows, &bars, sample).unwrap();
    let first = windows.window(key).unwrap().focus().unwrap();
    // A chart in window 0 with its candles, which no layout shows.
    let graph = host.graph_mut();
    graph.begin_group();
    // Both charts have their symbol, so opening names none and drops no step for that.
    let state = ChartState {
        symbol: SAMPLE_SYMBOL.into(),
        timeframe: String::new(),
        window: WindowId(key.0),
    };
    let unshown = graph.add_chart(state).unwrap();
    let layout = workspace::new_chart();
    charts::show_bars(graph, &bars, unshown, &layout, sample).unwrap();
    graph.end_group();
    // A split of window 0, whose layout doesn't have that chart, with its candles.
    host.graph_mut().begin_group();
    let beside = Beside {
        next_to: first,
        direction: Direction::LeftToRight,
        place: Place::After,
    };
    let named = NewChart {
        symbol: SAMPLE_SYMBOL.into(),
        ..new_chart()
    };
    let split = windows.split(&mut host, key, beside, named).unwrap();
    charts::show_bars(host.graph_mut(), &bars, split, &layout, sample).unwrap();
    host.graph_mut().end_group();
    windows.set_symbol(&mut host, key, first, "BTC").unwrap();
    host.save_workspace(&folder, &windows.saved()).unwrap();

    let (mut host, started, mut windows) = reopen(&folder);
    assert_eq!(started.relaid, [key].into(), "window 0 adopted the chart");
    assert_eq!(shown(&windows, key), [first, split, unshown]);
    undo(&mut host, &mut windows);
    assert_eq!(
        symbol(&host, first),
        SAMPLE_SYMBOL,
        "the symbol was the last step"
    );
    assert!(
        !host.graph().can_undo(),
        "the split was dropped, which would lay window 0 out without the chart"
    );
    assert_eq!(shown(&windows, key), [first, split, unshown]);
}

#[test]
fn a_workspace_saved_with_an_unnamed_sample_chart_opens_it_named() {
    let folder = empty_folder("repair-name");
    let (mut host, _, mut windows) = reopen(&folder);
    let key = WindowKey(0);
    let chart = windows.window(key).unwrap().focus().unwrap();
    // As a workspace saved before charts took their source's symbol.
    windows.set_symbol(&mut host, key, chart, "").unwrap();
    host.save_workspace(&folder, &windows.saved()).unwrap();
    let (host, _, _) = reopen(&folder);
    assert_eq!(symbol(&host, chart), SAMPLE_SYMBOL);
    assert!(!host.graph().can_undo(), "named outside the history");
}

#[test]
fn a_new_workspaces_first_window_is_outside_the_history() {
    let folder = empty_folder("repair-new");
    let (mut host, _, windows) = reopen(&folder);
    assert_eq!(windows.keys(), [WindowKey(0)]);
    assert!(!host.graph().can_undo(), "nothing to undo");
    assert!(
        matches!(host.undo(), Ok(achart_core::Walked::Nothing)),
        "an undo walks nothing"
    );
    host.save_workspace(&folder, &windows.saved()).unwrap();
    let (host, _, windows) = reopen(&folder);
    assert_eq!(windows.keys(), [WindowKey(0)], "nor after a save");
    assert!(!host.graph().can_undo());
}
