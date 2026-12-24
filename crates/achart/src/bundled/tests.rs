use std::fs;
use std::path::Path;

use achart_desktop::DesktopError;
use achart_host::manifest::Permission;
use achart_host::{read_manifest, read_settings_schema};
use achart_ui::Icon;

use super::{
    Bundled, CANDLES, KRAKEN_HOSTS, KRAKEN_SOURCE, LINE, MOVING_AVERAGE, OSCILLATOR, SAMPLE_SOURCE,
    SHELL_DEFAULT, TRENDLINE, VOLUME, WATCHLIST, folder_beside, granted, icon, is_loaded, load,
    loaded_tools, modules, series_title, summary, table, themes_beside, tool_command,
    tool_of_command, tool_problem,
};
use crate::test_support::{
    LONG_TOOL_ID, candles_wasm, empty_folder, empty_host, kraken_wasm, line_wasm,
    long_id_tool_wasm, moving_average_wasm, sample_wasm, shell_wasm, tool_and_node_feed_wasm,
    tool_feed_wasm, trendline_wasm, volume_wasm, watchlist_wasm,
};

#[test]
fn the_plugins_and_themes_sit_beside_the_executable() {
    let exe = Path::new("/opt/achart/achart");
    assert_eq!(
        folder_beside(exe),
        Path::new("/opt/achart/plugins"),
        "a `plugins` folder in the executable's folder"
    );
    assert_eq!(
        themes_beside(exe),
        Path::new("/opt/achart/themes"),
        "a `themes` folder in the executable's folder"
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
}

#[test]
fn load_skips_a_bad_module_and_loads_the_rest() {
    let folder = empty_folder("bad-module");
    fs::write(folder.join("src.sample.wasm"), sample_wasm()).unwrap();
    fs::write(folder.join("chart.candles.wasm"), candles_wasm()).unwrap();
    fs::write(folder.join("shell.default.wasm"), shell_wasm()).unwrap();
    fs::write(folder.join("zz-notes.wasm"), b"not a module").unwrap();
    let mut host = empty_host(&folder);
    let table = table();
    let loaded = load(&mut host, &folder, &table);
    assert_eq!(
        loaded.ids,
        [CANDLES, SHELL_DEFAULT, SAMPLE_SOURCE],
        "the others loaded"
    );
    let [problem] = &loaded.problems[..] else {
        panic!("one problem: {:?}", loaded.problems);
    };
    assert!(
        problem.detail.contains("zz-notes.wasm"),
        "it names the module: {problem:?}"
    );
    assert!(
        loaded.missing(&table).is_empty(),
        "nothing required is missing"
    );
}

#[test]
fn load_refuses_a_plugin_the_table_doesnt_list() {
    let folder = empty_folder("unknown-id");
    fs::write(folder.join("src.sample.wasm"), sample_wasm()).unwrap();
    let mut host = empty_host(&folder);
    let table = [Bundled {
        id: "src.other",
        grants: Vec::new(),
        required: true,
    }];
    let loaded = load(&mut host, &folder, &table);
    assert!(loaded.ids.is_empty(), "nothing loaded: {:?}", loaded.ids);
    assert!(
        host.manifest(SAMPLE_SOURCE).is_none(),
        "the host doesn't have the plugin"
    );
    let [problem] = &loaded.problems[..] else {
        panic!("one problem: {:?}", loaded.problems);
    };
    assert!(
        problem
            .detail
            .contains("`src.sample` isn't a plugin the app bundles"),
        "it says why: {problem:?}"
    );
    assert_eq!(
        loaded.missing(&table),
        ["src.other"],
        "the required one is missing"
    );
}

#[test]
fn a_missing_folder_leaves_the_required_plugins_missing() {
    let folder = empty_folder("no-plugins").join("plugins");
    let mut host = empty_host(&folder);
    let table = table();
    let loaded = load(&mut host, &folder, &table);
    assert_eq!(loaded.problems.len(), 1, "the folder couldn't be listed");
    assert_eq!(
        loaded.missing(&table),
        [CANDLES, SHELL_DEFAULT],
        "the candles and the default shell are missing"
    );
}

#[test]
fn granted_keeps_only_what_both_hold_whole() {
    let requested = [
        Permission::Storage,
        Permission::Net(vec!["a.example".into(), "b.example".into()]),
        Permission::Notify,
        Permission::Net(vec!["a.example".into()]),
    ];
    let grants = [
        Permission::Net(vec!["a.example".into()]),
        Permission::Storage,
        Permission::Clipboard,
    ];
    assert_eq!(
        granted(&requested, &grants),
        [
            Permission::Storage,
            Permission::Net(vec!["a.example".into()])
        ],
        "the requests the grants cover, in the manifest's order"
    );
    assert!(
        granted(&requested, &[]).is_empty(),
        "no grants give nothing"
    );
}

#[test]
fn the_sample_source_isnt_required_and_is_granted_nothing() {
    let sample = table()
        .into_iter()
        .find(|plugin| plugin.id == SAMPLE_SOURCE)
        .unwrap();
    assert!(!sample.required, "the app starts without it");
    assert!(sample.grants.is_empty(), "it needs no permissions");
}

#[test]
fn the_kraken_source_gets_exactly_what_it_asks_for() {
    let kraken = table()
        .into_iter()
        .find(|plugin| plugin.id == KRAKEN_SOURCE)
        .unwrap();
    assert!(!kraken.required, "the app starts without it");
    let manifest = read_manifest(&kraken_wasm()).unwrap();
    assert_eq!(manifest.id, KRAKEN_SOURCE);
    assert_eq!(
        manifest.permissions, kraken.grants,
        "the grants cover its request whole, and nothing more"
    );
    assert_eq!(
        kraken.grants,
        [
            Permission::Net(KRAKEN_HOSTS.iter().map(|&host| host.into()).collect()),
            Permission::Storage
        ],
        "Kraken's REST and WebSocket hosts alone, and a store for the catalog"
    );

    let folder = empty_folder("kraken");
    fs::write(folder.join("src.kraken.wasm"), kraken_wasm()).unwrap();
    fs::write(folder.join("src.sample.wasm"), sample_wasm()).unwrap();
    let mut host = empty_host(&folder);
    let loaded = load(&mut host, &folder, &table());
    assert_eq!(
        loaded.ids,
        [KRAKEN_SOURCE, SAMPLE_SOURCE],
        "{:?}",
        loaded.problems
    );
}

#[test]
fn the_watchlist_gets_only_the_topics_it_tells_the_app_on() {
    let watchlist = table()
        .into_iter()
        .find(|plugin| plugin.id == WATCHLIST)
        .unwrap();
    assert!(!watchlist.required, "the app starts without it");
    let manifest = read_manifest(&watchlist_wasm()).unwrap();
    assert_eq!(manifest.id, WATCHLIST);
    assert_eq!(manifest.permissions, watchlist.grants);
    assert_eq!(
        watchlist.grants,
        [Permission::Bus {
            publish: vec!["symbol.1".into(), "watchlist.edit.1".into()],
            subscribe: Vec::new(),
        }],
        "no network and no store"
    );
}

#[test]
fn the_series_load_as_series_with_their_settings_and_no_grants() {
    let candles = table()
        .into_iter()
        .find(|plugin| plugin.id == CANDLES)
        .unwrap();
    assert!(candles.required, "the app can't draw a chart without them");
    assert!(candles.grants.is_empty(), "a series gets no permissions");
    let line = table()
        .into_iter()
        .find(|plugin| plugin.id == LINE)
        .unwrap();
    assert!(!line.required, "the app starts without it");
    assert!(line.grants.is_empty());
    let volume = table()
        .into_iter()
        .find(|plugin| plugin.id == VOLUME)
        .unwrap();
    assert!(!volume.required, "the app starts without it");
    assert!(volume.grants.is_empty());

    let folder = empty_folder("series");
    fs::write(folder.join("chart.candles.wasm"), candles_wasm()).unwrap();
    fs::write(folder.join("chart.line.wasm"), line_wasm()).unwrap();
    fs::write(folder.join("chart.volume.wasm"), volume_wasm()).unwrap();
    let mut host = empty_host(&folder);
    let loaded = load(&mut host, &folder, &table());
    assert_eq!(loaded.ids, [CANDLES, LINE, VOLUME], "{:?}", loaded.problems);
    for (id, wasm) in [
        (CANDLES, candles_wasm()),
        (LINE, line_wasm()),
        (VOLUME, volume_wasm()),
    ] {
        assert_eq!(
            loaded.series_schema(id),
            read_settings_schema(&wasm).unwrap().as_ref(),
            "{id} keeps its settings schema"
        );
        assert_eq!(
            host.manifest(id).map(|manifest| manifest.id.as_str()),
            Some(id),
            "the host keeps {id}'s manifest"
        );
        assert!(
            host.grants(id)
                .is_some_and(|grants| grants.permissions().is_empty()),
            "{id} runs with no permissions"
        );
        assert!(
            matches!(
                host.load_series_plugin(&wasm),
                Err(DesktopError::AlreadyLoaded(_))
            ),
            "{id} is a kind of series the host runs"
        );
    }
    assert_eq!(loaded.series_schema(SAMPLE_SOURCE), None, "a source isn't");
}

#[test]
fn the_moving_average_loads_as_a_node_with_no_grants() {
    let average = table()
        .into_iter()
        .find(|plugin| plugin.id == MOVING_AVERAGE)
        .unwrap();
    assert!(!average.required, "the app starts without it");
    assert!(average.grants.is_empty(), "it needs no permissions");
    let folder = empty_folder("moving-average");
    fs::write(folder.join("ind.ma.wasm"), moving_average_wasm()).unwrap();
    let mut host = empty_host(&folder);
    let loaded = load(&mut host, &folder, &table());
    assert_eq!(loaded.ids, [MOVING_AVERAGE], "{:?}", loaded.problems);
    assert!(loaded.series.is_empty(), "a compute plugin, not a series");
    assert_eq!(
        host.manifest(MOVING_AVERAGE).unwrap().display_name(),
        "Moving average"
    );
}

#[test]
fn the_trend_line_loads_as_a_tool_the_app_can_do_without() {
    let folder = empty_folder("bundled-tool");
    fs::write(folder.join("tool.trendline.wasm"), trendline_wasm()).unwrap();
    let mut host = empty_host(&folder);
    let table = table();
    let loaded = load(&mut host, &folder, &table);
    assert_eq!(loaded.ids, [TRENDLINE], "{:?}", loaded.problems);
    let tools = loaded_tools(&host);
    assert_eq!(tools[0].name, "Trend line");
    assert!(is_loaded(&host, TRENDLINE) && !is_loaded(&host, CANDLES));
    host.set_active_tool(Some(TRENDLINE)).unwrap();
    assert!(!loaded.missing(&table).contains(&TRENDLINE));
}

#[test]
fn a_tool_command_names_its_tool_as_long_as_the_id_fits() {
    let longest = "a".repeat(55);
    let command = tool_command(&longest).unwrap();
    assert_eq!(command, format!("tool.use.{longest}"));
    assert_eq!(tool_of_command(&command), Some(longest.as_str()));
    assert_eq!(tool_command(&"a".repeat(56)), None);
    assert_eq!(tool_of_command("tool.pointer"), None);
}

#[test]
fn a_tool_with_a_long_id_or_another_role_has_a_problem() {
    let problem = |wasm: Vec<u8>| tool_problem(&read_manifest(&wasm).unwrap());
    assert_eq!(LONG_TOOL_ID.len(), 64);
    assert_eq!(problem(tool_feed_wasm()), None);
    assert_eq!(problem(sample_wasm()), None, "not a tool");
    assert!(problem(long_id_tool_wasm()).unwrap().contains("too long"));
    assert!(
        problem(tool_and_node_feed_wasm())
            .unwrap()
            .contains("another role")
    );
}

#[test]
fn each_bundled_series_has_a_title_and_any_other_is_a_series() {
    assert_eq!(series_title(CANDLES), "Candles");
    assert_eq!(series_title(LINE), "Line");
    assert_eq!(series_title(VOLUME), "Volume");
    assert_eq!(series_title(OSCILLATOR), "Oscillator");
    assert_eq!(series_title("chart.other"), "Series");
    assert_eq!(series_title(""), "Series", "a series that's gone");
}

#[test]
fn each_bundled_plugin_has_an_icon_and_says_what_it_adds() {
    let shown: Vec<_> = table()
        .iter()
        .map(|plugin| (icon(plugin.id).map(Icon::name), summary(plugin.id)))
        .collect();
    let named = |icon: Icon| Some(icon.name());
    assert_eq!(
        shown,
        [
            (named(Icon::SYMBOL), "Made-up bars"),
            (named(Icon::SYMBOL), "Live crypto prices"),
            (named(Icon::CANDLES), "Prices as candlesticks"),
            (named(Icon::LINE), "Prices as a line"),
            (named(Icon::LAYERS), "Volume under the price"),
            (named(Icon::LINE), "A line between levels"),
            (named(Icon::LINE), "Simple and exponential"),
            (named(Icon::LINE), "Relative strength index"),
            (named(Icon::PANE), "Bars, tabs and panels"),
            (named(Icon::TREND_LINE), "Lines between two points"),
            (named(Icon::EYE), "Symbols with live prices"),
        ]
    );
    assert_eq!((icon("other"), summary("other")), (None, ""));
}
