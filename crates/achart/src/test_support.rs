//! What the app's tests share: folders of their own, a host with the sample source and the
//! candles, a plugin to install, and a source that keeps a store.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process;
use std::sync::Once;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, SystemTime};

use achart_chart::ChartView;
use achart_core::{
    Change, ColumnSpec, ColumnType, Context, Input, Node, NodeError, NodeId, Schema, Settings,
    Timestamp, Walked,
};
use achart_desktop::{
    FileStorage, Host, PLUGINS_FOLDER, PluginLoaded, Preferences, WindowKey, Windows, YourDefaults,
};
use achart_draw::text::{Boundary, Measure, Metrics, Run};
use achart_draw::theme::ColorToken;
use achart_draw::{Command, Paint, Rect};
use achart_host::SettingsCodec;
use achart_host::manifest::{self, Orders, Permission, Role, StaticManifest, StaticPermission};
use achart_host::read_settings_schema;
use achart_host::settings_schema::{self, StaticField, StaticGroup, StaticSettingsSchema};
use achart_host_wasmtime::WasmtimeRuntime;

use crate::app::AChart;
use crate::charts::Bars;
use crate::trust::{ManagerClock, Trust};
use crate::workspace::stores_before_open;

/// How old a test's folder must be before a later run deletes it. A test run, mutation runs
/// included, finishes well within it, so no running test loses its folder.
const LEFT_OVER_AFTER: Duration = Duration::from_hours(1);

/// How long [`finish_loads`] waits for a worker. The test plugins compile in well under a
/// second on an idle machine, but a CI runner busy with other tests can take many seconds
/// to compile one cold; the wait only ends a run that hangs.
const COMPILE_WAIT: Duration = Duration::from_mins(2);

/// Finishes `host`'s loads as the event loop does once their workers wake it, waiting until at
/// least `loads` have ended, and returns them in the order they ended.
///
/// # Panics
///
/// If they don't end within [`COMPILE_WAIT`].
#[expect(
    clippy::disallowed_methods,
    reason = "waiting on a worker thread is wall-clock time"
)]
pub(crate) fn finish_loads(host: &mut Host, loads: usize) -> Vec<PluginLoaded> {
    let started = std::time::Instant::now();
    let mut finished = Vec::new();
    while finished.len() < loads {
        assert!(started.elapsed() < COMPILE_WAIT, "the loads finished");
        std::thread::sleep(Duration::from_millis(5));
        finished.extend(host.finish_loads());
    }
    finished
}

/// A new empty folder for a test, under the system's temporary folder. The name holds the
/// process id and a counter, so tests running side by side, in this process or another, never
/// share one.
///
/// Tests don't delete their folders, so the first call in each process deletes the ones
/// [`LEFT_OVER_AFTER`] old: without that, every run and every mutant leaves its folders behind,
/// and a mutation run fills the disk.
#[expect(
    clippy::disallowed_methods,
    reason = "a folder's age is wall-clock time; nothing a test checks depends on it"
)]
pub(crate) fn empty_folder(test: &str) -> PathBuf {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    static SWEPT: Once = Once::new();
    let root = std::env::temp_dir().join("achart-tests");
    SWEPT.call_once(|| delete_left_over(&root, SystemTime::now()));
    let number = NEXT.fetch_add(1, Ordering::Relaxed);
    let folder = root.join(format!("{}-{number}-{test}", process::id()));
    // Left over from an earlier run whose process had the same id.
    let _missing = fs::remove_dir_all(&folder);
    fs::create_dir_all(&folder).unwrap();
    folder
}

/// Deletes each test folder under `root` last changed [`LEFT_OVER_AFTER`] or more before `now`.
/// A folder another process is deleting at the same time may already be gone, which is fine.
fn delete_left_over(root: &Path, now: SystemTime) {
    let Ok(entries) = fs::read_dir(root) else {
        return;
    };
    for entry in entries.flatten() {
        let changed = entry.metadata().and_then(|metadata| metadata.modified());
        let old = changed.is_ok_and(|changed| {
            now.duration_since(changed)
                .is_ok_and(|age| age >= LEFT_OVER_AFTER)
        });
        if old {
            let _gone = fs::remove_dir_all(entry.path());
        }
    }
}

/// The sample source's wasm build.
pub(crate) fn sample_wasm() -> Vec<u8> {
    achart_host_wasmtime::build_plugin!("achart-plugin-src-sample").unwrap()
}

/// The Kraken source's wasm build.
pub(crate) fn kraken_wasm() -> Vec<u8> {
    achart_host_wasmtime::build_plugin!("achart-plugin-src-kraken").unwrap()
}

/// The candles' wasm build.
pub(crate) fn candles_wasm() -> Vec<u8> {
    achart_host_wasmtime::build_plugin!("achart-plugin-chart-candles").unwrap()
}

/// The line's wasm build.
pub(crate) fn line_wasm() -> Vec<u8> {
    achart_host_wasmtime::build_plugin!("achart-plugin-chart-line").unwrap()
}

/// The volume bars' wasm build.
pub(crate) fn volume_wasm() -> Vec<u8> {
    achart_host_wasmtime::build_plugin!("achart-plugin-chart-volume").unwrap()
}

/// The moving average's wasm build.
pub(crate) fn moving_average_wasm() -> Vec<u8> {
    achart_host_wasmtime::build_plugin!("achart-plugin-ind-ma").unwrap()
}

/// The oscillator's wasm build.
pub(crate) fn oscillator_wasm() -> Vec<u8> {
    achart_host_wasmtime::build_plugin!("achart-plugin-chart-oscillator").unwrap()
}

