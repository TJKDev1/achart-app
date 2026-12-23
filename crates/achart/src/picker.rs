//! The source picker: lists the installed sources with a catalog, searches and pages each one's
//! entries, and hands the entry the user picks to the app to open (engine ADR 0067).
//!
//! The picker opens on the chart that has the keyboard, at the tab of the source that chart
//! shows, or the first source. It starts that source's catalog and those of the first
//! [`MAX_PINNED_STARTED`] sources the user pinned, which load their first pages, and the
//! catalog of each source the user moves to; closing the picker stops them all. Pinned tabs
//! come first, in pin order. The app's `pin` command (Primary+P) and a secondary click on a tab
//! pin or unpin it; the pins are an app setting no settings page shows, [`PINNED`], and a
//! plugin the user removes loses its pin ([`unpin`]). What the user types goes to the catalog
//! of the tab they are on at the first step that passes without a key, so a burst of keys sends
//! one query; another tab is asked for it when the user moves there.
//! Each request asks for [`PAGE`] entries, and the next page is asked for as the highlight
//! nears the end of the list. A catalog that stopped, such as one that trapped, starts again
//! with the next request.
//! The engine reads no clock, so the app keeps the time: a page not answered in [`TIMEOUT`]
//! shows as Unavailable, and its answer is dropped if it comes later.
//!
//! When a catalog answers Denied after the host refused one of its calls for want of a
//! permission ([`Host::catalog_refused_permissions`]), the status line names what it needs,
//! such as Needs network, beside the source's message, with a Review control, which opens the
//! permission prompt for the plugin as the plugin manager's Review does (engine ADR 0067,
//! ADR 0059). Enter opens it too when nothing is listed. A Denied with no such refusal is only
//! the source's word, so the line shows Not allowed and its message, with no Review. A bundled
//! plugin's grants come from the bundled table, so it gets no Review either. Once a review
//! changes the grants, the app applies them at once and the host starts the catalog again
//! ([`Picker::regranted`]), which the picker asks for the query's first page again.
//!
//! The model here talks to the host and acts on input; [`draw`] lays it out from a [`View`].
//! The model draws nothing, so the layout can move to an `achart-ui` panel (engine #300, #303)
//! without changing it.

use std::cmp::Ordering;

use achart_core::{ChartId, Timestamp};
use achart_desktop::{CatalogRestart, Host, Preferences, PreferencesError, WindowKey};
use achart_draw::input::{
    Button, Input, Key, KeyEvent, KeyState, NamedKey, PointerAction, WheelDelta,
};
use achart_host::catalog::{
    CatalogAnswer, CatalogRequest, Entry, MAX_QUERY_BYTES, Page, Problem, SERVICE,
};
use achart_host::manifest::Permission;
use achart_host::settings_schema::{StaticField, StaticGroup, StaticSettingsSchema, ToSchema};
use achart_host::{Reply, VersionRange, check_entry};

use crate::bundled;
use crate::charts::{Picked, your_defaults};
use crate::installed::is_bundled;
use crate::picker::draw::Surface;
use crate::preferences;
use crate::report;

pub(crate) mod draw;
pub(crate) mod linked;

/// The versions of `source.catalog` the picker reads.
const RANGE: &str = "^0.1";
/// How many entries each request asks for.
pub(crate) const PAGE: u32 = 50;
/// How long the picker waits for a page before it shows the source as Unavailable: 10 seconds,
/// in nanoseconds.
pub(crate) const TIMEOUT: i64 = 10_000_000_000;
/// How long a notice, such as why an entry didn't open, stays: 5 seconds, in nanoseconds.
pub(crate) const NOTICE_FOR: i64 = 5_000_000_000;
/// The picker asks for the next page once the highlight is this many rows from the end.
const MORE_WITHIN: usize = 10;
/// How many rows a notch of the mouse wheel moves the highlight.
const ROWS_PER_NOTCH: f32 = 3.0;
/// The most pinned catalogs the picker starts when it opens. Each runs a plugin instance and
/// may reach the network, so a long list of pins doesn't start them all at once; the rest
/// start when the user moves to their tabs.
pub(crate) const MAX_PINNED_STARTED: usize = 4;

/// The app setting that holds the pinned sources: their plugin ids, in pin order, between
/// spaces.
pub(crate) const PINNED: &str = "picker.pinned";
/// The picker's app settings. The app doesn't pass them to the settings pages: the pins are
/// plugin ids, which users never see (SETTINGS.md §1), and are changed in the picker.
pub(crate) const PICKER_STATE: StaticSettingsSchema =
    StaticSettingsSchema::new(&[StaticGroup::inputs(
        "Source picker",
        &[StaticField::text(PINNED, "Pinned sources", "")],
    )]);

/// The picker while it's open.
#[derive(Debug)]
pub(crate) struct Picker {
    /// The window it shows in, and the chart of its layout it opens entries on.
    pub(crate) window: WindowKey,
    pub(crate) chart: ChartId,
    /// A tab for each plugin whose catalog it lists: the pinned ones first, in pin order, then
    /// the rest in the order of their ids.
    tabs: Vec<Tab>,
    /// The tab the user is on, an index into `tabs`.
    source: usize,
    /// What the user typed, which a tab's list is asked for when the user is on it.
    query: String,
    /// The plugins the user pinned, in pin order, as the app setting [`PINNED`] holds them.
    /// A plugin that isn't loaded keeps its pin.
    pinned: Vec<String>,
    /// Whether the user typed since the last step. The query goes out at the first step after
    /// the user stops typing.
    typing: bool,
    /// A notice the picker shows for [`NOTICE_FOR`], and when it first showed.
    notice: Option<(Shown, Option<Timestamp>)>,
    /// Whether anything shown changed since [`take_changed`](Self::take_changed).
    changed: bool,
    /// The query the entries [`listed`](Self::listed) are for: the one [`ask`](Self::ask) last
    /// sent, or `None` once [`stop_asking`](Self::stop_asking) asked nothing.
    listing: Option<String>,
}

