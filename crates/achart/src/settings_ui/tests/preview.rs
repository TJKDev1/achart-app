//! Tests of the preview: which pages have one, where it goes and what it draws.

use achart_chart::ChartView;
use achart_core::{ChartId, Timestamp};
use achart_desktop::{LogicalSize, MultiWindowApp as _};
use achart_draw::theme::{ColorToken, LengthToken, Mode, Theme};
use achart_draw::{Command, Paint, Point, Rect};
use achart_host::View;
use achart_view::{ChartRange, Viewport};

use super::super::layout::{Layout, Shape, frame_commands};
use super::super::pages::draws_on;
use super::super::preview::Preview;
use super::super::search::Destination;
use super::super::views::ChromeMessage;
use super::super::{Page, SettingsEnv, SettingsUi, SubjectOpen};
use super::pages::{candles, own_page, with_average};
use super::{Fixture, drawn_text, near, send};
use crate::bundled::{CANDLES, LINE, MOVING_AVERAGE, SAMPLE_SOURCE};
use crate::panel::inset;
use crate::test_support::line_wasm;

const WIDE: LogicalSize<u32> = LogicalSize::new(1400, 900);

fn layout_of(width: u32, height: u32) -> Layout {
    let theme = Theme::new(Mode::Dark);
    let size = LogicalSize::new(width, height);
    Layout::compute(&theme, size, Shape::FullWithPreview)
}

#[test]
fn a_preview_narrows_and_then_goes_as_the_page_needs_its_room() {
    // The dialog is 32 narrower than the window, and the navigation takes 232.
    for (window, width) in [
        (1400, Some(300.0)),
        (1044, Some(300.0)),
        (1043, Some(260.0)),
        (1004, Some(260.0)),
        (1003, None),
        (400, None),
    ] {
        let preview = layout_of(window, 720).preview;
        assert_eq!(preview.map(|at| at.width), width, "{window}");
    }
    let theme = Theme::new(Mode::Dark);
    for shape in [Shape::Full, Shape::Quick { height: None }] {
        assert_eq!(Layout::compute(&theme, WIDE, shape).preview, None);
    }
}

#[test]
fn a_preview_is_at_the_dialogs_right_under_its_bar_beside_the_page() {
    let theme = Theme::new(Mode::Dark);
    let layout = layout_of(1400, 900);
    let (dialog, at) = (layout.dialog, layout.preview.unwrap());
    assert!(near(at.x + at.width, dialog.x + dialog.width));
    assert!(near(at.y, layout.bar.y + layout.bar.height));
    assert!(near(at.y + at.height, dialog.y + dialog.height));
    let margin = theme.length(LengthToken::LargeSpace);
    let page = layout.header;
    assert!(near(page.x + page.width + 2.0 * margin, at.x), "{layout:?}");
    let alone = Layout::compute(&theme, WIDE, Shape::Full).header;
    assert!(near(page.x, alone.x), "the page's edge stays where it is");

    let (title, chart) = layout.preview_parts(&theme).unwrap();
    let inner = inset(at, margin);
    let control = theme.length(LengthToken::ControlHeight);
    let same = |rect: Rect, expected: [f32; 4]| {
        let found = [rect.x, rect.y, rect.width, rect.height];
        let same = found.iter().zip(expected).all(|(&a, b)| near(a, b));
        assert!(same, "{found:?} isn't {expected:?}");
    };
    same(title, [inner.x, inner.y, inner.width, control]);
    same(chart, [inner.x, inner.y + control, inner.width, 300.0]);

    let low = layout_of(1400, 300);
    let (title, chart) = low.preview_parts(&theme).unwrap();
    let inner = inset(low.preview.unwrap(), margin);
    assert!(near(chart.height, inner.height - title.height));
}

#[test]
fn a_line_parts_the_preview_from_the_page() {
    let layout = layout_of(1400, 900);
    let commands = frame_commands(layout);
    let line = commands.iter().find_map(|command| {
        let Command::Segments { segments, .. } = command else {
            return None;
        };
        segments.last()
    });
    let (at, [from, to]) = (layout.preview.unwrap(), line.unwrap());
    let found = [from.x, from.y, to.x, to.y];
    let expected = [at.x, at.y, at.x, at.y + at.height];
    let same = found.iter().zip(expected).all(|(&a, b)| near(a, b));
    assert!(same, "{found:?} isn't {expected:?}");
}

