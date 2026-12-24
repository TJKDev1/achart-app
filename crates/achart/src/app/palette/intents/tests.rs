use achart_core::{NodeId, Settings, Timestamp};
use achart_desktop::{MODE_SETTING, OVERLAYS_SETTING};
use achart_host::catalog::{TimeUnit, Timeframe};
use achart_host::manifest::{Manifest, Role};
use achart_host::settings_schema::{
    StaticChoice, StaticField, StaticGroup, StaticSettingsSchema, ToSchema,
};
use achart_palette::{CatalogEntry, Workspace};

use super::*;

const MODES: [StaticChoice; 3] = [
    StaticChoice {
        value: "system",
        label: "System",
    },
    StaticChoice {
        value: "light",
        label: "Light",
    },
    StaticChoice {
        value: "dark",
        label: "Dark",
    },
];
const SHADES: [StaticChoice; 2] = [
    StaticChoice {
        value: "dark",
        label: "Dark",
    },
    StaticChoice {
        value: "pale",
        label: "Pale",
    },
];
const APP_FIELDS: [StaticField; 2] = [
    StaticField::text(OVERLAYS_SETTING, "Overlays", ""),
    StaticField::choice(MODE_SETTING, "Mode", "system", &MODES),
];
const NODE_FIELDS: [StaticField; 2] = [
    StaticField::bool("live", "Live bars", true),
    StaticField::choice("shade", "Shade", "pale", &SHADES),
];
const SCHEMA: StaticSettingsSchema = StaticSettingsSchema::new(&[
    StaticGroup::inputs("Appearance", &APP_FIELDS),
    StaticGroup::inputs("Inputs", &NODE_FIELDS),
]);
const RSI_INPUTS: [StaticField; 1] = [StaticField::int("period", "Period", 14, 1..=500, 1)];
const RSI: StaticSettingsSchema =
    StaticSettingsSchema::new(&[StaticGroup::inputs("Inputs", &RSI_INPUTS)]);

const NODE: NodeId = NodeId::from_index(3);

/// What the phrases are read against.
struct Fixture {
    settings: Vec<PaletteSetting>,
    add_plugins: Vec<AddPlugin>,
    entries: Vec<CatalogEntry>,
    workspaces: Vec<Workspace>,
    overlays: Vec<String>,
    indicators: Vec<Indicator>,
    removals_from: Option<&'static str>,
}

fn manifest(id: &str, role: Role) -> Manifest {
    Manifest {
        id: id.into(),
        version: "1.0.0".into(),
        roles: vec![role],
        permissions: Vec::new(),
        name: None,
        icon: None,
        ..Manifest::BLANK
    }
}

fn timeframe(count: u32, unit: TimeUnit) -> Timeframe {
    Timeframe {
        count,
        unit,
        settings: Settings::new(),
    }
}

fn entry(id: &str, title: &str, symbol: &str, timeframes: Vec<Timeframe>) -> CatalogEntry {
    CatalogEntry {
        plugin_id: "src.test".into(),
        plugin_name: "Test".into(),
        manifest: manifest("src.test", Role::Compute),
        bundled: true,
        installed_at: Timestamp(0),
        entry: Entry {
            id: id.into(),
            title: title.into(),
            detail: String::new(),
            kind: EntryKind::Symbol(symbol.into()),
            settings: Settings::new(),
            timeframes,
        },
    }
}

fn workspace(name: &str, current: bool) -> Workspace {
    Workspace {
        folder: format!("/w/{name}"),
        name: name.into(),
        current,
        charts: Some(0),
        saved: None,
    }
}