/// A source's tab: its catalog's list for one query, and where the user is in it.
#[derive(Debug)]
pub(crate) struct Tab {
    pub(crate) plugin: String,
    /// Whether the app bundles the plugin, so its grants come from the bundled table and the
    /// user can't review them.
    bundled: bool,
    /// Whether its catalog was started since the picker opened.
    started: bool,
    /// The query `rows` are for.
    query: String,
    rows: Vec<Row>,
    /// The cursor of the next page, or `None` once the last page came.
    next: Option<Vec<u8>>,
    /// The request a reply is awaited for.
    asking: Option<Asking>,
    /// The request to send at the next step.
    wanted: Option<Wanted>,
    /// What went wrong with the last request, if anything.
    problem: Option<Failure>,
    /// The highlighted row, and the first row shown.
    highlight: usize,
    top: usize,
}

/// What went wrong with a tab's last request.
#[derive(Clone, Debug)]
struct Failure {
    shown: Shown,
    /// Whether the catalog answered Denied after the host refused one of its calls for want of
    /// a permission, so a review of the plugin's grants may help.
    refused: bool,
}

/// An entry the picker lists.
#[derive(Clone, Debug)]
pub(crate) struct Row {
    pub(crate) entry: Entry,
    /// The timeframe chosen for it, by its index in the entry's.
    pub(crate) timeframe: usize,
    /// Whether its values fail the plugin's settings schema, so it can't be opened.
    pub(crate) invalid: bool,
}

/// A request the picker sent and waits for.
#[derive(Debug)]
struct Asking {
    reply: Reply,
    request: CatalogRequest,
    /// When it went out.
    sent: Timestamp,
}

/// Which page to ask for.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Wanted {
    /// The first page of this query, in place of what's listed. The query travels with the
    /// request, so a send never reads text typed after it was queued.
    First(String),
    /// The page after the last one listed.
    More,
}

/// A label and, if there is one, the words that came with it, such as a source's message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Shown {
    pub(crate) label: &'static str,
    pub(crate) detail: String,
}

/// What the app does after the picker took an input.
#[derive(Debug, PartialEq)]
pub(crate) enum Response {
    /// Nothing more; the bool says whether the window should draw again.
    Redraw(bool),
    /// Close the picker.
    Close,
    /// Open the entry, then close the picker.
    Open(Box<Picked>),
    /// Open the permission prompt for the installed plugin with this id, over the picker, as
    /// the plugin manager's Review does (engine ADR 0059).
    Review(String),
}

/// What [`draw`] draws: a snapshot of the picker.
#[derive(Debug)]
pub(crate) struct View<'a> {
    /// The tabs, in order.
    pub(crate) tabs: &'a [Tab],
    /// How many of the first tabs are pinned.
    pub(crate) pinned: usize,
    pub(crate) source: usize,
    pub(crate) query: &'a str,
    pub(crate) rows: &'a [Row],
    pub(crate) highlight: usize,
    pub(crate) top: usize,
    /// What the line under the rows says, if anything.
    pub(crate) status: Option<Shown>,
    /// Whether the status line ends with the Review control, which opens the review of the
    /// source's grants.
    pub(crate) review: bool,
}

/// The plugins that provide `source.catalog` in a version the picker reads, in the order of
/// their ids.
pub(crate) fn sources(host: &Host) -> Vec<String> {
    let Ok(range) = VersionRange::parse(RANGE) else {
        return Vec::new();
    };
    host.bus()
        .providers(SERVICE)
        .into_iter()
        .filter(|provider| range.contains(provider.version))
        .map(|provider| provider.plugin)
        .collect()
}

/// Whether the plugin `id` is a source: one with a catalog to pick from, or bundled as one.
pub(crate) fn is_source(host: &Host, id: &str) -> bool {
    bundled::SOURCES.contains(&id) || sources(host).iter().any(|source| source == id)
}

/// The plugins pinned in `preferences`, in pin order.
pub(crate) fn read_pins(preferences: &Preferences) -> Vec<String> {
    let settings = preferences.app(&PICKER_STATE.to_schema());
    let mut pinned: Vec<String> = Vec::new();
    for plugin in settings.str(PINNED).unwrap_or_default().split_whitespace() {
        if !pinned.iter().any(|seen| seen == plugin) {
            pinned.push(plugin.to_owned());
        }
    }
    pinned
}

/// Saves `pinned` in `preferences`, in pin order, and nothing else: no pins take the setting
/// out of the file.
///
/// # Errors
///
/// If the preferences file can't be written. The pins stay as they were.
fn save_pins(preferences: &mut Preferences, pinned: &[String]) -> Result<(), PreferencesError> {
    if pinned.is_empty() {
        return preferences.reset_app_value(PINNED);
    }
    preferences.set_app_value(&PICKER_STATE.to_schema(), PINNED, pinned.join(" "))
}

/// `pinned` with `plugin` pinned after the others, or unpinned if it was pinned.
fn toggled(pinned: &[String], plugin: &str) -> Vec<String> {
    if pinned.iter().any(|pin| pin == plugin) {
        pinned
            .iter()
            .filter(|pin| *pin != plugin)
            .cloned()
            .collect()
    } else {
        let mut pinned = pinned.to_vec();
        pinned.push(plugin.to_owned());
        pinned
    }
}

