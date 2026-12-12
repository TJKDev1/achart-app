//! What AChart does in its windows while it runs.

use std::path::PathBuf;

use achart_core::{NodeId, Timestamp};
use achart_desktop::{DesktopError, Host, MultiWindowApp, PhysicalSize, WindowKey, Windows};
use achart_draw::Command;
use achart_draw::input::Input;
use achart_draw::theme::Theme;

use crate::report;

/// The title of every AChart window.
pub(crate) const TITLE: &str = "AChart";

/// The app while it runs: the source it wakes, its windows, and the workspace it saves to.
#[derive(Debug)]
pub(crate) struct AChart {
    /// The node of the source the chart shows, which makes new bars when it's woken.
    pub(crate) source: NodeId,
    pub(crate) windows: Windows,
    /// The workspace's folder, which the app saves to when the user closes it.
    pub(crate) workspace: PathBuf,
    pub(crate) theme: Theme,
    /// Whether the user closed the window. The next step saves the workspace and closes it,
    /// because only a step has the host to save with.
    pub(crate) closing: bool,
}

impl AChart {
    /// Saves the graph and the first window's layout as the workspace. A failed save is
    /// reported, and the app still closes.
    fn save(&self, host: &mut Host) {
        let layout = self
            .windows
            .keys()
            .first()
            .and_then(|&key| self.windows.window(key))
            .map(achart_desktop::ChartWindow::layout);
        if let Err(error) = host.save_workspace(&self.workspace, layout) {
            report(&format!(
                "couldn't save the workspace in {}: {error}",
                self.workspace.display()
            ));
        }
    }
}

impl MultiWindowApp for AChart {
    fn before_step(&mut self, host: &mut Host, _now: Timestamp) -> Result<(), DesktopError> {
        host.graph_mut().wake(self.source);
        // The app keeps no journal yet, so it drops each step's to keep memory flat.
        drop(host.take_journal());
        if self.closing {
            self.save(host);
            for key in self.windows.keys() {
                self.windows.close(key);
            }
        }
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
        self.closing = true;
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
        report(&error.to_string());
        Ok(())
    }
}
