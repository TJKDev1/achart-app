//! When a connection counts as lost, and what the source and the quotes tell the host about theirs.

use achart_sdk::core::Timestamp;
use achart_sdk::host::source::{self, ConnectionState};

/// How long a connection may bring nothing before it counts as lost, as after the computer slept or a
/// router dropped it. Nothing closes the socket then. The desktop host pings a quiet one and gives it
/// up after a minute (engine ADR 0072), and by a clock that may stand still while the computer sleeps.
///
/// Kraken sends a heartbeat every second while a connection has a subscription, on the `ohlc` channel
/// as on `ticker`, so a pair that nobody trades isn't silent.
const SILENT_FOR: i64 = 30_000_000_000;

/// When a connection last brought something, whatever it was. Starting it counts too, so one that
/// never opens is lost as well.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct LastHeard(Option<Timestamp>);

impl LastHeard {
    /// Notes that something came at `now`, or that the connection started.
    pub(crate) fn note(&mut self, now: Timestamp) {
        self.0 = Some(now);
    }

    /// Whether nothing has come for [`SILENT_FOR`]. What has arrived must be read before, since the
    /// computer may have slept while it waited.
    pub(crate) fn is_silent(self, now: Timestamp) -> bool {
        self.0
            .is_some_and(|heard| now.0.saturating_sub(heard.0) >= SILENT_FOR)
    }
}

/// The connection state an instance last told the host, so it tells it only a change.
#[derive(Debug, Default)]
pub(crate) struct ConnectionReport {
    told: Option<ConnectionState>,
}

impl ConnectionReport {
    /// Tells the host `state` if it changed since the last report. A report is a host call and
    /// sends nothing over the network. A refused one isn't tried again until the state changes, so
    /// a host that refuses it costs one call a change.
    pub(crate) fn tell(&mut self, state: ConnectionState) {
        if self.told != Some(state) {
            self.told = Some(state);
            // Natively there's no host, and a host that refuses it changes nothing shown.
            let _told = source::set_connection_state(state);
        }
    }
}