/// Pins `plugin` after the pinned sources in `preferences`, or unpins it, as the picker's pin
/// does, for the command palette's source tabs.
///
/// # Errors
///
/// If the preferences file can't be written. The pins stay as they were.
pub(crate) fn toggle_pin_in(
    preferences: &mut Preferences,
    plugin: &str,
) -> Result<(), PreferencesError> {
    save_pins(preferences, &toggled(&read_pins(preferences), plugin))
}

/// Takes `plugin`'s pin out of `preferences`, as when the user removes the plugin, which then
/// has no tab to unpin it from. Writes nothing if it isn't pinned.
///
/// # Errors
///
/// If the preferences file can't be written. The pins stay as they were.
pub(crate) fn unpin(preferences: &mut Preferences, plugin: &str) -> Result<(), PreferencesError> {
    let pins = read_pins(preferences);
    if !pins.iter().any(|pin| pin == plugin) {
        return Ok(());
    }
    let kept: Vec<String> = pins.into_iter().filter(|pin| pin != plugin).collect();
    save_pins(preferences, &kept)
}

/// `message` with what would change how a line of text reads taken out: control characters,
/// line breaks among them, and the bidirectional marks, embeddings, overrides and isolates
/// (U+061C, U+200E, U+200F, U+202A to U+202E, U+2066 to U+2069). A source's message is shown
/// on one line beside the app's controls, so it mustn't break the line or reorder what's
/// drawn around it. A line break or tab becomes a space.
pub(crate) fn plain(message: &str) -> String {
    message
        .chars()
        .filter_map(|character| match character {
            '\n' | '\r' | '\t' => Some(' '),
            '\u{061C}'
            | '\u{200E}'
            | '\u{200F}'
            | '\u{202A}'..='\u{202E}'
            | '\u{2066}'..='\u{2069}' => None,
            other if other.is_control() => None,
            other => Some(other),
        })
        .collect()
}

impl Picker {
    /// Opens the picker in `window` on its chart `chart`, at the tab of `current`, the plugin
    /// of the source the chart shows, if it has a catalog. Starts that catalog and those of the
    /// first [`MAX_PINNED_STARTED`] pinned sources.
    pub(crate) fn open(
        host: &mut Host,
        window: WindowKey,
        chart: ChartId,
        current: Option<&str>,
    ) -> Self {
        let mut picker = Self::catalogs_only(host, window, chart);
        picker.changed = true;
        picker.source = current
            .and_then(|plugin| picker.tabs.iter().position(|tab| tab.plugin == plugin))
            .unwrap_or(0);
        picker.start(host, picker.source, String::new());
        let current = picker.source;
        let pinned = picker.pinned_tabs().min(MAX_PINNED_STARTED);
        for index in (0..pinned).filter(|&index| index != current) {
            picker.start(host, index, String::new());
        }
        picker
    }

    /// The picker's catalogs alone, for the command palette's symbols: a tab for each source,
    /// in the picker's order, with none started. [`ask`](Self::ask) starts them.
    pub(crate) fn catalogs_only(host: &Host, window: WindowKey, chart: ChartId) -> Self {
        let table = bundled::table();
        let tabs = sources(host)
            .into_iter()
            .map(|plugin| Tab::new(is_bundled(&plugin, &table), plugin))
            .collect();
        let mut picker = Self {
            window,
            chart,
            tabs,
            source: 0,
            query: String::new(),
            pinned: read_pins(preferences::of(host)),
            typing: false,
            notice: None,
            changed: false,
            listing: None,
        };
        picker.order();
        picker
    }

    /// The sources the picker opens with for the source `current`: its tab, or the first, and
    /// the first [`MAX_PINNED_STARTED`] pinned ones, in tab order.
    pub(crate) fn opening_sources(&self, current: Option<&str>) -> Vec<String> {
        let at = current
            .and_then(|plugin| self.tabs.iter().position(|tab| tab.plugin == plugin))
            .unwrap_or(0);
        let pinned = self.pinned_tabs().min(MAX_PINNED_STARTED);
        self.tabs
            .iter()
            .enumerate()
            .filter(|&(index, _)| index == at || index < pinned)
            .map(|(_, tab)| tab.plugin.clone())
            .collect()
    }

    /// Asks the catalogs of `plugins` for the first page of `query` once the user stops
    /// typing, starting those whose catalog isn't running, so one that doesn't start waits for
    /// nothing. Every other tab drops the request it was to send and the one out, whose late
    /// answer would ask for its next page, so it never gets text meant for another, and keeps
    /// its list, which
    /// [`listed`](Self::listed) leaves out, since it's for another query.
    pub(crate) fn ask(&mut self, host: &mut Host, query: &str, plugins: &[String]) {
        self.listing = Some(query.to_owned());
        for index in 0..self.tabs.len() {
            let Some(tab) = self.tabs.get_mut(index) else {
                continue;
            };
            let open = host.open_catalogs().any(|open| open == tab.plugin);
            if !plugins.contains(&tab.plugin) {
                tab.drop_requests();
            } else if open {
                tab.asking = None;
                tab.problem = None;
                tab.wanted = Some(Wanted::First(query.to_owned()));
            } else {
                self.start(host, index, query.to_owned());
            }
        }
        self.typing = true;
        self.changed = true;
    }