/// The relative strength index's wasm build.
pub(crate) fn rsi_wasm() -> Vec<u8> {
    achart_host_wasmtime::build_plugin!("achart-plugin-ind-rsi").unwrap()
}

/// The trend line's wasm build.
pub(crate) fn trendline_wasm() -> Vec<u8> {
    achart_host_wasmtime::build_plugin!("achart-plugin-tool-trendline").unwrap()
}

/// The watchlist panel's wasm build.
pub(crate) fn watchlist_wasm() -> Vec<u8> {
    achart_host_wasmtime::build_plugin!("achart-plugin-panel-watchlist").unwrap()
}

/// Loads the watchlist panel into `host` with the grants the app gives it.
pub(crate) fn load_watchlist(host: &mut Host) {
    let table = crate::bundled::table();
    let row = table.iter().find(|row| row.id == crate::bundled::WATCHLIST);
    host.load_plugin(&watchlist_wasm(), &row.unwrap().grants)
        .unwrap();
}

/// The id of [`panel_wasm`]'s plugin.
pub(crate) const PANEL_ID: &str = "test.panel";

/// The wasm build of a panel with nothing in it.
pub(crate) fn panel_wasm() -> Vec<u8> {
    achart_host_wasmtime::build_plugin!("achart-test-plugin-panel").unwrap()
}

/// The id by which the shell knows the order ticket.
pub(crate) const TICKET_ID: &str = "panel.ticket";
/// The id by which the shell knows the positions.
pub(crate) const POSITIONS_ID: &str = "panel.positions";

/// [`panel_wasm`]'s panel as the order ticket.
pub(crate) fn ticket_wasm() -> Vec<u8> {
    const TICKET: StaticManifest = panel_named(TICKET_ID, "Order");
    const LEN: usize = TICKET.encoded_len();
    with_sections(
        &panel_wasm(),
        &[(manifest::SECTION, TICKET.encode::<LEN>().unwrap().to_vec())],
    )
}

/// [`ticket_wasm`]'s panel with one setting, the number `count`, which is 5 by default.
pub(crate) fn ticket_with_a_setting_wasm() -> Vec<u8> {
    const FIELDS: [StaticField; 1] = [StaticField::int("count", "Count", 5, 1..=99, 1)];
    const SCHEMA: StaticSettingsSchema =
        StaticSettingsSchema::new(&[StaticGroup::inputs("Inputs", &FIELDS)]);
    const LEN: usize = settings_schema::static_len(&SCHEMA);
    let schema = settings_schema::encode_static::<LEN>(&SCHEMA).unwrap();
    with_sections(
        &ticket_wasm(),
        &[(settings_schema::SECTION, schema.to_vec())],
    )
}

/// [`panel_wasm`]'s panel as the positions.
pub(crate) fn positions_wasm() -> Vec<u8> {
    const POSITIONS: StaticManifest = panel_named(POSITIONS_ID, "Positions");
    const LEN: usize = POSITIONS.encoded_len();
    with_sections(
        &panel_wasm(),
        &[(
            manifest::SECTION,
            POSITIONS.encode::<LEN>().unwrap().to_vec(),
        )],
    )
}

/// The manifest of a panel without permissions.
const fn panel_named(id: &'static str, name: &'static str) -> StaticManifest {
    StaticManifest {
        id,
        name: Some(name),
        icon: None,
        version: "1.0.0",
        roles: &[Role::Panel],
        permissions: &[],
        ..StaticManifest::BLANK
    }
}

/// Loads the order ticket and the positions panel themselves. The ticket gets the permission to order,
/// which it asks for once it can send.
pub(crate) fn load_trading_panels(host: &mut Host) {
    load_ticket(host, false);
    let positions = achart_host_wasmtime::build_plugin!("achart-plugin-panel-positions").unwrap();
    host.load_plugin(&positions, &[]).unwrap();
}

/// Loads the order ticket itself, or a `newer` version of it.
pub(crate) fn load_ticket(host: &mut Host, newer: bool) {
    const TICKET: StaticManifest = StaticManifest {
        permissions: &[
            StaticPermission::Clipboard,
            StaticPermission::Orders(Orders::Paper),
        ],
        ..panel_named(TICKET_ID, "Order")
    };
    const NEWER: StaticManifest = StaticManifest {
        version: "1.0.1",
        ..TICKET
    };
    const LEN: usize = TICKET.encoded_len();
    let ticket = achart_host_wasmtime::build_plugin!("achart-plugin-panel-ticket").unwrap();
    let manifest = if newer { NEWER } else { TICKET };
    let manifest = manifest.encode::<LEN>().unwrap().to_vec();
    let ticket = with_sections(&ticket, &[(manifest::SECTION, manifest)]);
    let grants = [Permission::Clipboard, Permission::Orders(Orders::Paper)];
    host.load_plugin(&ticket, &grants).unwrap();
}

/// The wasm build of `test-plugins/faulty`, which fails when a test needs it to, in the place of the
/// ticket, the paper broker or [`FEED_ID`]. It may order on paper.
pub(crate) fn faulty_wasm(id: &str) -> Vec<u8> {
    const fn faulty(id: &'static str) -> StaticManifest {
        StaticManifest {
            permissions: &[StaticPermission::Orders(Orders::Paper)],
            ..panel_named(id, "Faulty")
        }
    }
    const TICKET: StaticManifest = faulty(TICKET_ID);
    const BROKER: StaticManifest = faulty(crate::bundled::PAPER_BROKER);
    const FEED: StaticManifest = faulty(FEED_ID);
    let manifest = match id {
        TICKET_ID => TICKET
            .encode::<{ TICKET.encoded_len() }>()
            .unwrap()
            .to_vec(),
        crate::bundled::PAPER_BROKER => BROKER
            .encode::<{ BROKER.encoded_len() }>()
            .unwrap()
            .to_vec(),
        _ => FEED.encode::<{ FEED.encoded_len() }>().unwrap().to_vec(),
    };
    let wasm = achart_host_wasmtime::build_plugin!("achart-test-plugin-faulty").unwrap();
    with_sections(&wasm, &[(manifest::SECTION, manifest)])
}

