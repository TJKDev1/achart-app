//! What AChart does in its windows while it runs.

use std::path::PathBuf;

use achart_core::{NodeId, SavedGraph, Timestamp};
use achart_desktop::{
    ChartWindow, DesktopError, Host, MultiWindowApp, PhysicalSize, WindowKey, Windows,
    WorkspaceError,
};
use achart_draw::Command;
use achart_draw::input::Input;
use achart_draw::theme::Theme;
use achart_view::ChartLayout;

use crate::report;

/// The title of every AChart window.
pub(crate) const TITLE: &str = "AChart";

/// How long from one autosave to the next, in nanoseconds: five minutes. A crash loses at most
/// this much work.
pub(crate) const AUTOSAVE_EVERY: i64 = 5 * 60 * 1_000_000_000;

/// The app while it runs: the source it wakes, its windows, and the workspace it saves to.
#[derive(Debug)]
pub(crate) struct AChart {
    /// The node of the source the chart shows, which makes new bars when it's woken.
    pub(crate) source: NodeId,
    pub(crate) windows: Windows,
    pub(crate) theme: Theme,
    pub(crate) saver: Saver,
    pub(crate) closing: Closing,
    pub(crate) failures: Failures,
}

/// How far the user has got with closing the app.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Closing {
    /// The window is open.
    No,
    /// The user closed the window. The next step saves the workspace and closes it, because
    /// only a step has the host to save with.
    Requested,
    /// The save at close failed, and the window stayed open. Closing it again quits without
    /// saving.
    SaveFailed,
}

impl AChart {
    /// Saves at close, or autosaves at `now` when it's due, as [`Closing`] and the [`Saver`]
    /// decide.
    fn save_if_due(&mut self, host: &mut Host, now: Timestamp) {
        let layout = first_layout(&self.windows);
        if self.closing == Closing::Requested {
            match self.saver.save(host, layout.as_ref(), now) {
                Ok(()) => self.close_all(),
                Err(error) => {
                    report(&format!(
                        "couldn't save the workspace in {}: {error}. The window stays open; \
                         close it again to quit without saving",
                        self.saver.folder.display()
                    ));
                    self.closing = Closing::SaveFailed;
                }
            }
        } else if let Err(error) = self.saver.autosave(host, layout.as_ref(), now) {
            report(&format!(
                "couldn't autosave the workspace in {}: {error}",
                self.saver.folder.display()
            ));
        }
    }

    fn close_all(&mut self) {
        for key in self.windows.keys() {
            self.windows.close(key);
        }
    }
}

impl MultiWindowApp for AChart {
    fn before_step(&mut self, host: &mut Host, now: Timestamp) -> Result<(), DesktopError> {
        host.graph_mut().wake(self.source);
        // The app keeps no journal yet, so it drops each step's to keep memory flat.
        drop(host.take_journal());
        self.save_if_due(host, now);
        self.failures.stepping();
        Ok(())
    }

    fn windows(&self) -> Vec<(WindowKey, String)> {
        self.windows
            .keys()
            .into_iter()
            .map(|key| (key, TITLE.into()))
            .collect()
    }

    fn input(
        &mut self,
        host: &mut Host,
        window: WindowKey,
        input: &Input,
        size: PhysicalSize<u32>,
    ) -> Result<bool, DesktopError> {
        self.windows.input(host.graph(), window, input, size)
    }

    fn delivered(&mut self, _: &mut Host) -> Result<bool, DesktopError> {
        self.failures.delivered();
        // The chart has no symbol yet, so no source follows one.
        let (changed, _symbols) = self.windows.receive();
        Ok(changed)
    }

    fn draw(
        &mut self,
        host: &Host,
        window: WindowKey,
        size: PhysicalSize<u32>,
    ) -> Result<Vec<Command>, DesktopError> {
        self.windows.draw(host.graph(), window, size)
    }

    fn close_requested(&mut self, _: WindowKey) {
        // The app has one window, so closing it quits.
        match self.closing {
            Closing::No => self.closing = Closing::Requested,
            Closing::Requested => {}
            Closing::SaveFailed => self.close_all(),
        }
    }

    fn focused(&mut self, window: WindowKey, focused: bool) {
        self.windows.set_focused(window, focused);
    }