    /// Drops every request the tabs were to send or have out, and lists nothing, for a query
    /// no catalog may read.
    pub(crate) fn stop_asking(&mut self) {
        for tab in &mut self.tabs {
            tab.drop_requests();
        }
        self.listing = None;
        self.changed = true;
    }

    /// The entries listed for the query, each with its source and whether the app bundles it,
    /// in tab order. An entry whose values fail its source's settings schema is left out, since
    /// it can't be opened.
    pub(crate) fn listed(&self) -> impl Iterator<Item = (&str, bool, &Row)> {
        self.tabs
            .iter()
            .filter(|tab| tab.started && self.listing.as_ref() == Some(&tab.query))
            .flat_map(|tab| {
                tab.rows
                    .iter()
                    .filter(|row| !row.invalid)
                    .map(|row| (tab.plugin.as_str(), tab.bundled, row))
            })
    }

    /// Each source's plugin, in tab order, with whether the user pinned it: the pinned ones
    /// first, in pin order, as the picker's tabs are.
    pub(crate) fn source_tabs(&self) -> impl Iterator<Item = (&str, bool)> {
        self.tabs
            .iter()
            .map(|tab| (tab.plugin.as_str(), self.pinned.contains(&tab.plugin)))
    }

    /// The sources asked for a page that hasn't come yet.
    pub(crate) fn loading(&self) -> Vec<String> {
        self.tabs
            .iter()
            .filter(|tab| tab.asking.is_some() || tab.wanted.is_some())
            .map(|tab| tab.plugin.clone())
            .collect()
    }

    /// The entry `entry_id` that `plugin` listed for the query, to open in `timeframe`, by its
    /// index in the entry's, or its first, as the picker opens it.
    pub(crate) fn picked(
        &self,
        plugin: &str,
        entry_id: &str,
        timeframe: Option<usize>,
    ) -> Option<Picked> {
        let (_, _, row) = self
            .listed()
            .find(|(source, _, row)| *source == plugin && row.entry.id == entry_id)?;
        let timeframe = (!row.entry.timeframes.is_empty()).then(|| timeframe.unwrap_or(0));
        Some(Picked {
            plugin: plugin.to_owned(),
            entry: row.entry.clone(),
            timeframe,
            window: self.window,
            chart: self.chart,
        })
    }

    /// Puts the pinned tabs first, in pin order, and the rest in the order of their ids,
    /// keeping the user on the tab they are on.
    fn order(&mut self) {
        let current = self.plugin().map(str::to_owned);
        let pinned = &self.pinned;
        self.tabs.sort_by(|a, b| {
            let rank = |tab: &Tab| pinned.iter().position(|plugin| *plugin == tab.plugin);
            match (rank(a), rank(b)) {
                (Some(a), Some(b)) => a.cmp(&b),
                (Some(_), None) => Ordering::Less,
                (None, Some(_)) => Ordering::Greater,
                (None, None) => a.plugin.cmp(&b.plugin),
            }
        });
        if let Some(current) = current {
            self.source = self
                .tabs
                .iter()
                .position(|tab| tab.plugin == current)
                .unwrap_or(0);
        }
    }

    /// How many of the first tabs are pinned.
    fn pinned_tabs(&self) -> usize {
        self.tabs
            .iter()
            .take_while(|tab| self.pinned.contains(&tab.plugin))
            .count()
    }

    fn tab(&self) -> Option<&Tab> {
        self.tabs.get(self.source)
    }

    fn tab_mut(&mut self) -> Option<&mut Tab> {
        self.tabs.get_mut(self.source)
    }

    /// The plugin of the tab the user is on.
    fn plugin(&self) -> Option<&str> {
        self.tab().map(|tab| tab.plugin.as_str())
    }

    /// Starts the catalog of the tab `index`, and asks it for the first page of `query`.
    fn start(&mut self, host: &mut Host, index: usize, query: String) {
        self.changed = true;
        let Some(tab) = self.tabs.get_mut(index) else {
            return;
        };
        tab.clear(query.clone());
        tab.started = true;
        let yours = your_defaults(host, &tab.plugin);
        match host.open_catalog(&tab.plugin, yours.as_your_defaults()) {
            Ok(()) => tab.wanted = Some(Wanted::First(query)),
            Err(error) => {
                report(&format!(
                    "couldn't start the catalog of {}: {error}",
                    tab.plugin
                ));
                tab.problem = Some(Failure::new("Didn't start"));
            }
        }
    }

    /// A catalog may answer only its newest request. Requeue outstanding pages
    /// before the linked charts use the catalogs, in case the picker stays open.
    pub(crate) fn pause(&mut self) {
        for tab in &mut self.tabs {
            let Some(asking) = tab.asking.take() else {
                continue;
            };
            let page = if asking.request.after.is_some() {
                Wanted::More
            } else {
                Wanted::First(asking.request.query)
            };
            tab.wanted.get_or_insert(page);
        }
        self.notice("Loading");
    }

    /// Resume browsing after the user interrupts a linked symbol search.
    pub(crate) fn resume(&mut self) {
        self.notice = None;
        self.changed = true;
    }

    /// Sends the requests the tabs want, steps the catalogs at `now`, takes their answers, and
    /// gives up on a request that waited [`TIMEOUT`].
    pub(crate) fn step(&mut self, host: &mut Host, now: Timestamp) {
        // A query the user is still typing waits for a step without keys.
        let typed = std::mem::take(&mut self.typing);
        if !typed {
            for index in 0..self.tabs.len() {
                self.send(host, index, now);
            }
        }
        for failed in host.step_catalogs(now) {
            report(&format!(
                "the catalog of {} stopped: {}",
                failed.plugin, failed.error
            ));
        }
        for index in 0..self.tabs.len() {
            self.receive(host, index, now);
        }
        if let Some((_, shown_at)) = &mut self.notice {
            match shown_at {
                None => *shown_at = Some(now),
                Some(at) if now.0.saturating_sub(at.0) >= NOTICE_FOR => {
                    self.notice = None;
                    self.changed = true;
                }
                Some(_) => {}
            }
        }
    }