/// The wasm build of `test-plugins/asker`, which has a word for each order that it can request, in the
/// place of the ticket or of the positions. It may order on paper.
pub(crate) fn asker_wasm(id: &str) -> Vec<u8> {
    const fn asker(id: &'static str) -> StaticManifest {
        StaticManifest {
            permissions: &[StaticPermission::Orders(Orders::Paper)],
            ..panel_named(id, "Asker")
        }
    }
    const TICKET: StaticManifest = asker(TICKET_ID);
    const POSITIONS: StaticManifest = asker(POSITIONS_ID);
    let manifest = if id == TICKET_ID {
        TICKET
            .encode::<{ TICKET.encoded_len() }>()
            .unwrap()
            .to_vec()
    } else {
        POSITIONS
            .encode::<{ POSITIONS.encoded_len() }>()
            .unwrap()
            .to_vec()
    };
    let wasm = achart_host_wasmtime::build_plugin!("achart-test-plugin-asker").unwrap();
    with_sections(&wasm, &[(manifest::SECTION, manifest)])
}

/// Loads the paper broker, which the app doesn't bundle yet, with what it will be granted: orders on
/// paper, never any others, and a store.
pub(crate) fn load_paper(host: &mut Host) {
    let wasm = achart_host_wasmtime::build_plugin!("achart-plugin-broker-paper").unwrap();
    let grants = [Permission::Orders(Orders::Paper), Permission::Storage];
    host.load_plugin(&wasm, &grants).unwrap();
}

/// The default shell's wasm build.
pub(crate) fn shell_wasm() -> Vec<u8> {
    achart_host_wasmtime::build_plugin!("achart-plugin-shell-default").unwrap()
}

/// A `plugins` folder in `folder` with the module of every bundled plugin, as the build puts one
/// beside the binary.
pub(crate) fn bundled_folder(folder: &Path) -> PathBuf {
    let modules = folder.join("bundled");
    fs::create_dir_all(&modules).unwrap();
    for (id, wasm) in [
        ("src.sample", sample_wasm()),
        ("src.kraken", kraken_wasm()),
        ("chart.candles", candles_wasm()),
        ("chart.line", line_wasm()),
        ("chart.volume", volume_wasm()),
        ("chart.oscillator", oscillator_wasm()),
        ("ind.ma", moving_average_wasm()),
        ("ind.rsi", rsi_wasm()),
        ("tool.trendline", trendline_wasm()),
        ("panel.watchlist", watchlist_wasm()),
        ("shell.default", shell_wasm()),
    ] {
        fs::write(modules.join(format!("{id}.wasm")), wasm).unwrap();
    }
    modules
}

/// The app on a new workspace in `folder`, whose chart draws the sample's candles, with every
/// bundled plugin loaded, its modules to restore them from, and the shell running. Returns its
/// window too.
pub(crate) fn full_app(folder: &Path) -> (AChart, Host, WindowKey) {
    app_without(folder, &[])
}

/// The [`full_app`] on the workspace in `folder`, started without the plugins `without`, which
/// the user removed.
pub(crate) fn app_without(folder: &Path, without: &[&str]) -> (AChart, Host, WindowKey) {
    let data = folder.join("data");
    let (mut app, mut host) = AChart::started_without_for_test(folder, &data, without);
    let installs = crate::installed::folder_in(folder);
    app.trust = Trust::new(installs, crate::bundled::table()).with_modules(bundled_folder(folder));
    app.trust.clock = slow_presses();
    app.start_shell(&mut host);
    let window = app.windows.keys()[0];
    (app, host, window)
}

/// A clock on which every press comes a second after the one before, so none is a double click.
pub(crate) fn slow_presses() -> ManagerClock {
    let seconds = std::cell::Cell::new(0u64);
    ManagerClock::at(move || {
        seconds.set(seconds.get() + 1);
        seconds.get() * 1_000_000_000
    })
}

/// A node with the outputs it's given and no inputs, which never changes them.
#[derive(Debug)]
pub(crate) struct Outputs(pub(crate) Vec<Schema>);

impl Node for Outputs {
    fn inputs(&self) -> Vec<Schema> {
        Vec::new()
    }

    fn outputs(&self) -> Vec<Schema> {
        self.0.clone()
    }

