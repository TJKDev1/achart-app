use std::cell::RefCell;
use std::fs;
use std::path::{Path, PathBuf};

use achart_desktop::{BundledThemes, Host, THEME_FILE, WORKSPACE_FILE};
use achart_host::manifest::Permission;

use achart_chart::ChartView;
use achart_desktop::NewChart;
use achart_draw::theme::{ColorToken, Theme};

use super::{DEFAULT, MAX_NAME_BYTES, NameError, check_name, free_name, named};
use crate::app::tests::{press, primary_key, started_app};
use crate::app::{AChart, DUPLICATE_WORKSPACE, NEW_WORKSPACE, PREVIOUS_WORKSPACE, Saver};
use crate::bundled::{DEFAULT_THEME, SAMPLE_SYMBOL};
use crate::in_use::InUse;
use crate::test_support::{CATALOG_ID, catalog_wasm, empty_folder, run_catalog, store_at};
use crate::workspace::{self, Unswitched, sample_node};

thread_local! {
    /// The folder whose windows [`fail_if_set`] makes fail to open after its graph opened.
    static FAIL_OPEN: RefCell<Option<PathBuf>> = const { RefCell::new(None) };
}

/// Fails as a switch whose windows don't open does, after the graph of `folder` opened, if a
/// test set it as the folder to fail ([`FAIL_OPEN`]).
pub(super) fn fail_if_set(folder: &Path) -> Result<(), Unswitched> {
    FAIL_OPEN.with_borrow(|fail| {
        if fail.as_deref() == Some(folder) {
            Err(Unswitched {
                message: "the test fails it".into(),
                graph_kept: false,
            })
        } else {
            Ok(())
        }
    })
}

/// The app on a new workspace `default` in `root`'s `workspaces`, with `root` as its data folder.
fn app_in(root: &Path) -> (AChart, Host) {
    started_app(&root.join("workspaces").join(DEFAULT), root)
}

/// A workspace named `name` in `root`'s `workspaces` whose `workspace.json` holds `text`.
fn workspace_holding(root: &Path, name: &str, text: &[u8]) -> PathBuf {
    let folder = root.join("workspaces").join(name);
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join(WORKSPACE_FILE), text).unwrap();
    folder
}

/// Sets the symbol of the first chart in the app's first window.
fn set_symbol(app: &mut AChart, host: &mut Host, symbol: &str) {
    let window = app.windows.keys()[0];
    let chart = app.windows.window(window).unwrap().focus().unwrap();
    app.windows.set_symbol(host, window, chart, symbol).unwrap();
}

/// The symbol of the first chart in the app's first window.
fn symbol(app: &AChart, host: &Host) -> String {
    let window = app.windows.keys()[0];
    let chart = app.windows.window(window).unwrap().focus().unwrap();
    host.graph().chart(chart).unwrap().symbol.clone()
}

/// The recent list's folders, newest first.
fn recent(app: &AChart) -> Vec<PathBuf> {
    app.recent
        .entries()
        .into_iter()
        .map(|entry| entry.folder)
        .collect()
}

/// Every file under `folder` with its bytes, by its path inside `folder`.
fn files(folder: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut found = Vec::new();
    for entry in fs::read_dir(folder).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            for (inner, bytes) in files(&path) {
                found.push((Path::new(&entry.file_name()).join(inner), bytes));
            }
        } else {
            found.push((PathBuf::from(entry.file_name()), fs::read(&path).unwrap()));
        }
    }
    found.sort();
    found
}

/// Runs the app's command `command` from its first window, and says whether the windows draw
/// again.
fn run(app: &mut AChart, host: &mut Host, command: &str) -> bool {
    let window = app.windows.keys()[0];
    app.run_command(host, window, command)
}

#[test]
fn a_name_is_anything_a_folder_can_be_called_on_every_system() {
    let longest = "a".repeat(MAX_NAME_BYTES);
    let too_long = "a".repeat(MAX_NAME_BYTES + 1);
    // Three bytes each: 40 fit.
    let devanagari = "क".repeat(MAX_NAME_BYTES / 3);
    let cases = [
        (DEFAULT, true, "the default"),
        ("Crypto 2_b-c", true, "ASCII"),
        ("Märkte", true, "letters past ASCII"),
        ("बाज\u{93c}ार", true, "Hindi, with its combining marks"),
        ("சந்தை", true, "Tamil"),
        (
            "می\u{200c}خواهم",
            true,
            "Persian with a zero-width non-joiner",
        ),
        ("a.b", true, "a dot inside"),
        ("v1.2 (old)", true, "dots and brackets"),
        (longest.as_str(), true, "the longest"),
        (devanagari.as_str(), true, "the longest in Devanagari"),
        (too_long.as_str(), false, "too long"),
        ("", false, "empty"),
        ("a/b", false, "a slash"),
        ("a\\b", false, "a backslash"),
        ("a:b", false, "a colon"),
        ("a*", false, "a star"),
        ("a?", false, "a question mark"),
        ("a<b>", false, "angle brackets"),
        ("\"a\"", false, "quotes"),
        ("a|b", false, "a bar"),
        ("a\nb", false, "a line break"),
        ("a\tb", false, "a tab"),
        ("..", false, "the parent"),
        (".hidden", false, "a dot first"),
        ("a.", false, "a dot last"),
        (" a", false, "a space first"),
        ("a ", false, "a space last"),
        ("a.damaged", false, "a set-aside folder"),
        (
            "a.DAMAGED.12",
            false,
            "a numbered set-aside folder, in capitals",
        ),
        ("a.damaged.x", true, "not a number after it"),
        ("a.damaged.", false, "a dot last anyway"),
        ("a.damagedx", true, "more after the word"),
    ];
    for (name, valid, case) in cases {
        assert_eq!(check_name(name).is_ok(), valid, "{case}: {name:?}");
    }
}