impl Fixture {
    #[expect(clippy::too_many_lines, reason = "one fixture of every kind of source")]
    fn new() -> Self {
        let schema = SCHEMA.to_schema();
        let field = |name: &str| schema.field(name).unwrap().clone();
        let app = |name: &str, current: Setting| PaletteSetting {
            target: SettingTarget::App,
            group_label: "Appearance".into(),
            field: field(name),
            current,
        };
        let node = |name: &str, current: Setting| PaletteSetting {
            target: SettingTarget::Node {
                node: NODE,
                node_name: "Sample".into(),
                plugin_id: "src.sample".into(),
            },
            group_label: "Inputs".into(),
            field: field(name),
            current,
        };
        let mut defaults = node("live", Setting::Bool(true));
        defaults.target = SettingTarget::Defaults {
            plugin_id: "src.sample".into(),
            plugin_name: "Sample".into(),
        };
        let minutes = timeframe(5, TimeUnit::Minutes);
        let mut detailed = entry("XBTEUR", "BTC/EUR", "BTC/EUR", vec![minutes.clone()]);
        detailed.entry.detail = "Spot".into();
        Self {
            settings: vec![
                defaults,
                app(OVERLAYS_SETTING, Setting::Str("clear-signal".into())),
                app(MODE_SETTING, Setting::Str("system".into())),
                node("live", Setting::Bool(true)),
                node("shade", Setting::Str("pale".into())),
            ],
            add_plugins: vec![AddPlugin {
                plugin_id: "test.rsi".into(),
                name: "RSI".into(),
                input_aliases: Vec::new(),
                aliases: vec!["relative strength".into()],
                keywords: Vec::new(),
                manifest: manifest("test.rsi", Role::Compute),
                bundled: true,
                installed_at: Timestamp(0),
                schema: RSI.to_schema(),
                default_place: PanePlace::New,
            }],
            entries: vec![
                entry("SYM1", "SYM1/USD", "SYM1", vec![minutes]),
                entry(
                    "XBTUSD",
                    "BTC/USD",
                    "BTC/USD",
                    vec![
                        timeframe(1, TimeUnit::Minutes),
                        timeframe(4, TimeUnit::Hours),
                        timeframe(1, TimeUnit::Days),
                        timeframe(1, TimeUnit::Weeks),
                        timeframe(1, TimeUnit::Months),
                    ],
                ),
                detailed,
            ],
            workspaces: vec![workspace("default", true), workspace("Long term", false)],
            overlays: vec!["red-up".into(), "clear-signal".into()],
            indicators: Vec::new(),
            removals_from: None,
        }
    }

    /// The rows `query` parses to in `scope`.
    fn parse(&self, scope: Option<Scope>, query: &str) -> Vec<IntentRow> {
        let sources = Sources {
            settings: &self.settings,
            add_plugins: &self.add_plugins,
            catalog_entries: &self.entries,
            workspaces: &self.workspaces,
            ..Sources::default()
        };
        let intents = AppIntents {
            sources: &sources,
            overlays: &self.overlays,
            indicators: &self.indicators,
            removals_from: self.removals_from,
        };
        intents.parse(IntentContext {
            scope,
            query,
            chart_symbol: None,
            chart_timeframe: None,
        })
    }

    /// The one row `query` parses to with no scope.
    fn one(&self, query: &str) -> IntentRow {
        let rows = self.parse(None, query);
        assert_eq!(rows.len(), 1, "{query}: {rows:?}");
        rows.into_iter().next().unwrap()
    }

    /// Whether `query` parses to nothing with no scope.
    fn none(&self, query: &str) -> bool {
        self.parse(None, query).is_empty()
    }
}

fn set(node: Option<NodeId>, field: &str, value: Setting) -> IntentAction {
    IntentAction::SetSetting {
        node,
        field: field.into(),
        value,
    }
}

#[test]
fn a_setting_and_a_value_set_it() {
    let fixture = Fixture::new();
    let row = fixture.one("Mode dark");
    assert_eq!(
        (row.id.as_str(), row.title.as_str(), row.hint.as_str()),
        ("set", "Mode Dark", "Appearance")
    );
    assert_eq!(
        row.action,
        set(None, MODE_SETTING, Setting::Str("dark".into()))
    );
    let live = fixture.one("live bars off");
    assert_eq!(
        (live.title.as_str(), live.hint.as_str()),
        ("Live bars off", "Sample"),
        "a node's setting is hinted by its node"
    );
    assert_eq!(live.action, set(Some(NODE), "live", Setting::Bool(false)));
    assert_eq!(
        fixture.one("live on").action,
        set(Some(NODE), "live", Setting::Bool(true)),
        "by its name too"
    );
    assert!(fixture.none("mode purple"), "a value the field refuses");
    assert!(fixture.none("dark"), "a value alone names no setting");
    assert!(fixture.none(""));
}