    fn update(
        &mut self,
        _: &mut Context<'_>,
        _: &[Input<'_>],
    ) -> Result<Vec<Vec<Change>>, NodeError> {
        Ok(vec![Vec::new(); self.0.len()])
    }
}

/// A schema keyed by `key` with `columns`, each a name and a type.
pub(crate) fn schema(key: Option<ColumnType>, columns: &[(&str, ColumnType)]) -> Schema {
    Schema {
        columns: columns
            .iter()
            .map(|&(name, column_type)| ColumnSpec::new(name, column_type))
            .collect(),
        key,
        tags: Vec::new(),
    }
}

/// Adds a node of the loaded plugin `id` with its default settings and no owner.
pub(crate) fn add_plugin_node(host: &mut Host, id: &str) -> NodeId {
    let (_, schema) = host
        .settings_schemas()
        .find(|&(other, _)| other == id)
        .unwrap();
    let settings = schema.defaults().encode().unwrap();
    let none = YourDefaults {
        version: schema.version,
        values: &Settings::new(),
        variants: &[],
    };
    host.add_node(id, settings, none).unwrap()
}

/// Adds a node of Kraken's source, as [`add_plugin_node`].
pub(crate) fn add_kraken(host: &mut Host) -> NodeId {
    add_plugin_node(host, crate::bundled::KRAKEN_SOURCE)
}

/// Candles with their plugin's default settings.
pub(crate) fn bars() -> Bars {
    let schema = read_settings_schema(&candles_wasm()).unwrap().unwrap();
    Bars::new(&schema, &Preferences::empty("unused")).unwrap()
}

/// The [`bars`] with volume on a new workspace's chart, as when the volume plugin is loaded.
pub(crate) fn bars_with_volume() -> Bars {
    let schema = read_settings_schema(&volume_wasm()).unwrap().unwrap();
    let mut bars = bars();
    bars.add_volume(&schema, &Preferences::empty("unused"))
        .unwrap();
    bars
}

/// A host whose plugins keep their stores in `workspace`, with the sample source and the
/// candles loaded.
pub(crate) fn host_with_sample(workspace: &Path) -> Host {
    let mut host = empty_host(workspace);
    host.load_plugin(&sample_wasm(), &[]).unwrap();
    host.load_series_plugin(&candles_wasm()).unwrap();
    host
}

/// Hands `host` empty preferences at `folder/preferences.toml`, as `main` hands it the user's.
pub(crate) fn hand_empty_preferences(host: &mut Host, folder: &Path) {
    host.set_preferences(Preferences::empty(folder.join("preferences.toml")));
}

/// Undoes the graph's last step and lays `windows` out again, as an undo command would.
pub(crate) fn undo(host: &mut Host, windows: &mut Windows) {
    let Walked::Step { app_edits, .. } = host.undo().unwrap() else {
        panic!("there was a step to undo");
    };
    let others = windows.walked(host, &app_edits, |_, _, _| ChartView::new());
    assert!(others.is_empty(), "the app makes no edits of its own");
}

/// Makes the graph's last undone step again and lays `windows` out again, as a redo command
/// would.
pub(crate) fn redo(host: &mut Host, windows: &mut Windows) {
    let Walked::Step { app_edits, .. } = host.redo().unwrap() else {
        panic!("there was a step to redo");
    };
    let others = windows.walked(host, &app_edits, |_, _, _| ChartView::new());
    assert!(others.is_empty(), "the app makes no edits of its own");
}

/// The id of [`catalog_wasm`]'s plugin.
pub(crate) const CATALOG_ID: &str = "test.catalog";

/// A source whose catalog lists the symbols `SYM000` to `SYM119`, from `test-plugins/catalog`.
pub(crate) fn catalog_wasm() -> Vec<u8> {
    achart_host_wasmtime::build_plugin!("achart-test-plugin-catalog").unwrap()
}

/// The id of [`second_catalog_wasm`]'s plugin.
pub(crate) const SECOND_CATALOG_ID: &str = "test.catalog-2";

/// The catalog test plugin under the id [`SECOND_CATALOG_ID`].
pub(crate) fn second_catalog_wasm() -> Vec<u8> {
    const SECOND: StaticManifest = StaticManifest {
        id: SECOND_CATALOG_ID,
        name: None,
        icon: None,
        version: "1.0.0",
        roles: &[Role::Compute],
        permissions: &[],
        ..StaticManifest::BLANK
    };
    const LEN: usize = SECOND.encoded_len();
    with_sections(
        &catalog_wasm(),
        &[(manifest::SECTION, SECOND.encode::<LEN>().unwrap().to_vec())],
    )
}

/// The catalog test plugin under the id `test.catalog-<n>`, for a digit `n` from 3 to 9: the
/// id of [`second_catalog_wasm`]'s plugin with its last character changed, which keeps the
/// manifest's length.
pub(crate) fn numbered_catalog_wasm(n: u8) -> Vec<u8> {
    assert!(
        (3..=9).contains(&n),
        "one digit, other than the second catalog's"
    );
    let mut wasm = second_catalog_wasm();
    let from = SECOND_CATALOG_ID.as_bytes();
    let at = wasm
        .windows(from.len())
        .position(|window| window == from)
        .unwrap();
    wasm[at + from.len() - 1] = b'0' + n;
    wasm
}

/// The id of [`net_catalog_wasm`]'s plugin.
pub(crate) const NET_CATALOG_ID: &str = "test.net-catalog";

/// The catalog test plugin under the id [`NET_CATALOG_ID`], asking to reach a host, so its
/// permission prompt has something to change.
pub(crate) fn net_catalog_wasm() -> Vec<u8> {
    const NET: StaticManifest = StaticManifest {
        id: NET_CATALOG_ID,
        name: None,
        icon: None,
        version: "1.0.0",
        roles: &[Role::Compute],
        permissions: &[StaticPermission::Net(&["api.example.com"])],
        ..StaticManifest::BLANK
    };
    const LEN: usize = NET.encoded_len();
    with_sections(
        &catalog_wasm(),
        &[(manifest::SECTION, NET.encode::<LEN>().unwrap().to_vec())],
    )
}

/// The id of [`broken_catalog_wasm`]'s plugin.
pub(crate) const BROKEN_CATALOG_ID: &str = "test.broken-catalog";

/// The sample source under the id [`BROKEN_CATALOG_ID`], saying it provides `source.catalog`,
/// which its code doesn't serve, so its catalog doesn't start.
pub(crate) fn broken_catalog_wasm() -> Vec<u8> {
    const BROKEN: StaticManifest = StaticManifest {
        id: BROKEN_CATALOG_ID,
        name: None,
        icon: None,
        version: "1.0.0",
        roles: &[Role::Compute],
        permissions: &[],
        ..StaticManifest::BLANK
    };
    const LEN: usize = BROKEN.encoded_len();
    with_sections(
        &sample_wasm(),
        &[
            (manifest::SECTION, BROKEN.encode::<LEN>().unwrap().to_vec()),
            (
                SERVICES_SECTION,
                services(&[("source.catalog", "0.1.0")], &[]),
            ),
        ],
    )
}

/// A host whose plugins keep their stores in `workspace`, with the sample source and the
/// catalog test plugin loaded.
pub(crate) fn host_with_catalog(workspace: &Path) -> Host {
    let mut host = host_with_sample(workspace);
    host.load_plugin(&catalog_wasm(), &[]).unwrap();
    host
}

/// A runtime that keeps the plugins it compiles in `test-wasm-cache` beside the build's profile
/// folder, such as `target/test-wasm-cache`. Compiling them is most of what a test costs, and the
/// tests, their reruns and `cargo mutants` all load the same few modules.
fn cached_runtime() -> WasmtimeRuntime {
    /// Signs the cached modules. Only tests read them, so the key needn't be secret.
    const KEY: [u8; 32] = *b"achart-app tests' module cache .";
    let exe = std::env::current_exe().unwrap();
    // The test binary is `<target>/<profile>/deps/achart-<hash>`.
    let target = exe.ancestors().nth(3).unwrap();
    WasmtimeRuntime::with_cache(target.join("test-wasm-cache"), &KEY).unwrap()
}

/// A host with no plugins, whose plugins would keep their stores in `workspace`, and their
/// catalogs' in `catalogs` inside it.
pub(crate) fn empty_host(workspace: &Path) -> Host {
    let storage = FileStorage::new(workspace.join(PLUGINS_FOLDER), 1 << 20);
    let catalogs = FileStorage::new(workspace.join("catalogs"), 1 << 20);
    Host::with_runtime(7, storage, catalogs, cached_runtime())
}

/// A plugin the user might install: the sample source's module under the id `test.feed`,
/// asking for a host, a secret and storage.
pub(crate) fn feed_wasm() -> Vec<u8> {
    const FEED: StaticManifest = StaticManifest {
        id: FEED_ID,
        name: None,
        icon: None,
        version: "1.0.0",
        roles: &[Role::Compute],
        permissions: &[
            StaticPermission::Net(&["api.example.com"]),
            StaticPermission::Secrets(&["feed-key"]),
            StaticPermission::Storage,
        ],
        ..StaticManifest::BLANK
    };
    const LEN: usize = FEED.encoded_len();
    with_sections(
        &sample_wasm(),
        &[(manifest::SECTION, FEED.encode::<LEN>().unwrap().to_vec())],
    )
}

/// The sample's module under the paper broker's id, which has none of its inputs.
pub(crate) fn broken_broker_wasm() -> Vec<u8> {
    const BROKER: StaticManifest = StaticManifest {
        id: crate::bundled::PAPER_BROKER,
        ..feed_with_role(&[Role::Compute])
    };
    const LEN: usize = BROKER.encoded_len();
    with_sections(
        &sample_wasm(),
        &[(manifest::SECTION, BROKER.encode::<LEN>().unwrap().to_vec())],
    )
}

/// The feed with a second type section at its end: its sections read, so the prompt opens and
/// the install saves it, but its module doesn't compile.
pub(crate) fn broken_feed_wasm() -> Vec<u8> {
    let mut wasm = feed_wasm();
    // Section 1 (types), 1 byte long, holding 0 types.
    wasm.extend_from_slice(&[1, 1, 0]);
    wasm
}

/// The feed with the command `mark`, bound to the primary modifier and K.
pub(crate) fn commanded_feed_wasm() -> Vec<u8> {
    // `[[["mark", "Mark"]], [[[primary, [character, "k"]], "mark"]], []]` in MessagePack.
    let mut commands = vec![0x93, 0x91, 0x92, 0xa4];
    commands.extend_from_slice(b"mark");
    commands.push(0xa4);
    commands.extend_from_slice(b"Mark");
    commands.extend_from_slice(&[0x91, 0x92, 0x92, 0x10, 0x92, 0x01, 0xa1, b'k', 0xa4]);
    commands.extend_from_slice(b"mark");
    commands.push(0x90);
    with_sections(&feed_wasm(), &[("achart.commands", commands)])
}

/// The feed as a drawing tool, which isn't a graph node, so the host won't begin loading it.
pub(crate) fn tool_feed_wasm() -> Vec<u8> {
    const TOOL: StaticManifest = feed_with_role(&[Role::Tool]);
    const LEN: usize = TOOL.encoded_len();
    with_sections(
        &sample_wasm(),
        &[(manifest::SECTION, TOOL.encode::<LEN>().unwrap().to_vec())],
    )
}

/// The id of [`long_id_tool_wasm`]: 64 bytes, as long as a plugin's id may be.
pub(crate) const LONG_TOOL_ID: &str =
    "test.a-drawing-tool-whose-id-is-as-long-as-the-engine-lets-it-be";

/// A drawing tool with the longest id a plugin may have.
pub(crate) fn long_id_tool_wasm() -> Vec<u8> {
    const TOOL: StaticManifest = StaticManifest {
        id: LONG_TOOL_ID,
        ..feed_with_role(&[Role::Tool])
    };
    const LEN: usize = TOOL.encoded_len();
    with_sections(
        &sample_wasm(),
        &[(manifest::SECTION, TOOL.encode::<LEN>().unwrap().to_vec())],
    )
}

/// The feed as both a drawing tool and a node.
pub(crate) fn tool_and_node_feed_wasm() -> Vec<u8> {
    const BOTH: StaticManifest = feed_with_role(&[Role::Tool, Role::Compute]);
    const LEN: usize = BOTH.encoded_len();
    with_sections(
        &sample_wasm(),
        &[(manifest::SECTION, BOTH.encode::<LEN>().unwrap().to_vec())],
    )
}

/// The feed as a series, which isn't a graph node either, and which an install can't load.
pub(crate) fn series_feed_wasm() -> Vec<u8> {
    const SERIES: StaticManifest = feed_with_role(&[Role::Series]);
    const LEN: usize = SERIES.encoded_len();
    with_sections(
        &sample_wasm(),
        &[(manifest::SECTION, SERIES.encode::<LEN>().unwrap().to_vec())],
    )
}

/// The feed's manifest with `roles` and no permissions.
const fn feed_with_role(roles: &'static [Role]) -> StaticManifest {
    StaticManifest {
        id: FEED_ID,
        name: None,
        icon: None,
        version: "1.0.0",
        roles,
        permissions: &[],
        ..StaticManifest::BLANK
    }
}

/// The feed's next version, which also asks to notify.
pub(crate) fn feed_v2_wasm() -> Vec<u8> {
    const FEED: StaticManifest = StaticManifest {
        id: FEED_ID,
        name: None,
        icon: None,
        version: "2.0.0",
        roles: &[Role::Compute],
        permissions: &[
            StaticPermission::Net(&["api.example.com"]),
            StaticPermission::Secrets(&["feed-key"]),
            StaticPermission::Storage,
            StaticPermission::Notify,
        ],
        ..StaticManifest::BLANK
    };
    const LEN: usize = FEED.encoded_len();
    with_sections(
        &sample_wasm(),
        &[(manifest::SECTION, FEED.encode::<LEN>().unwrap().to_vec())],
    )
}

/// The id of [`feed_wasm`]'s plugin.
pub(crate) const FEED_ID: &str = "test.feed";
/// The id of [`provider_wasm`]'s plugin.
pub(crate) const PROVIDER_ID: &str = "test.provider";

/// A plugin that provides the service `prices` 1.0.0, which [`user_wasm`]'s plugin needs.
pub(crate) fn provider_wasm() -> Vec<u8> {
    const PROVIDER: StaticManifest = StaticManifest {
        id: PROVIDER_ID,
        name: None,
        icon: None,
        version: "1.0.0",
        roles: &[Role::Compute],
        permissions: &[],
        ..StaticManifest::BLANK
    };
    const LEN: usize = PROVIDER.encoded_len();
    with_sections(
        &sample_wasm(),
        &[
            (
                manifest::SECTION,
                PROVIDER.encode::<LEN>().unwrap().to_vec(),
            ),
            (SERVICES_SECTION, services(&[("prices", "1.0.0")], &[])),
        ],
    )
}

/// The id of [`user_wasm`]'s plugin.
pub(crate) const USER_ID: &str = "test.user";

/// A plugin that needs the service `prices`, which only [`provider_wasm`]'s plugin provides.
pub(crate) fn user_wasm() -> Vec<u8> {
    const USER: StaticManifest = StaticManifest {
        id: USER_ID,
        name: None,
        icon: None,
        version: "1.0.0",
        roles: &[Role::Compute],
        permissions: &[],
        ..StaticManifest::BLANK
    };
    const LEN: usize = USER.encoded_len();
    with_sections(
        &sample_wasm(),
        &[
            (manifest::SECTION, USER.encode::<LEN>().unwrap().to_vec()),
            (SERVICES_SECTION, services(&[], &[("prices", "^1")])),
        ],
    )
}

/// The id of [`other_average_wasm`]'s plugin.
pub(crate) const OTHER_AVERAGE_ID: &str = "test.other";

/// The moving average under another id, so an indicator that goes by its plugin's name, which is
/// "Other", and not by its length.
pub(crate) fn other_average_wasm() -> Vec<u8> {
    const OTHER: StaticManifest = StaticManifest {
        id: OTHER_AVERAGE_ID,
        name: None,
        icon: None,
        version: "1.0.0",
        roles: &[Role::Compute],
        permissions: &[],
        ..StaticManifest::BLANK
    };
    const LEN: usize = OTHER.encoded_len();
    with_sections(
        &moving_average_wasm(),
        &[(manifest::SECTION, OTHER.encode::<LEN>().unwrap().to_vec())],
    )
}

/// A compute plugin with the id `$id` whose settings are `$fields`, an array of `$count`.
macro_rules! settings_wasm {
    ($id:expr, $count:literal, $fields:expr) => {{
        const MANIFEST: StaticManifest = StaticManifest {
            id: $id,
            name: None,
            icon: None,
            version: "1.0.0",
            roles: &[Role::Compute],
            permissions: &[],
            ..StaticManifest::BLANK
        };
        const LEN: usize = MANIFEST.encoded_len();
        const FIELDS: [StaticField; $count] = $fields;
        const SCHEMA: StaticSettingsSchema =
            StaticSettingsSchema::new(&[StaticGroup::inputs("Inputs", &FIELDS)]);
        const SCHEMA_LEN: usize = settings_schema::static_len(&SCHEMA);
        let schema = settings_schema::encode_static::<SCHEMA_LEN>(&SCHEMA).unwrap();
        with_sections(
            &sample_wasm(),
            &[
                (
                    manifest::SECTION,
                    MANIFEST.encode::<LEN>().unwrap().to_vec(),
                ),
                (settings_schema::SECTION, schema.to_vec()),
            ],
        )
    }};
}

/// The id of [`one_number_wasm`]'s plugin.
pub(crate) const ONE_NUMBER_ID: &str = "test.number";

/// A plugin whose one setting is a number, `count`.
pub(crate) fn one_number_wasm() -> Vec<u8> {
    settings_wasm!(
        ONE_NUMBER_ID,
        1,
        [StaticField::int("count", "Count", 5, 1..=99, 1)]
    )
}

/// The id of [`column_first_wasm`]'s plugin.
pub(crate) const COLUMN_FIRST_ID: &str = "test.column";

/// A plugin whose first setting is a column, which is typed where no chart says which there are and
/// refuses to be empty, with numbers under it that make its form scroll in a low window.
pub(crate) fn column_first_wasm() -> Vec<u8> {
    settings_wasm!(
        COLUMN_FIRST_ID,
        4,
        [
            StaticField::column("source", "Source", "close", &[ColumnType::F64]),
            StaticField::int("first", "First", 5, 1..=99, 1),
            StaticField::int("second", "Second", 5, 1..=99, 1),
            StaticField::int("third", "Third", 5, 1..=99, 1),
        ]
    )
}

/// The id of [`search_wasm`]'s plugin.
pub(crate) const SEARCH_ID: &str = "test.search";

/// A palette search provider that answers every query with the row `Found`, from
/// `test-plugins/search`.
pub(crate) fn search_wasm() -> Vec<u8> {
    achart_host_wasmtime::build_plugin!("achart-test-plugin-search").unwrap()
}

// The functions below write wasm sections, LEB128 numbers and the services section's MessagePack
// by hand, because the engine has no test helper that builds a module with a given manifest or
// services, and `achart_host` doesn't re-export `StaticServices`. They go once it has one.

/// The custom section of a plugin's services (engine ADR 0046).
const SERVICES_SECTION: &str = "achart.services";

/// The services section of a plugin that provides `provides`, each a name and a version, and
/// needs `needs`, each a name and a version range: `[[[name, version]...], [[name, range]...]]`
/// in MessagePack, short enough for fixed arrays and strings.
fn services(provides: &[(&str, &str)], needs: &[(&str, &str)]) -> Vec<u8> {
    let fixed = |base: u8, len: usize| base + u8::try_from(len).unwrap();
    let mut bytes = vec![fixed(0x90, 2)];
    for list in [provides, needs] {
        bytes.push(fixed(0x90, list.len()));
        for (name, version) in list {
            bytes.push(fixed(0x90, 2));
            for text in [name, version] {
                bytes.push(fixed(0xa0, text.len()));
                bytes.extend_from_slice(text.as_bytes());
            }
        }
    }
    bytes
}

/// `wasm` with each of `sections`, a custom section's name and contents, in place of the custom
/// section of that name. The code stays, so the module still loads, under the id and with the
/// permissions and services the new sections give.
fn with_sections(wasm: &[u8], sections: &[(&str, Vec<u8>)]) -> Vec<u8> {
    let mut module = wasm[..8].to_vec();
    let mut rest = &wasm[8..];
    while let Some((&id, after_id)) = rest.split_first() {
        let (length, used) = read_leb(after_id);
        let body = &after_id[used..used + length];
        let replaced = sections
            .iter()
            .any(|(name, _)| id == 0 && custom_name(body) == name.as_bytes());
        if !replaced {
            module.extend_from_slice(&rest[..1 + used + length]);
        }
        rest = &after_id[used + length..];
    }
    for (name, contents) in sections {
        let mut body = leb(name.len());
        body.extend_from_slice(name.as_bytes());
        body.extend_from_slice(contents);
        module.push(0);
        module.extend(leb(body.len()));
        module.extend(body);
    }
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

/// A host as `main` makes it for the workspace in `folder`, with its stores where
/// [`stores_before_open`] says, the sample source, the candles, and the catalog test plugin with
/// the storage grant. Returns it and where its unsaved stores would go.
pub(crate) fn host_for(folder: &Path) -> (Host, PathBuf) {
    let mut unsaved = folder.as_os_str().to_owned();
    unsaved.push(".unsaved");
    let unsaved = PathBuf::from(unsaved);
    let stores = FileStorage::new(
        stores_before_open(folder, &unsaved, crate::in_use::Access::Free),
        1 << 20,
    );
    let catalogs = FileStorage::new(unsaved.join("catalogs"), 1 << 20);
    let mut host = Host::with_runtime(7, stores, catalogs, cached_runtime());
    host.load_plugin(&sample_wasm(), &[]).unwrap();
    host.load_series_plugin(&candles_wasm()).unwrap();
    host.load_plugin(&catalog_wasm(), &[Permission::Storage])
        .unwrap();
    (host, unsaved)
}

/// Adds a node of the catalog test plugin and steps it twice, so it stores `updates` = 2.
pub(crate) fn run_catalog(host: &mut Host) {
    let settings = Settings::new()
        .with("symbol", "SYM000")
        .with("minutes", 1_i64)
        .with("retries", 3_i64)
        .encode()
        .unwrap();
    let no_defaults = YourDefaults {
        version: 1,
        values: &Settings::new(),
        variants: &[],
    };
    let node = host.add_node(CATALOG_ID, settings, no_defaults).unwrap();
    for at in [1, 2] {
        host.graph_mut().wake(node);
        host.step(Timestamp(at)).unwrap();
    }
}

/// The keys and values of the store at `path`, as `FileStorage` writes one: `ACHS`, a version,
/// then each key and value with a little-endian `u32` length before it.
pub(crate) fn store_at(path: &Path) -> BTreeMap<String, String> {
    let bytes = fs::read(path).unwrap();
    let mut rest = bytes.get(5..).unwrap();
    let mut store = BTreeMap::new();
    while !rest.is_empty() {
        let key = take_text(&mut rest);
        store.insert(key, take_text(&mut rest));
    }
    store
}

/// The text at the start of `rest`, after its `u32` length, taking both off.
fn take_text(rest: &mut &[u8]) -> String {
    let (length, after) = rest.split_first_chunk::<4>().unwrap();
    let length = usize::try_from(u32::from_le_bytes(*length)).unwrap();
    let (text, after) = after.split_at(length);
    *rest = after;
    String::from_utf8(text.to_vec()).unwrap()
}

/// A pressed key event for a named key with no modifiers.
pub(crate) fn named_key_press(key: achart_draw::input::NamedKey) -> achart_draw::input::Input {
    achart_draw::input::Input::Key(achart_draw::input::KeyEvent {
        key: achart_draw::input::Key::Named(key),
        unmodified: achart_draw::input::Key::Named(key),
        state: achart_draw::input::KeyState::Pressed,
        modifiers: achart_draw::input::Modifiers::NONE,
    })
}

/// Window-pixel origin of the first text command in `commands` matching `target` (walking clips).
pub(crate) fn find_text_origin(commands: &[Command], target: &str) -> Option<achart_draw::Point> {
    fn walk(
        commands: &[Command],
        offset: achart_draw::Point,
        target: &str,
    ) -> Option<achart_draw::Point> {
        for command in commands {
            match command {
                Command::Text {
                    origin, content, ..
                } if content == target => {
                    return Some(achart_draw::Point::new(
                        origin.x + offset.x,
                        origin.y + offset.y,
                    ));
                }
                Command::Clip {
                    offset: clip,
                    commands,
                    ..
                } => {
                    if let Some(found) = walk(
                        commands,
                        achart_draw::Point::new(offset.x + clip.x, offset.y + clip.y),
                        target,
                    ) {
                        return Some(found);
                    }
                }
                Command::Text { .. }
                | Command::FillRects { .. }
                | Command::Shadow { .. }
                | Command::FillTriangles { .. }
                | Command::Segments { .. }
                | Command::Polyline { .. }
                | Command::StrokeRects { .. } => {}
            }
        }
        None
    }
    walk(commands, achart_draw::Point::new(0.0, 0.0), target)
}

/// The catalog test plugin's store with `updates` already at `count`, as a run keeps it.
pub(crate) fn catalog_store(count: &str) -> Vec<u8> {
    let mut bytes = b"ACHS\x01".to_vec();
    for text in ["updates", count] {
        bytes.extend(u32::try_from(text.len()).unwrap().to_le_bytes());
        bytes.extend(text.as_bytes());
    }
    bytes
}

#[test]
#[expect(
    clippy::disallowed_methods,
    reason = "a folder's age is wall-clock time, compared with the same clock"
)]
fn only_old_test_folders_are_deleted() {
    let root = empty_folder("left-over");
    let folder = root.join("1-0-a-test");
    fs::create_dir_all(folder.join("inside")).unwrap();
    let now = SystemTime::now();
    delete_left_over(&root, now);
    assert!(folder.is_dir(), "a folder from now is kept");
    delete_left_over(&root, now + LEFT_OVER_AFTER + Duration::from_mins(1));
    assert!(!folder.exists(), "a folder past the limit is deleted");
    fs::remove_dir_all(&root).unwrap();
}

