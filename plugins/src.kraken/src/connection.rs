//! What the source and the quotes tell the host about their connections.

use achart_sdk::host::source::{self, ConnectionState};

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
