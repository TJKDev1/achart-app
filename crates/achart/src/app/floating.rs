//! Which part of a window a toast or a notice floats in.

use achart_desktop::{Host, LogicalSize, WindowKey};
use achart_draw::Rect;
use achart_draw::theme::LengthToken;
use achart_view::{Area, Span};

use super::AChart;
use crate::foot;

/// How high a chart's time axis is, in pixels. The engine's chart keeps this room and doesn't say so.
const TIME_AXIS_HEIGHT: f32 = 24.0;

impl AChart {
    /// The part of `window` whose foot its toast stands at: the charts, or the whole window while
    /// Settings or the plugin manager covers them, and above the notice if one shows.
    pub(crate) fn toast_area(
        &self,
        host: &Host,
        window: WindowKey,
        size: LogicalSize<u32>,
    ) -> Rect {
        let area = if self.settings_in(window) || self.toasts.is_over_manager() {
            self.window_area(host, window, size)
        } else {
            self.charts_area(host, window, size)
        };
        let notice = if self.loading_in(window) || self.notices.shows(window) {
            foot::height(&self.theme) + self.theme.length(LengthToken::SmallSpace)
        } else {
            0.0
        };
        Rect {
            height: area.height - notice,
            ..area
        }
    }

    /// Where the charts of `window` were last drawn, without the dates under them. What floats there
    /// covers none of the panels around them, where orders are placed, changed and cancelled. A
    /// window that shows no chart has its whole area.
    pub(super) fn charts_area(
        &self,
        host: &Host,
        window: WindowKey,
        size: LogicalSize<u32>,
    ) -> Rect {
        self.drawn_charts(window).map_or_else(
            || self.window_area(host, window, size),
            |charts| Rect {
                height: charts.height - TIME_AXIS_HEIGHT,
                ..charts
            },
        )
    }

    /// Where the charts that `window` shows were last drawn, or `None` if it shows none.
    fn drawn_charts(&self, window: WindowKey) -> Option<Rect> {
        let open = self.windows.window(window)?;
        let layout = open.layout()?;
        let active = open.focus()?;
        let drawn = |chart| open.view(chart)?.last_area();
        let own = drawn(active)?;
        let all = layout.charts().into_iter();
        let all = all.filter_map(|(chart, _)| drawn(chart));
        let all = all.fold(own, around);
        // A chart shown alone has more than its share, and the others keep the area they had.
        let mut shares = layout.areas(all).into_iter();
        let (_, share) = shares.find(|&(chart, _)| chart == active)?;
        Some(rect(if is_as_large(own, share) { all } else { own }))
    }

    /// All of `window` above its status bar.
    fn window_area(&self, host: &Host, window: WindowKey, size: LogicalSize<u32>) -> Rect {
        // Window sizes are far below where `f32` loses whole pixels.
        #[expect(clippy::cast_precision_loss, reason = "window sizes fit in f32")]
        let (width, height) = (size.width as f32, size.height as f32);
        Rect {
            x: 0.0,
            y: 0.0,
            width,
            height: height - self.status_bar_height(host, window),
        }
    }
}

/// The smallest area around both.
fn around(a: Area, b: Area) -> Area {
    let span = |a: Span, b: Span| Span::new(a.min().min(b.min()), a.max().max(b.max()));
    Area {
        x: span(a.x, b.x),
        y: span(a.y, b.y),
    }
}

/// Whether both have the same width and height, but for less than half a pixel.
fn is_as_large(a: Area, b: Area) -> bool {
    let length = |span: Span| span.max() - span.min();
    let is_same = |a: Span, b: Span| (length(a) - length(b)).abs() < 0.5;
    is_same(a.x, b.x) && is_same(a.y, b.y)
}

/// `area` as a rectangle to draw in.
// A window's pixels are far below where `f32` loses whole ones.
#[expect(clippy::cast_possible_truncation, reason = "window pixels fit in f32")]
fn rect(area: Area) -> Rect {
    let (x, y) = (area.x.min(), area.y.min());
    Rect {
        x: x as f32,
        y: y as f32,
        width: (area.x.max() - x) as f32,
        height: (area.y.max() - y) as f32,
    }
}

#[cfg(test)]
mod tests;
