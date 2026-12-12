//! What the app's tests share: folders of their own, a host with the sample source, and a
//! plugin to install.

use std::fs;
use std::path::{Path, PathBuf};
use std::process;
use std::sync::atomic::{AtomicU32, Ordering};

use achart_desktop::{FileStorage, Host, PLUGINS_FOLDER};
use achart_host::manifest::{self, Role, StaticManifest, StaticPermission};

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

/// A plugin the user might install: the sample source's module under the id `test.feed`,
/// asking for a host, a secret and storage.
pub(crate) fn feed_wasm() -> Vec<u8> {
    const FEED: StaticManifest = StaticManifest {
        id: FEED_ID,
        version: "1.0.0",
        roles: &[Role::Compute],
        permissions: &[
            StaticPermission::Net(&["api.example.com"]),
            StaticPermission::Secrets(&["feed-key"]),
            StaticPermission::Storage,
        ],
    };
    const LEN: usize = FEED.encoded_len();
    with_manifest(&sample_wasm(), &FEED.encode::<LEN>().unwrap())
}

/// The id of [`feed_wasm`]'s plugin.
pub(crate) const FEED_ID: &str = "test.feed";

/// `wasm` with `manifest` in place of its manifest section. The code stays, so the module
/// still loads, under the id and with the permissions the new manifest gives.
fn with_manifest(wasm: &[u8], manifest: &[u8]) -> Vec<u8> {
    let mut module = wasm[..8].to_vec();
    let mut rest = &wasm[8..];
    while let Some((&id, after_id)) = rest.split_first() {
        let (length, used) = read_leb(after_id);
        let body = &after_id[used..used + length];
        if id != 0 || custom_name(body) != manifest::SECTION.as_bytes() {
            module.extend_from_slice(&rest[..1 + used + length]);
        }
        rest = &after_id[used + length..];
    }
    let mut body = leb(manifest::SECTION.len());
    body.extend_from_slice(manifest::SECTION.as_bytes());
    body.extend_from_slice(manifest);
    module.push(0);
    module.extend(leb(body.len()));
    module.extend(body);
    module
}

/// The name of the custom section whose contents are `body`.
fn custom_name(body: &[u8]) -> &[u8] {
    let (length, used) = read_leb(body);
    &body[used..used + length]
}

/// The unsigned LEB128 number at the start of `bytes`, and how many bytes it took.
fn read_leb(bytes: &[u8]) -> (usize, usize) {
    let mut value = 0;
    for (index, &byte) in bytes.iter().enumerate() {
        value |= usize::from(byte & 0x7f) << (7 * index);
        if byte & 0x80 == 0 {
            return (value, index + 1);
        }
    }
    panic!("the module ends inside a number");
}

/// `value` in unsigned LEB128.
fn leb(mut value: usize) -> Vec<u8> {
    let mut bytes = Vec::new();
    loop {
        let byte = u8::try_from(value & 0x7f).unwrap();
        value >>= 7;
        if value == 0 {
            bytes.push(byte);
            return bytes;
        }
        bytes.push(byte | 0x80);
    }
}
