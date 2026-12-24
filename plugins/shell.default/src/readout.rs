//! The corner price readout over a single chart: the symbol, the source and timeframe, the
//! price and its change, drawn with theme tokens and `plugin/shell.default/readout-size`
//! (DESIGN-SYSTEM §2, §3).

use achart_sdk::core::ChartId;
use achart_sdk::draw::text::Measure;
use achart_sdk::draw::theme::{ColorToken, LengthToken, WeightToken};
use achart_sdk::draw::{Command, Length, Point, Rect, Weight};
use achart_sdk::shell::{Item, WindowChart};
use achart_sdk::view::{ChangeDirection, ChangeSince, ReadoutChange};

use crate::chrome::{BASELINE_RATIO, READOUT_STEP, source_name, text_command, timeframe_label};
use crate::layout::{Metrics, READOUT_WEIGHT, text_width, ui_run};

/// Minimum chart area in `space.large` multiples before the corner price readout hides.
const MIN_READOUT_WIDTH_GAPS: f32 = 4.0;
const MIN_READOUT_HEIGHT_GAPS: f32 = 3.0;

/// The corner readout over a chart: its drawing, and where the chart's legend starts so the
/// readout doesn't cover it.
pub(crate) struct Readout {
    /// The drawing of the symbol, timeframe and price.
    pub(crate) item: Item,
    /// Below the readout and in line with it, from the top-left of the charts' area.
    pub(crate) legend: Point,
    /// How wide the drawing is, from the legend's left edge.
    pub(crate) width: f32,
}

/// How much room the readout of one chart takes, so the last price's line starts right of it.
///
/// The price and the change at the crosshair change with the pointer. The line mustn't move with
/// them, so it keeps to the widest the readout has been.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct HeaderRoom {
    chart: ChartId,
    /// What the first line says. Other bars have other prices.
    heading: (String, Option<String>),
    metrics: Metrics,
    width: f32,
}

impl HeaderRoom {
    /// The room for the readout of `chart`, now `width` wide, after `before`.
    pub(crate) fn after(
        before: Option<Self>,
        chart: &WindowChart,
        metrics: &Metrics,
        width: f32,
    ) -> Self {
        let step = metrics.space_lg.max(1.0);
        let now = Self {
            chart: chart.id,
            heading: (chart.symbol.clone(), readout_detail(chart)),
            metrics: *metrics,
            // To the next step, so that it seldom grows.
            width: (width / step).ceil() * step,
        };
        let same = before.filter(|before| {
            (before.chart, &before.heading, &before.metrics)
                == (now.chart, &now.heading, &now.metrics)
        });
        let widest = same.map_or(0.0, |before| before.width);
        Self {
            width: now.width.max(widest),
            ..now
        }
    }

    pub(crate) fn width(&self) -> f32 {
        self.width
    }
}

/// The price `chart`'s readout shows, or `None` with no value.
fn readout_value(chart: &WindowChart) -> Option<&str> {
    chart
        .readout
        .as_ref()
        .map(|readout| readout.value.as_str())
        .filter(|text| !text.is_empty())
}

/// The change beside the price: the amount and, when there is one, the percent, as
/// `+1,822.2 +1.92%`. A fall has the true minus, as wide as the plus, where the engine writes a
/// hyphen.
fn change_text(change: &ReadoutChange) -> String {
    let written = match &change.percent {
        Some(percent) => format!("{} {percent}", change.amount),
        None => change.amount.clone(),
    };
    written.replace('-', "\u{2212}")
}

/// What a change is measured from. A chart measures a day from the close of a bar, and a watchlist's
/// source from the price exactly 24 hours before, so the two differ and each names its own period.
const fn since_text(since: ChangeSince) -> &'static str {
    match since {
        ChangeSince::Bar => "1 bar",
        ChangeSince::SessionClose => "Prev. close",
        ChangeSince::Day => "1 day",
    }
}

/// The colour a change is written in: `color.up-text` for a rise, `color.down-text` for a fall
/// and `color.text-muted` when the value stayed.
pub(crate) const fn change_color(direction: ChangeDirection) -> ColorToken {
    match direction {
        ChangeDirection::Up => ColorToken::UpText,
        ChangeDirection::Down => ColorToken::DownText,
        ChangeDirection::Flat => ColorToken::TextMuted,
    }
}

/// What the readout writes muted after the symbol: the source's name and the timeframe, as
/// `Kraken · 1h`, or whichever of them there is.
fn readout_detail(chart: &WindowChart) -> Option<String> {
    let timeframe = (!chart.timeframe.is_empty()).then(|| timeframe_label(&chart.timeframe));
    match (source_name(chart), timeframe) {
        (Some(source), Some(timeframe)) => Some(format!("{source} · {timeframe}")),
        (Some(source), None) => Some(source.to_owned()),
        (None, Some(timeframe)) => Some(timeframe.into_owned()),
        (None, None) => None,
    }
}