/// Whether `ui` has a preview, checking that it is of the fixture's chart.
fn has_preview(fx: &Fixture, ui: &SettingsUi) -> bool {
    let preview = ui.preview(fx.env(&fx.app.theme), WIDE);
    assert!(preview.is_none_or(|(chart, _)| chart == fx.chart));
    preview.is_some()
}

#[test]
fn the_pages_of_what_the_chart_draws_have_a_preview() {
    let (fx, _, _) = with_average("preview-pages");
    for (plugin, draws) in [
        (CANDLES, true),
        (MOVING_AVERAGE, true),
        (LINE, true),
        (SAMPLE_SOURCE, false),
    ] {
        assert_eq!(draws_on(&fx.host, fx.chart, plugin), draws, "{plugin}");
        assert!(!draws_on(&fx.host, ChartId(99), plugin), "{plugin}");
        let ui = SettingsUi::open_plugin(fx.window, Some(fx.chart), plugin);
        assert_eq!(has_preview(&fx, &ui), draws, "{plugin}");
        let ui = SettingsUi::open_plugin(fx.window, None, plugin);
        assert!(!has_preview(&fx, &ui), "{plugin} with no chart");
    }
    let mut ui = SettingsUi::open_full(fx.window, Some(fx.chart));
    assert!(!has_preview(&fx, &ui), "Appearance");
    let candles = Destination::Plugin(CANDLES.into());
    send(&mut ui, &fx.host, vec![ChromeMessage::Open(candles)]);
    assert!(has_preview(&fx, &ui));
    let query = ChromeMessage::Search("width".into());
    send(&mut ui, &fx.host, vec![query]);
    assert!(!has_preview(&fx, &ui), "Search");
}

#[test]
fn a_plugin_that_draws_nothing_on_the_chart_has_no_preview() {
    let mut fx = Fixture::new("preview-absent");
    fx.host.load_series_plugin(&line_wasm()).unwrap();
    assert!(draws_on(&fx.host, fx.chart, CANDLES));
    assert!(!draws_on(&fx.host, fx.chart, LINE), "loaded, but not added");
}

#[test]
fn the_quick_panel_has_no_preview() {
    let fx = Fixture::new("preview-quick");
    let subject = candles(&fx);
    let Page::Subject { target, .. } = own_page(&fx, subject) else {
        panic!("expected a page of the candles");
    };
    for (view, expected) in [(View::Primary, false), (View::Full, true)] {
        let open = SubjectOpen {
            window: fx.window,
            subject,
            target: target.clone(),
            view,
        };
        let ui = SettingsUi::open_subject(open, Some(fx.chart));
        assert_eq!(has_preview(&fx, &ui), expected, "{view:?}");
    }
}

/// What the fixture's window draws, and where in it the preview's chart is.
fn drawn(fx: &mut Fixture) -> (Vec<Command>, Option<Rect>) {
    let commands = fx.app.draw(&mut fx.host, fx.window, WIDE).unwrap();
    let env = SettingsEnv::new(
        &fx.host,
        &fx.app.theme,
        &fx.app.app_choices,
        fx.app.shell_bars(&fx.host, fx.window),
    );
    let settings = fx.app.settings.as_ref();
    let preview = settings.and_then(|settings| settings.preview(env, WIDE));
    (commands, preview.map(|(_, rect)| rect))
}

/// The commands of `drawn` that draw the preview's chart in `rect`, up to its frame.
fn preview_of(drawn: &[Command], rect: Rect) -> Vec<Command> {
    let is_frame = |command: &Command| matches!(command, Command::StrokeRects { rects, .. } if rects[..] == [rect]);
    let end = drawn.iter().position(is_frame).expect("a frame");
    let outline = |command: &Command| matches!(command, Command::Polyline { .. });
    let start = drawn[..end].iter().rposition(outline).unwrap();
    drawn[start + 1..end].to_vec()
}

