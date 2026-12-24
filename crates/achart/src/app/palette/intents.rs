//! The app's market phrases (#95): the palette's [`Intents`], which turn a whole phrase into
//! the row Enter runs (the mock's SPEC §4).
//!
//! The parsers are tried in the order SPEC §4 gives them, and the first that parses wins:
//!
//! - a setting to a value (`mode dark`, `turn off live bars`, `make it dark`);
//! - an overlay on or off (`red up on`);
//! - an Add with its inputs (`add rsi 21 new pane`);
//! - a symbol at a timeframe (`btc 4h`, `gold daily`);
//! - a workspace (`open workspace swing`, `switch to swing workspace`).
//!
//! Before them comes what takes indicators off the chart (`delete the ema 50`, `clear chart`), which
//! may have a row for each that fits.
//!
//! Each reads only what the rows are built from, so a phrase names nothing the user couldn't
//! pick by hand, and the palette checks each action again as it checks a picked row.
//!
//! Alerts at a price, ratios and comparisons, and definitions need app commands that don't
//! exist yet, so those phrases parse to nothing.

use achart_core::Setting;
use achart_desktop::OVERLAYS_SETTING;
use achart_host::catalog::{Entry, EntryKind};
use achart_host::palette::PanePlace;
use achart_host::settings_schema::{Field, FieldKind};
use achart_palette::{
    AddPlugin, IntentAction, IntentContext, IntentRow, Intents, PaletteSetting, Scope,
    SettingTarget, Sources, find_timeframe_index, parse_add_inputs_for, parse_setting_value_for,
    split_words,
};

use crate::indicators::{self, Indicator};
use crate::settings_ui::catalog::format_setting;

/// The verbs that make a phrase an Add (SPEC §4: `add rsi 21`, `put rsi 21 on chart`).
const ADD_VERBS: [&str; 4] = ["add", "put", "plot", "draw"];
/// The words between an Add's verb and its plugin that say nothing (`add a rsi 21`).
const FILLERS: [&str; 3] = ["a", "an", "the"];
/// What may close an Add's phrase, which keeps the default pane.
const ON_CHART: [&[&str]; 4] = [
    &["on", "chart"],
    &["on", "the", "chart"],
    &["to", "chart"],
    &["to", "the", "chart"],
];
/// What may close a phrase that takes an indicator off.
const OFF_CHART: [&[&str]; 4] = [
    &["from", "chart"],
    &["from", "the", "chart"],
    &["off", "chart"],
    &["off", "the", "chart"],
];
/// What makes a phrase take an indicator off the chart, the longest first (SPEC §4: `remove rsi`,
/// `delete the ema 50`, `clear chart`).
const REMOVE_LEADS: [&[&str]; 6] = [
    &["get", "rid", "of"],
    &["take", "off"],
    &["remove"],
    &["delete"],
    &["drop"],
    &["clear"],
];
/// What names every indicator, after one of [`REMOVE_LEADS`]. `chart` does so only after `clear`:
/// who deletes a chart means the chart.
const EVERY_ONE: [&str; 6] = [
    "all",
    "everything",
    "indicators",
    "studies",
    "all indicators",
    "all studies",
];

/// The app's phrases, read against the sources the palette builds its rows from.
#[derive(Debug)]
pub(super) struct AppIntents<'a> {
    /// What the rows are built from.
    pub(super) sources: &'a Sources<'a>,
    /// Overlay file names a phrase can turn on or off.
    pub(super) overlays: &'a [String],
    /// The indicators on the chart, which a phrase can take off it.
    pub(super) indicators: &'a [Indicator],
    /// What tells their chart from the others in the window, if there are others.
    pub(super) removals_from: Option<&'a str>,
}

/// A parser of one kind of phrase.
type Parser<'a> = fn(&AppIntents<'a>, &[String]) -> Option<IntentRow>;

