//! The problems of the graph's series: a few words at the foot of each window that shows the
//! series, and the whole message on stderr (DESIGN-SYSTEM §4). The app's own notices, such as
//! one for a workspace that didn't open, show the same way, and come before a series problem while
//! they last. A standing notice, such as one that the app saves nothing this run, shows in every
//! window that shows no other, so a problem that clears brings it back.
//!
//! A problem that lasts until something changes, such as a source whose bars lack a column,
//! stays until the series binds again. One that may pass by itself, such as a failed Draw or a
//! slow one, shows for [`NOTICE_FOR`].

use std::collections::BTreeMap;

use achart_chart::{Problem, SeriesInstances, SeriesProblem};
use achart_core::{Graph, SchemaMismatch, SeriesId, Timestamp};
use achart_desktop::{LogicalSize, WindowKey};
use achart_draw::theme::{ColorToken, FontToken, LengthToken, Theme, WeightToken};
use achart_draw::{Command, Dash, Length, Paint, Point, Rect, Stroke};
use achart_series::Unfit;

use crate::bundled::{VOLUME, series_title};
use crate::picker::NOTICE_FOR;
use crate::picker::draw::CHAR_WIDTH;
use crate::report;
use crate::toast::toast_height;

/// A notice a window shows.
#[derive(Debug)]
struct Shown {
    label: String,
    until: Until,
}

/// How long a notice stays.
#[derive(Clone, Copy, Debug)]
enum Until {
    /// Until the series binds again and its outputs fit, or goes.
    Bound(SeriesId),
    /// For [`NOTICE_FOR`] from when it first showed, `None` until the next step.
    Shown(Option<Timestamp>),
}

/// The notice each window shows, if any.
#[derive(Debug, Default)]
pub(crate) struct Notices {
    shown: BTreeMap<WindowKey, Shown>,
    /// The app's own passing notices, which a window shows before its series problem.
    app: BTreeMap<WindowKey, Shown>,
    /// The app's own notices that stay until the app takes them down, as while an install
    /// compiles. A window shows its passing notice over one and its series problem under it.
    until_taken_down: BTreeMap<WindowKey, String>,
    /// The label every window shows while it shows no other notice, until the app quits.
    standing: Option<String>,
    /// Whether a notice came or went since [`take_changed`](Self::take_changed).
    changed: bool,
}

/// The windows that show series `id` on `graph`: the windows of the charts it is placed on.
fn windows_of(graph: &Graph, id: SeriesId) -> Vec<WindowKey> {
    let mut windows: Vec<WindowKey> = graph
        .series(id)
        .into_iter()
        .flat_map(|series| &series.placements)
        .filter_map(|placement| graph.chart(placement.chart))
        .map(|state| WindowKey(state.window.0))
        .collect();
    windows.sort_unstable();
    windows.dedup();
    windows
}

impl Notices {
    /// Reports each of `problems` in full, and shows each one's label in the windows that show
    /// its series on `graph`, or in `drawn`, the window whose draw found it, if the series is
    /// gone. A window shows the last problem it got.
    pub(crate) fn add(&mut self, graph: &Graph, drawn: WindowKey, problems: &[SeriesProblem]) {
        for problem in problems {
            let kind = graph
                .series(problem.series)
                .map(|series| series.kind.as_str());
            // A source without volume is an ordinary source, so its chart shows no bars and says
            // nothing.
            if kind == Some(VOLUME) && lacks_volume(&problem.kind) {
                continue;
            }
            report(&format!(
                "{} ({}): {}",
                kind.unwrap_or("a removed series"),
                problem.series,
                problem.kind
            ));
            let label = label(&problem.kind, series_title(kind.unwrap_or_default()));
            let until = if lasts(&problem.kind) {
                Until::Bound(problem.series)
            } else {
                Until::Shown(None)
            };
            let mut windows = windows_of(graph, problem.series);
            if windows.is_empty() {
                windows.push(drawn);
            }
            for window in windows {
                let shown = Shown {
                    label: label.clone(),
                    until,
                };
                self.shown.insert(window, shown);
                self.changed = true;
            }
        }
    }

    /// Shows `label` in `window` for [`NOTICE_FOR`] from the next step, before any series
    /// problem the window shows.
    pub(crate) fn show_passing(&mut self, window: WindowKey, label: &str) {
        let label = label.to_owned();
        let until = Until::Shown(None);
        self.app.insert(window, Shown { label, until });
        self.changed = true;
    }

    /// Shows `label` in `window`, before any series problem there, until
    /// [`take_down`](Self::take_down) removes it. A passing notice shows over it while it lasts.
    pub(crate) fn show_until_taken_down(&mut self, window: WindowKey, label: &str) {
        self.until_taken_down.insert(window, label.to_owned());
        self.changed = true;
    }

    /// Takes down the notice [`show_until_taken_down`](Self::show_until_taken_down) put in
    /// `window`, if it's still there.
    pub(crate) fn take_down(&mut self, window: WindowKey) {
        if self.until_taken_down.remove(&window).is_some() {
            self.changed = true;
        }
    }

    /// Shows `label` in every window that shows no other notice, until the app quits.
    pub(crate) fn show_standing(&mut self, label: &str) {
        self.standing = Some(label.to_owned());
        self.changed = true;
    }

    /// Takes down the standing notice, such as when the app starts saving.
    pub(crate) fn take_down_standing(&mut self) {
        self.standing = None;
        self.changed = true;
    }

