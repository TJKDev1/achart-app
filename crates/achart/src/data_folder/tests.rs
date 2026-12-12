use std::ffi::OsString;
use std::path::PathBuf;

use super::{System, data_folder};

/// The data folder on `system` when the environment holds `vars`.
fn folder(system: System, vars: &[(&str, &str)]) -> Option<PathBuf> {
    data_folder(system, |name| {
        vars.iter()
            .find(|&&(var, _)| var == name)
            .map(|&(_, value)| OsString::from(value))
    })
}

/// An absolute path on the system the tests run on, so `is_absolute` sees what the app would.
fn absolute(path: &str) -> String {
    if cfg!(windows) {
        format!("C:{path}")
    } else {
        path.into()
    }
}

#[test]
fn windows_keeps_it_in_app_data() {
    let app_data = r"C:\Users\ada\AppData\Roaming";
    let cases = [
        (
            "APPDATA set",
            vec![("APPDATA", app_data)],
            Some(PathBuf::from(app_data).join("AChart")),
        ),
        ("APPDATA empty", vec![("APPDATA", "")], None),
        ("APPDATA missing", vec![("HOME", "/home/ada")], None),
    ];
    for (case, vars, expected) in cases {
        assert_eq!(folder(System::Windows, &vars), expected, "{case}");
    }
}

#[test]
fn macos_keeps_it_in_application_support() {
    let cases = [
        (
            "HOME set",
            vec![("HOME", "/Users/ada"), ("XDG_DATA_HOME", "/elsewhere")],
            Some(PathBuf::from(
                "/Users/ada/Library/Application Support/AChart",
            )),
        ),
        ("HOME empty", vec![("HOME", "")], None),
        ("HOME missing", vec![], None),
    ];
    for (case, vars, expected) in cases {
        assert_eq!(folder(System::MacOs, &vars), expected, "{case}");
    }
}

#[test]
fn xdg_systems_prefer_xdg_data_home_when_it_is_absolute() {
    let data = absolute("/data");
    let cases = [
        (
            "XDG_DATA_HOME absolute",
            vec![("XDG_DATA_HOME", data.as_str()), ("HOME", "/home/ada")],
            Some(PathBuf::from(&data).join("achart")),
        ),
        (
            "XDG_DATA_HOME relative",
            vec![("XDG_DATA_HOME", "data"), ("HOME", "/home/ada")],
            Some(PathBuf::from("/home/ada/.local/share/achart")),
        ),
        (
            "XDG_DATA_HOME empty",
            vec![("XDG_DATA_HOME", ""), ("HOME", "/home/ada")],
            Some(PathBuf::from("/home/ada/.local/share/achart")),
        ),
        (
            "XDG_DATA_HOME missing",
            vec![("HOME", "/home/ada")],
            Some(PathBuf::from("/home/ada/.local/share/achart")),
        ),
        ("nothing set", vec![], None),
    ];
    for (case, vars, expected) in cases {
        assert_eq!(folder(System::Xdg, &vars), expected, "{case}");
    }
}

#[test]
fn the_current_system_matches_the_build() {
    let expected = if cfg!(windows) {
        System::Windows
    } else if cfg!(target_os = "macos") {
        System::MacOs
    } else {
        System::Xdg
    };
    assert_eq!(System::current(), expected, "the build's system");
}
