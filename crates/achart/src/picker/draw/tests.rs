use achart_core::Settings;
use achart_desktop::PhysicalSize;
use achart_draw::theme::{ColorToken, LengthToken, Mode, Theme, WeightToken};
use achart_draw::{Command, Paint, Point, Rect, Weight};
use achart_host::catalog::{Entry, EntryKind, TimeUnit, Timeframe};

use super::{
    Drawn, Hit, MAX_ROWS, Surface, cut, cut_start, draw, row_height, rows_that_fit, text_width,
    top_for,
};
use crate::picker::{Row, Shown, View};

fn theme() -> Theme {
    Theme::new(Mode::Dark)
}

fn surface(theme: &Theme, width: u32, height: u32) -> Surface<'_> {
    Surface {
        theme,
        size: PhysicalSize::new(width, height),
    }
}

fn row(title: &str, invalid: bool) -> Row {
    let minutes = |count| Timeframe {
        count,
        unit: TimeUnit::Minutes,
        settings: Settings::new(),
    };
    Row {
        entry: Entry {
            id: title.into(),
            title: title.into(),
            detail: "Test exchange".into(),
            kind: EntryKind::Symbol(title.into()),
            settings: Settings::new(),
            timeframes: vec![minutes(1), minutes(5)],
        },
        timeframe: 1,
        invalid,
    }
}

fn sources() -> Vec<String> {
    vec!["test.catalog".into(), "test.other".into()]
}

/// Each text the commands draw, with its colour and weight.
fn texts(commands: &[Command]) -> Vec<(String, ColorToken, WeightToken)> {
    commands
        .iter()
        .filter_map(|command| {
            let Command::Text {
                content,
                color: Paint::Token(color),
                weight: Weight::Token(weight),
                ..
            } = command
            else {
                return None;
            };
            Some((content.clone(), *color, *weight))
        })
        .collect()
}

/// The rectangles the commands fill with `color`.
fn fills(commands: &[Command], color: ColorToken) -> Vec<Rect> {
    commands
        .iter()
        .filter_map(|command| {
            let Command::FillRects {
                color: Paint::Token(token),
                rects,
            } = command
            else {
                return None;
            };
            (*token == color).then(|| rects.clone())
        })
        .flatten()
        .collect()
}

#[test]
fn the_top_row_moves_only_to_show_the_highlight() {
    assert_eq!(top_for(5, 3, 10), 3, "up to a row above");
    assert_eq!(top_for(5, 5, 10), 5);
    assert_eq!(top_for(5, 14, 10), 5, "the last row shown");
    assert_eq!(top_for(5, 15, 10), 6, "down to a row below");
    assert_eq!(top_for(5, 30, 0), 5, "no rows shown");
}

#[test]
fn a_tall_window_shows_twelve_rows_and_a_short_one_fewer() {
    let theme = theme();
    let tall = PhysicalSize::new(800, 2000);
    assert_eq!(rows_that_fit(&theme, tall), MAX_ROWS);
    let short = rows_that_fit(&theme, PhysicalSize::new(800, 400));
    assert!(short > 0 && short < MAX_ROWS, "{short}");
    assert_eq!(rows_that_fit(&theme, PhysicalSize::new(800, 100)), 0);
    assert!(row_height(&theme) > theme.length(LengthToken::TextMd));
}

/// Three rows, the second highlighted and the third invalid, with the second source chosen.
fn three_rows(theme: &Theme) -> Drawn {
    let rows = vec![row("SYM000", false), row("SYM001", false), row("BAD", true)];
    let sources = sources();
    let view = View {
        sources: &sources,
        source: 1,
        query: "",
        rows: &rows,
        highlight: 1,
        top: 0,
        status: None,
    };
    draw(&view, surface(theme, 800, 800))
}

#[test]
fn the_highlighted_row_reads_as_selected_and_an_invalid_one_faint() {
    let theme = theme();
    let drawn = three_rows(&theme);
    let texts = texts(&drawn.commands);
    let find = |text: &str| {
        texts
            .iter()
            .find(|(content, _, _)| content == text)
            .map(|&(_, color, weight)| (color, weight))
    };
    assert_eq!(find("SYM000"), Some((ColorToken::Text, WeightToken::Text)));
    assert_eq!(
        find("SYM001"),
        Some((ColorToken::SelectedRowText, WeightToken::Text))
    );
    assert_eq!(
        find("BAD"),
        Some((ColorToken::TextFaint, WeightToken::Text))
    );
    assert_eq!(
        find("Search"),
        Some((ColorToken::TextMuted, WeightToken::Text)),
        "the placeholder"
    );
    assert_eq!(
        find("test.other"),
        Some((ColorToken::SelectedOptionText, WeightToken::Selected)),
        "the chosen source"
    );
    assert_eq!(
        find("test.catalog"),
        Some((ColorToken::TextMuted, WeightToken::Text))
    );
    let chosen: Vec<_> = texts
        .iter()
        .filter(|(content, _, _)| content == "5m")
        .map(|&(_, color, weight)| (color, weight))
        .collect();
    assert_eq!(
        chosen,
        [
            (ColorToken::TextMuted, WeightToken::Text),
            (ColorToken::SelectedRowText, WeightToken::Selected),
            (ColorToken::TextMuted, WeightToken::Text),
        ],
        "the chosen timeframe stands out on the highlighted row only"
    );
}