#[test]
fn a_switch_turns_on_and_off_in_any_order() {
    let fixture = Fixture::new();
    let off = set(Some(NODE), "live", Setting::Bool(false));
    let on = set(Some(NODE), "live", Setting::Bool(true));
    assert_eq!(fixture.one("turn off live bars").action, off);
    assert_eq!(fixture.one("turn live bars off").action, off);
    assert_eq!(fixture.one("Turn On live bars").action, on);
    assert_eq!(fixture.one("disable live bars").action, off);
    assert_eq!(fixture.one("enable live bars").action, on);
    assert!(fixture.none("turn live bars"), "turn needs on or off");
    assert!(
        fixture.none("enable dark bars"),
        "no such setting to enable"
    );
    assert!(fixture.none("disable mode"), "Mode isn't a switch");
    assert!(fixture.none("turn up live bars"));
    assert!(
        fixture.none("turn mode dark") && fixture.none("turn dark mode"),
        "turn takes on or off, not a choice"
    );
}

#[test]
fn make_it_sets_the_one_setting_with_that_choice() {
    let fixture = Fixture::new();
    assert_eq!(
        fixture.one("make it light").action,
        set(None, MODE_SETTING, Setting::Str("light".into()))
    );
    assert_eq!(
        fixture.one("make it pale").action,
        set(Some(NODE), "shade", Setting::Str("pale".into()))
    );
    assert!(fixture.none("make it dark"), "Mode and Shade both offer it");
    assert!(fixture.none("make it on"), "a switch isn't a choice");
    assert!(fixture.none("make it"));
}

#[test]
fn only_the_apps_and_the_nodes_settings_are_set() {
    let mut fixture = Fixture::new();
    fixture
        .settings
        .retain(|setting| setting.field.name != "live" || setting.target == SettingTarget::App);
    assert!(
        fixture.none("live bars off"),
        "your defaults' row alone isn't one an intent sets"
    );
}

#[test]
fn an_overlay_goes_on_last_and_comes_off() {
    let fixture = Fixture::new();
    let row = fixture.one("red up on");
    assert_eq!(
        (row.title.as_str(), row.hint.as_str()),
        ("Red up on", "Overlays")
    );
    assert_eq!(
        row.action,
        set(
            None,
            OVERLAYS_SETTING,
            Setting::Str("clear-signal red-up".into())
        )
    );
    assert_eq!(
        fixture.one("turn off clear signal").action,
        set(None, OVERLAYS_SETTING, Setting::Str(String::new()))
    );
    assert!(fixture.none("clear signal on"), "already on");
    assert!(fixture.none("red up off"), "already off");
    assert!(fixture.none("red up dark"), "only on or off");
    assert!(fixture.none("blue up on"), "no such overlay");
    let mut odd = Fixture::new();
    for setting in &mut odd.settings {
        if setting.field.name == OVERLAYS_SETTING {
            setting.current = Setting::Bool(true);
        }
    }
    assert!(odd.none("red up on"), "overlays that aren't text");
    odd.settings
        .retain(|setting| setting.field.name != OVERLAYS_SETTING);
    assert!(odd.none("red up on"), "no overlays setting");
}

#[test]
fn an_add_needs_its_verb_and_takes_inputs_and_a_pane() {
    let fixture = Fixture::new();
    let row = fixture.one("add rsi 21");
    assert_eq!(
        (row.id.as_str(), row.title.as_str(), row.hint.as_str()),
        ("add", "Add RSI 21", "New pane")
    );
    assert_eq!(
        row.action,
        IntentAction::AddPlugin {
            plugin: "test.rsi".into(),
            inputs: Settings::new().with("period", Setting::Int(21)),
            place: PanePlace::New,
        }
    );
    let priced = fixture.one("plot a rsi 9 price pane");
    assert_eq!(
        (priced.title.as_str(), priced.hint.as_str()),
        ("Add RSI 9", "On price")
    );
    let charted = fixture.one("put the relative strength on the chart");
    assert_eq!(charted.title, "Add RSI");
    assert!(matches!(
        charted.action,
        IntentAction::AddPlugin { ref inputs, .. } if *inputs == Settings::new().with("period", Setting::Int(14))
    ));
    assert_eq!(fixture.one("draw rsi to chart").title, "Add RSI");
    assert!(
        fixture.none("rsi 21"),
        "the palette's own Add row reads that"
    );
    assert!(fixture.none("add macd"));
    assert!(fixture.none("add rsi 9000"), "an input out of range");
    assert!(fixture.none("add"));
}