#[test]
fn a_name_has_one_spelling_and_reads_one_way() {
    let cases = [
        ("Zo\u{eb}", true, "an accented letter"),
        (
            "Zoe\u{308}",
            false,
            "a separate accent, as macOS may store it",
        ),
        ("\u{d55c}\u{ae00}", true, "Korean syllables"),
        (
            "\u{1112}\u{1161}\u{11ab}",
            false,
            "Korean jamo, which compose",
        ),
        ("\u{5e9}\u{5d5}\u{5e7}", true, "Hebrew"),
        ("a\u{202e}b", false, "a right-to-left override"),
        ("a\u{202a}b", false, "the first embedding"),
        ("a\u{2067}b\u{2069}", false, "a right-to-left isolate"),
        ("a\u{2066}b", false, "the first isolate"),
        ("\u{5e9}\u{200f}1", true, "a right-to-left mark"),
        ("a\u{1dc0}", false, "an accent of the supplement"),
        ("a\u{20d0}", false, "an accent for symbols"),
        ("a\u{fe20}", false, "a half mark"),
        ("a\u{1ab0}", false, "an extended accent"),
        ("a\u{036f}", false, "the last of the accents"),
        ("a\u{0370}", true, "the letter after them"),
        ("\u{928}\u{93c}", false, "a nukta that fuses with na"),
        ("\u{930}\u{93c}", false, "a nukta that fuses with ra"),
        ("\u{933}\u{93c}", false, "a nukta that fuses with lla"),
        ("\u{929}", true, "na with its nukta, composed"),
        (
            "\u{95b}",
            false,
            "a precomposed za, which the composed form splits",
        ),
        ("\u{304b}\u{3099}", false, "a kana voicing mark"),
        ("\u{304c}", true, "a voiced kana"),
        ("\u{628}\u{64e}", false, "an Arabic vowel mark"),
        ("\u{5e9}\u{5c1}", false, "a Hebrew point"),
        ("\u{5d0}\u{5be}\u{5d1}", true, "a Hebrew hyphen"),
        ("\u{fb2a}", false, "a Hebrew presentation form"),
        ("\u{2126}", false, "the Ohm sign, not omega"),
        ("\u{3a9}", true, "omega"),
        (
            "\u{1f71}",
            false,
            "a Greek letter the composed form maps to another",
        ),
    ];
    for (name, valid, case) in cases {
        assert_eq!(check_name(name).is_ok(), valid, "{case}: {name:?}");
    }
}

#[test]
fn each_refusal_has_a_short_label() {
    let too_long = "a".repeat(MAX_NAME_BYTES + 1);
    let cases = [
        ("", "Name needed"),
        (too_long.as_str(), "Name too long"),
        ("a<b", "Can't use <"),
        (" a", "No edge spaces or dots"),
        ("NUL", "Reserved by Windows"),
        ("a.damaged", "Reserved name"),
        ("e\u{301}", "Use composed accents"),
    ];
    for (name, label) in cases {
        let error = check_name(name).unwrap_err();
        assert_eq!(error.label(), label, "{name:?}");
        assert!(error.to_string().len() > label.len(), "a longer message");
    }
    assert_eq!(NameError::Taken("a".into()).label(), "Name taken");
}

#[test]
fn names_in_another_case_clash() {
    let root = empty_folder("ws-clash");
    let (mut app, mut host) = app_in(&root);
    app.duplicate(&mut host, "Work").unwrap();
    for name in ["work", "WORK", "Default"] {
        let error = app.duplicate(&mut host, name).unwrap_err();
        assert!(error.contains("already"), "{name}: {error}");
    }
    app.duplicate(&mut host, "\u{3a3}\u{3bf}\u{3c6}\u{3cc}\u{3c2}")
        .unwrap();
    let error = app
        .duplicate(&mut host, "\u{3c3}\u{3bf}\u{3c6}\u{3cc}\u{3c3}")
        .unwrap_err();
    assert!(
        error.contains("already"),
        "a final sigma is a sigma: {error}"
    );
}

#[test]
fn windows_device_names_are_refused_whatever_follows() {
    let cases = [
        ("nul", false, "a device"),
        ("COM1", false, "a device in capitals"),
        ("com0", false, "port zero"),
        ("LPT0", false, "printer zero"),
        ("COM\u{b9}", false, "a superscript one"),
        ("lpt\u{b2}", false, "a superscript two"),
        ("com\u{b3}", false, "a superscript three"),
        ("con.txt", false, "a device before a dot"),
        ("aux .x", false, "a device before a space and a dot"),
        ("CONIN$", false, "the console's input"),
        ("conout$.log", false, "the console's output before a dot"),
        ("Clock$", false, "the old clock"),
        ("conin", true, "without the dollar"),
        ("com10", true, "two digits"),
        ("com", true, "no digit"),
        ("console", true, "longer than a device"),
    ];
    for (name, valid, case) in cases {
        assert_eq!(check_name(name).is_ok(), valid, "{case}: {name:?}");
    }
}

