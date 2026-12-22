//! Theme-scaled geometry for the Workstation layout (DESIGN-SYSTEM §2 and §4).
//!
//! Every size derives from the theme's [`Lengths`] tokens and measured text, so no pixel size is
//! hardcoded. The top bar is one control high with `space.medium` above and below it. When a window
//! shrinks, the drawing-tools rail and panel dock collapse before the chart loses its minimum
//! space.

use achart_sdk::draw::text::{Measure, Run};
use achart_sdk::draw::theme::{FontToken, LengthToken, Lengths, WeightToken};
use achart_sdk::draw::{Font, Point, Rect, Weight};
use achart_ui::Area as UiArea;

/// Em-multiples of `size.text-md` that keep docked panels and charts readable across text scales.
/// 18 em: 234 px at 13 px `size.text-md`.
const DOCK_EM_WIDTH: f32 = 18.0;
const MIN_CHART_EM_WIDTH: f32 = 16.0;
const MIN_DOCK_EM_WIDTH: f32 = 8.0;
/// The widest name the rail writes, before it cuts it: 5 em, 65 px at 13 px `size.text-md`.
const RAIL_LABEL_EM_WIDTH: f32 = 5.0;

/// Plugin length token name for the large corner price readout (DESIGN-SYSTEM §3).
pub(crate) const READOUT_SIZE_TOKEN: &str = "readout-size";
/// Default readout font size (32 px) expressed relative to AChart's 18 px `size.text-xl` token so
/// text-scale presets scale the readout even when a theme omits `plugin/shell.default/readout-size`.
const READOUT_DEFAULT_PX: f32 = 32.0;
const TEXT_XL_BASE_PX: f32 = 18.0;
/// Corner price readout font weight (light, DESIGN-SYSTEM §3).
pub(crate) const READOUT_WEIGHT: u16 = 300;

/// Which collapsible chrome strips the shell wants visible in a window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Wanted {
    /// Show the left drawing-tools rail when the window is wide enough: the toggle is on and a
    /// tool plugin is installed.
    pub(crate) rail: bool,
    /// Show the right panel dock (requires both the toggle on and at least one open panel).
    pub(crate) dock: bool,
    /// Show the status bar at the window's foot: the window has a chart to report on.
    pub(crate) status: bool,
}

/// Resolved theme metrics for laying out one window's chrome.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Metrics {
    /// Resolved `size.text-md` in pixels.
    pub(crate) text_md: f32,
    /// Resolved `size.text-sm` in pixels.
    pub(crate) text_sm: f32,
    /// Resolved `size.text-lg` in pixels, the readout's symbol.
    pub(crate) text_lg: f32,
    /// Resolved corner readout price size (`plugin/shell.default/readout-size`, 32 px default).
    pub(crate) readout_size: f32,
    /// Resolved `space.small` in pixels.
    pub(crate) space_sm: f32,
    /// Resolved `space.medium` in pixels.
    pub(crate) space_md: f32,
    /// Resolved `space.large` in pixels.
    pub(crate) space_lg: f32,
    /// Resolved `width.thin` in pixels (minimum 1 px).
    pub(crate) border: f32,
    /// Resolved `width.thin` as `achart-ui` draws an upright divider in a row: at least 0.
    pub(crate) thin: f32,
    /// Resolved `width.focus`: how far a focus ring reaches outside a control, which
    /// `achart-ui` keeps inside a strip's edges.
    pub(crate) ring: f32,
    /// A control's height as `achart-ui` draws it: `size.control`, or a line of `size.text-md`
    /// and `space.small` above and below when that is taller. An icon button is this square.
    pub(crate) control: f32,
    /// The side of an icon: `size.icon`, or a line of `size.text-md` when that isn't positive.
    pub(crate) icon: f32,
    /// Measured single-line height at `text_md`.
    pub(crate) line_md: f32,
    /// Measured single-line height at `text_sm`.
    pub(crate) line_sm: f32,
    /// Measured single-line height at `text_lg` in `weight.strong`.
    pub(crate) line_lg: f32,
    /// Measured single-line height at `readout_size` and [`READOUT_WEIGHT`].
    pub(crate) line_readout: f32,
    /// Full height of the top bar, including its bottom divider.
    pub(crate) top_bar_h: f32,
    /// Full height of the panel dock header, including its bottom divider.
    pub(crate) dock_header_h: f32,
    /// Full height of the status bar: a line of `size.text-sm` with `space.small` above and
    /// below, and its top divider.
    pub(crate) status_h: f32,
    /// The widest name the rail writes for a tool without an icon; a longer one is cut to it.
    pub(crate) rail_label_w: f32,
    /// Full width of the left drawing-tools rail, including its right divider: a square icon
    /// button, or the widest name it writes and a button's padding when that is wider, with a
    /// focus ring's reach and `space.small` on each side.
    pub(crate) rail_w: f32,
    /// Target width of the right panel dock before window clamping.
    pub(crate) dock_w: f32,
    /// Minimum width reserved for the chart area before chrome strips collapse.
    pub(crate) min_chart_w: f32,
}