#[test]
fn a_symbol_opens_at_a_timeframe_its_entry_offers() {
    let fixture = Fixture::new();
    let row = fixture.one("btc 4h");
    assert_eq!(
        (row.id.as_str(), row.title.as_str(), row.hint.as_str()),
        ("open", "BTC/USD · 4h", "Test"),
        "an entry with no detail is hinted by its source"
    );
    assert_eq!(
        row.action,
        IntentAction::OpenSymbol {
            plugin: "src.test".into(),
            entry_id: "XBTUSD".into(),
            timeframe: Some("4h".into()),
        }
    );
    for (query, timeframe) in [
        ("BTC/USD 4 hours", "4h"),
        ("btcusd 4hrs", "4h"),
        ("xbtusd daily", "1d"),
        ("btc 1D", "1d"),
        ("btc weekly", "1w"),
        ("btc 1 week", "1w"),
        ("btc monthly", "1M"),
        ("btc 1M", "1M"),
        ("btc 1mo", "1M"),
        ("btc 1 month", "1M"),
        ("btc 1m", "1m"),
        ("btc 1 min", "1m"),
    ] {
        let IntentAction::OpenSymbol { timeframe: got, .. } = fixture.one(query).action else {
            panic!("{query}");
        };
        assert_eq!(got.as_deref(), Some(timeframe), "{query}");
    }
    let eur = fixture.one("btc/eur 5m");
    assert_eq!(
        (eur.title.as_str(), eur.hint.as_str()),
        ("BTC/EUR · 5m", "Spot"),
        "the second entry that offers it, hinted by its detail"
    );
    assert_eq!(
        fixture.one("btc 5m").title,
        "BTC/EUR · 5m",
        "BTC/USD doesn't offer it, so the first that does"
    );
    assert!(fixture.none("btc 4"), "a bare number is no timeframe");
    assert!(fixture.none("btc 0h"));
    assert!(fixture.none("btc 4x"));
    assert!(fixture.none("btc h"));
    assert!(fixture.none("btc 1.5m"));
    assert!(fixture.none("btc 4 h 2"));
    assert!(fixture.none("btc four hours"), "a count in digits");
    assert!(fixture.none("btc 4 fortnights"));
    assert!(fixture.none("btc +4 hours"), "a count has no sign");
    assert!(fixture.none("eth 4h"), "no such symbol");
    assert!(fixture.none("btc"), "the symbol's own row reads that");
}

#[test]
fn a_workspace_opens_by_its_name_but_not_the_current_one() {
    let fixture = Fixture::new();
    let open = IntentAction::OpenWorkspace {
        folder: "/w/Long term".into(),
    };
    for query in [
        "open workspace long term",
        "switch to Long term workspace",
        "go to workspace long term",
        "workspace long term",
        "long term workspace",
    ] {
        let row = fixture.one(query);
        assert_eq!(
            (row.id.as_str(), row.title.as_str(), row.hint.as_str()),
            ("workspace", "Switch to Long term", "Workspace"),
            "{query}"
        );
        assert_eq!(row.action, open, "{query}");
    }
    assert!(fixture.none("open workspace default"), "already open");
    assert!(fixture.none("open long term"), "the word workspace says it");
    assert!(fixture.none("open workspace swing"), "no such workspace");
    assert!(fixture.none("workspace"));
}

#[test]
fn a_scope_parses_only_its_own_phrases() {
    let fixture = Fixture::new();
    let parsed = |scope, query| fixture.parse(Some(scope), query).len();
    assert_eq!(parsed(Scope::Settings, "mode dark"), 1);
    assert_eq!(parsed(Scope::Add, "mode dark"), 0);
    assert_eq!(parsed(Scope::Add, "add rsi"), 1);
    assert_eq!(parsed(Scope::Settings, "add rsi"), 0);
    assert_eq!(parsed(Scope::Symbols, "btc 4h"), 1);
    assert_eq!(parsed(Scope::Workspaces, "btc 4h"), 0);
    assert_eq!(parsed(Scope::Workspaces, "workspace long term"), 1);
    assert_eq!(parsed(Scope::Symbols, "workspace long term"), 0);
    assert_eq!(parsed(Scope::Commands, "mode dark"), 0);
}

