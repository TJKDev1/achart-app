//! The status bar along a window's foot: the active chart's source, how its connection
//! stands, and the time zone (DESIGN-SYSTEM §2).

use achart_sdk::draw::text::Measure;
use achart_sdk::draw::theme::{ColorToken, LengthToken, WeightToken};
use achart_sdk::draw::{Command, Dash, Length, Point, Rect, Stroke, Weight};
use achart_sdk::host::source::ConnectionState;
use achart_sdk::shell::{Installed, WindowChart, ZoneLabel};

use crate::chrome::{
    BASELINE_RATIO, REMOVED_COMMAND, app_command, divider_stroke, source_name, text_command,
};
use crate::layout::{Metrics, text_width};

/// The space at the status bar's ends and between what it shows.
fn gap(metrics: &Metrics) -> f32 {
    metrics.space_sm + metrics.space_md
}

/// How a connection state reads in the status bar (DESIGN-SYSTEM §4).
pub(crate) const fn connection_label(state: ConnectionState) -> &'static str {
    match state {
        ConnectionState::Connected => "Connected",
        ConnectionState::Connecting => "Connecting",
        ConnectionState::Reconnecting => "Reconnecting",
        ConnectionState::Offline => "Offline",
        ConnectionState::Error => "Failed",
    }
}

/// The colour a connection state is written in: muted while it is or will be connected, and
/// `color.warning` while it isn't trying or can't.
pub(crate) const fn connection_color(state: ConnectionState) -> ColorToken {
    match state {
        ConnectionState::Connected
        | ConnectionState::Connecting
        | ConnectionState::Reconnecting => ColorToken::TextMuted,
        ConnectionState::Offline | ConnectionState::Error => ColorToken::Warning,
    }
}

/// The mark in the status bar while a plugin the app needs is removed: a triangle and what is
/// removed, such as "Candles removed", which opens the plugin manager.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Mark {
    pub(crate) text: String,
    /// Where it is in the window, over the bar's whole height.
    pub(crate) rect: Rect,
}

/// What the status bar shows at its right end, in order.
#[derive(Clone, Copy)]
pub(crate) struct RightEnd<'a> {
    pub(crate) mark: Option<&'a Mark>,
    pub(crate) zone: &'a ZoneLabel,
}

/// The mark in the status bar `rect` if `installed` holds the app's [`REMOVED_COMMAND`], which
/// the app lists only while something is removed: at the right, before the time zone `zone`.
pub(crate) fn removed_mark(
    rect: Rect,
    installed: &Installed,
    zone: &ZoneLabel,
    metrics: &Metrics,
    measure: &dyn Measure,
) -> Option<Mark> {
    let command = app_command(installed, REMOVED_COMMAND)?;
    let zone_w = text_width(&zone_label(zone), metrics.text_xs, measure);
    let width =
        metrics.line_xs + metrics.space_sm + text_width(&command.title, metrics.text_xs, measure);
    Some(Mark {
        text: command.title.clone(),
        rect: Rect {
            x: rect.x + rect.width - 2.0 * gap(metrics) - zone_w - width,
            width,
            ..rect
        },
    })
}

/// The commands that draw `mark` in `color.danger`, its text on `baseline`.
fn mark_commands(mark: &Mark, baseline: f32, metrics: &Metrics) -> [Command; 3] {
    let side = metrics.line_xs;
    let top = mark.rect.y + (mark.rect.height + metrics.border - side) / 2.0;
    let at = |x: f32, y: f32| Point::new(mark.rect.x + x / 16.0 * side, top + y / 16.0 * side);
    let line = |points: Vec<Point>| Command::Polyline {
        stroke: Stroke {
            color: ColorToken::Danger.into(),
            width: Length::Token(LengthToken::IconLineWidth),
            dash: Dash::SOLID,
        },
        points,
    };
    [
        line(vec![
            at(8.0, 2.5),
            at(14.0, 13.5),
            at(2.0, 13.5),
            at(8.0, 2.5),
        ]),
        line(vec![at(8.0, 6.5), at(8.0, 10.5)]),
        small_text(
            &mark.text,
            Point::new(mark.rect.x + side + metrics.space_sm, baseline),
            ColorToken::Danger,
        ),
    ]
}