#[test]
fn a_free_name_counts_up_past_taken_ones() {
    let root = empty_folder("ws-free-name");
    assert_eq!(free_name(&root, "a copy").as_deref(), Some("a copy"));
    fs::create_dir_all(root.join("a copy")).unwrap();
    fs::create_dir_all(root.join("a copy 2")).unwrap();
    assert_eq!(free_name(&root, "a copy").as_deref(), Some("a copy 3"));
    fs::create_dir_all(root.join("A Copy 3")).unwrap();
    assert_eq!(
        free_name(&root, "a copy").as_deref(),
        Some("a copy 4"),
        "a name taken in another case"
    );
    assert_eq!(free_name(&root, "a/b"), None, "not a valid name");
    let longest = "a".repeat(MAX_NAME_BYTES);
    fs::create_dir_all(root.join(&longest)).unwrap();
    assert_eq!(
        free_name(&root, &longest),
        None,
        "a number makes it too long"
    );
}

#[cfg(unix)]
#[test]
fn a_free_name_skips_one_taken_in_a_folder_it_cant_list() {
    use std::os::unix::fs::PermissionsExt;
    let root = empty_folder("ws-free-name-unlisted");
    fs::create_dir_all(root.join("a copy")).unwrap();
    fs::set_permissions(&root, fs::Permissions::from_mode(0o300)).unwrap();
    let free = free_name(&root, "a copy");
    fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
    assert_eq!(free.as_deref(), Some("a copy 2"));
}

#[cfg(unix)]
#[test]
fn a_folder_already_there_is_taken_even_where_it_cant_be_listed() {
    use std::os::unix::fs::PermissionsExt;

    use super::make_folder;
    let root = empty_folder("ws-make-unlisted");
    fs::create_dir_all(root.join("a copy")).unwrap();
    fs::set_permissions(&root, fs::Permissions::from_mode(0o300)).unwrap();
    let made = make_folder(&root.join("a copy"), "a copy");
    fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
    assert!(
        matches!(&made, Err(NameError::Taken(name)) if name == "a copy"),
        "{made:?}"
    );
}

#[test]
fn the_named_workspaces_are_the_valid_folders_with_a_workspace() {
    let root = empty_folder("ws-named");
    assert!(named(&root.join("workspaces")).is_empty(), "no folder yet");
    workspace_holding(&root, "b", b"{}");
    workspace_holding(&root, DEFAULT, b"{}");
    workspace_holding(&root, "b.damaged", b"{}");
    workspace_holding(&root, "Zeta", b"{}");
    workspace_holding(&root, "alpha", b"{}");
    fs::create_dir_all(root.join("workspaces/empty")).unwrap();
    assert_eq!(
        named(&root.join("workspaces")),
        ["alpha", "b", DEFAULT, "Zeta"],
        "in alphabetical order whatever the case"
    );
    // A name in Unicode's decomposed form, as macOS may store one.
    let decomposed = "Zoe\u{308}";
    workspace_holding(&root, decomposed, b"{}");
    assert!(
        named(&root.join("workspaces"))
            .iter()
            .any(|name| { name.as_str() == decomposed || name.as_str() == "Zo\u{eb}" })
    );
}

#[test]
fn duplicate_copies_the_workspace_with_its_stores_and_switches_to_it() {
    let root = empty_folder("ws-duplicate");
    let (mut app, mut host) = app_in(&root);
    let default = root.join("workspaces").join(DEFAULT);
    host.load_plugin(&catalog_wasm(), &[Permission::Storage])
        .unwrap();
    run_catalog(&mut host);
    set_symbol(&mut app, &mut host, "BTC");
    fs::write(default.join(THEME_FILE), "version = 1\n").unwrap();

    app.duplicate(&mut host, "copy").unwrap();
    let copy = root.join("workspaces/copy");
    // The copy's stores are in a folder of their own name, which its `workspace.json` has.
    let named_alike = |folder: &Path, stores: &str| {
        let mut files = files(folder);
        // The engine locks this empty file to write a store, and a copy goes without it.
        let lock = Path::new(stores).join(format!("write {CATALOG_ID}"));
        files.retain(|(name, _)| *name != lock);
        for (name, bytes) in &mut files {
            if name.ends_with(WORKSPACE_FILE) {
                let text = String::from_utf8(bytes.clone()).unwrap();
                let line = format!("\"stores\": \"{stores}\"");
                assert!(text.contains(&line), "{text}");
                *bytes = text.replace(&line, "").into_bytes();
            } else if let Ok(store) = name.strip_prefix(stores) {
                *name = Path::new("stores").join(store);
            }
        }
        files.sort();
        files
    };
    assert_eq!(
        named_alike(&copy, "stores-1"),
        named_alike(&default, "plugins"),
        "the same files, stores and all"
    );
    assert!(
        store_at(&copy.join("stores-1").join(CATALOG_ID).join("store")).contains_key("updates"),
        "the catalog's store came along"
    );
    assert_eq!(app.folder, copy, "later saves go to the copy");
    assert_eq!(app.theme_files.workspace, Some(copy.join(THEME_FILE)));
    assert_eq!(recent(&app), [copy.clone(), default.clone()]);

    // The copy is its own workspace from now on, and the original keeps what it had.
    set_symbol(&mut app, &mut host, "ETH");
    app.open_folder(&mut host, &default).unwrap();
    assert_eq!(symbol(&app, &host), "BTC");
    app.open_folder(&mut host, &copy).unwrap();
    assert_eq!(symbol(&app, &host), "ETH");
}