impl<'a> AppIntents<'a> {
    /// The parsers in the order SPEC §4 tries them, each with the scope whose phrases it reads.
    const PARSERS: [(Scope, Parser<'a>); 4] = [
        (Scope::Settings, Self::setting),
        (Scope::Add, Self::add),
        (Scope::Symbols, Self::symbol),
        (Scope::Workspaces, Self::workspace),
    ];
}

impl Intents for AppIntents<'_> {
    fn parse(&self, context: IntentContext<'_>) -> Vec<IntentRow> {
        let words = split_words(context.query);
        if context.scope.is_none_or(|scope| scope == Scope::Commands) {
            let removals = self.removals(&words);
            if !removals.is_empty() {
                return removals;
            }
        }
        Self::PARSERS
            .iter()
            .filter(|(scope, _)| context.scope.is_none_or(|current| current == *scope))
            .find_map(|(_, parser)| parser(self, &words))
            .into_iter()
            .collect()
    }
}

/// Whether `words`, joined by spaces, name `name`, whatever the case.
fn is_named(words: &[String], name: &str) -> bool {
    !words.is_empty() && words.join(" ").to_lowercase() == name.to_lowercase()
}

/// `words` without the leading words `lead`, compared in lowercase, if they start with them.
fn strip_lead<'a>(words: &'a [String], lead: &[&str]) -> Option<&'a [String]> {
    let starts = words.len() >= lead.len()
        && words
            .iter()
            .zip(lead)
            .all(|(word, expected)| word.to_lowercase() == *expected);
    starts.then(|| words.get(lead.len()..)).flatten()
}

/// The lead of [`REMOVE_LEADS`] that `words` start with, and the words after it.
fn split_removal(words: &[String]) -> Option<(&'static [&'static str], &[String])> {
    REMOVE_LEADS
        .iter()
        .find_map(|&lead| Some((lead, strip_lead(words, lead)?)))
}

/// Whether `query` starts as a phrase that takes an indicator off the chart. The search has the
/// commands for it only then.
pub(super) fn starts_removal(query: &str) -> bool {
    split_removal(&split_words(query)).is_some()
}

/// Whether each word of `name`, in small letters, starts a word of `text`, as `20` does of `EMA 20`.
fn starts_words(name: &str, text: &str) -> bool {
    let text = text.to_lowercase();
    name.split(' ')
        .all(|word| text.split(' ').any(|other| other.starts_with(word)))
}

/// The setting and the value of a phrase that sets one: `turn on <setting>`, `turn <setting>
/// off`, `enable <setting>`, `disable <setting>` or `<setting> <value>`.
fn split_switch(words: &[String]) -> Option<(&[String], &str)> {
    if let Some(rest) = strip_lead(words, &["turn"]) {
        return match rest {
            [switch, name @ ..] if is_switch(switch) => Some((name, switch)),
            [name @ .., switch] if is_switch(switch) => Some((name, switch)),
            _ => None,
        };
    }
    if let Some(name) = strip_lead(words, &["enable"]) {
        return Some((name, "on"));
    }
    if let Some(name) = strip_lead(words, &["disable"]) {
        return Some((name, "off"));
    }
    let (value, name) = words.split_last()?;
    Some((name, value))
}