/// Draws the status bar in `rect` (DESIGN-SYSTEM §2): on `color.surface-1` under a divider,
/// the source of `chart` and how its connection stands at the left and `end` at the right, in
/// `size.text-xs`.
pub(crate) fn status_commands(
    rect: Rect,
    chart: Option<&WindowChart>,
    end: RightEnd<'_>,
    metrics: &Metrics,
    measure: &dyn Measure,
) -> Vec<Command> {
    let RightEnd { mark, zone } = end;
    let y = rect.y + metrics.border / 2.0;
    let mut texts = Vec::new();
    // Under the divider, in the middle of the rest.
    let top = rect.y + (rect.height + metrics.border - metrics.line_xs) / 2.0;
    let baseline = top + metrics.line_xs * BASELINE_RATIO;
    let mut x = rect.x + gap(metrics);
    let source = chart.and_then(|chart| chart.source.as_ref());
    if let Some(name) = chart.and_then(source_name) {
        texts.push(small_text(
            name,
            Point::new(x, baseline),
            ColorToken::TextMuted,
        ));
        x += text_width(name, metrics.text_xs, measure) + gap(metrics);
    }
    if let Some(state) = source.and_then(|source| source.connection) {
        texts.push(small_text(
            connection_label(state),
            Point::new(x, baseline),
            connection_color(state),
        ));
    }
    if let Some(mark) = mark {
        texts.extend(mark_commands(mark, baseline, metrics));
    }
    let zone_text = zone_label(zone);
    let zone_w = text_width(&zone_text, metrics.text_xs, measure);
    texts.push(small_text(
        &zone_text,
        Point::new(rect.x + rect.width - gap(metrics) - zone_w, baseline),
        ColorToken::TextMuted,
    ));
    vec![
        Command::FillRects {
            color: ColorToken::Surface1.into(),
            rects: vec![rect],
        },
        Command::Segments {
            stroke: divider_stroke(),
            segments: vec![[Point::new(rect.x, y), Point::new(rect.x + rect.width, y)]],
        },
        Command::Clip {
            offset: Point::new(0.0, 0.0),
            rect,
            commands: texts,
        },
    ]
}

/// How the status bar names the time zone: its city with spaces and its offset after it in
/// short, as `New York UTC−5` or `Berlin UTC+2`, or `UTC` alone.
pub(crate) fn zone_label(zone: &ZoneLabel) -> String {
    let city = zone
        .name
        .rsplit('/')
        .next()
        .unwrap_or_default()
        .replace('_', " ");
    let offset = short_offset(&zone.offset);
    if offset.is_empty() || offset == city {
        city
    } else if city.is_empty() {
        offset
    } else {
        format!("{city} {offset}")
    }
}

/// An offset as the engine writes it, `UTC+02:00` or `UTC-04:30`, in short: whole hours
/// without a leading zero and minutes only when there are some, with a true minus sign, as
/// `UTC+2` or `UTC−4:30`. Anything else stays as it is.
pub(crate) fn short_offset(offset: &str) -> String {
    let Some(rest) = offset.strip_prefix("UTC") else {
        return offset.to_owned();
    };
    let mut chars = rest.chars();
    let sign = match chars.next() {
        Some('+') => '+',
        Some('-' | '−') => '−',
        _ => return offset.to_owned(),
    };
    let mut parts = chars.as_str().split(':');
    let hours = parts.next().unwrap_or_default().trim_start_matches('0');
    let hours = if hours.is_empty() { "0" } else { hours };
    let mut short = format!("UTC{sign}{hours}");
    for part in parts.filter(|part| part.chars().any(|digit| digit != '0')) {
        short.push(':');
        short.push_str(part);
    }
    short
}

/// Text in `size.text-xs` and `weight.text`.
fn small_text(content: &str, origin: Point, color: ColorToken) -> Command {
    text_command(
        content,
        origin,
        Length::Token(LengthToken::TextXs),
        color,
        Weight::Token(WeightToken::Text),
    )
}
