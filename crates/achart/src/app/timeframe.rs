//! What the app says about a timeframe the shell sets. The host loads the bars and names the chart by
//! them, in one step (engine ADR 0064). A source marks the setting that picks it with the alias
//! "timeframe" ([`is_timeframe`](crate::charts::is_timeframe)).

use achart_desktop::{ShellEffect, TimeframeRefusal};

use super::AChart;
use crate::charts::NotOpened;
use crate::report;

impl AChart {
    /// Says in its window why a chart didn't change to the timeframe the shell asked for, if `effect`
    /// tells of one: the host refused it, or left it to the app because the chart has no source, or
    /// one that doesn't say which of its settings picks it. Nothing changed. Returns whether the
    /// windows draw again, with the notice.
    pub(super) fn timeframe_refused(&mut self, effect: &ShellEffect) -> bool {
        let (window, timeframe, error) =
            if let ShellEffect::SetTimeframe {
                window, timeframe, ..
            } = effect
            {
                (window, timeframe, NotOpened::NoTimeframe)
            } else if let ShellEffect::TimeframeRefused {
                window,
                timeframe,
                reason,
                ..
            } = effect
            {
                let error = match reason {
                    TimeframeRefusal::NotOffered => NotOpened::NoTimeframe,
                    TimeframeRefusal::NotLoaded(why) | TimeframeRefusal::HalfMade(why) => {
                        NotOpened::Graph(why.clone())
                    }
                };
                (window, timeframe, error)
            } else {
                return false;
            };
        report(&format!("couldn't show {timeframe}: {error}"));
        self.notices.show_passing(*window, error.label());
        true
    }
}

#[cfg(test)]
mod tests;