#[test]
fn a_setting_wins_over_the_later_phrases() {
    let mut fixture = Fixture::new();
    fixture.workspaces.push(workspace("mode", false));
    let rows = fixture.parse(None, "workspace mode");
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].id, "workspace", "workspace isn't a mode");
    fixture.overlays.push("workspace".into());
    // `workspace on` isn't an overlay that's off already; it is one to turn on.
    assert_eq!(fixture.one("workspace on").id, "set");
}

#[test]
fn small_helpers_read_as_they_say() {
    assert_eq!(capitalised("red up"), "Red up");
    assert_eq!(capitalised(""), "");
    let words = |text: &str| split_words(text);
    assert_eq!(
        without_chart_suffix(&words("rsi on chart"), &ON_CHART),
        words("rsi").as_slice()
    );
    assert_eq!(
        without_chart_suffix(&words("rsi chart"), &ON_CHART),
        words("rsi chart").as_slice()
    );
    assert!(without_chart_suffix(&words("on the chart"), &ON_CHART).is_empty());
    assert!(without_chart_suffix(&words("on chart"), &ON_CHART).is_empty());
    assert_eq!(
        without_chart_suffix(&words("rsi to the chart"), &ON_CHART),
        words("rsi").as_slice()
    );
    assert_eq!(
        without_chart_suffix(&words("rsi to chart"), &ON_CHART),
        words("rsi").as_slice()
    );
    assert!(!is_named(&[], ""));
    assert_eq!(strip_lead(&words("a b"), &["a", "b", "c"]), None);
    for word in ["new", "price", "pane", "in", "on", "own"] {
        assert!(is_pane_word(word), "{word}");
    }
    assert!(!is_pane_word("21"));
    assert!(is_switch("ON") && is_switch("off") && !is_switch("up"));
}

#[test]
fn a_timeframe_counts_from_one_in_digits_alone() {
    for (text, timeframe) in [
        ("1m", Some("1m")),
        ("4 hours", Some("4h")),
        ("0h", None),
        ("0 hours", None),
        ("+4 hours", None),
        ("four hours", None),
        ("h", None),
    ] {
        assert_eq!(
            timeframe_token(&split_words(text)).as_deref(),
            timeframe,
            "{text}"
        );
    }
}

#[test]
fn a_symbol_is_named_by_its_id_symbol_title_or_base() {
    let listed = entry("XBTUSD", "Bitcoin/USD", "BTC", Vec::new()).entry;
    for word in ["xbtusd", "BTC", "bitcoin/usd", "bitcoinusd", "Bitcoin"] {
        assert!(symbol_names(word, &listed), "{word}");
    }
    assert!(!symbol_names("usd", &listed));
    let mut file = listed;
    file.kind = EntryKind::File;
    assert!(!symbol_names("btc", &file), "a file has no symbol");
}

#[test]
fn two_settings_a_phrase_could_set_leave_it_unread() {
    let mut fixture = Fixture::new();
    let mut twin = fixture
        .settings
        .iter()
        .find(|setting| {
            setting.field.name == "live" && matches!(setting.target, SettingTarget::Node { .. })
        })
        .unwrap()
        .clone();
    twin.target = SettingTarget::Node {
        node: NodeId::from_index(4),
        node_name: "Other".into(),
        plugin_id: "src.other".into(),
    };
    fixture.settings.push(twin);
    assert!(fixture.none("live bars off"), "two nodes have Live bars");
    assert!(fixture.none("turn off live bars"));
    assert_eq!(fixture.one("mode dark").id, "set", "Mode is still one");
}

/// Indicators of the plugins `ids` with these names, from the node 5 on.
fn indicators(of: &[(&str, &str)]) -> Vec<Indicator> {
    let numbered = (5..).zip(of);
    numbered
        .map(|(number, &(plugin, name))| Indicator {
            node: NodeId::from_index(number),
            plugin: plugin.into(),
            name: name.into(),
            readers: Vec::new(),
        })
        .collect()
}