    /// Sends the page the tab `index` wants to its catalog, sent at `now`. A first page is of
    /// the query queued with it and clears the list; a later one is of the query the list is
    /// for. A catalog that stopped, such as one that trapped, starts again first, asked for the
    /// same query.
    fn send(&mut self, host: &mut Host, index: usize, now: Timestamp) {
        let Some(tab) = self.tabs.get(index) else {
            return;
        };
        let again = match &tab.wanted {
            None => return,
            Some(Wanted::First(query)) => query.clone(),
            Some(Wanted::More) => tab.query.clone(),
        };
        if !host.open_catalogs().any(|open| open == tab.plugin) {
            self.start(host, index, again);
        }
        let Some(tab) = self.tabs.get_mut(index) else {
            return;
        };
        let Some(wanted) = tab.wanted.clone() else {
            return;
        };
        let first = matches!(wanted, Wanted::First(_));
        let (query, after) = match wanted {
            Wanted::First(query) => (query, None),
            Wanted::More => {
                let Some(cursor) = &tab.next else {
                    tab.wanted = None;
                    return;
                };
                (tab.query.clone(), Some(cursor.clone()))
            }
        };
        let request = CatalogRequest {
            query,
            after,
            limit: PAGE,
        };
        let bytes = match request.encode() {
            Ok(bytes) => bytes,
            Err(error) => {
                report(&format!("couldn't ask {} for entries: {error}", tab.plugin));
                tab.wanted = None;
                return;
            }
        };
        // A full bus leaves the request wanted, for the next step.
        if let Ok(reply) = host.bus().call_catalog(&tab.plugin, SERVICE, bytes) {
            if first {
                tab.clear(request.query.clone());
            }
            tab.problem = None;
            tab.asking = Some(Asking {
                reply,
                request,
                sent: now,
            });
            tab.wanted = None;
            self.changed = true;
        }
    }

    /// Takes the answer to the tab `index`'s request out, or gives up on it if it waited
    /// [`TIMEOUT`] at `now`.
    ///
    /// A Denied shows the first permission the host refused the catalog, such as Needs
    /// storage, or Not allowed when the host refused nothing.
    fn receive(&mut self, host: &Host, index: usize, now: Timestamp) {
        let Some(tab) = self.tabs.get_mut(index) else {
            return;
        };
        let Some(asking) = &tab.asking else {
            return;
        };
        let Some(answer) = asking.reply.take() else {
            if now.0.saturating_sub(asking.sent.0) >= TIMEOUT {
                // Dropping the reply drops an answer that comes later.
                tab.asking = None;
                tab.problem = Some(Failure::new("Unavailable"));
                self.changed = true;
            }
            return;
        };
        let request = asking.request.clone();
        tab.asking = None;
        self.changed = true;
        let page = answer.map_err(|error| error.message).and_then(|delivered| {
            CatalogAnswer::decode(&delivered.message).map_err(|error| error.to_string())
        });
        match page {
            Ok(CatalogAnswer::Page(page)) => match page.check_limit(&request) {
                Ok(()) => tab.list(host, page),
                Err(error) => tab.failed(&error.to_string()),
            },
            Ok(CatalogAnswer::Problem { problem, message }) => {
                let refused = match problem {
                    Problem::Denied => host.catalog_refused_permissions(&tab.plugin),
                    Problem::Unavailable | Problem::Failed => Vec::new(),
                };
                let label = match (problem, refused.first()) {
                    (Problem::Denied, Some(permission)) => needs(permission),
                    (Problem::Denied, None) => "Not allowed",
                    (Problem::Unavailable, _) => "Unavailable",
                    (Problem::Failed, _) => "Failed",
                };
                tab.problem = Some(Failure {
                    shown: Shown {
                        label,
                        detail: plain(&message),
                    },
                    refused: !refused.is_empty(),
                });
            }
            Err(error) => tab.failed(&error),
        }
    }

    /// Shows `notice` for [`NOTICE_FOR`] from the next step, such as why an entry didn't open.
    pub(crate) fn notice(&mut self, label: &'static str) {
        self.notice = Some((
            Shown {
                label,
                detail: String::new(),
            },
            None,
        ));
        self.changed = true;
    }

    /// Takes in what [`Host::set_approval`] did with `plugin`'s catalog after a review changed
    /// its grants. A catalog that started again is asked for the query's first page; the
    /// requests the old one held are dropped, and fail later without reaching the picker. One
    /// that didn't start again shows Didn't start.
    pub(crate) fn regranted(&mut self, plugin: &str, catalog: &CatalogRestart) {
        let Some(tab) = self.tabs.iter_mut().find(|tab| tab.plugin == plugin) else {
            return;
        };
        // Either way the list is for the query on screen, as when `start` opens a catalog.
        match catalog {
            CatalogRestart::Restarted => {
                tab.clear(self.query.clone());
                tab.wanted = Some(Wanted::First(self.query.clone()));
            }
            CatalogRestart::Failed(error) => {
                report(&format!(
                    "couldn't start the catalog of {plugin} again: {}",
                    error.message
                ));
                tab.clear(self.query.clone());
                tab.problem = Some(Failure::new("Didn't start"));
            }
            CatalogRestart::NotOpen => return,
        }
        self.changed = true;
    }