#[test]
fn duplicate_refuses_a_taken_or_invalid_name() {
    let root = empty_folder("ws-duplicate-taken");
    let (mut app, mut host) = app_in(&root);
    let default = root.join("workspaces").join(DEFAULT);
    let error = app.duplicate(&mut host, "a/b").unwrap_err();
    assert!(error.contains("'/'"), "{error}");
    assert!(
        !default.join(WORKSPACE_FILE).exists(),
        "an invalid name saves nothing"
    );
    workspace_holding(&root, "taken", b"{}");
    let error = app.duplicate(&mut host, "taken").unwrap_err();
    assert!(error.contains("already"), "{error}");
    let error = app.duplicate(&mut host, "TAKEN").unwrap_err();
    assert!(error.contains("named taken already"), "{error}");
    assert!(
        !root.join("workspaces/TAKEN").exists() || cfg!(not(target_os = "linux")),
        "no second folder told apart only by case"
    );
    let error = app.new_workspace(&mut host, "Taken").unwrap_err();
    assert!(error.contains("named taken already"), "{error}");
    let error = app.duplicate(&mut host, "Zoe\u{308}").unwrap_err();
    assert!(error.contains("accented letters"), "{error}");
    assert_eq!(
        fs::read(root.join("workspaces/taken/workspace.json")).unwrap(),
        b"{}"
    );
    assert_eq!(app.folder, default);
}

/// A store the app can't read, which a save copies, makes the save fail after the copy's
/// folder was made. Permissions don't stop a superuser, so the test checks they hold first.
#[cfg(unix)]
#[test]
fn a_duplicate_that_cant_be_written_leaves_no_folder() {
    use std::os::unix::fs::PermissionsExt as _;

    let root = empty_folder("ws-duplicate-fails");
    let (mut app, mut host) = app_in(&root);
    host.load_plugin(&catalog_wasm(), &[Permission::Storage])
        .unwrap();
    run_catalog(&mut host);
    let store = root
        .join("workspaces")
        .join(DEFAULT)
        .join("plugins")
        .join("test.unloaded")
        .join("store");
    fs::create_dir_all(store.parent().unwrap()).unwrap();
    fs::write(&store, b"").unwrap();
    fs::set_permissions(&store, fs::Permissions::from_mode(0o000)).unwrap();
    if fs::read(&store).is_ok() {
        return;
    }
    // The workspace it leaves would fail the same way, so it saves nothing this run.
    app.saver = None;
    let error = app.duplicate(&mut host, "copy").unwrap_err();
    fs::set_permissions(&store, fs::Permissions::from_mode(0o644)).unwrap();
    assert!(error.contains("couldn't copy"), "{error}");
    assert!(
        !root.join("workspaces/copy").exists(),
        "the name is free again"
    );
    assert!(app.saver.is_none(), "the app stays as it was");
}

#[test]
fn a_link_that_leads_nowhere_takes_its_name() {
    let root = empty_folder("ws-dangling");
    let (mut app, mut host) = app_in(&root);
    fs::create_dir_all(root.join("workspaces")).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(root.join("nowhere"), root.join("workspaces/copy")).unwrap();
    #[cfg(not(unix))]
    fs::write(root.join("workspaces/copy"), b"").unwrap();
    let error = app.duplicate(&mut host, "copy").unwrap_err();
    assert!(error.contains("already"), "{error}");
    assert_eq!(
        free_name(&root.join("workspaces"), "copy").as_deref(),
        Some("copy 2")
    );
}

#[test]
fn duplicating_a_workspace_left_alone_copies_this_runs_and_saves_it() {
    let root = empty_folder("ws-duplicate-left-alone");
    let newer = br#"{"version": 4000000000}"#;
    let left_alone = workspace_holding(&root, DEFAULT, newer);
    let (mut app, mut host) = app_in(&root);
    assert!(app.saver.is_none(), "the start left it alone");
    let window = app.windows.keys()[0];
    assert!(app.notices.shows(window), "with its standing notice");
    set_symbol(&mut app, &mut host, "BTC");

    assert!(
        run(&mut app, &mut host, DUPLICATE_WORKSPACE),
        "it succeeded"
    );
    let copy = root.join("workspaces/default copy");
    assert_eq!(app.folder, copy);
    assert!(app.saver.is_some());
    assert!(!app.notices.shows(window), "the standing notice went");
    assert_eq!(
        fs::read(left_alone.join(WORKSPACE_FILE)).unwrap(),
        newer,
        "the newer workspace wasn't touched"
    );
    assert_eq!(files(&left_alone).len(), 1, "nothing written there");
    // The copy holds what this run ran.
    app.new_workspace(&mut host, "other").unwrap();
    app.open_folder(&mut host, &copy).unwrap();
    assert_eq!(symbol(&app, &host), "BTC");
}

#[test]
fn a_copy_of_a_workspace_without_a_theme_has_none() {
    let root = empty_folder("ws-duplicate-no-theme");
    let (mut app, mut host) = app_in(&root);
    app.duplicate(&mut host, "copy").unwrap();
    let copy = root.join("workspaces/copy");
    assert!(!copy.join(THEME_FILE).exists());
    assert_eq!(app.theme_files.workspace, Some(copy.join(THEME_FILE)));
    assert!(app.theme_problems.is_empty(), "nothing to report");
}

