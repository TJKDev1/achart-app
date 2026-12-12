use std::fs;
use std::path::{Path, PathBuf};

use super::{folder_beside, modules};

/// An empty folder for one test, under the system's temporary folder.
fn empty_folder(test: &str) -> PathBuf {
    let folder = std::env::temp_dir().join(format!("achart-bundled-{test}"));
    // Left over from an earlier run, if that run failed.
    let _missing = fs::remove_dir_all(&folder);
    fs::create_dir_all(&folder).unwrap();
    folder
}

#[test]
fn the_plugins_sit_beside_the_executable() {
    assert_eq!(
        folder_beside(Path::new("/opt/achart/achart")),
        Path::new("/opt/achart/plugins"),
        "a `plugins` folder in the executable's folder"
    );
}

#[test]
fn modules_lists_the_wasm_files_in_order() {
    let folder = empty_folder("order");
    for name in [
        "src.sample.wasm",
        "ind.ma.wasm",
        "notes.txt",
        "chart.line.wasm",
    ] {
        fs::write(folder.join(name), b"").unwrap();
    }
    fs::create_dir(folder.join("folder.wasm")).unwrap();
    let names: Vec<String> = modules(&folder)
        .unwrap()
        .iter()
        .map(|path| path.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    assert_eq!(
        names,
        ["chart.line.wasm", "ind.ma.wasm", "src.sample.wasm"],
        "the .wasm files by name, without other files or folders"
    );
    fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn modules_fails_without_the_folder() {
    let folder = empty_folder("missing").join("plugins");
    assert!(modules(&folder).is_err(), "a missing folder is an error");
}
