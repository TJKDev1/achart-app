use std::ffi::OsString;
use std::path::PathBuf;

use achart_chart::ChartView;
use achart_core::{Settings, Timestamp};
use achart_desktop::{Preferences, SavedWindow, WindowKey};
use achart_host::catalog::{Entry, EntryKind};
use achart_view::{ChartLayout, Viewport};

use super::{ICONS, app, install_arg, open_windows, set_aside_message, window_icon};
use crate::charts::{self, Picked};
use crate::test_support::{CATALOG_ID, empty_folder, host_with_catalog, host_with_sample};
use crate::workspace;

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
fn the_only_argument_is_a_plugin_to_install() {
    let args = |list: &[&str]| install_arg(list.iter().map(OsString::from));
    assert_eq!(args(&[]), Ok(None), "no arguments");
    assert_eq!(
        args(&["--install", "feed.wasm"]),
        Ok(Some(PathBuf::from("feed.wasm"))),
        "a file to install"
    );
    assert!(args(&["--install"]).is_err(), "no file");
    assert!(args(&["feed.wasm"]).is_err(), "no flag");
    assert!(
        args(&["--install", "a.wasm", "b.wasm"]).is_err(),
        "two files"
    );
}

#[test]
fn every_app_command_has_its_keybinding() {
    let commands = app::commands();
    assert_eq!(
        commands.keybindings.len(),
        commands.commands.len(),
        "each chord parses"
    );
}

#[test]
fn every_saved_window_opens_again() {
    let folder = empty_folder("open-windows");
    let mut host = host_with_sample(&folder);
    let preferences = Preferences::empty(folder.join("preferences.toml"));
    let mut started = workspace::open(&mut host, &preferences, &folder).unwrap();
    assert_eq!(
        open_windows(&host, &started).unwrap().keys(),
        [WindowKey(0)],
        "a new workspace gets one window"
    );
    let mut zoomed = workspace::new_chart();
    zoomed.viewport = Some(Viewport::new(Timestamp(10), Timestamp(20)).unwrap());
    started.windows = [(2, workspace::new_chart()), (5, zoomed)]
        .into_iter()
        .map(|(key, chart)| SavedWindow::new(key, Some(ChartLayout::single(chart)), Vec::new()))
        .collect();
    let windows = open_windows(&host, &started).unwrap();
    assert_eq!(
        windows.keys(),
        [WindowKey(2), WindowKey(5)],
        "each with its key"
    );
    assert_eq!(windows.saved(), started.windows, "and its charts' ranges");
}

#[test]
fn a_reopened_workspace_shows_the_source_an_entry_opened() {
    let folder = empty_folder("reopen-entry");
    let preferences = Preferences::empty(folder.join("preferences.toml"));
    let mut host = host_with_catalog(&folder);
    let started = workspace::open(&mut host, &preferences, &folder).unwrap();
    let mut windows = open_windows(&host, &started).unwrap();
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
    charts::open(
        &mut host,
        &mut windows,
        &preferences,
        &picked,
        started.source,
    )
    .unwrap();
    host.save_workspace(&folder, &windows.saved()).unwrap();

    let mut reopened = host_with_catalog(&folder);
    let started = workspace::open(&mut reopened, &preferences, &folder).unwrap();
    let windows = open_windows(&reopened, &started).unwrap();
    let shown = charts::shown_source(reopened.graph(), &windows.saved(), key, chart).unwrap();
    assert_eq!(
        reopened.graph().description(shown).unwrap().kind,
        CATALOG_ID
    );
    let view = windows.window(key).unwrap().view(chart);
    let plotted = ChartView::new(vec![charts::close_of(shown)]);
    assert_eq!(
        format!("{view:?}"),
        format!("{:?}", Some(&plotted)),
        "the chart plots it"
    );
}

#[test]
fn a_damaged_workspace_says_where_its_file_went() {
    let folder = empty_folder("set-aside-message");
    let preferences = Preferences::empty(folder.join("preferences.toml"));
    let mut host = host_with_sample(&folder);
    let started = workspace::open(&mut host, &preferences, &folder).unwrap();
    assert_eq!(set_aside_message(&started), None, "a new workspace");
    std::fs::write(
        folder.join(achart_desktop::WORKSPACE_FILE),
        "not a workspace",
    )
    .unwrap();
    let mut host = host_with_sample(&folder);
    let started = workspace::open(&mut host, &preferences, &folder).unwrap();
    let message = set_aside_message(&started).unwrap();
    let to = folder.join("workspace.json.damaged");
    assert!(
        message.ends_with(&format!(
            "moved its file to {} and started a new one",
            to.display()
        )),
        "{message}"
    );
}