    /// Adds a tab for `plugin`, which an install just loaded, if it provides a catalog and has
    /// no tab yet. The tab's catalog starts if it's the one the user is on, as when the picker
    /// had no tabs.
    pub(crate) fn plugin_loaded(&mut self, host: &mut Host, plugin: &str) {
        let has_tab = self.tabs.iter().any(|tab| tab.plugin == plugin);
        if has_tab || !sources(host).iter().any(|source| source == plugin) {
            return;
        }
        self.tabs.push(Tab::new(false, plugin.to_owned()));
        self.order();
        self.changed = true;
        if self.plugin() == Some(plugin) {
            self.start(host, self.source, self.query.clone());
        }
    }

    /// Reads the pins from `preferences` again, as after a removed plugin lost its pin, and
    /// puts the tabs in their order.
    pub(crate) fn reload_pins(&mut self, preferences: &Preferences) {
        self.pinned = read_pins(preferences);
        self.order();
        self.changed = true;
    }

    /// Whether anything shown changed since the last call.
    pub(crate) fn take_changed(&mut self) -> bool {
        std::mem::take(&mut self.changed)
    }

    /// What [`draw`] draws.
    pub(crate) fn view(&self) -> View<'_> {
        let tab = self.tab();
        View {
            tabs: &self.tabs,
            pinned: self.pinned_tabs(),
            source: self.source,
            query: &self.query,
            rows: tab.map_or(&[], |tab| tab.rows.as_slice()),
            highlight: tab.map_or(0, |tab| tab.highlight),
            top: tab.map_or(0, |tab| tab.top),
            status: self.status(),
            review: self.offers_review(),
        }
    }

    /// What the line under the rows says: a notice, a problem, or how the list stands.
    fn status(&self) -> Option<Shown> {
        let label = |label| {
            Some(Shown {
                label,
                detail: String::new(),
            })
        };
        if let Some((notice, _)) = &self.notice {
            return Some(notice.clone());
        }
        let Some(tab) = self.tab() else {
            return label("No sources");
        };
        if let Some(problem) = &tab.problem {
            return Some(problem.shown.clone());
        }
        if tab.asking.is_some() || tab.wanted.is_some() {
            return label("Loading");
        }
        if tab.rows.is_empty() {
            return label("No matches");
        }
        None
    }

    /// Whether the status line offers Review: for a source the app doesn't bundle whose
    /// catalog answered Denied after the host refused it a permission. A notice on the line
    /// leaves it.
    fn offers_review(&self) -> bool {
        self.tab().is_some_and(|tab| {
            let refused = tab.problem.as_ref().is_some_and(|problem| problem.refused);
            refused && !tab.bundled
        })
    }

    /// The plugin of the tab the user is on, if the status line offers to review its grants.
    fn review_offered(&self) -> Option<&str> {
        self.plugin().filter(|_| self.offers_review())
    }

    /// Acts on `input` in the window the picker shows in, `surface`. A pin or an unpin is
    /// saved in the host's preferences.
    pub(crate) fn input(
        &mut self,
        host: &mut Host,
        input: &Input,
        surface: Surface<'_>,
    ) -> Response {
        let fit = draw::rows_that_fit(surface.theme, surface.size);
        let response = match input {
            Input::Key(key) => self.key(host, key, fit),
            Input::Pointer(event) => match event.action {
                PointerAction::Pressed(Button::Primary) => {
                    let drawn = draw::draw(&self.view(), surface);
                    match drawn.hit(event.point) {
                        Some(draw::Hit::Source(index)) => {
                            self.switch_to(host, index);
                            Response::Redraw(true)
                        }
                        Some(draw::Hit::Row(index)) => {
                            if let Some(tab) = self.tab_mut() {
                                tab.highlight = index;
                            }
                            self.choose()
                        }
                        Some(draw::Hit::Review) => self.review(),
                        Some(draw::Hit::Panel) => Response::Redraw(false),
                        None => Response::Close,
                    }
                }
                PointerAction::Pressed(Button::Secondary) => {
                    let drawn = draw::draw(&self.view(), surface);
                    match drawn.hit(event.point) {
                        Some(draw::Hit::Source(index)) => {
                            Response::Redraw(self.toggle_pin_of(host, index))
                        }
                        Some(draw::Hit::Row(_) | draw::Hit::Review | draw::Hit::Panel) => {
                            Response::Redraw(false)
                        }
                        None => Response::Close,
                    }
                }
                PointerAction::Moved
                | PointerAction::Pressed(_)
                | PointerAction::Released(_)
                | PointerAction::Left => Response::Redraw(false),
            },
            Input::Wheel(event) => {
                let notches = match event.delta {
                    WheelDelta::Lines { y, .. } => y,
                    WheelDelta::Pixels { y, .. } => y / draw::row_height(surface.theme),
                };
                let rows = (-notches * ROWS_PER_NOTCH).round();
                // A wheel moves a few rows at a time, far inside `i32`.
                #[expect(clippy::cast_possible_truncation, reason = "a few rows")]
                let rows = rows as i32;
                Response::Redraw(self.move_by(i64::from(rows), fit))
            }
            Input::Touch(_) => Response::Redraw(false),
        };
        Response::Redraw(self.take_changed()).or(response)
    }

    fn key(&mut self, host: &mut Host, key: &KeyEvent, fit: usize) -> Response {
        if key.state == KeyState::Released {
            return Response::Redraw(false);
        }
        let fit_rows = i64::try_from(fit.max(1)).unwrap_or(i64::MAX);
        let all = i64::try_from(self.tab().map_or(0, |tab| tab.rows.len())).unwrap_or(i64::MAX);
        let modifiers = key.modifiers;
        match &key.key {
            Key::Named(NamedKey::Escape) => Response::Close,
            Key::Named(NamedKey::Enter) => self.choose(),
            Key::Named(NamedKey::ArrowDown) => Response::Redraw(self.move_by(1, fit)),
            Key::Named(NamedKey::ArrowUp) => Response::Redraw(self.move_by(-1, fit)),
            Key::Named(NamedKey::PageDown) => Response::Redraw(self.move_by(fit_rows, fit)),
            Key::Named(NamedKey::PageUp) => Response::Redraw(self.move_by(-fit_rows, fit)),
            Key::Named(NamedKey::Home) => Response::Redraw(self.move_by(-all, fit)),
            Key::Named(NamedKey::End) => Response::Redraw(self.move_by(all, fit)),
            Key::Named(NamedKey::ArrowRight) => Response::Redraw(self.step_timeframe(true)),
            Key::Named(NamedKey::ArrowLeft) => Response::Redraw(self.step_timeframe(false)),
            Key::Named(NamedKey::Tab) => {
                let count = self.tabs.len();
                if count < 2 {
                    return Response::Redraw(false);
                }
                let index = if modifiers.shift {
                    (self.source + count - 1) % count
                } else {
                    (self.source + 1) % count
                };
                self.switch_to(host, index);
                Response::Redraw(true)
            }
            Key::Named(NamedKey::Backspace) => {
                let edited = self.query.pop().is_some();
                if edited {
                    self.search();
                    self.typing = true;
                }
                Response::Redraw(edited)
            }
            Key::Named(NamedKey::Space) => Response::Redraw(self.type_text(" ")),
            Key::Character(text) if !(modifiers.control || modifiers.alt || modifiers.meta) => {
                Response::Redraw(self.type_text(text))
            }
            Key::Named(_) | Key::Character(_) | Key::Other => Response::Redraw(false),
        }
    }

    /// Whether the tab the user is on is pinned, which the app's `pin` toggle shows, or `None`
    /// with no tab.
    pub(crate) fn source_pinned(&self) -> Option<bool> {
        let tab = self.tabs.get(self.source)?;
        Some(self.pinned.contains(&tab.plugin))
    }

    /// Pins or unpins the tab the user is on, for the app's `pin` command, as
    /// [`toggle_pin_of`](Self::toggle_pin_of) does.
    pub(crate) fn toggle_pin(&mut self, host: &mut Host) -> bool {
        self.toggle_pin_of(host, self.source)
    }

    /// Pins the tab `index` after the pinned ones, or unpins it, saves the pins in the host's
    /// preferences, and says whether the picker should draw again. The tabs move to their new
    /// order, and the user stays on the tab they are on. If the pins can't be saved, they stay
    /// as they were and a notice says so.
    fn toggle_pin_of(&mut self, host: &mut Host, index: usize) -> bool {
        let Some(plugin) = self.tabs.get(index).map(|tab| tab.plugin.clone()) else {
            return false;
        };
        let pinned = toggled(&self.pinned, &plugin);
        if let Err(error) =
            preferences::of_mut(host).and_then(|preferences| save_pins(preferences, &pinned))
        {
            report(&format!("couldn't save the pinned sources: {error}"));
            self.notice("Not saved");
            return true;
        }
        self.pinned = pinned;
        self.order();
        self.changed = true;
        true
    }

    /// Adds `text` to the query, unless that makes it longer than a request may carry.
    fn type_text(&mut self, text: &str) -> bool {
        if self.query.len() + text.len() > MAX_QUERY_BYTES {
            return false;
        }
        self.query.push_str(text);
        self.search();
        self.typing = true;
        true
    }

    /// Asks the tab the user is on for the first page of the query at the next step, in place
    /// of any request out. A catalog that stopped starts again then.
    fn search(&mut self) {
        let query = self.query.clone();
        if let Some(tab) = self.tab_mut() {
            tab.asking = None;
            tab.problem = None;
            tab.wanted = Some(Wanted::First(query));
        }
        self.changed = true;
    }

    /// Moves to the tab `index`. Its list stays if it is for the query; otherwise its catalog
    /// starts, if it hasn't, and is asked for the query.
    fn switch_to(&mut self, host: &mut Host, index: usize) {
        if index == self.source || index >= self.tabs.len() {
            return;
        }
        self.source = index;
        self.changed = true;
        let current = self
            .tab()
            .is_some_and(|tab| tab.started && tab.query == self.query);
        if !current {
            self.start(host, index, self.query.clone());
        }
    }

    /// Opens the highlighted entry. With nothing listed, opens the review of the source's
    /// grants if the status line offers it, even under a notice, or tries the query again
    /// after another problem.
    fn choose(&mut self) -> Response {
        let Some(tab) = self.tab() else {
            return Response::Redraw(false);
        };
        let Some(row) = tab.rows.get(tab.highlight) else {
            if let Some(plugin) = self.review_offered() {
                return Response::Review(plugin.to_owned());
            }
            if self.tab().is_some_and(|tab| tab.problem.is_some()) {
                self.search();
                return Response::Redraw(true);
            }
            return Response::Redraw(false);
        };
        if row.invalid {
            self.notice("Invalid entry");
            return Response::Redraw(true);
        }
        Response::Open(Box::new(Picked {
            plugin: tab.plugin.clone(),
            entry: row.entry.clone(),
            timeframe: (!row.entry.timeframes.is_empty()).then_some(row.timeframe),
            window: self.window,
            chart: self.chart,
        }))
    }

    /// Opens the review of the source's grants, if the status line offers it.
    fn review(&self) -> Response {
        self.review_offered()
            .map_or(Response::Redraw(false), |plugin| {
                Response::Review(plugin.to_owned())
            })
    }

    /// Moves the highlight `by` rows, within the list, keeps it among the `fit` rows shown, and
    /// says whether it moved.
    fn move_by(&mut self, by: i64, fit: usize) -> bool {
        let Some(tab) = self.tab_mut() else {
            return false;
        };
        let Some(last) = tab.rows.len().checked_sub(1) else {
            return false;
        };
        let from = i64::try_from(tab.highlight).unwrap_or(i64::MAX);
        let to = usize::try_from(from.saturating_add(by).max(0))
            .unwrap_or(usize::MAX)
            .min(last);
        if to == tab.highlight {
            return false;
        }
        tab.highlight = to;
        tab.top = draw::top_for(tab.top, to, fit);
        tab.want_more();
        true
    }

    /// Moves the highlighted entry's timeframe to the next, or the one before, round its
    /// timeframes, and says whether it moved.
    fn step_timeframe(&mut self, forward: bool) -> bool {
        let Some(tab) = self.tab_mut() else {
            return false;
        };
        let Some(row) = tab.rows.get_mut(tab.highlight) else {
            return false;
        };
        let count = row.entry.timeframes.len();
        if count < 2 {
            return false;
        }
        row.timeframe = if forward {
            (row.timeframe + 1) % count
        } else {
            (row.timeframe + count - 1) % count
        };
        true
    }
}