/// Draws the large top-left symbol and price readout over a single shown chart (DESIGN-SYSTEM §2).
///
/// The drawing carries no pointer regions so drags, hovers and clicks pass straight through
/// to the chart underneath. The chart's legend goes below the readout (#69). Uses `plugin/shell.default/readout-size` (32 px default) and weight
/// 300; `Font::Token(FontToken::Ui)` is used until `achart-draw` exposes plugin font tokens.
pub(crate) fn readout_item(
    chart: &WindowChart,
    area: Rect,
    metrics: &Metrics,
    measure: &dyn Measure,
) -> Option<Readout> {
    let has_symbol = !chart.symbol.is_empty();
    let price = readout_value(chart);
    if !has_symbol && price.is_none() {
        return None;
    }
    if area.width < MIN_READOUT_WIDTH_GAPS * metrics.space_lg
        || area.height < MIN_READOUT_HEIGHT_GAPS * metrics.space_lg
    {
        return None;
    }
    let left = area.x + metrics.space_lg;
    let mut y = area.y + metrics.space_md;
    let mut commands = Vec::new();
    let mut right = left;
    if has_symbol {
        let baseline = y + metrics.line_lg * BASELINE_RATIO;
        let at = Point::new(left, baseline);
        let (header, end) = header_commands(chart, at, metrics, measure);
        commands.extend(header);
        right = end;
        y += metrics.line_lg;
    }
    if let Some(price) = price {
        if has_symbol {
            y += metrics.space_sm;
        }
        let baseline = y + metrics.line_readout * BASELINE_RATIO;
        commands.push(text_command(
            price,
            Point::new(left, baseline),
            Length::Pixels(metrics.readout_size),
            ColorToken::Text,
            Weight::Number(READOUT_WEIGHT),
        ));
        let end = Point::new(left + price_width(price, metrics, measure), baseline);
        let (change, end) = change_commands(chart, end, metrics, measure);
        commands.extend(change);
        right = right.max(end);
        y += metrics.line_readout;
    }
    Some(Readout {
        item: Item::Drawing {
            step: READOUT_STEP,
            commands: vec![Command::Clip {
                offset: Point::new(0.0, 0.0),
                rect: area,
                commands,
            }],
            regions: Vec::new(),
        },
        legend: Point::new(left - area.x, y + metrics.space_sm - area.y),
        width: right - left,
    })
}

/// The readout's first line from `at`: the symbol in `size.text-lg` and `weight.strong`, and
/// the source and timeframe muted after it on the same baseline. Also gives where it ends.
fn header_commands(
    chart: &WindowChart,
    at: Point,
    metrics: &Metrics,
    measure: &dyn Measure,
) -> (Vec<Command>, f32) {
    let mut end = at.x + strong_width(&chart.symbol, metrics.text_lg, measure);
    let mut commands = vec![text_command(
        &chart.symbol,
        at,
        Length::Token(LengthToken::TextLg),
        ColorToken::Text,
        Weight::Token(WeightToken::Strong),
    )];
    if let Some(detail) = readout_detail(chart) {
        end += metrics.space_md;
        commands.push(text_command(
            &detail,
            Point::new(end, at.y),
            Length::Token(LengthToken::TextSm),
            ColorToken::TextMuted,
            Weight::Token(WeightToken::Text),
        ));
        end += text_width(&detail, metrics.text_sm, measure);
    }
    (commands, end)
}

/// The change `chart`'s readout gives, in `size.text-md` coloured by its direction, and muted after it
/// what it is measured from, written on one baseline after the price, which ends at `after`, with
/// `space.medium` between them. Also gives where it ends.
fn change_commands(
    chart: &WindowChart,
    after: Point,
    metrics: &Metrics,
    measure: &dyn Measure,
) -> (Vec<Command>, f32) {
    let Some(change) = chart
        .readout
        .as_ref()
        .and_then(|readout| readout.change.as_ref())
    else {
        return (Vec::new(), after.x);
    };
    let text = change_text(change);
    let since = since_text(change.since);
    let start = after.x + metrics.space_md;
    let since_x = start + text_width(&text, metrics.text_md, measure) + metrics.space_md;
    let written = |text: &str, x: f32, size, color| {
        let weight = Weight::Token(WeightToken::Text);
        text_command(
            text,
            Point::new(x, after.y),
            Length::Token(size),
            color,
            weight,
        )
    };
    let commands = vec![
        written(
            &text,
            start,
            LengthToken::TextMd,
            change_color(change.direction),
        ),
        written(since, since_x, LengthToken::TextSm, ColorToken::TextMuted),
    ];
    let end = since_x + text_width(since, metrics.text_sm, measure);
    (commands, end)
}

/// How wide the readout writes `price`.
fn price_width(price: &str, metrics: &Metrics, measure: &dyn Measure) -> f32 {
    measure
        .measure(&ui_run(
            price,
            metrics.readout_size,
            Weight::Number(READOUT_WEIGHT),
        ))
        .advance
        .max(0.0)
}

/// The width of `text` at `size` in `weight.strong`.
fn strong_width(text: &str, size: f32, measure: &dyn Measure) -> f32 {
    measure
        .measure(&ui_run(text, size, Weight::Token(WeightToken::Strong)))
        .advance
        .max(0.0)
}