/// The workspace it leaves can't be written, so the copy is all that keeps the work. Permissions
/// don't stop a superuser, so the test checks they hold first.
#[cfg(unix)]
#[test]
fn a_workspace_that_cant_be_saved_is_still_duplicated() {
    use std::os::unix::fs::PermissionsExt as _;

    let root = empty_folder("ws-duplicate-rescue");
    let (mut app, mut host) = app_in(&root);
    let default = root.join("workspaces").join(DEFAULT);
    set_symbol(&mut app, &mut host, "BTC");
    app.saver
        .as_mut()
        .unwrap()
        .save(&mut host, &app.windows)
        .unwrap();
    let last_save = fs::read(default.join(WORKSPACE_FILE)).unwrap();
    set_symbol(&mut app, &mut host, "ETH");
    fs::set_permissions(&default, fs::Permissions::from_mode(0o555)).unwrap();
    if fs::write(default.join("probe"), b"").is_ok() {
        fs::set_permissions(&default, fs::Permissions::from_mode(0o755)).unwrap();
        return;
    }
    let duplicated = app.duplicate(&mut host, "rescue");
    fs::set_permissions(&default, fs::Permissions::from_mode(0o755)).unwrap();
    duplicated.unwrap();

    let rescue = root.join("workspaces/rescue");
    assert_eq!(app.folder, rescue);
    assert_eq!(
        fs::read(default.join(WORKSPACE_FILE)).unwrap(),
        last_save,
        "the old folder keeps its last save"
    );
    app.open_folder(&mut host, &default).unwrap();
    assert_eq!(symbol(&app, &host), "BTC");
    app.open_folder(&mut host, &rescue).unwrap();
    assert_eq!(symbol(&app, &host), "ETH", "the copy has the work");
}

#[test]
fn the_bundled_theme_stays_when_the_workspace_changes() {
    let root = empty_folder("ws-bundled-theme");
    let (mut app, mut host) = app_in(&root);
    let themes = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/themes");
    app.theme_files.bundled = Some(BundledThemes::with_default(&themes, DEFAULT_THEME));
    app.appearance = app.theme_files.default_appearance();
    app.rebuild_theme();
    assert_eq!(app.appearance.theme, DEFAULT_THEME);
    let background = app.theme.color(ColorToken::Background);
    let base = Theme::new(app.system_mode).color(ColorToken::Background);
    assert_ne!(
        background, base,
        "the bundled theme differs from the engine's base"
    );

    app.duplicate(&mut host, "copy").unwrap();
    assert_eq!(app.theme.color(ColorToken::Background), background);

    let default = root.join("workspaces").join(DEFAULT);
    app.open_folder(&mut host, &default).unwrap();
    assert_eq!(app.theme.color(ColorToken::Background), background);
    assert!(app.theme_problems.is_empty(), "the theme was found");
}

#[test]
fn the_duplicate_command_names_the_copy_after_the_workspace() {
    let root = empty_folder("ws-duplicate-command");
    let (mut app, mut host) = app_in(&root);
    run(&mut app, &mut host, DUPLICATE_WORKSPACE);
    run(&mut app, &mut host, DUPLICATE_WORKSPACE);
    let workspaces = root.join("workspaces");
    assert_eq!(app.folder, workspaces.join("default copy copy"));
    assert_eq!(
        named(&workspaces),
        [DEFAULT, "default copy", "default copy copy"]
    );
}

#[test]
fn switching_saves_the_workspace_it_leaves_and_brings_the_others_history() {
    let root = empty_folder("ws-switch");
    let (mut app, mut host) = app_in(&root);
    let default = root.join("workspaces").join(DEFAULT);
    set_symbol(&mut app, &mut host, "BTC");
    app.duplicate(&mut host, "b").unwrap();
    set_symbol(&mut app, &mut host, "ETH");

    app.open_folder(&mut host, &default).unwrap();
    assert_eq!(symbol(&app, &host), "BTC");
    assert_eq!(app.folder, default);
    assert_eq!(app.theme_files.workspace, Some(default.join(THEME_FILE)));
    let b = root.join("workspaces/b");
    assert_eq!(recent(&app), [default.clone(), b.clone()]);

    app.open_folder(&mut host, &b).unwrap();
    assert_eq!(symbol(&app, &host), "ETH", "b was saved as it was left");
    app.rebuild_keymap(&mut host);
    let window = app.windows.keys()[0];
    press(&mut app, &mut host, window, &primary_key("z", false));
    assert_eq!(symbol(&app, &host), "BTC", "b's own history came along");
}

#[test]
fn the_windows_of_another_workspace_save_with_the_same_key() {
    let root = empty_folder("ws-switch-chords");
    let (mut app, mut host) = app_in(&root);
    app.duplicate(&mut host, "b").unwrap();
    let wanted = crate::shell::reserved_chords();
    assert!(wanted.save.is_some());
    assert_eq!(app.windows.reserved_chords(), &wanted);
}

#[test]
fn switching_closes_settings() {
    let root = empty_folder("ws-switch-settings");
    let (mut app, mut host) = app_in(&root);
    app.duplicate(&mut host, "b").unwrap();
    run(&mut app, &mut host, crate::app::SETTINGS_CMD);
    assert!(app.settings.is_some());

    app.open_folder(&mut host, &root.join("workspaces").join(DEFAULT))
        .unwrap();
    assert!(
        app.settings.is_none(),
        "it showed the other workspace's charts"
    );
    assert!(app.pref_undo.is_none());
}

#[test]
fn opening_the_open_workspace_does_nothing() {
    let root = empty_folder("ws-same");
    let (mut app, mut host) = app_in(&root);
    let default = root.join("workspaces").join(DEFAULT);
    set_symbol(&mut app, &mut host, "BTC");
    app.open_folder(&mut host, &default).unwrap();
    assert!(!default.join(WORKSPACE_FILE).exists(), "not even saved");
    assert_eq!(symbol(&app, &host), "BTC");
}

#[test]
fn a_folder_without_a_workspace_is_refused_and_forgotten() {
    let root = empty_folder("ws-gone");
    let (mut app, mut host) = app_in(&root);
    app.duplicate(&mut host, "b").unwrap();
    let default = root.join("workspaces").join(DEFAULT);
    app.open_folder(&mut host, &default).unwrap();
    let b = root.join("workspaces/b");
    fs::remove_dir_all(&b).unwrap();
    assert!(app.recent.entries()[1].missing);
    let keys = app.windows.keys();
    let error = app.open_folder(&mut host, &b).unwrap_err();
    assert!(error.contains("holds no workspace"), "{error}");
    assert_eq!(app.windows.keys(), keys, "the app stays where it was");
    assert_eq!(app.folder, default);
    assert_eq!(recent(&app), [default], "the list forgot it");
}