/// Checks that everything `commands` clip lies in `rect`.
fn assert_inside(commands: &[Command], rect: Rect) {
    let mut clips = 0;
    for command in commands {
        let Command::Clip {
            offset, rect: clip, ..
        } = command
        else {
            continue;
        };
        clips += 1;
        let (left, top) = (clip.x + offset.x - rect.x, clip.y + offset.y - rect.y);
        assert!(left >= 0.0 && left + clip.width <= rect.width, "{clip:?}");
        assert!(top >= 0.0 && top + clip.height <= rect.height, "{clip:?}");
    }
    assert!(clips > 0, "a clipped plot");
}

#[test]
fn the_preview_draws_the_newest_bars_and_leaves_the_windows_chart_alone() {
    let (mut fx, _, _) = with_average("preview-draws");
    for at in [1, 2] {
        fx.host.graph_mut().wake(fx.sample);
        fx.host.step(Timestamp(at)).unwrap();
    }
    let (alone, none) = drawn(&mut fx);
    assert_eq!(none, None);
    assert!(
        fx.app
            .open_settings_plugin(&mut fx.host, fx.window, CANDLES)
    );
    let (first, rect) = drawn(&mut fx);
    assert!(first.starts_with(&alone), "the window's chart is as it was");
    let preview = preview_of(&first, rect.unwrap());
    assert_inside(&preview, rect.unwrap());
    // Each candle's wick is a line. The newest is half a bar before the room right of it.
    let gap = preview.iter().find_map(|command| {
        let Command::Clip { rect, commands, .. } = command else {
            return None;
        };
        let wicks = commands.iter().filter_map(|command| {
            let Command::Segments { segments, .. } = command else {
                return None;
            };
            segments.iter().map(|[from, _]| from.x).reduce(f32::max)
        });
        wicks
            .reduce(f32::max)
            .map(|newest| rect.x + rect.width - newest)
    });
    let gap = gap.expect("candles");
    assert!((10.0..=14.0).contains(&gap), "{gap}");
    let title = drawn_text(&first);
    assert!(title.contains(&"Preview".to_owned()) && title.contains(&"BTC 1h".to_owned()));

    // The window's chart goes back to its oldest bars, and the preview stays on the newest.
    let old = Viewport::new(Timestamp(0), Timestamp(3_600_000_000_000)).unwrap();
    let range = ChartRange::Fixed(old);
    fx.app
        .windows
        .set_range(fx.window, fx.chart, range)
        .unwrap();
    let (moved, rect) = drawn(&mut fx);
    assert!(!moved.starts_with(&alone));
    assert_eq!(preview_of(&moved, rect.unwrap()), preview);
}

#[test]
fn the_previews_last_price_line_runs_across_it_whatever_the_window_draws_above_its_legend() {
    let (mut fx, _, _) = with_average("preview-price-line");
    for at in [1, 2] {
        fx.host.graph_mut().wake(fx.sample);
        fx.host.step(Timestamp(at)).unwrap();
    }
    // The first draw makes the chart's series.
    let _window = drawn(&mut fx);
    let window = fx.app.windows.window(fx.window).unwrap();
    let mut view = window.view(fx.chart).unwrap().clone();
    let layout = window.layout().unwrap();
    let chart = layout.chart(fx.chart).unwrap().clone();
    let rect = Rect {
        x: 1000.0,
        y: 160.0,
        width: 270.0,
        height: 300.0,
    };
    let mut preview_line = |view: &ChartView| {
        let mut preview = Preview::new(view);
        let of = (fx.chart, &chart);
        preview.draw(&mut fx.host, of, rect, &fx.app.theme).unwrap();
        let commands = preview.take();
        let colours = [
            ColorToken::LastPrice,
            ColorToken::LastPriceUp,
            ColorToken::LastPriceDown,
        ];
        let colours = colours.map(|token| Paint::Color(fx.app.theme.color(token)));
        let line = commands.iter().find_map(|command| {
            let Command::Segments { stroke, segments } = command else {
                return None;
            };
            let is_line = colours.contains(&stroke.color);
            segments.first().copied().filter(|_| is_line)
        });
        line.expect("the last price's line")
    };
    let [from, to] = preview_line(&view);
    assert!(to.x - from.x > 0.6 * rect.width, "{from:?} to {to:?}");
    // The window's readout is wider than the preview, and the preview doesn't show it.
    view.set_legend_origin(Some(Point::new(8.0, 200.0)));
    view.set_header_width(Some(400.0));
    assert_eq!(preview_line(&view), [from, to]);
}
