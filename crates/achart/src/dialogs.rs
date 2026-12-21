//! Problem reports, including the window for a launch that stopped before opening a chart.

use std::env;

use achart_core::Timestamp;
use achart_desktop::{App, DesktopError, Dialogs, Host, LogicalSize, run};
use achart_draw::Command;
use achart_draw::input::Input;
use achart_draw::theme::Theme;

use crate::{SYSTEM_MODE_AT_START, new_host, report, window_options};

/// Paths and plugin errors can contain control characters or exceed the dialog's text limit.
fn bounded(text: &str) -> String {
    let mut chars = text.chars().map(|c| if c.is_control() { ' ' } else { c });
    let mut short: String = chars.by_ref().take(Dialogs::MAX_TEXT).collect();
    if chars.next().is_some() {
        short.pop();
        short.push('…');
    }
    short
}

pub(crate) fn message(dialogs: &mut Dialogs, text: &str) {
    if let Err(error) = dialogs.message(bounded(text)) {
        report(&error.to_string());
    }
}

/// A failed launch has no workspace or plugins. The empty host supplies the text measurer.
struct FailedLaunch {
    dialogs: Dialogs,
    theme: Theme,
}

pub(crate) fn show_failure(mut dialogs: Dialogs, reason: &str) -> Result<(), DesktopError> {
    let failure = format!("Couldn't start AChart: {reason}");
    // A folder full of broken plugins can fill the queue before the fatal error arrives.
    if dialogs.message(bounded(&failure)).is_err() {
        dialogs = Dialogs::new();
        message(&mut dialogs, &failure);
    }
    let temp = env::temp_dir();
    let host = new_host(&temp, &temp)?;
    let theme = Theme::new(SYSTEM_MODE_AT_START);
    let options = window_options(theme.clone())?;
    run(host, FailedLaunch { dialogs, theme }, options)
}

impl App for FailedLaunch {
    fn before_step(&mut self, _host: &mut Host, _now: Timestamp) -> Result<(), DesktopError> {
        Ok(())
    }

    fn input(
        &mut self,
        host: &mut Host,
        input: &Input,
        size: LogicalSize<u32>,
    ) -> Result<bool, DesktopError> {
        Ok(self
            .dialogs
            .input(input, &self.theme, size, host.measurer())
            .redraw)
    }

    fn draw(
        &mut self,
        host: &mut Host,
        size: LogicalSize<u32>,
    ) -> Result<Vec<Command>, DesktopError> {
        Ok(self
            .dialogs
            .draw(&self.theme, size, host.measurer())
            .commands)
    }

    fn is_open(&self) -> bool {
        self.dialogs.is_open()
    }
}
