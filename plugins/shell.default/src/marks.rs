//! The room the top bar leaves for the host's marks.
//!
//! The host draws a mark at the window's top right for each panel that is open but not on show, if
//! its plugin holds a permission (engine ADR 0064). A mark lies over whatever the shell draws there
//! and takes its clicks, so the top bar's controls end before the first one.
//!
//! The View doesn't say where the marks are, so this repeats how the engine lays them out
//! (`achart-desktop`'s `windows/shell/hidden.rs`). Remove it once engine #1078 lands.

use achart_sdk::draw::text::Measure;
use achart_sdk::shell::{WindowPanel, WindowView};

use crate::layout::{Metrics, text_width};

/// The least width of a mark's dot, which is as wide as `space.small`.
const LEAST_DOT: f32 = 4.0;

/// Where the top bar's controls have to end in `view`, if the shell places only the panel `shown`:
/// `space.small` before the host's first mark. `None` while every panel shows.
///
/// A shell doesn't know which plugins hold a permission, so each panel counts.
pub(crate) fn controls_end(
    view: &WindowView,
    shown: Option<u64>,
    metrics: &Metrics,
    measure: &dyn Measure,
) -> Option<f32> {
    let marks: Vec<f32> = view
        .panels
        .iter()
        .filter(|panel| Some(panel.node) != shown)
        .map(|panel| mark_width(panel, metrics, measure))
        .collect();
    // `space.small` stands after each mark, the last one's before the window's edge.
    let taken: f32 = marks.iter().map(|width| width + metrics.space_sm).sum();
    (!marks.is_empty()).then_some(view.width - taken - metrics.space_sm)
}

/// The width of the host's mark for `panel`: a dot and the panel's title, or its plugin's id without
/// one, in `size.text-sm`, with `space.small` between them and at the ends.
fn mark_width(panel: &WindowPanel, metrics: &Metrics, measure: &dyn Measure) -> f32 {
    let label = if panel.title.is_empty() {
        &panel.plugin
    } else {
        &panel.title
    };
    let dot = metrics.space_sm.max(LEAST_DOT);
    text_width(label, metrics.text_sm, measure) + dot + 3.0 * metrics.space_sm
}