impl AppIntents<'_> {
    /// The indicators a phrase takes off the chart: each that goes by the name it gives, or all of
    /// them. After `remove` the start of a name will do, and with none yet it's the whole list,
    /// which is what Remove indicator opens.
    fn removals(&self, words: &[String]) -> Vec<IntentRow> {
        let Some((lead, mut rest)) = split_removal(words) else {
            return Vec::new();
        };
        while let Some(more) = strip_lead(rest, &["the"]) {
            rest = more;
        }
        let name = without_chart_suffix(rest, &OFF_CHART)
            .join(" ")
            .to_lowercase();
        let every = self.remove_every();
        if EVERY_ONE.contains(&name.as_str()) || *lead == ["clear"] && name == "chart" {
            return every.into_iter().collect();
        }
        let (mut listed, others): (Vec<_>, Vec<_>) = self
            .indicators
            .iter()
            .partition(|indicator| self.names(indicator).contains(&name));
        if *lead == ["remove"] {
            let starts = |indicator: &&Indicator| {
                let mut names = self.names(indicator).into_iter();
                starts_words(&name, &indicator.name) || names.any(|text| text.starts_with(&name))
            };
            listed.extend(others.iter().copied().filter(starts));
            let several = every.filter(|_| self.indicators.len() > 1);
            // `remove 3`, of Remove 3 indicators.
            let typed = format!("remove {name}");
            let counted = several
                .clone()
                .filter(|row| row.title.to_lowercase().starts_with(&typed));
            let is_every = EVERY_ONE.iter().any(|every| every.starts_with(&name));
            if name.is_empty() || listed.is_empty() && counted.is_none() && is_every {
                listed = self.indicators.iter().collect();
                return self.removal_rows(&listed).chain(several).collect();
            }
            return self.removal_rows(&listed).chain(counted).collect();
        }
        self.removal_rows(&listed).collect()
    }

    /// The rows that each remove one of `indicators`.
    fn removal_rows(&self, indicators: &[&Indicator]) -> impl Iterator<Item = IntentRow> {
        indicators
            .iter()
            .map(|indicator| self.removal_row(indicator.command(), indicator.remove_label()))
    }

    /// The row that removes every indicator, or the only one.
    fn remove_every(&self) -> Option<IntentRow> {
        Some(match self.indicators {
            [] => return None,
            [one] => self.removal_row(one.command(), one.remove_label()),
            several => self.removal_row(
                indicators::REMOVE_LISTED.into(),
                indicators::remove_all_label(several.len()),
            ),
        })
    }

    /// The row that runs `command`, which says what it is removed from.
    fn removal_row(&self, command: String, title: String) -> IntentRow {
        IntentRow {
            id: command.clone(),
            title,
            hint: self.removals_from.unwrap_or("On chart").into(),
            action: IntentAction::RunAppCommand {
                command,
                arguments: None,
            },
        }
    }

    /// What `indicator` goes by, in small letters: `ema 20`, `ema`, `moving average` and `ma`, the
    /// last three with its length after them too.
    fn names(&self, indicator: &Indicator) -> Vec<String> {
        let title = indicator.name.to_lowercase();
        let (short, length) = title.rsplit_once(' ').unwrap_or((&title, ""));
        let mut plugins = self.sources.add_plugins.iter();
        let plugin = plugins.find(|plugin| plugin.plugin_id == indicator.plugin);
        let others = plugin.into_iter().flat_map(|plugin| {
            let aliases = plugin.aliases.iter();
            aliases
                .chain([&plugin.name])
                .map(|name| name.to_lowercase())
        });
        let names = others.chain([short.to_owned()]);
        names
            .flat_map(|name| [format!("{name} {length}").trim_end().to_owned(), name])
            .collect()
    }

    /// A setting to a value, as [`split_switch`] reads it, or `make it <choice>` for the one
    /// setting with that choice. Two settings the phrase could set leave it unread, as two
    /// with the choice do, and with none it may turn an overlay on or off.
    fn setting(&self, words: &[String]) -> Option<IntentRow> {
        if let Some([value]) = strip_lead(words, &["make", "it"]) {
            return self.setting_with_choice(value);
        }
        let (name, value) = split_switch(words)?;
        let mut rows = self
            .settable()
            .filter(|setting| {
                is_named(name, &setting.field.label) || is_named(name, &setting.field.name)
            })
            .filter_map(|setting| setting_row(setting, value));
        match (rows.next(), rows.next()) {
            (Some(row), None) => Some(row),
            (Some(_), Some(_)) => None,
            (None, _) => self.overlay(name, value),
        }
    }

    /// An overlay on or off, such as the user's own `quiet grid on`: the app's Overlay order
    /// with the overlay `name` names added last or taken out. One already as asked parses to
    /// nothing. The bundled overlays are switches of their own, which [`Self::setting`] reads.
    fn overlay(&self, name: &[String], value: &str) -> Option<IntentRow> {
        let on = match value.to_lowercase().as_str() {
            "on" => true,
            "off" => false,
            _ => return None,
        };
        let wanted = name.join("-").to_lowercase();
        let overlay = self
            .overlays
            .iter()
            .find(|overlay| overlay.to_lowercase() == wanted)?;
        let setting = self.settable().find(|setting| {
            setting.target == SettingTarget::App && setting.field.name == OVERLAYS_SETTING
        })?;
        let Setting::Str(current) = &setting.current else {
            return None;
        };
        let mut overlays: Vec<&str> = current.split_whitespace().collect();
        let had = overlays.contains(&overlay.as_str());
        if had == on {
            return None;
        }
        if on {
            overlays.push(overlay);
        } else {
            overlays.retain(|listed| listed != overlay);
        }
        let label = overlay.replace('-', " ");
        let label = capitalised(&label);
        Some(IntentRow {
            id: "set".into(),
            title: format!("{label} {}", if on { "on" } else { "off" }),
            hint: setting.field.label.clone(),
            action: IntentAction::SetSetting {
                node: None,
                field: OVERLAYS_SETTING.into(),
                value: Setting::Str(overlays.join(" ")),
            },
        })
    }

    /// The one setting with a choice named `value` (`make it dark`), set to it.
    fn setting_with_choice(&self, value: &str) -> Option<IntentRow> {
        let mut found = self.settable().filter(|setting| {
            matches!(setting.field.kind, FieldKind::Choice { .. })
                && parse_value(setting, value).is_some()
        });
        let setting = found.next()?;
        // Two settings that both offer the choice leave the phrase unread.
        found
            .next()
            .is_none()
            .then(|| setting_row(setting, value))?
    }

    /// The settings an intent may set: the app's and the chart's nodes'.
    fn settable(&self) -> impl Iterator<Item = &PaletteSetting> {
        self.sources.settings.iter().filter(|setting| {
            matches!(
                setting.target,
                SettingTarget::App | SettingTarget::Node { .. }
            )
        })
    }

    /// An Add with its verb, `add rsi 21 new pane`: the plugin whose name or alias the words
    /// after the verb start with, and inputs from the rest.
    fn add(&self, words: &[String]) -> Option<IntentRow> {
        let (verb, mut rest) = words.split_first()?;
        if !ADD_VERBS.contains(&verb.to_lowercase().as_str()) {
            return None;
        }
        while let Some((first, more)) = rest.split_first()
            && FILLERS.contains(&first.to_lowercase().as_str())
        {
            rest = more;
        }
        let rest = without_chart_suffix(rest, &ON_CHART);
        let (plugin, arguments) = (1..=rest.len()).rev().find_map(|length| {
            let (name, arguments) = rest.split_at(length);
            self.add_plugin(name).map(|plugin| (plugin, arguments))
        })?;
        let parsed = parse_add_inputs_for(
            &plugin.schema,
            arguments,
            plugin.default_place,
            Some(&plugin.plugin_id),
        )?;
        let values: Vec<&str> = arguments
            .iter()
            .map(String::as_str)
            .take_while(|word| !is_pane_word(word))
            .collect();
        let title = std::iter::once(plugin.name.as_str())
            .chain(values)
            .collect::<Vec<_>>()
            .join(" ");
        Some(IntentRow {
            id: "add".into(),
            title: format!("Add {title}"),
            hint: match parsed.place {
                PanePlace::Price => "On price",
                PanePlace::New => "New pane",
            }
            .into(),
            action: IntentAction::AddPlugin {
                plugin: plugin.plugin_id.clone(),
                inputs: parsed.inputs,
                place: parsed.place,
            },
        })
    }

    /// The plugin an Add row adds whose name or one of whose aliases `words` are.
    fn add_plugin(&self, words: &[String]) -> Option<&AddPlugin> {
        self.sources.add_plugins.iter().find(|plugin| {
            is_named(words, &plugin.name)
                || plugin.aliases.iter().any(|alias| is_named(words, alias))
        })
    }

    /// A symbol at a timeframe, `btc 4h` or `gold 4 hours`: the first listed entry the symbol
    /// names that the source offers in that timeframe.
    fn symbol(&self, words: &[String]) -> Option<IntentRow> {
        let (symbol, timeframe) = words.split_first()?;
        let timeframe = timeframe_token(timeframe)?;
        self.sources.catalog_entries.iter().find_map(|listed| {
            if !symbol_names(symbol, &listed.entry) {
                return None;
            }
            let index = find_timeframe_index(&listed.entry.timeframes, &timeframe)?;
            let timeframe = listed.entry.timeframes.get(index)?.chart_timeframe();
            let hint = if listed.entry.detail.is_empty() {
                listed.plugin_name.clone()
            } else {
                listed.entry.detail.clone()
            };
            Some(IntentRow {
                id: "open".into(),
                title: format!("{} · {timeframe}", listed.entry.title),
                hint,
                action: IntentAction::OpenSymbol {
                    plugin: listed.plugin_id.clone(),
                    entry_id: listed.entry.id.clone(),
                    timeframe: Some(timeframe),
                },
            })
        })
    }

    /// A workspace by its name, `open workspace swing` or `switch to swing workspace`. The
    /// one open now isn't one to switch to.
    fn workspace(&self, words: &[String]) -> Option<IntentRow> {
        let rest = [&["open"][..], &["switch", "to"], &["go", "to"]]
            .iter()
            .find_map(|lead| strip_lead(words, lead))
            .unwrap_or(words);
        let name = strip_lead(rest, &["workspace"]).or_else(|| {
            let (last, name) = rest.split_last()?;
            (last.to_lowercase() == "workspace").then_some(name)
        })?;
        let workspace = self
            .sources
            .workspaces
            .iter()
            .find(|workspace| !workspace.current && is_named(name, &workspace.name))?;
        Some(IntentRow {
            id: "workspace".into(),
            title: format!("Switch to {}", workspace.name),
            hint: "Workspace".into(),
            action: IntentAction::OpenWorkspace {
                folder: workspace.folder.clone(),
            },
        })
    }
}