impl Failure {
    /// A failure shown as `label`, which no review can help.
    fn new(label: &'static str) -> Self {
        Self {
            shown: Shown {
                label,
                detail: String::new(),
            },
            refused: false,
        }
    }
}

/// What the status line says a source needs when the host refused it `permission`: a word or
/// two for the kind, as the review names it in full.
fn needs(permission: &Permission) -> &'static str {
    match permission {
        Permission::Net(_) | Permission::UserHosts => "Needs network",
        Permission::Storage => "Needs storage",
        Permission::Secrets(_) => "Needs API keys",
        Permission::Orders(_) => "Needs orders",
        Permission::ReadGraph => "Needs chart data",
        Permission::Notify => "Needs notifications",
        Permission::Clipboard => "Needs clipboard",
        Permission::FilesPick => "Needs files",
        Permission::Bus { .. } => "Needs messages",
    }
}

impl Tab {
    /// The tab of `plugin`, whose catalog hasn't started.
    pub(crate) fn new(bundled: bool, plugin: String) -> Self {
        Self {
            plugin,
            bundled,
            started: false,
            query: String::new(),
            rows: Vec::new(),
            next: None,
            asking: None,
            wanted: None,
            problem: None,
            highlight: 0,
            top: 0,
        }
    }

    /// Empties the list, for `query`, and forgets the request out and the problem.
    fn clear(&mut self, query: String) {
        self.query = query;
        self.rows.clear();
        self.next = None;
        self.asking = None;
        self.wanted = None;
        self.problem = None;
        self.highlight = 0;
        self.top = 0;
    }