/// Where the panel at the start of `commands` is.
pub(crate) fn panel_of(commands: &[Command]) -> Rect {
    match commands {
        [Command::Shadow { rect, .. }, ..] => *rect,
        _ => panic!("a panel starts with its shadow: {commands:?}"),
    }
}

/// The token of `paint`, on whichever step of the ladder of surfaces it is.
pub(crate) const fn token_of(paint: Paint) -> Option<ColorToken> {
    match paint {
        Paint::Token(token) | Paint::Raised(token, _) => Some(token),
        Paint::Color(_) | Paint::Surface(_) => None,
    }
}

/// Measures each character as half as wide as its size, with a line that reaches 0.8 of the size
/// above its baseline and 0.2 below, so tests can work positions out.
#[derive(Debug)]
pub(crate) struct HalfEm;

impl Measure for HalfEm {
    fn measure(&self, run: &Run<'_>) -> Metrics {
        let boundaries = carets(run);
        Metrics {
            advance: boundaries.last().map_or(0.0, |end| end.x),
            ascent: run.size * 0.8,
            descent: run.size * 0.2,
            boundaries,
        }
    }
}

/// The places a caret may stand in `run`, half its size apart. An accent that combines with the
/// letter before it takes no width and no caret of its own.
fn carets(run: &Run<'_>) -> Vec<Boundary> {
    let is_accent = |character: char| ('\u{300}'..'\u{370}').contains(&character);
    let starts = run.content.char_indices();
    let starts = starts.filter(|&(_, character)| !is_accent(character));
    let ends = [run.content.len()];
    let offsets = starts.map(|(offset, _)| offset).chain(ends);
    let mut x = -run.size / 2.0;
    offsets
        .map(|offset| {
            x += run.size / 2.0;
            Boundary { offset, x }
        })
        .collect()
}