/// `text` with its first letter in capitals, as a label starts: `Red up`.
fn capitalised(text: &str) -> String {
    let mut characters = text.chars();
    characters.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(characters).collect()
    })
}

/// Whether `word` turns a switch on or off.
fn is_switch(word: &str) -> bool {
    matches!(word.to_lowercase().as_str(), "on" | "off")
}

/// `value` as `setting`'s field reads it, if it reads it.
fn parse_value(setting: &PaletteSetting, value: &str) -> Option<Setting> {
    let plugin = match &setting.target {
        SettingTarget::App => None,
        SettingTarget::Node { plugin_id, .. }
        | SettingTarget::Series { plugin_id, .. }
        | SettingTarget::Defaults { plugin_id, .. } => Some(plugin_id.as_str()),
    };
    parse_setting_value_for(&setting.field, value, Some(&setting.current), plugin)
}

/// The row that sets `setting` to `value`, if its field reads it.
fn setting_row(setting: &PaletteSetting, value: &str) -> Option<IntentRow> {
    let parsed = parse_value(setting, value)?;
    let node = match &setting.target {
        SettingTarget::Node { node, .. } => Some(*node),
        SettingTarget::App | SettingTarget::Series { .. } | SettingTarget::Defaults { .. } => None,
    };
    let hint = match &setting.target {
        SettingTarget::Node { node_name, .. } => node_name.clone(),
        SettingTarget::App | SettingTarget::Series { .. } | SettingTarget::Defaults { .. } => {
            setting.group_label.clone()
        }
    };
    Some(IntentRow {
        id: "set".into(),
        title: format!(
            "{} {}",
            setting.field.label,
            value_text(&setting.field, &parsed)
        ),
        hint,
        action: IntentAction::SetSetting {
            node,
            field: setting.field.name.clone(),
            value: parsed,
        },
    })
}