impl Metrics {
    /// Resolves every layout metric from `lengths` and `measure`, sizing the drawing-tools rail
    /// for its icons and for `rail_labels`, the names of the tools it has no icon for.
    pub(crate) fn of(lengths: &Lengths, measure: &dyn Measure, rail_labels: &[&str]) -> Self {
        let text_md = lengths.length(LengthToken::TextMd).max(1.0);
        let text_sm = lengths.length(LengthToken::TextSm).max(1.0);
        let text_lg = lengths.length(LengthToken::TextLg).max(1.0);
        let text_xl = lengths.length(LengthToken::TextXl).max(1.0);
        let readout_size = lengths
            .plugin_length(READOUT_SIZE_TOKEN)
            .unwrap_or(text_xl * (READOUT_DEFAULT_PX / TEXT_XL_BASE_PX))
            .max(1.0);
        let space_sm = lengths.length(LengthToken::SmallSpace).max(0.0);
        let space_md = lengths.length(LengthToken::MediumSpace).max(0.0);
        let space_lg = lengths.length(LengthToken::LargeSpace).max(0.0);
        let thin = lengths.length(LengthToken::ThinLineWidth).max(0.0);
        let border = thin.max(1.0);
        let ring = lengths.length(LengthToken::FocusWidth).max(0.0);
        let line_md = line_height(text_md, Weight::Token(WeightToken::Text), measure);
        let line_sm = line_height(text_sm, Weight::Token(WeightToken::Text), measure);
        let line_lg = line_height(text_lg, Weight::Token(WeightToken::Strong), measure);
        let line_readout = line_height(readout_size, Weight::Number(READOUT_WEIGHT), measure);
        // `achart-ui` draws a button, segmented control or menu `size.control` tall, or a line
        // and its padding when that is taller.
        let control = lengths
            .length(LengthToken::ControlHeight)
            .max(line_md + 2.0 * space_sm)
            .max(1.0);
        let icon = Some(lengths.length(LengthToken::IconSize))
            .filter(|side| side.is_finite() && *side > 0.0)
            .unwrap_or(line_md);
        let bar_h = control + 2.0 * space_md + border;
        let rail_label_w = RAIL_LABEL_EM_WIDTH * text_md;
        let rail_button = rail_labels
            .iter()
            .map(|label| text_width(label, text_md, measure).min(rail_label_w) + 2.0 * space_md)
            .fold(control, f32::max);
        Self {
            text_md,
            text_sm,
            text_lg,
            readout_size,
            space_sm,
            space_md,
            space_lg,
            border,
            thin,
            ring,
            control,
            icon,
            line_md,
            line_sm,
            line_lg,
            line_readout,
            top_bar_h: bar_h,
            dock_header_h: control + 2.0 * space_sm + border,
            status_h: line_sm + 2.0 * space_sm + border,
            rail_label_w,
            rail_w: rail_button + 2.0 * ring + 2.0 * space_sm + border,
            dock_w: DOCK_EM_WIDTH * text_md,
            min_chart_w: MIN_CHART_EM_WIDTH * text_md,
        }
    }
}

