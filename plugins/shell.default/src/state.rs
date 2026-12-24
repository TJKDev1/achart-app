//! Persisted layout state for `shell.default`, saved inside the workspace (`Save` / `Start`).
//!
//! Format version 2 (little-endian):
//! - 4 bytes magic `b"ACSD"`
//! - 1 byte version (`2`)
//! - 1 byte flags (`bit 0`: show the left rail; `bit 1`: show panel dock)
//! - 4 bytes `u32` count of per-window isolated-chart tabs, followed by `(window_id: u64, chart_id: u64)`
//! - 4 bytes `u32` count of per-window active panel tabs, followed by `(window_id: u64, node: u64)`
//! - 4 bytes `u32` count of windows with a [`TradeLayout`] other than the first, followed by
//!   `(window_id: u64, flags: u64)` (`bit 0`: in Trade mode; `bit 1`: the ticket is closed;
//!   `bit 2`: the positions are closed)
//!
//! Version 1 ends before that last table, and every window is as it starts. The shell still writes
//! it while that is so.

use core::fmt;
use std::collections::{BTreeMap, BTreeSet};

use achart_sdk::core::{ChartId, WindowId};
use achart_sdk::shell::{KeyboardTarget, WindowChart, WindowPanel, WindowView};

use crate::trade::Part;

const MAGIC: &[u8; 4] = b"ACSD";
const VERSION: u8 = 2;
/// The version without a table of [`TradeLayout`]s.
const VERSION_WITHOUT_TRADE: u8 = 1;
const FLAG_RAIL: u8 = 0b01;
const FLAG_PANELS: u8 = 0b10;
const VALID_FLAGS: u8 = 0b11;
const FLAG_TRADE: u8 = 0b001;
const FLAG_TICKET_CLOSED: u8 = 0b010;
const FLAG_POSITIONS_CLOSED: u8 = 0b100;
const VALID_TRADE_FLAGS: u8 = 0b111;

/// Encoded size of one `(u64, u64)` table entry.
const PAIR_BYTES: usize = 16;

/// Why saved `shell.default` bytes could not be decoded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum StateError {
    UnknownHeader,
    UnsupportedVersion(u8),
    UnknownFlags(u8),
    CountOverflow,
    Truncated,
    TrailingBytes(usize),
}

impl fmt::Display for StateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownHeader => f.write_str("saved shell state has an unknown header"),
            Self::UnsupportedVersion(version) => {
                write!(
                    f,
                    "saved shell state has version {version}, expected {VERSION}"
                )
            }
            Self::UnknownFlags(flags) => {
                write!(f, "saved shell state has unknown flags 0x{flags:02x}")
            }
            Self::CountOverflow => f.write_str("saved shell state count overflow"),
            Self::Truncated => f.write_str("saved shell state ended early"),
            Self::TrailingBytes(count) => {
                write!(f, "saved shell state has {count} trailing bytes")
            }
        }
    }
}

/// What a window shows for trading, as it starts: TA mode, and with Trade chosen both
/// its parts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct TradeLayout {
    /// The user chose Trade.
    pub(crate) on: bool,
    /// The user closed the ticket.
    pub(crate) ticket_closed: bool,
    /// The user closed the positions under the charts.
    pub(crate) positions_closed: bool,
}

impl TradeLayout {
    /// Whether the user closed `part`.
    pub(crate) const fn is_closed(self, part: Part) -> bool {
        match part {
            Part::Ticket => self.ticket_closed,
            Part::Positions => self.positions_closed,
        }
    }

    /// Closes `part`, or shows it.
    pub(crate) const fn set_closed(&mut self, part: Part, closed: bool) {
        match part {
            Part::Ticket => self.ticket_closed = closed,
            Part::Positions => self.positions_closed = closed,
        }
    }

    /// The flags that are set, added up, since each has a bit of its own.
    fn flags(self) -> u8 {
        let flags = [
            (self.on, FLAG_TRADE),
            (self.ticket_closed, FLAG_TICKET_CLOSED),
            (self.positions_closed, FLAG_POSITIONS_CLOSED),
        ];
        let set = flags.into_iter().filter(|&(is_set, _)| is_set);
        set.map(|(_, flag)| flag).sum()
    }

    fn of_flags(flags: u64) -> Result<Self, StateError> {
        let known = u8::try_from(flags).unwrap_or(u8::MAX);
        if known & !VALID_TRADE_FLAGS != 0 {
            return Err(StateError::UnknownFlags(known));
        }
        Ok(Self {
            on: known & FLAG_TRADE != 0,
            ticket_closed: known & FLAG_TICKET_CLOSED != 0,
            positions_closed: known & FLAG_POSITIONS_CLOSED != 0,
        })
    }
}