#[test]
fn a_workspace_that_cant_be_saved_isnt_left() {
    let root = empty_folder("ws-stuck");
    let (mut app, mut host) = app_in(&root);
    let other = workspace_holding(&root, "other", b"{}");
    // A file where the workspace's folder should be, so the save before the switch fails.
    let stuck = root.join("stuck");
    fs::write(&stuck, b"").unwrap();
    app.saver = Some(Saver::unsaved(stuck.clone()));
    app.folder.clone_from(&stuck);
    assert!(!run(&mut app, &mut host, NEW_WORKSPACE), "reported");
    for error in [
        app.open_folder(&mut host, &other).unwrap_err(),
        app.new_workspace(&mut host, "new").unwrap_err(),
    ] {
        assert!(error.contains("couldn't save"), "{error}");
        assert!(error.contains("stayed in it"), "{error}");
    }
    assert_eq!(app.folder, stuck, "it stayed");
    assert!(!root.join("workspaces/new").exists(), "the new folder went");
    assert!(!root.join("workspaces/workspace").exists());
    InUse::take(&root, &other).unwrap();
}

#[test]
fn switching_to_a_damaged_workspace_sets_it_aside_and_starts_a_new_one() {
    let root = empty_folder("ws-damaged");
    let (mut app, mut host) = app_in(&root);
    set_symbol(&mut app, &mut host, "BTC");
    let damaged = b"{\"version\": 7, \"nodes\": [\xE2\x82";
    let folder = workspace_holding(&root, "broken", damaged);
    fs::create_dir_all(folder.join("plugins/x")).unwrap();
    fs::write(folder.join("plugins/x/store"), b"kept").unwrap();

    app.open_folder(&mut host, &folder).unwrap();
    let aside = root.join("workspaces/broken.damaged");
    assert_eq!(fs::read(aside.join(WORKSPACE_FILE)).unwrap(), damaged);
    assert_eq!(fs::read(aside.join("plugins/x/store")).unwrap(), b"kept");
    assert_eq!(app.folder, folder);
    assert!(
        folder.join(WORKSPACE_FILE).is_file(),
        "a new workspace is there"
    );
    assert!(sample_node(&host).is_some());
    assert_eq!(app.windows.keys().len(), 1, "with its first window");
    assert!(app.dialogs.is_open(), "the move needs acknowledgement");
    assert!(!host.graph().can_undo(), "and nothing to undo");

    // The workspace it left was saved.
    app.open_folder(&mut host, &root.join("workspaces").join(DEFAULT))
        .unwrap();
    assert_eq!(symbol(&app, &host), "BTC");
}

#[test]
fn switching_to_a_newer_workspace_leaves_it_alone_and_stays() {
    let root = empty_folder("ws-newer");
    let (mut app, mut host) = app_in(&root);
    set_symbol(&mut app, &mut host, "BTC");
    let newer = br#"{"version": 4000000000}"#;
    let folder = workspace_holding(&root, "newer", newer);
    let keys = app.windows.keys();
    app.notices.show_passing(keys[0], "Shown");

    let error = app.open_folder(&mut host, &folder).unwrap_err();
    assert!(error.contains("left it as it is"), "{error}");
    assert_eq!(fs::read(folder.join(WORKSPACE_FILE)).unwrap(), newer);
    assert_eq!(files(&folder).len(), 1, "nothing written there");
    let default = root.join("workspaces").join(DEFAULT);
    assert_eq!(app.folder, default);
    assert_eq!(app.windows.keys(), keys);
    assert!(
        app.notices.shows(keys[0]),
        "the app didn't open anything again"
    );
    assert_eq!(symbol(&app, &host), "BTC", "the graph is the one it ran");
    set_symbol(&mut app, &mut host, "ETH");
    app.saver
        .as_mut()
        .unwrap()
        .save(&mut host, &app.windows)
        .unwrap();
    assert!(default.join(WORKSPACE_FILE).is_file(), "and it still saves");
}

#[test]
fn a_new_workspace_starts_empty_and_the_old_one_is_saved() {
    let root = empty_folder("ws-new");
    let (mut app, mut host) = app_in(&root);
    set_symbol(&mut app, &mut host, "BTC");
    assert!(run(&mut app, &mut host, NEW_WORKSPACE));
    let new = root.join("workspaces/workspace");
    assert_eq!(app.folder, new);
    assert!(new.join(WORKSPACE_FILE).is_file());
    assert_eq!(app.windows.keys().len(), 1);
    assert_eq!(symbol(&app, &host), SAMPLE_SYMBOL, "a new chart");
    assert!(!host.graph().can_undo(), "nothing to undo");
    assert!(run(&mut app, &mut host, NEW_WORKSPACE));
    assert_eq!(app.folder, root.join("workspaces/workspace 2"));

    let refused = app.new_workspace(&mut host, DEFAULT).unwrap_err();
    assert!(refused.contains("already"), "{refused}");
    app.open_folder(&mut host, &root.join("workspaces").join(DEFAULT))
        .unwrap();
    assert_eq!(symbol(&app, &host), "BTC");
}