    /// Adds `page`'s entries to the list, each checked against the plugin's settings schema.
    fn list(&mut self, host: &Host, page: Page) {
        let schema = host
            .settings_schemas()
            .find(|&(id, _)| id == self.plugin)
            .map(|(_, schema)| schema);
        self.rows.extend(page.entries.into_iter().map(|entry| Row {
            invalid: schema.is_none_or(|schema| check_entry(schema, &entry).is_err()),
            entry,
            timeframe: 0,
        }));
        self.next = page.next;
        self.want_more();
    }

    /// Forgets the request to send and the one out: a reply that comes later is dropped, so it
    /// lists nothing and asks for no next page.
    fn drop_requests(&mut self) {
        self.wanted = None;
        self.asking = None;
    }

    fn failed(&mut self, error: &str) {
        report(&format!("the catalog of {} failed: {error}", self.plugin));
        self.problem = Some(Failure::new("Failed"));
    }

    /// Asks for the next page if the highlight is near the end of the list and there is one.
    fn want_more(&mut self) {
        let near_end = self.highlight + MORE_WITHIN >= self.rows.len();
        if near_end && self.next.is_some() && self.asking.is_none() && self.wanted.is_none() {
            self.wanted = Some(Wanted::More);
        }
    }
}

impl Response {
    /// `other`, unless it's a redraw, which this one may turn into one that draws.
    fn or(self, other: Self) -> Self {
        match (self, other) {
            (Self::Redraw(mine), Self::Redraw(theirs)) => Self::Redraw(mine || theirs),
            (_, other) => other,
        }
    }
}

#[cfg(test)]
impl Picker {
    /// Every query `plugin`'s tab holds: the one its list is for, the one out, and the one
    /// queued, so a test can tell whether text ever reached or was bound for its catalog.
    pub(crate) fn queries_of(&self, plugin: &str) -> Vec<String> {
        let Some(tab) = self.tabs.iter().find(|tab| tab.plugin == plugin) else {
            return Vec::new();
        };
        let mut queries = vec![tab.query.clone()];
        if let Some(asking) = &tab.asking {
            queries.push(asking.request.query.clone());
        }
        if let Some(Wanted::First(query)) = &tab.wanted {
            queries.push(query.clone());
        }
        queries
    }
}

#[cfg(test)]
mod tests;