    fn theme(&self) -> Option<&Theme> {
        Some(&self.theme)
    }

    /// A source that fails shouldn't close the app: the user sees the last bars it made, and
    /// the graph tries it again at the next step.
    fn step_failed(&mut self, error: DesktopError) -> Result<(), DesktopError> {
        if let Some(message) = self.failures.failed(error.to_string()) {
            report(&message);
        }
        Ok(())
    }
}

/// Saves the workspace, and knows whether the graph or the layout changed since the last save.
#[derive(Debug)]
pub(crate) struct Saver {
    /// The workspace's folder.
    pub(crate) folder: PathBuf,
    /// The graph and layout as last saved or opened. `None` if they never were, so the first
    /// autosave writes them.
    saved: Option<(SavedGraph, Option<ChartLayout>)>,
    /// When the last autosave was due, or when the app first stepped.
    last_due: Option<Timestamp>,
}

impl Saver {
    /// A saver for the workspace in `folder`, from which the host opened the graph it runs and
    /// the window `layout`. Nothing needs autosaving until one of them changes.
    pub(crate) fn new(folder: PathBuf, host: &Host, layout: Option<&ChartLayout>) -> Self {
        Self {
            folder,
            saved: Some((host.graph().save(), layout.cloned())),
            last_due: None,
        }
    }

    /// A saver for a workspace that was never saved, which the first autosave writes.
    pub(crate) fn unsaved(folder: PathBuf) -> Self {
        Self {
            folder,
            saved: None,
            last_due: None,
        }
    }

    /// Saves the graph and `layout` at `now`.
    ///
    /// # Errors
    ///
    /// If the workspace can't be written. The last save stays as it was.
    pub(crate) fn save(
        &mut self,
        host: &mut Host,
        layout: Option<&ChartLayout>,
        now: Timestamp,
    ) -> Result<(), WorkspaceError> {
        host.save_workspace(&self.folder, layout)?;
        self.saved = Some((host.graph().save(), layout.cloned()));
        self.last_due = Some(now);
        Ok(())
    }

    /// Saves if an autosave is due at `now` and the graph or `layout` changed since the last
    /// save. The first call only starts the clock. Returns whether it saved.
    ///
    /// # Errors
    ///
    /// As [`save`](Self::save). The next autosave tries again.
    pub(crate) fn autosave(
        &mut self,
        host: &mut Host,
        layout: Option<&ChartLayout>,
        now: Timestamp,
    ) -> Result<bool, WorkspaceError> {
        let Some(last) = self.last_due else {
            self.last_due = Some(now);
            return Ok(false);
        };
        if now.0.saturating_sub(last.0) < AUTOSAVE_EVERY {
            return Ok(false);
        }
        self.last_due = Some(now);
        let current = (host.graph().save(), layout.cloned());
        if self.saved.as_ref() == Some(&current) {
            return Ok(false);
        }
        self.save(host, layout, now)?;
        Ok(true)
    }
}

/// The steps that failed, so a failure that repeats at every step is reported once.
#[derive(Debug, Default)]
pub(crate) struct Failures {
    /// The last failure reported, until a step succeeds.
    last: Option<String>,
    /// Whether a step started and hasn't failed yet.
    stepping: bool,
}

impl Failures {
    /// A step starts.
    pub(crate) fn stepping(&mut self) {
        self.stepping = true;
    }

    /// The step failed with `message`. Returns the message if it should be reported: it
    /// differs from the last failure, or a step succeeded since.
    pub(crate) fn failed(&mut self, message: String) -> Option<String> {
        self.stepping = false;
        if self.last.as_ref() == Some(&message) {
            return None;
        }
        self.last = Some(message.clone());
        Some(message)
    }

    /// The bus delivered. After a step that didn't fail, the next failure is reported again.
    pub(crate) fn delivered(&mut self) {
        if self.stepping {
            self.stepping = false;
            self.last = None;
        }
    }
}

/// The layout of the first window, which is the one the workspace saves.
pub(crate) fn first_layout(windows: &Windows) -> Option<ChartLayout> {
    windows
        .keys()
        .first()
        .and_then(|&key| windows.window(key))
        .map(ChartWindow::layout)
        .cloned()
}

#[cfg(test)]
mod tests;