#[test]
fn previous_switches_to_the_last_other_workspace() {
    let root = empty_folder("ws-previous");
    let (mut app, mut host) = app_in(&root);
    assert!(
        !run(&mut app, &mut host, PREVIOUS_WORKSPACE),
        "nothing else yet"
    );
    set_symbol(&mut app, &mut host, "BTC");
    app.duplicate(&mut host, "b").unwrap();
    set_symbol(&mut app, &mut host, "ETH");
    let default = root.join("workspaces").join(DEFAULT);
    let b = root.join("workspaces/b");
    app.open_folder(&mut host, &default).unwrap();

    assert!(run(&mut app, &mut host, PREVIOUS_WORKSPACE));
    assert_eq!(app.folder, b);
    assert_eq!(symbol(&app, &host), "ETH");
    assert!(run(&mut app, &mut host, PREVIOUS_WORKSPACE));
    assert_eq!(app.folder, default);
    assert_eq!(symbol(&app, &host), "BTC");
}

#[test]
fn previous_from_a_workspace_left_alone_skips_it() {
    let root = empty_folder("ws-previous-left-alone");
    let default = root.join("workspaces").join(DEFAULT);
    let b = root.join("workspaces/b");
    {
        let (mut app, mut host) = app_in(&root);
        app.duplicate(&mut host, "b").unwrap();
        app.open_folder(&mut host, &default).unwrap();
    }
    // A newer app wrote `default` since, so the next start leaves it alone, and the recent
    // list still has it first.
    let newer = br#"{"version": 4000000000}"#;
    fs::write(default.join(WORKSPACE_FILE), newer).unwrap();
    let (mut app, mut host) = app_in(&root);
    assert!(app.saver.is_none(), "the start left it alone");
    assert_eq!(recent(&app), [default.clone(), b.clone()]);

    assert!(run(&mut app, &mut host, PREVIOUS_WORKSPACE));
    assert_eq!(app.folder, b);
    assert!(app.saver.is_some(), "and saves again");
    assert!(
        app.notices.shows(app.windows.keys()[0]),
        "it says the workspace this run ran wasn't saved"
    );
    assert_eq!(fs::read(default.join(WORKSPACE_FILE)).unwrap(), newer);
}

#[test]
fn the_workspace_commands_come_unbound() {
    let root = empty_folder("ws-unbound");
    let (mut app, mut host) = app_in(&root);
    app.rebuild_keymap(&mut host);
    let window = app.windows.keys()[0];
    // Primary+S is the host's own, and saves (`shell::reserved_chords`).
    for (key, shift) in [("s", true), ("r", false), ("o", true)] {
        assert!(!press(
            &mut app,
            &mut host,
            window,
            &primary_key(key, shift)
        ));
    }
    assert_eq!(app.folder, root.join("workspaces").join(DEFAULT));
    assert!(
        named(&root.join("workspaces")).is_empty(),
        "nothing saved or made"
    );
}

#[test]
fn a_workspace_another_run_has_open_is_refused() {
    let root = empty_folder("ws-in-use");
    let (mut app, mut host) = app_in(&root);
    let default = root.join("workspaces").join(DEFAULT);
    app.duplicate(&mut host, "b").unwrap();
    let b = root.join("workspaces/b");
    assert!(InUse::take(&root, &b).is_err(), "the app holds the copy");
    InUse::take(&root, &default).unwrap();
    app.open_folder(&mut host, &default).unwrap();
    assert!(
        InUse::take(&root, &default).is_err(),
        "and now the one it opened"
    );
    assert!(
        !app.notices.shows(app.windows.keys()[0]),
        "the workspace it left was saved"
    );

    let other = InUse::take(&root, &b).unwrap();
    set_symbol(&mut app, &mut host, "BTC");
    let error = app.open_folder(&mut host, &b).unwrap_err();
    assert!(error.contains("another AChart"), "{error}");
    assert_eq!(app.folder, default);
    assert_eq!(symbol(&app, &host), "BTC", "the app stays");
    assert!(
        !run(&mut app, &mut host, PREVIOUS_WORKSPACE),
        "the only other one is open in another run"
    );
    assert_eq!(app.folder, default);
    drop(other);

    let c = root.join("workspaces/c");
    app.new_workspace(&mut host, "c").unwrap();
    app.open_folder(&mut host, &default).unwrap();
    assert_eq!(recent(&app), [default.clone(), c.clone(), b.clone()]);
    let other = InUse::take(&root, &c).unwrap();
    assert!(run(&mut app, &mut host, PREVIOUS_WORKSPACE));
    assert_eq!(app.folder, b, "past the newer one another run has open");
    drop(other);
}

/// A workspace whose one chart's series has the last id a series can have, so the graph can't
/// give a chart without one its candles. `extra` is a window with such a chart.
fn ids_used_up(extra: bool) -> String {
    let (windows, chart, layout) = if extra {
        (
            "[0, 1]",
            r#", {"chart": 1, "window": 1, "symbol": "", "timeframe": ""}"#,
            r#", {"window": 1, "layout": {"chart": 1, "viewport": null, "panes": [{"id": 0,
              "height": 1.0, "axes": [{"id": 1, "side": "right", "y": "auto"}]}],
              "link": null}}"#,
        )
    } else {
        ("[0]", "", "")
    };
    format!(
        r#"{{"version": 7, "seed": 7,
  "nodes": [{{"id": 0, "kind": "src.sample", "settings_version": 1, "settings": {{
    "history": 500, "interval": "1h", "live": true, "start": 100.0, "volatility": 0.01,
    "volume": 1000.0}}}}],
  "connections": [], "drawings": [], "windows": {windows},
  "charts": [{{"chart": 0, "window": 0, "symbol": "", "timeframe": ""}}{chart}],
  "series": [{{"id": 9007199254740991, "kind": "chart.candles", "settings": {{
    "body_fraction": 0.7}}, "inputs": [{{"node": 0, "port": 0}}],
    "placements": [{{"chart": 0, "pane": 0, "axis": 1}}], "owner": {{"chart": 0}}}}],
  "layers": [], "history": {{"undo": [], "redo": []}},
  "layouts": [{{"window": 0, "layout": {{"chart": 0, "viewport": null, "panes": [{{"id": 0,
    "height": 1.0, "axes": [{{"id": 1, "side": "right", "y": "auto"}}]}}], "link": null}}}}
    {layout}],
  "shells": {{}}}}"#
    )
}