#[test]
fn the_highlighted_row_is_filled_and_marked() {
    let theme = theme();
    let drawn = three_rows(&theme);
    let selected = fills(&drawn.commands, ColorToken::SelectedRow);
    let [highlighted] = selected.as_slice() else {
        panic!("one selected row: {selected:?}");
    };
    let mark = fills(&drawn.commands, ColorToken::SelectedRowMark);
    assert_eq!(
        mark,
        [Rect {
            width: theme.length(LengthToken::SelectedRowMarkWidth),
            ..*highlighted
        }]
    );
    let inside = Point::new(highlighted.x + 1.0, highlighted.y + 1.0);
    assert_eq!(drawn.hit(inside), Some(Hit::Row(1)));
    assert_eq!(drawn.hit(Point::new(0.0, 0.0)), None, "outside");
    assert_eq!(fills(&drawn.commands, ColorToken::Surface2).len(), 1);
    assert_eq!(fills(&drawn.commands, ColorToken::Track).len(), 1);
}

#[test]
fn only_the_rows_in_view_are_drawn() {
    let theme = theme();
    let rows: Vec<Row> = (0..40).map(|n| row(&format!("SYM{n:03}"), false)).collect();
    let view = View {
        sources: &[],
        source: 0,
        query: "sym",
        rows: &rows,
        highlight: 30,
        top: 0,
        status: Some(Shown {
            label: "Unavailable",
            detail: "the server is down".into(),
        }),
    };
    let drawn = draw(&view, surface(&theme, 800, 2000));
    let rows_hit: Vec<usize> = drawn
        .hits
        .iter()
        .filter_map(|(_, hit)| match hit {
            Hit::Row(index) => Some(*index),
            Hit::Panel | Hit::Source(_) => None,
        })
        .collect();
    assert_eq!(
        rows_hit,
        (19..31).collect::<Vec<_>>(),
        "the highlight in view"
    );
    let texts = texts(&drawn.commands);
    let has = |text: &str, color| {
        texts
            .iter()
            .any(|(content, found, _)| content == text && *found == color)
    };
    assert!(has("sym", ColorToken::Text), "what the user typed");
    assert!(has("Unavailable", ColorToken::Text));
    assert!(has("the server is down", ColorToken::TextMuted));
    assert!(!has("Search", ColorToken::TextMuted));
}

#[test]
fn long_text_is_cut_with_an_ellipsis() {
    let theme = theme();
    let ten = text_width("0123456789", &theme);
    assert_eq!(cut("0123456789", ten, &theme), "0123456789");
    assert_eq!(cut("0123456789", ten - 1.0, &theme), "01234567\u{2026}");
    assert_eq!(cut("0123", 0.0, &theme), "\u{2026}");
    assert_eq!(cut_start("0123456789", ten, &theme), "0123456789");
    assert_eq!(
        cut_start("0123456789", ten - 1.0, &theme),
        "\u{2026}23456789",
        "the end the user types at stays"
    );
}

#[test]
fn tabs_that_dont_fit_are_left_out() {
    let theme = theme();
    let sources: Vec<String> = (0..20).map(|n| format!("source.number-{n}")).collect();
    let view = View {
        sources: &sources,
        source: 0,
        query: "",
        rows: &[],
        highlight: 0,
        top: 0,
        status: None,
    };
    let drawn = draw(&view, surface(&theme, 800, 800));
    let tabs: Vec<Rect> = drawn
        .hits
        .iter()
        .filter(|(_, hit)| matches!(hit, Hit::Source(_)))
        .map(|&(rect, _)| rect)
        .collect();
    assert!(tabs.len() > 1 && tabs.len() < 20, "{}", tabs.len());
    let panel = drawn.hits.first().unwrap().0;
    let last = tabs.last().unwrap();
    assert!(last.x + last.width <= panel.x + panel.width);
}
