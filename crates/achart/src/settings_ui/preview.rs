//! The small chart beside a plugin's page, which shows what its settings do (`docs/SETTINGS.md` §3).

use achart_chart::{ChartError, ChartView};
use achart_core::ChartId;
use achart_desktop::Host;
use achart_draw::theme::Theme;
use achart_draw::{Command, Rect};
use achart_view::{Area, Chart, ChartRange, Latest, Span};

use super::layout::frame_line;

/// How wide the preview draws each bar, in pixels, so it fits about 50.
const BAR_WIDTH: f64 = 3.5;
/// How many bars' room it leaves right of the newest one.
const BARS_OF_ROOM: f64 = 3.0;

/// The preview's own view of the chart. Its caches are its own too, so drawing it leaves the
/// window's chart as it was.
#[derive(Debug)]
pub(super) struct Preview {
    view: ChartView,
    /// What the chart last drew, until the screen takes it.
    drawn: Vec<Command>,
}

impl Preview {
    /// A preview that writes prices and times as `view`, the window's own view of the chart, does.
    pub(super) fn new(view: &ChartView) -> Self {
        let mut view = view.clone();
        view.forget_pointer();
        // It says whether that changed anything, and nothing was drawn yet.
        let _changed = view.set_show_legend(false);
        // The window's readout isn't in the preview, so its lines needn't start right of it.
        let _changed = view.set_header_width(None);
        Self {
            view,
            drawn: Vec::new(),
        }
    }

    /// Draws the newest bars of `chart` in `rect` of the window, in `theme`, whatever times the
    /// window's own chart shows.
    pub(super) fn draw(
        &mut self,
        host: &mut Host,
        (id, chart): (ChartId, &Chart),
        rect: Rect,
        theme: &Theme,
    ) -> Result<(), ChartError> {
        let mut chart = chart.clone();
        // Both are finite and in range, so this never falls back.
        chart.range =
            Latest::new(BAR_WIDTH, BARS_OF_ROOM).map_or(ChartRange::All, ChartRange::Latest);
        let area = Area {
            x: Span::new(f64::from(rect.x), f64::from(rect.x + rect.width)),
            y: Span::new(f64::from(rect.y), f64::from(rect.y + rect.height)),
        };
        let (graph, series, measure) = host.measured_draw_parts();
        let parts = (graph, series);
        let mut commands =
            self.view
                .draw_in_measured(parts, (id, &chart), area, (theme, measure))?;
        theme.resolve_tokens(&mut commands, Theme::BACKGROUND_STEP);
        commands.push(frame_line(rect));
        self.drawn = commands;
        Ok(())
    }

    /// What the chart drew for this frame.
    pub(super) fn take(&mut self) -> Vec<Command> {
        std::mem::take(&mut self.drawn)
    }
}
