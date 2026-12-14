//! The source picker: lists the installed sources with a catalog, searches and pages each one's
//! entries, and hands the entry the user picks to the app to open (engine ADR 0067).
//!
//! The picker opens on the chart that has the keyboard, at the tab of the source that chart
//! shows, or the first source. It starts that source's catalog, and the catalog of each source
//! the user moves to; closing the picker stops them all. What the user types goes to the
//! catalog at the first step that passes without a key, so a burst of keys sends one query.
//! Each request asks for [`PAGE`] entries, and the next page is asked for as the highlight
//! nears the end of the list. A catalog that stopped, such as one that trapped, starts again
//! with the next request.
//! The engine reads no clock, so the app keeps the time: a page not answered in [`TIMEOUT`]
//! shows as Unavailable, and its answer is dropped if it comes later.
//!
//! The model here talks to the host and acts on input; [`draw`] lays it out from a [`View`].
//! The model draws nothing, so the layout can move to an `achart-ui` panel (engine #300, #303)
//! without changing it.

use achart_core::{ChartId, Timestamp};
use achart_desktop::{Host, Preferences, WindowKey, YourDefaults};
use achart_draw::input::{
    Button, Input, Key, KeyEvent, KeyState, NamedKey, PointerAction, WheelDelta,
};
use achart_host::catalog::{
    CatalogAnswer, CatalogRequest, Entry, MAX_QUERY_BYTES, Page, Problem, SERVICE,
};
use achart_host::{Reply, VersionRange, check_entry};

use crate::charts::{Picked, your_defaults};
use crate::picker::draw::Surface;
use crate::report;

pub(crate) mod draw;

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

/// The picker while it's open.
#[derive(Debug)]
pub(crate) struct Picker {
    /// The window it shows in, and the chart of its layout it opens entries on.
    pub(crate) window: WindowKey,
    pub(crate) chart: ChartId,
    /// The plugins whose catalogs it lists, in the order of their ids.
    sources: Vec<String>,
    /// The tab the user is on, an index into `sources`.
    source: usize,
    query: String,
    rows: Vec<Row>,
    /// The cursor of the next page, or `None` once the last page came.
    next: Option<Vec<u8>>,
    /// The request a reply is awaited for.
    asking: Option<Asking>,
    /// The request to send at the next step.
    wanted: Option<Wanted>,
    /// What went wrong with the last request, if anything.
    problem: Option<Shown>,
    /// The highlighted row, and the first row shown.
    highlight: usize,
    top: usize,
    /// Whether the user typed since the last step. The query goes out at the first step after
    /// the user stops typing.
    typing: bool,
    /// A notice the picker shows for [`NOTICE_FOR`], and when it first showed.
    notice: Option<(Shown, Option<Timestamp>)>,
    /// Whether anything shown changed since [`take_changed`](Self::take_changed).
    changed: bool,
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
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Wanted {
    /// The first page of the query, in place of what's listed.
    First,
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
}

/// What [`draw`] draws: a snapshot of the picker.
#[derive(Debug)]
pub(crate) struct View<'a> {
    pub(crate) sources: &'a [String],
    pub(crate) source: usize,
    pub(crate) query: &'a str,
    pub(crate) rows: &'a [Row],
    pub(crate) highlight: usize,
    pub(crate) top: usize,
    /// What the line under the rows says, if anything.
    pub(crate) status: Option<Shown>,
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

impl Picker {
    /// Opens the picker in `window` on its chart `chart`, at the tab of `current`, the plugin
    /// of the source the chart shows, if it has a catalog, and starts that catalog.
    pub(crate) fn open(
        host: &mut Host,
        preferences: &Preferences,
        window: WindowKey,
        chart: ChartId,
        current: Option<&str>,
    ) -> Self {
        let sources = sources(host);
        let source = current
            .and_then(|plugin| sources.iter().position(|id| id == plugin))
            .unwrap_or(0);
        let mut picker = Self {
            window,
            chart,
            sources,
            source,
            query: String::new(),
            rows: Vec::new(),
            next: None,
            asking: None,
            wanted: None,
            problem: None,
            highlight: 0,
            top: 0,
            typing: false,
            notice: None,
            changed: true,
        };
        picker.start(host, preferences);
        picker
    }

    /// The plugin of the tab the user is on.
    fn plugin(&self) -> Option<&str> {
        self.sources.get(self.source).map(String::as_str)
    }

    /// Starts the catalog of the tab the user is on, and asks it for the query's first page.
    fn start(&mut self, host: &mut Host, preferences: &Preferences) {
        self.rows.clear();
        self.next = None;
        self.asking = None;
        self.problem = None;
        self.highlight = 0;
        self.top = 0;
        self.changed = true;
        let Some(plugin) = self.plugin().map(str::to_owned) else {
            self.wanted = None;
            return;
        };
        let (version, values) = your_defaults(host, preferences, &plugin);
        let defaults = YourDefaults {
            version,
            values: &values,
            variants: &[],
        };
        match host.open_catalog(&plugin, defaults) {
            Ok(()) => self.wanted = Some(Wanted::First),
            Err(error) => {
                report(&format!("couldn't start the catalog of {plugin}: {error}"));
                self.wanted = None;
                self.problem = Some(Shown {
                    label: "Didn't start",
                    detail: String::new(),
                });
            }
        }
    }

