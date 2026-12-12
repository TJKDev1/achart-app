//! What the app's tests share: folders of their own, and a host with the sample source.

use std::fs;
use std::path::{Path, PathBuf};
use std::process;
use std::sync::atomic::{AtomicU32, Ordering};

use achart_desktop::{FileStorage, Host, PLUGINS_FOLDER};

/// A new empty folder for a test, under the system's temporary folder. The name holds the
/// process id and a counter, so tests running side by side, in this process or another, never
/// share one.
pub(crate) fn empty_folder(test: &str) -> PathBuf {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let number = NEXT.fetch_add(1, Ordering::Relaxed);
    let folder = std::env::temp_dir()
        .join("achart-tests")
        .join(format!("{}-{number}-{test}", process::id()));
    // Left over from an earlier run whose process had the same id.
    let _missing = fs::remove_dir_all(&folder);
    fs::create_dir_all(&folder).unwrap();
    folder
}

/// The sample source's wasm build.
pub(crate) fn sample_wasm() -> Vec<u8> {
    achart_host_wasmtime::build_plugin!("achart-plugin-src-sample").unwrap()
}

/// A host whose plugins keep their stores in `workspace`, with the sample source loaded.
pub(crate) fn host_with_sample(workspace: &Path) -> Host {
    let mut host = empty_host(workspace);
    host.load_plugin(&sample_wasm(), &[]).unwrap();
    host
}

/// A host with no plugins, whose plugins would keep their stores in `workspace`.
pub(crate) fn empty_host(workspace: &Path) -> Host {
    let storage = FileStorage::new(workspace.join(PLUGINS_FOLDER), 1 << 20);
    Host::new(7, storage).unwrap()
}