/// Layout choices of `shell.default`, persisted in the workspace except for
/// [`last_chart`](Self::last_chart).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct LayoutState {
    /// Whether the left rail is shown when the window is wide enough.
    pub(crate) show_rail: bool,
    /// Whether the right panel dock is shown when a window holds panels.
    pub(crate) show_panels: bool,
    /// The chart isolated in each window when a single-chart tab is picked instead of `All`.
    pub(crate) isolated: BTreeMap<WindowId, ChartId>,
    /// The selected panel node in each window's right dock when multiple panels are open.
    pub(crate) active_panel: BTreeMap<WindowId, u64>,
    /// What each window shows for trading, if it isn't what a window starts with.
    pub(crate) trade: BTreeMap<WindowId, TradeLayout>,
    /// The chart that last had the keyboard in each window: the one the user pressed last. It isn't
    /// saved, since the host gives the keyboard of a window it opens to the first chart.
    pub(crate) last_chart: BTreeMap<WindowId, ChartId>,
}

impl Default for LayoutState {
    fn default() -> Self {
        Self {
            show_rail: true,
            show_panels: true,
            isolated: BTreeMap::new(),
            active_panel: BTreeMap::new(),
            trade: BTreeMap::new(),
            last_chart: BTreeMap::new(),
        }
    }
}

impl LayoutState {
    /// Remembers the chart of `view` that has the keyboard. While the shell or a panel has it, the
    /// one before stays, unless that chart is gone.
    pub(crate) fn follow_keyboard(&mut self, view: &WindowView) {
        if let KeyboardTarget::Chart(chart) = view.keyboard {
            self.last_chart.insert(view.window, chart);
        } else if self.last_chart_in(view).is_none() {
            self.last_chart.remove(&view.window);
        }
    }

    /// The chart of `view` that last had the keyboard, if it's still there.
    fn last_chart_in<'a>(&self, view: &'a WindowView) -> Option<&'a WindowChart> {
        let id = self.last_chart.get(&view.window).copied()?;
        view.charts.iter().find(|chart| chart.id == id)
    }

    /// The chart of `view` whose keyboard it is, now or once a menu or a panel gives it back. The
    /// app's commands act on it, and the app marks its chart type. It is the first chart until the
    /// user presses another, as in the host.
    pub(crate) fn keyboard_chart<'a>(&self, view: &'a WindowView) -> Option<&'a WindowChart> {
        self.last_chart_in(view).or_else(|| view.charts.first())
    }

    /// The chart isolated in `view`, if one is selected and still present in `view.charts`.
    pub(crate) fn isolated_in<'a>(&self, view: &'a WindowView) -> Option<&'a WindowChart> {
        let id = self.isolated.get(&view.window).copied()?;
        view.charts.iter().find(|chart| chart.id == id)
    }

    /// The active chart of `view`, which the bar and the status bar speak of: the isolated chart when
    /// valid, else the one the user pressed last.
    pub(crate) fn active_chart<'a>(&self, view: &'a WindowView) -> Option<&'a WindowChart> {
        self.isolated_in(view).or_else(|| self.keyboard_chart(view))
    }

    /// The active panel docked in `view`, or `None` if the window has no panels.
    pub(crate) fn active_panel_in<'a>(&self, view: &'a WindowView) -> Option<&'a WindowPanel> {
        if let Some(&saved) = self.active_panel.get(&view.window)
            && let Some(panel) = view.panels.iter().find(|panel| panel.node == saved)
        {
            return Some(panel);
        }
        view.panels.first()
    }

    /// Encodes the state for `Save`, keeping only windows in `live_windows` once at least one
    /// window has been viewed so closed windows drop out over time.
    pub(crate) fn encode(&self, live_windows: Option<&BTreeSet<WindowId>>) -> Vec<u8> {
        let keep = |window: &WindowId| live_windows.is_none_or(|live| live.contains(window));
        let isolated: Vec<(u64, u64)> = self
            .isolated
            .iter()
            .filter(|(window, _)| keep(window))
            .map(|(window, chart)| (window.0, chart.0))
            .collect();
        let active_panel: Vec<(u64, u64)> = self
            .active_panel
            .iter()
            .filter(|(window, _)| keep(window))
            .map(|(window, &node)| (window.0, node))
            .collect();
        let trade: Vec<(u64, u64)> = self
            .trade
            .iter()
            .filter(|&(window, &layout)| keep(window) && layout != TradeLayout::default())
            .map(|(window, layout)| (window.0, layout.flags().into()))
            .collect();
        let flags = match (self.show_rail, self.show_panels) {
            (false, false) => 0,
            (true, false) => FLAG_RAIL,
            (false, true) => FLAG_PANELS,
            (true, true) => VALID_FLAGS,
        };
        let mut out = Vec::new();
        out.extend_from_slice(MAGIC);
        out.push(if trade.is_empty() {
            VERSION_WITHOUT_TRADE
        } else {
            VERSION
        });
        out.push(flags);
        write_pairs(&mut out, &isolated);
        write_pairs(&mut out, &active_panel);
        if !trade.is_empty() {
            write_pairs(&mut out, &trade);
        }
        out
    }

    /// Decodes a saved state from `Start`, rejecting unknown versions, flags or trailing bytes.
    ///
    /// # Errors
    ///
    /// Returns the [`StateError`] describing why `bytes` aren't a valid layout state.
    pub(crate) fn decode(bytes: &[u8]) -> Result<Self, StateError> {
        let mut reader = ByteReader::new(bytes);
        if &reader.array::<4>()? != MAGIC {
            return Err(StateError::UnknownHeader);
        }
        let [version] = reader.array::<1>()?;
        if version != VERSION && version != VERSION_WITHOUT_TRADE {
            return Err(StateError::UnsupportedVersion(version));
        }
        let [flags] = reader.array::<1>()?;
        if flags & !VALID_FLAGS != 0 {
            return Err(StateError::UnknownFlags(flags));
        }
        let isolated_pairs = read_pairs(&mut reader)?;
        let panel_pairs = read_pairs(&mut reader)?;
        let trade_pairs = if version == VERSION {
            read_pairs(&mut reader)?
        } else {
            Vec::new()
        };
        if !reader.is_empty() {
            return Err(StateError::TrailingBytes(reader.remaining()));
        }
        let isolated = isolated_pairs
            .into_iter()
            .map(|(window, chart)| (WindowId(window), ChartId(chart)))
            .collect();
        let active_panel = panel_pairs
            .into_iter()
            .map(|(window, node)| (WindowId(window), node))
            .collect();
        let trade = trade_pairs
            .into_iter()
            .map(|(window, flags)| Ok((WindowId(window), TradeLayout::of_flags(flags)?)))
            .collect::<Result<_, StateError>>()?;
        Ok(Self {
            show_rail: flags & FLAG_RAIL != 0,
            show_panels: flags & FLAG_PANELS != 0,
            isolated,
            active_panel,
            trade,
            last_chart: BTreeMap::new(),
        })
    }
}