#[test]
fn a_phrase_takes_the_indicators_it_names_off_the_chart() {
    let mut fixture = Fixture::new();
    let rsi = fixture.add_plugins[0].plugin_id.clone();
    fixture.indicators =
        indicators(&[("ind.ma", "EMA 20"), ("ind.ma", "EMA 50"), (&rsi, "RSI 14")]);
    let titles = |query: &str| {
        let rows = fixture.parse(None, query);
        rows.into_iter().map(|row| row.title).collect::<Vec<_>>()
    };
    let everything = "Remove 3 indicators";
    for (query, expected) in [
        ("delete the ema 50", &["Remove EMA 50"][..]),
        ("take off ema", &["Remove EMA 20", "Remove EMA 50"]),
        ("Drop RSI 14 from the chart", &["Remove RSI 14"]),
        ("get rid of the rsi", &["Remove RSI 14"]),
        ("clear chart", &[everything]),
        ("clear the chart", &[everything]),
        ("remove all", &[everything]),
        ("delete all indicators", &[everything]),
        ("remove the ema 20", &["Remove EMA 20"]),
        ("delete the chart", &[]),
        ("drop chart", &[]),
        ("delete e", &[]),
        ("delete ema 30", &[]),
        ("delete macd", &[]),
        ("delete", &[]),
    ] {
        assert_eq!(titles(query), expected, "{query}");
    }
    let row = fixture.one("delete ema 50");
    let command = IntentAction::RunAppCommand {
        command: "-6".into(),
        arguments: None,
    };
    assert_eq!(row.action, command);
    assert!(
        fixture
            .parse(Some(Scope::Symbols), "clear chart")
            .is_empty()
    );
    fixture.indicators.truncate(1);
    assert_eq!(fixture.one("clear chart").title, "Remove EMA 20");
    assert_eq!(fixture.one("remove").title, "Remove EMA 20", "once");
    assert_eq!(fixture.one("remove").hint, "On chart");
    fixture.removals_from = Some("BTC/USD 1h");
    assert_eq!(fixture.one("remove").hint, "BTC/USD 1h");
    fixture.indicators.clear();
    assert!(fixture.none("clear chart") && fixture.none("remove"));
}

#[test]
fn after_remove_the_start_of_a_name_will_do() {
    let mut fixture = Fixture::new();
    let rsi = fixture.add_plugins[0].plugin_id.clone();
    fixture.indicators =
        indicators(&[("ind.ma", "EMA 20"), ("ind.ma", "EMA 50"), (&rsi, "RSI 14")]);
    let everything = "Remove 3 indicators";
    let list = [
        "Remove EMA 20",
        "Remove EMA 50",
        "Remove RSI 14",
        everything,
    ];
    for (query, expected) in [
        // With no name it's the whole list.
        ("remove", &list[..]),
        ("remove the", &list),
        ("remove ind", &list),
        ("remove indicators", &[everything]),
        ("remove r", &["Remove RSI 14"]),
        ("remove e", &["Remove EMA 20", "Remove EMA 50"]),
        ("remove ema", &["Remove EMA 20", "Remove EMA 50"]),
        ("remove 5", &["Remove EMA 50"]),
        ("remove relative strength 1", &["Remove RSI 14"]),
        ("remove 3", &[everything]),
        ("remove 3 indicators", &[everything]),
        ("remove macd", &[]),
        ("remove chart", &[]),
    ] {
        let rows = fixture.parse(None, query);
        let titles: Vec<_> = rows.iter().map(|row| row.title.as_str()).collect();
        assert_eq!(titles, expected, "{query}");
    }
}

#[test]
fn the_name_as_typed_comes_before_the_one_it_starts() {
    let mut fixture = Fixture::new();
    fixture.indicators = indicators(&[("ind.ma", "EMA 200"), ("ind.ma", "EMA 20")]);
    let rows = fixture.parse(None, "remove ema 20");
    let titles: Vec<_> = rows.iter().map(|row| row.title.as_str()).collect();
    assert_eq!(titles, ["Remove EMA 20", "Remove EMA 200"]);
}
