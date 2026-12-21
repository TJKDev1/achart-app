//! Exact symbol searches for linked charts. Only the current page and the first valid
//! match from each source need to stay in memory.

use std::collections::{BTreeMap, BTreeSet};

use achart_core::Timestamp;
use achart_desktop::{Host, Windows};
use achart_host::catalog::{Entry, EntryKind};

use super::{Picker, TIMEOUT};
use crate::charts::{NotOpened, Picked, followers};

/// One pending selection, valid only while the workspace stays at the same revision.
#[derive(Debug)]
pub(crate) struct Lookup {
    /// The original selection from the picker or palette.
    pub(crate) picked: Picked,
    revision: u64,
    catalogs: Picker,
    started: Option<Timestamp>,
    /// The first valid exact match from each other source, keyed by plugin id.
    pub(crate) matches: BTreeMap<String, Entry>,
}

impl Lookup {
    /// The picked entry already answers for its own plugin.
    pub(crate) fn new(
        host: &Host,
        windows: &Windows,
        picked: &Picked,
    ) -> Result<Option<Self>, NotOpened> {
        let needed: BTreeSet<_> = followers(host.graph(), windows, picked)?
            .into_iter()
            .map(|(_, _, plugin)| plugin)
            .filter(|plugin| plugin != &picked.plugin)
            .collect();
        if needed.is_empty() {
            return Ok(None);
        }
        let mut catalogs = Picker::catalogs_only(host, picked.window, picked.chart);
        catalogs.tabs.retain(|tab| needed.contains(&tab.plugin));
        if catalogs.tabs.len() != needed.len() {
            return Err(NotOpened::Unavailable);
        }
        Ok(Some(Self {
            picked: picked.clone(),
            revision: host.graph().revision(),
            catalogs,
            started: None,
            matches: BTreeMap::new(),
        }))
    }

    /// Start on the next step, after the palette's Close has stopped its catalogs.
    /// Bound the whole search as well as each request: a source can page forever.
    pub(crate) fn ready(&mut self, host: &mut Host, now: Timestamp) -> Result<bool, NotOpened> {
        if self.revision != host.graph().revision() {
            return Err(NotOpened::Stale);
        }
        let EntryKind::Symbol(symbol) = &self.picked.entry.kind else {
            return Err(NotOpened::Unavailable);
        };
        if let Some(started) = self.started {
            if now.0.saturating_sub(started.0) >= TIMEOUT {
                return Err(NotOpened::TimedOut);
            }
        } else {
            self.started = Some(now);
            for index in 0..self.catalogs.tabs.len() {
                self.catalogs.start(host, index, symbol.clone());
            }
        }
        self.catalogs.step(host, now);
        for tab in &mut self.catalogs.tabs {
            if self.matches.contains_key(&tab.plugin) || tab.asking.is_some() {
                continue;
            }
            if let Some(row) = tab
                .rows
                .iter()
                .find(|row| !row.invalid && row.entry.kind == self.picked.entry.kind)
            {
                self.matches.insert(tab.plugin.clone(), row.entry.clone());
                tab.drop_requests();
            } else if tab.problem.is_some() || (tab.next.is_none() && tab.wanted.is_none()) {
                return Err(NotOpened::Unavailable);
            } else {
                // Keep the cursor but discard the page before asking for the next one.
                tab.rows.clear();
                tab.want_more();
            }
        }
        Ok(self.matches.len() == self.catalogs.tabs.len())
    }
}