/// `value` as a setting row's title shows it: a switch as on or off, as the mock does, and
/// anything else as the settings screen writes it.
fn value_text(field: &Field, value: &Setting) -> String {
    match value {
        Setting::Bool(on) => if *on { "on" } else { "off" }.into(),
        other @ (Setting::Int(_) | Setting::F64(_) | Setting::Str(_)) => {
            format_setting(field, other)
        }
    }
}

/// `words` without the closing words of `suffixes` that they end in, if any, which say nothing.
fn without_chart_suffix<'a>(words: &'a [String], suffixes: &[&[&str]]) -> &'a [String] {
    for suffix in suffixes {
        if let Some(start) = words.len().checked_sub(suffix.len())
            && let Some(tail) = words.get(start..)
            && strip_lead(tail, suffix).is_some()
        {
            return words.get(..start).unwrap_or_default();
        }
    }
    words
}

/// Whether `word` starts the pane an Add names, such as `new pane` or `in a new pane`, which
/// a row's title leaves out since its hint says it.
fn is_pane_word(word: &str) -> bool {
    matches!(
        word.to_lowercase().as_str(),
        "new" | "price" | "pane" | "in" | "on" | "own"
    )
}

/// The timeframe `words` name, as a chart names it, such as `4h`, `1d` or `1M` (SPEC §4): a
/// count and its unit in one word or two, or `daily`, `weekly` or `monthly`. A bare number is
/// never a timeframe, and only a lone `M` means months.
pub(super) fn timeframe_token(words: &[String]) -> Option<String> {
    let (count, unit) = match words {
        [word] => match word.to_lowercase().as_str() {
            "daily" => return Some("1d".into()),
            "weekly" => return Some("1w".into()),
            "monthly" => return Some("1M".into()),
            _ => {
                let digits = word.find(|c: char| !c.is_ascii_digit())?;
                word.split_at(digits)
            }
        },
        [count, unit] => (count.as_str(), unit.as_str()),
        _ => return None,
    };
    if count.is_empty() || !count.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let count: u32 = count.parse().ok().filter(|&count| count > 0)?;
    let unit = match unit {
        "m" => 'm',
        "M" => 'M',
        _ => match unit.to_lowercase().as_str() {
            "min" | "mins" | "minute" | "minutes" => 'm',
            "mo" | "mon" | "month" | "months" => 'M',
            "h" | "hr" | "hrs" | "hour" | "hours" => 'h',
            "d" | "day" | "days" => 'd',
            "w" | "wk" | "week" | "weeks" => 'w',
            _ => return None,
        },
    };
    Some(format!("{count}{unit}"))
}

/// Whether `word` names `entry`: its id, its symbol, its title, or its title without the `/`
/// of a pair or before it, whatever the case (`btc` names `BTC/USD`).
fn symbol_names(word: &str, entry: &Entry) -> bool {
    let word = word.to_lowercase();
    let title = entry.title.to_lowercase();
    let base = title.split('/').next().unwrap_or_default();
    let symbol = match &entry.kind {
        EntryKind::Symbol(symbol) => symbol.to_lowercase(),
        EntryKind::File | EntryKind::Metric => String::new(),
    };
    [
        entry.id.to_lowercase(),
        symbol,
        title.replace('/', ""),
        base.to_owned(),
        title.clone(),
    ]
    .contains(&word)
}

#[cfg(test)]
mod tests;