/// One UI surface placed inside a window: its full background rect, inner UI origin and UI size.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Strip {
    pub(crate) rect: Rect,
    pub(crate) origin: Point,
    pub(crate) width: f32,
    pub(crate) height: f32,
}

impl Strip {
    /// The width `achart-ui` lays widgets out in: the strip's less `ring`, a focus ring's
    /// reach, on each side.
    pub(crate) fn inner_width(self, ring: f32) -> f32 {
        (self.width - 2.0 * ring).max(0.0)
    }

    /// The `achart-ui` layout area for this strip's inner widget region.
    pub(crate) const fn area(self, focused: bool) -> UiArea {
        UiArea {
            width: self.width,
            height: self.height,
            focused,
        }
    }
}

/// Geometry of the right panel dock: its full frame, header strip and panel content area.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct DockGeometry {
    pub(crate) frame: Rect,
    pub(crate) header: Strip,
    pub(crate) panel: Rect,
}

/// Full Workstation geometry computed for one window's content rectangle.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Geometry {
    pub(crate) content: Rect,
    pub(crate) top_bar: Strip,
    pub(crate) rail: Option<Strip>,
    pub(crate) dock: Option<DockGeometry>,
    /// The status bar along the window's foot, below the rail, the charts and the dock.
    pub(crate) status: Option<Rect>,
    pub(crate) charts: Rect,
}

impl Geometry {
    /// Splits `content` into the top bar, optional left rail, optional right panel dock
    /// and the remaining chart area.
    pub(crate) fn compute(content: Rect, metrics: &Metrics, wanted: Wanted) -> Self {
        let top_bar = compute_top_bar(content, metrics);
        let below_bar = (content.height - top_bar.rect.height).max(0.0);
        let status = compute_status(content, below_bar, metrics, wanted.status);
        let status_used = status.map_or(0.0, |rect| rect.height);
        let body = Rect {
            x: content.x,
            y: content.y + top_bar.rect.height,
            width: content.width.max(0.0),
            height: (below_bar - status_used).max(0.0),
        };
        let rail = compute_rail(body, metrics, wanted.rail);
        let rail_used = rail.map_or(0.0, |strip| strip.rect.width);
        let remaining = Rect {
            x: body.x + rail_used,
            y: body.y,
            width: (body.width - rail_used).max(0.0),
            height: body.height,
        };
        let dock = compute_dock(remaining, metrics, wanted.dock);
        let dock_used = dock.map_or(0.0, |dock| dock.frame.width);
        let charts = Rect {
            x: remaining.x,
            y: remaining.y,
            width: (remaining.width - dock_used).max(0.0),
            height: remaining.height,
        };
        Self {
            content,
            top_bar,
            rail,
            dock,
            status,
            charts,
        }
    }
}

/// The status bar along the foot of `content`, when wanted and there is room for it and a
/// strip of chart above: `below_bar` is the height under the top bar.
fn compute_status(content: Rect, below_bar: f32, metrics: &Metrics, wanted: bool) -> Option<Rect> {
    (wanted && below_bar >= 2.0 * metrics.status_h).then(|| Rect {
        x: content.x,
        y: content.y + content.height - metrics.status_h,
        width: content.width.max(0.0),
        height: metrics.status_h,
    })
}

/// The top bar: one control high with `space.medium` around it. Its `achart-ui` area reaches
/// `width.focus` further on each side, since `achart-ui` lays widgets out that far inside its
/// area, so the controls sit `space.medium` in and a focus ring around them isn't cut off.
fn compute_top_bar(content: Rect, metrics: &Metrics) -> Strip {
    let top_h = metrics.top_bar_h.min(content.height.max(0.0));
    let inset = (metrics.space_md - metrics.ring).max(0.0);
    Strip {
        rect: Rect {
            x: content.x,
            y: content.y,
            width: content.width.max(0.0),
            height: top_h,
        },
        origin: Point::new(content.x + inset, content.y + inset),
        width: (content.width - 2.0 * inset).max(0.0),
        height: (top_h - metrics.border - 2.0 * inset).max(0.0),
    }
}