    /// Takes down each notice whose series bound again or went, as `graph` and `series` say,
    /// starts the clock of each new passing notice at `now`, and takes down each that showed for
    /// [`NOTICE_FOR`].
    pub(crate) fn step(&mut self, now: Timestamp, graph: &Graph, series: &SeriesInstances) {
        let before = self.shown.len() + self.app.len();
        let mut stays = |_: &WindowKey, shown: &mut Shown| match &mut shown.until {
            Until::Bound(id) => graph.series(*id).is_some() && series.bound(*id).is_none(),
            Until::Shown(at) => now.0.saturating_sub(at.get_or_insert(now).0) < NOTICE_FOR,
        };
        self.shown.retain(&mut stays);
        self.app.retain(stays);
        self.changed |= self.shown.len() + self.app.len() != before;
    }

    /// Whether a notice came or went since the last call.
    pub(crate) fn take_changed(&mut self) -> bool {
        std::mem::take(&mut self.changed)
    }

    /// Whether `window` shows a notice.
    pub(crate) fn shows(&self, window: WindowKey) -> bool {
        self.label(window).is_some()
    }

    /// The label `window` shows: the app's passing notice's, or else the one that stays until
    /// taken down, or else its series problem's, or else the standing one.
    fn label(&self, window: WindowKey) -> Option<&str> {
        let passing = self.app.get(&window).map(|shown| shown.label.as_str());
        passing
            .or_else(|| self.until_taken_down.get(&window).map(String::as_str))
            .or_else(|| self.shown.get(&window).map(|shown| shown.label.as_str()))
            .or(self.standing.as_deref())
    }

    /// Forgets the notice of `window`, which closed.
    pub(crate) fn close(&mut self, window: WindowKey) {
        self.shown.remove(&window);
        self.app.remove(&window);
        self.until_taken_down.remove(&window);
    }

    /// The notice of `window`, of `size`, drawn in `theme`: its label on a raised surface,
    /// centred above the window's foot, raised `above` more to clear a status bar. Empty if it
    /// has none.
    pub(crate) fn draw(
        &self,
        window: WindowKey,
        theme: &Theme,
        size: LogicalSize<u32>,
        above: f32,
    ) -> Vec<Command> {
        let Some(label) = self.label(window) else {
            return Vec::new();
        };
        Self::draw_label(label, theme, size, above)
    }

    /// `label` as a notice in a window of `size`, raised `above` more than a notice sits.
    pub(crate) fn draw_label(
        label: &str,
        theme: &Theme,
        size: LogicalSize<u32>,
        above: f32,
    ) -> Vec<Command> {
        let font = theme.length(LengthToken::TextMd);
        let padding = theme.length(LengthToken::MediumSpace);
        // Labels are a few words, far below where `f32` loses whole numbers.
        #[expect(clippy::cast_precision_loss, reason = "a label of a few words")]
        let text_width = label.chars().count() as f32 * font * CHAR_WIDTH;
        let (width, height) = (text_width + 2.0 * padding, toast_height(theme));
        // Window sizes are far below where `f32` loses whole pixels.
        #[expect(clippy::cast_precision_loss, reason = "window sizes fit in f32")]
        let (window_width, window_height) = (size.width as f32, size.height as f32);
        let x = (window_width - width) / 2.0;
        let y = window_height - height - theme.length(LengthToken::LargeSpace) - above;
        let (right, bottom) = (x + width, y + height);
        let corner = Point::new(x, y);
        vec![
            Command::FillRects {
                color: Paint::Token(ColorToken::Surface2),
                rects: vec![Rect {
                    x,
                    y,
                    width,
                    height,
                }],
            },
            Command::Polyline {
                stroke: Stroke {
                    color: Paint::Token(ColorToken::Border),
                    width: Length::Token(LengthToken::ThinLineWidth),
                    dash: Dash::SOLID,
                },
                points: vec![
                    corner,
                    Point::new(right, y),
                    Point::new(right, bottom),
                    Point::new(x, bottom),
                    corner,
                ],
            },
            Command::Text {
                // The baseline sits about a quarter of a font size above the text's foot.
                origin: Point::new(x + padding, bottom - padding - font * 0.25),
                content: label.to_owned(),
                size: Length::Token(LengthToken::TextMd),
                color: Paint::Token(ColorToken::Text),
                font: FontToken::Ui.into(),
                weight: WeightToken::Text.into(),
            },
        ]
    }
}

/// Whether `problem` is that the series' source has no `volume` column.
fn lacks_volume(problem: &Problem) -> bool {
    matches!(
        problem,
        Problem::Unfit(Unfit::Input {
            mismatch: SchemaMismatch::MissingColumn { column },
            ..
        }) if column == "volume"
    )
}

/// Whether `problem` lasts until the series binds again: until its kind, settings or outputs
/// change. A failed Feed or Draw, or a slow Draw, may pass by itself.
fn lasts(problem: &Problem) -> bool {
    match problem {
        Problem::UnknownKind(_) | Problem::Start(_) | Problem::Bind(_) | Problem::Unfit(_) => true,
        Problem::Feed(_) | Problem::Draw(_) | Problem::OverBudget { .. } => false,
    }
}

/// A few words for `problem` of a series called `title`, for a notice.
pub(crate) fn label(problem: &Problem, title: &str) -> String {
    match problem {
        Problem::UnknownKind(_) => format!("{title} missing"),
        Problem::Start(_) => format!("{title} didn't start"),
        Problem::Unfit(_) => "Data doesn't fit".into(),
        Problem::Bind(_) | Problem::Feed(_) | Problem::Draw(_) => format!("{title} failed"),
        Problem::OverBudget { .. } => format!("{title} slow"),
    }
}

#[cfg(test)]
mod tests;