#[test]
fn a_workspace_whose_windows_dont_open_sends_the_app_back() {
    let root = empty_folder("ws-reopen");
    let (mut app, mut host) = app_in(&root);
    let default = root.join("workspaces").join(DEFAULT);
    set_symbol(&mut app, &mut host, "BTC");
    let broken = workspace_holding(&root, "broken", ids_used_up(true).as_bytes());

    let error = app.open_folder(&mut host, &broken).unwrap_err();
    assert!(error.contains("couldn't open"), "{error}");
    assert_eq!(app.folder, default, "back where it was");
    assert_eq!(symbol(&app, &host), "BTC", "from the save it made");
    assert_eq!(app.windows.keys().len(), 1);
    assert_eq!(
        app.saver.as_ref().map(|saver| saver.folder.clone()),
        Some(default.clone())
    );
    assert!(InUse::take(&root, &broken).is_ok(), "the other's lock went");
    assert!(InUse::take(&root, &default).is_err(), "this one's stays");
}

#[test]
fn when_neither_workspace_opens_the_app_closes_and_saves_nothing() {
    let root = empty_folder("ws-reopen-fails");
    let (mut app, mut host) = app_in(&root);
    let full = workspace_holding(&root, "full", ids_used_up(false).as_bytes());
    let broken = workspace_holding(&root, "broken", ids_used_up(true).as_bytes());
    app.open_folder(&mut host, &full).unwrap();
    // A second window whose chart has no series, which this workspace can't give candles
    // either once it opens again.
    let new = NewChart {
        view: ChartView::new(),
        chart: workspace::new_chart(),
        symbol: String::new(),
        timeframe: String::new(),
    };
    app.windows.open(&mut host, new).unwrap();

    let error = app.open_folder(&mut host, &broken).unwrap_err();
    assert!(error.contains("couldn't open"), "{error}");
    assert!(app.windows.keys().is_empty(), "the app closes");
    assert!(
        app.saver.is_none(),
        "and saves nothing over the folder it left"
    );
}

#[test]
fn a_new_workspace_that_doesnt_open_goes_and_the_app_goes_back() {
    let root = empty_folder("ws-new-fails-back");
    let (mut app, mut host) = app_in(&root);
    let default = root.join("workspaces").join(DEFAULT);
    set_symbol(&mut app, &mut host, "BTC");
    let new = root.join("workspaces/new");
    FAIL_OPEN.with_borrow_mut(|fail| *fail = Some(new.clone()));

    let error = app.new_workspace(&mut host, "new").unwrap_err();
    FAIL_OPEN.with_borrow_mut(|fail| *fail = None);
    assert!(error.contains("couldn't open"), "{error}");
    assert_eq!(app.folder, default, "back where it was");
    assert_eq!(symbol(&app, &host), "BTC", "from the save it made");
    assert!(!new.exists(), "the new folder went");
    assert!(InUse::take(&root, &new).is_ok(), "and its lock with it");
    assert_eq!(recent(&app), [default]);
}

#[test]
fn a_new_workspace_that_doesnt_open_stays_when_the_app_closes() {
    let root = empty_folder("ws-new-fails-closes");
    let default = root.join("workspaces").join(DEFAULT);
    let newer = br#"{"version": 4000000000}"#;
    workspace_holding(&root, DEFAULT, newer);
    let (mut app, mut host) = app_in(&root);
    assert!(app.saver.is_none(), "the start left default alone");
    // This run saved nothing to open again.
    let new = root.join("workspaces/new");
    FAIL_OPEN.with_borrow_mut(|fail| *fail = Some(new));

    let error = app.new_workspace(&mut host, "new").unwrap_err();
    FAIL_OPEN.with_borrow_mut(|fail| *fail = None);
    assert!(error.contains("couldn't open"), "{error}");
    assert!(app.windows.keys().is_empty(), "the app closes");
    assert!(app.saver.is_none());
    assert!(
        root.join("workspaces/new").join(WORKSPACE_FILE).is_file(),
        "the host's stores are in the new folder, so its workspace stays"
    );
    assert_eq!(fs::read(default.join(WORKSPACE_FILE)).unwrap(), newer);
}

#[test]
fn the_next_start_is_in_the_workspace_the_app_left() {
    let root = empty_folder("ws-restart");
    let workspaces = root.join("workspaces");
    {
        let (mut app, mut host) = app_in(&root);
        app.new_workspace(&mut host, "other").unwrap();
    }
    let list = crate::open_recent(root.join(crate::recent::RECENT_FILE));
    let claimed = crate::claim_workspace(&root, None, &list, &mut Vec::new()).unwrap();
    assert_eq!(claimed.folder, workspaces.join("other"));
    drop(claimed.in_use);
    let (app, _host) = started_app(&claimed.folder, &root);
    assert_eq!(app.folder, workspaces.join("other"));
    assert_eq!(
        recent(&app),
        [workspaces.join("other"), workspaces.join(DEFAULT)]
    );
}