    /// Sends the request the picker wants, steps the catalogs at `now`, takes their answers,
    /// and gives up on a request that waited [`TIMEOUT`].
    pub(crate) fn step(&mut self, host: &mut Host, preferences: &Preferences, now: Timestamp) {
        // A query the user is still typing waits for a step without keys.
        let typed = std::mem::take(&mut self.typing);
        if !typed {
            self.send(host, preferences, now);
        }
        for failed in host.step_catalogs(now) {
            report(&format!(
                "the catalog of {} stopped: {}",
                failed.plugin, failed.error
            ));
        }
        self.receive(host, now);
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

    /// Sends the page the picker wants to the catalog of the tab the user is on, sent at `now`.
    /// A first page clears the list.
    /// A catalog that stopped, such as one that trapped, starts again first.
    fn send(&mut self, host: &mut Host, preferences: &Preferences, now: Timestamp) {
        let (Some(_), Some(plugin)) = (self.wanted, self.plugin()) else {
            return;
        };
        if !host.open_catalogs().any(|open| open == plugin) {
            self.start(host, preferences);
        }
        let (Some(wanted), Some(plugin)) = (self.wanted, self.plugin()) else {
            return;
        };
        let after = match wanted {
            Wanted::First => None,
            Wanted::More => {
                let Some(cursor) = &self.next else {
                    self.wanted = None;
                    return;
                };
                Some(cursor.clone())
            }
        };
        let request = CatalogRequest {
            query: self.query.clone(),
            after,
            limit: PAGE,
        };
        let bytes = match request.encode() {
            Ok(bytes) => bytes,
            Err(error) => {
                report(&format!("couldn't ask {plugin} for entries: {error}"));
                self.wanted = None;
                return;
            }
        };
        // A full bus leaves the request wanted, for the next step.
        if let Ok(reply) = host.bus().call_catalog(plugin, SERVICE, bytes) {
            if wanted == Wanted::First {
                self.rows.clear();
                self.next = None;
                self.highlight = 0;
                self.top = 0;
            }
            self.problem = None;
            self.asking = Some(Asking {
                reply,
                request,
                sent: now,
            });
            self.wanted = None;
            self.changed = true;
        }
    }

    /// Takes the answer to the request out, or gives up on it if it waited [`TIMEOUT`] at
    /// `now`.
    fn receive(&mut self, host: &Host, now: Timestamp) {
        let Some(asking) = &self.asking else {
            return;
        };
        let Some(answer) = asking.reply.take() else {
            if now.0.saturating_sub(asking.sent.0) >= TIMEOUT {
                // Dropping the reply drops an answer that comes later.
                self.asking = None;
                self.problem = Some(Shown {
                    label: "Unavailable",
                    detail: String::new(),
                });
                self.changed = true;
            }
            return;
        };
        let request = asking.request.clone();
        self.asking = None;
        self.changed = true;
        let page = answer.map_err(|error| error.message).and_then(|delivered| {
            CatalogAnswer::decode(&delivered.message).map_err(|error| error.to_string())
        });
        match page {
            Ok(CatalogAnswer::Page(page)) => match page.check_limit(&request) {
                Ok(()) => self.list(host, page),
                Err(error) => self.failed(&error.to_string()),
            },
            Ok(CatalogAnswer::Problem { problem, message }) => {
                let label = match problem {
                    Problem::Denied => "Not allowed",
                    Problem::Unavailable => "Unavailable",
                    Problem::Failed => "Failed",
                };
                self.problem = Some(Shown {
                    label,
                    detail: message,
                });
            }
            Err(error) => self.failed(&error),
        }
    }

    /// Adds `page`'s entries to the list, each checked against the plugin's settings schema.
    fn list(&mut self, host: &Host, page: Page) {
        let schema = self.plugin().and_then(|plugin| {
            host.settings_schemas()
                .find(|&(id, _)| id == plugin)
                .map(|(_, schema)| schema)
        });
        self.rows.extend(page.entries.into_iter().map(|entry| Row {
            invalid: schema.is_none_or(|schema| check_entry(schema, &entry).is_err()),
            entry,
            timeframe: 0,
        }));
        self.next = page.next;
        self.want_more();
    }

    fn failed(&mut self, error: &str) {
        let plugin = self.plugin().unwrap_or_default();
        report(&format!("the catalog of {plugin} failed: {error}"));
        self.problem = Some(Shown {
            label: "Failed",
            detail: String::new(),
        });
    }

    /// Asks for the next page if the highlight is near the end of the list and there is one.
    fn want_more(&mut self) {
        let near_end = self.highlight + MORE_WITHIN >= self.rows.len();
        if near_end && self.next.is_some() && self.asking.is_none() && self.wanted.is_none() {
            self.wanted = Some(Wanted::More);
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

    /// Whether anything shown changed since the last call.
    pub(crate) fn take_changed(&mut self) -> bool {
        std::mem::take(&mut self.changed)
    }

    /// What [`draw`] draws.
    pub(crate) fn view(&self) -> View<'_> {
        View {
            sources: &self.sources,
            source: self.source,
            query: &self.query,
            rows: &self.rows,
            highlight: self.highlight,
            top: self.top,
            status: self.status(),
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
        if self.sources.is_empty() {
            return label("No sources");
        }
        if let Some(problem) = &self.problem {
            return Some(problem.clone());
        }
        if self.asking.is_some() || self.wanted.is_some() {
            return label("Loading");
        }
        if self.rows.is_empty() {
            return label("No matches");
        }
        None
    }

    /// Acts on `input` in the window the picker shows in, `surface`.
    pub(crate) fn input(
        &mut self,
        host: &mut Host,
        preferences: &Preferences,
        input: &Input,
        surface: Surface<'_>,
    ) -> Response {
        let fit = draw::rows_that_fit(surface.theme, surface.size);
        let response = match input {
            Input::Key(key) => self.key(host, preferences, key, fit),
            Input::Pointer(event) => match event.action {
                PointerAction::Pressed(Button::Primary) => {
                    let drawn = draw::draw(&self.view(), surface);
                    match drawn.hit(event.point) {
                        Some(draw::Hit::Source(index)) => {
                            self.switch_to(host, preferences, index);
                            Response::Redraw(true)
                        }
                        Some(draw::Hit::Row(index)) => {
                            self.highlight = index;
                            self.choose()
                        }
                        Some(draw::Hit::Panel) => Response::Redraw(false),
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

    fn key(
        &mut self,
        host: &mut Host,
        preferences: &Preferences,
        key: &KeyEvent,
        fit: usize,
    ) -> Response {
        if key.state == KeyState::Released {
            return Response::Redraw(false);
        }
        let fit_rows = i64::try_from(fit.max(1)).unwrap_or(i64::MAX);
        let all = i64::try_from(self.rows.len()).unwrap_or(i64::MAX);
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
                let count = self.sources.len();
                if count < 2 {
                    return Response::Redraw(false);
                }
                let index = if modifiers.shift {
                    (self.source + count - 1) % count
                } else {
                    (self.source + 1) % count
                };
                self.switch_to(host, preferences, index);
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

    /// Asks for the first page of the query at the next step, in place of any request out. A
    /// catalog that stopped starts again then.
    fn search(&mut self) {
        self.asking = None;
        self.problem = None;
        self.wanted = Some(Wanted::First);
        self.changed = true;
    }

    fn switch_to(&mut self, host: &mut Host, preferences: &Preferences, index: usize) {
        if index == self.source || index >= self.sources.len() {
            return;
        }
        self.source = index;
        self.start(host, preferences);
    }

    /// Opens the highlighted entry, or tries the query again if nothing is listed after a
    /// problem.
    fn choose(&mut self) -> Response {
        let Some(row) = self.rows.get(self.highlight) else {
            if self.problem.is_some() && self.plugin().is_some() {
                self.search();
                return Response::Redraw(true);
            }
            return Response::Redraw(false);
        };
        if row.invalid {
            self.notice("Invalid entry");
            return Response::Redraw(true);
        }
        let Some(plugin) = self.plugin() else {
            return Response::Redraw(false);
        };
        Response::Open(Box::new(Picked {
            plugin: plugin.to_owned(),
            entry: row.entry.clone(),
            timeframe: (!row.entry.timeframes.is_empty()).then_some(row.timeframe),
            window: self.window,
            chart: self.chart,
        }))
    }

    /// Moves the highlight `by` rows, within the list, keeps it among the `fit` rows shown, and
    /// says whether it moved.
    fn move_by(&mut self, by: i64, fit: usize) -> bool {
        let Some(last) = self.rows.len().checked_sub(1) else {
            return false;
        };
        let from = i64::try_from(self.highlight).unwrap_or(i64::MAX);
        let to = usize::try_from(from.saturating_add(by).max(0))
            .unwrap_or(usize::MAX)
            .min(last);
        if to == self.highlight {
            return false;
        }
        self.highlight = to;
        self.top = draw::top_for(self.top, to, fit);
        self.want_more();
        true
    }

    /// Moves the highlighted entry's timeframe to the next, or the one before, round its
    /// timeframes, and says whether it moved.
    fn step_timeframe(&mut self, forward: bool) -> bool {
        let Some(row) = self.rows.get_mut(self.highlight) else {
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
mod tests;