fn compute_rail(body: Rect, metrics: &Metrics, enabled: bool) -> Option<Strip> {
    (enabled && body.height > 0.0 && body.width >= metrics.rail_w + metrics.min_chart_w).then(
        || Strip {
            rect: Rect {
                x: body.x,
                y: body.y,
                width: metrics.rail_w,
                height: body.height,
            },
            origin: Point::new(body.x + metrics.space_sm, body.y + metrics.space_sm),
            width: (metrics.rail_w - metrics.border - 2.0 * metrics.space_sm).max(0.0),
            height: (body.height - 2.0 * metrics.space_sm).max(0.0),
        },
    )
}

fn compute_dock(area: Rect, metrics: &Metrics, enabled: bool) -> Option<DockGeometry> {
    if !enabled || area.height <= metrics.dock_header_h {
        return None;
    }
    let dock_w = metrics.dock_w.min(area.width / 3.0);
    // Since `dock_w <= area.width / 3.0`, keeping `dock_w >= 8 em` also guarantees charts keep at
    // least `16 em` (`min_chart_w`).
    if dock_w < MIN_DOCK_EM_WIDTH * metrics.text_md {
        return None;
    }
    let frame = Rect {
        x: area.x + area.width - dock_w,
        y: area.y,
        width: dock_w,
        height: area.height,
    };
    let inner_x = frame.x + metrics.border;
    let inner_w = (dock_w - metrics.border).max(0.0);
    let header = Strip {
        rect: Rect {
            x: inner_x,
            y: frame.y,
            width: inner_w,
            height: metrics.dock_header_h,
        },
        origin: Point::new(inner_x + metrics.space_md, frame.y + metrics.space_sm),
        width: (inner_w - 2.0 * metrics.space_md).max(0.0),
        height: (metrics.dock_header_h - metrics.border - 2.0 * metrics.space_sm).max(0.0),
    };
    let panel = Rect {
        x: inner_x,
        y: frame.y + metrics.dock_header_h,
        width: inner_w,
        height: (frame.height - metrics.dock_header_h).max(0.0),
    };
    Some(DockGeometry {
        frame,
        header,
        panel,
    })
}

/// Measures the width of one UI label in the default UI face.
pub(crate) fn text_width(text: &str, size: f32, measure: &dyn Measure) -> f32 {
    measure
        .measure(&ui_run(text, size, Weight::Token(WeightToken::Text)))
        .advance
        .max(0.0)
}

/// Measures the single-line height of the UI face at `size` and `weight`.
fn line_height(size: f32, weight: Weight, measure: &dyn Measure) -> f32 {
    measure
        .measure(&ui_run("Ag", size, weight))
        .height()
        .max(size)
}

/// Builds a [`Run`] for measuring UI text at `size` and `weight`.
pub(crate) fn ui_run(content: &str, size: f32, weight: Weight) -> Run<'_> {
    Run {
        content,
        size,
        font: Font::Token(FontToken::Ui),
        weight,
    }
}

/// Whether `point` lies inside `rect`.
pub(crate) fn contains(rect: Rect, point: Point) -> bool {
    point.x >= rect.x
        && point.x < rect.x + rect.width
        && point.y >= rect.y
        && point.y < rect.y + rect.height
}

/// Converts a window point into local coordinates of a strip starting at `origin`.
pub(crate) fn local_point(origin: Point, point: Point) -> Point {
    Point::new(point.x - origin.x, point.y - origin.y)
}

/// Moves a local rectangle from a strip at `origin` into window pixels.
pub(crate) fn to_window_rect(origin: Point, rect: Rect) -> Rect {
    Rect {
        x: rect.x + origin.x,
        y: rect.y + origin.y,
        width: rect.width,
        height: rect.height,
    }
}
