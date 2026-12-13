use std::ffi::OsString;
use std::path::PathBuf;

use achart_core::Timestamp;
use achart_desktop::{Preferences, SavedWindow, WindowKey};
use achart_view::{ChartLayout, Viewport};

use super::{ICONS, app, install_arg, open_windows, window_icon};
use crate::test_support::{empty_folder, host_with_sample};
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
