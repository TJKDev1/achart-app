use std::ffi::OsString;
use std::path::PathBuf;

use super::{ICON, ICON_SIZE, app, install_arg, window_icon};

#[test]
fn the_icon_is_square_rgba_of_its_size() {
    let pixels = usize::try_from(ICON_SIZE * ICON_SIZE).unwrap();
    assert_eq!(ICON.len(), pixels * 4, "four bytes a pixel");
    assert!(window_icon().is_ok(), "the system makes an icon of it");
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
