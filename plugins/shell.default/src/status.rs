//! The status bar along a window's foot: the active chart's source, how its connection
//! stands, and the time zone (DESIGN-SYSTEM §2).

use achart_sdk::draw::text::Measure;
use achart_sdk::draw::theme::{ColorToken, LengthToken, WeightToken};
use achart_sdk::draw::{Command, Length, Point, Rect, Weight};
use achart_sdk::host::source::ConnectionState;
use achart_sdk::shell::{WindowChart, ZoneLabel};

use crate::chrome::{BASELINE_RATIO, divider_stroke, source_name, text_command};
use crate::layout::{Metrics, text_width};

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

/// Draws the status bar in `rect` (DESIGN-SYSTEM §2): on `color.surface-1` under a divider,
/// the source of `chart` and how its connection stands at the left and the time zone at the
/// right, in `size.text-sm`.
pub(crate) fn status_commands(
    rect: Rect,
    chart: Option<&WindowChart>,
    zone: &ZoneLabel,
    metrics: &Metrics,
    measure: &dyn Measure,
) -> Vec<Command> {
    let y = rect.y + metrics.border / 2.0;
    let mut texts = Vec::new();
    let baseline = rect.y + metrics.border + metrics.space_sm + metrics.line_sm * BASELINE_RATIO;
    let mut x = rect.x + metrics.space_md;
    let source = chart.and_then(|chart| chart.source.as_ref());
    if let Some(name) = chart.and_then(source_name) {
        texts.push(small_text(
            name,
            Point::new(x, baseline),
            ColorToken::TextMuted,
        ));
        x += text_width(name, metrics.text_sm, measure) + metrics.space_md;
    }
    if let Some(state) = source.and_then(|source| source.connection) {
        texts.push(small_text(
            connection_label(state),
            Point::new(x, baseline),
            connection_color(state),
        ));
    }
    let zone_text = zone_label(zone);
    let zone_w = text_width(&zone_text, metrics.text_sm, measure);
    texts.push(small_text(
        &zone_text,
        Point::new(rect.x + rect.width - metrics.space_md - zone_w, baseline),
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

/// Text in `size.text-sm` and `weight.text`.
fn small_text(content: &str, origin: Point, color: ColorToken) -> Command {
    text_command(
        content,
        origin,
        Length::Token(LengthToken::TextSm),
        color,
        Weight::Token(WeightToken::Text),
    )
}
