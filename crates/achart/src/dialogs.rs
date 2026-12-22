//! Problem reports, including the window for a launch that stopped before opening a chart.

use std::env;

use achart_core::Timestamp;
use achart_desktop::{App, DesktopError, Dialogs, Host, LogicalSize, WindowOptions};
use achart_draw::Command;
use achart_draw::input::Input;
use achart_draw::theme::Theme;

use crate::{SYSTEM_MODE_AT_START, new_host, report, window_options};

/// Paths and plugin errors can contain control characters or exceed the dialog's text limit.
fn bounded(text: &str) -> String {
    let chars = text.chars().map(|c| if c.is_control() { ' ' } else { c });
    let count = text.chars().count();
    if count <= Dialogs::MAX_TEXT {
        return chars.collect();
    }
    // Keep the warning at the start and the folder name (including .damaged.N) at the end.
    let prefix = Dialogs::MAX_TEXT / 2;
    let suffix = Dialogs::MAX_TEXT - prefix - 1;
    let mut short: String = chars.clone().take(prefix).collect();
    short.push('…');
    short.extend(chars.skip(count - suffix));
    short
}

pub(crate) fn message(dialogs: &mut Dialogs, text: &str) {
    if let Err(error) = dialogs.message(bounded(text)) {
        report(&error.to_string());
    }
}

/// A failed launch has no workspace or plugins. The empty host supplies the text measurer.
pub(crate) struct FailedLaunch {
    dialogs: Dialogs,
    theme: Theme,
}

/// Leave space for a workspace warning, a repair report and an overflow count.
pub(crate) fn startup_reports(dialogs: &mut Dialogs, reports: &[String]) {
    const LIMIT: usize = Dialogs::MAX_QUEUED - 3;
    for text in reports.iter().take(LIMIT) {
        message(dialogs, text);
    }
    if reports.len() > LIMIT {
        message(
            dialogs,
            &format!("Other startup problems: {}", reports.len() - LIMIT),
        );
    }
}

/// Prepare the failure window before main starts the desktop event loop.
pub(crate) fn failure_window(
    reports: &[String],
    reason: &str,
) -> Result<(Host, FailedLaunch, WindowOptions), DesktopError> {
    let mut dialogs = Dialogs::new();
    message(&mut dialogs, &format!("Couldn't start AChart: {reason}"));
    startup_reports(&mut dialogs, reports);
    let temp = env::temp_dir();
    let host = new_host(&temp, &temp)?;
    let theme = Theme::new(SYSTEM_MODE_AT_START);
    let options = window_options(theme.clone());
    Ok((host, FailedLaunch { dialogs, theme }, options))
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