fn write_pairs(out: &mut Vec<u8>, pairs: &[(u64, u64)]) {
    let count = u32::try_from(pairs.len()).unwrap_or(u32::MAX);
    out.extend_from_slice(&count.to_le_bytes());
    for &(first, second) in pairs {
        out.extend_from_slice(&first.to_le_bytes());
        out.extend_from_slice(&second.to_le_bytes());
    }
}

fn read_pairs(reader: &mut ByteReader<'_>) -> Result<Vec<(u64, u64)>, StateError> {
    let count = usize::try_from(reader.u32()?).map_err(|_overflow| StateError::CountOverflow)?;
    let needed = count
        .checked_mul(PAIR_BYTES)
        .ok_or(StateError::CountOverflow)?;
    if needed > reader.remaining() {
        return Err(StateError::Truncated);
    }
    let mut pairs = Vec::with_capacity(count);
    for _ in 0..count {
        let first = reader.u64()?;
        let second = reader.u64()?;
        pairs.push((first, second));
    }
    Ok(pairs)
}

/// Bounds-checked byte reader over a saved shell state slice.
struct ByteReader<'a> {
    bytes: &'a [u8],
}

impl<'a> ByteReader<'a> {
    const fn new(bytes: &'a [u8]) -> Self {
        Self { bytes }
    }

    const fn remaining(&self) -> usize {
        self.bytes.len()
    }

    const fn is_empty(&self) -> bool {
        self.bytes.is_empty()
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N], StateError> {
        let Some((head, tail)) = self.bytes.split_at_checked(N) else {
            return Err(StateError::Truncated);
        };
        self.bytes = tail;
        head.try_into().map_err(|_len| StateError::Truncated)
    }

    fn u32(&mut self) -> Result<u32, StateError> {
        Ok(u32::from_le_bytes(self.array::<4>()?))
    }

    fn u64(&mut self) -> Result<u64, StateError> {
        Ok(u64::from_le_bytes(self.array::<8>()?))
    }
}
