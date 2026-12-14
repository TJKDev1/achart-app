use achart_core::Settings;
use achart_desktop::PhysicalSize;
use achart_draw::theme::{ColorToken, LengthToken, Mode, Theme, WeightToken};
use achart_draw::{Command, Length, Paint, Point, Rect, Weight};
use achart_host::catalog::{Entry, EntryKind, TimeUnit, Timeframe};

use super::{
    Drawn, Hit, MAX_ROWS, Surface, cut, cut_start, draw, first_tab, row_height, rows_that_fit,
    text_width, top_for,
};
use crate::picker::{Aside, Row, Shown, Tab, View};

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

/// A tab for each of `plugins`, none bundled.
fn tabs_of(plugins: &[&str]) -> Vec<Tab> {
    plugins
        .iter()
        .map(|&plugin| Tab::new(false, plugin.into()))
        .collect()
}

fn sources() -> Vec<Tab> {
    tabs_of(&["test.catalog", "test.other"])
}

/// Each text the commands draw, with its colour and weight.
fn texts(commands: &[Command]) -> Vec<(String, ColorToken, WeightToken)> {
    commands
        .iter()
        .flat_map(|command| match command {
            Command::Text {
                content,
                color: Paint::Token(color),
                weight: Weight::Token(weight),
                ..
            } => vec![(content.clone(), *color, *weight)],
            Command::Clip { commands, .. } => texts(commands),
            Command::Text { .. }
            | Command::FillRects { .. }
            | Command::FillTriangles { .. }
            | Command::Segments { .. }
            | Command::Polyline { .. }
            | Command::StrokeRects { .. } => Vec::new(),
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
        tabs: &sources,
        pinned: 0,
        source: 1,
        query: "",
        rows: &rows,
        highlight: 1,
        top: 0,
        status: None,
        aside: None,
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
        tabs: &[],
        pinned: 0,
        source: 0,
        query: "sym",
        rows: &rows,
        highlight: 30,
        top: 0,
        status: Some(Shown {
            label: "Unavailable",
            detail: "the server is down".into(),
        }),
        aside: None,
    };
    let drawn = draw(&view, surface(&theme, 800, 2000));
    let rows_hit: Vec<usize> = drawn
        .hits
        .iter()
        .filter_map(|(_, hit)| match hit {
            Hit::Row(index) => Some(*index),
            Hit::Panel | Hit::Source(_) | Hit::Review => None,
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
    let names: Vec<String> = (0..20).map(|n| format!("source.number-{n}")).collect();
    let sources: Vec<Tab> = names
        .iter()
        .map(|name| Tab::new(false, name.clone()))
        .collect();
    let view = View {
        tabs: &sources,
        pinned: 0,
        source: 0,
        query: "",
        rows: &[],
        highlight: 0,
        top: 0,
        status: None,
        aside: None,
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

/// The origin of the first text the commands draw with `content`, in a clip or not.
fn origin_of(drawn: &Drawn, content: &str) -> Point {
    find_origin(&drawn.commands, content).unwrap_or_else(|| panic!("no {content}"))
}

fn find_origin(commands: &[Command], content: &str) -> Option<Point> {
    commands.iter().find_map(|command| match command {
        Command::Text {
            content: drawn,
            origin,
            ..
        } => (drawn == content).then_some(*origin),
        Command::Clip { commands, .. } => find_origin(commands, content),
        Command::FillRects { .. }
        | Command::FillTriangles { .. }
        | Command::Segments { .. }
        | Command::Polyline { .. }
        | Command::StrokeRects { .. } => None,
    })
}

fn near(a: Point, b: Point) -> bool {
    (a.x - b.x).abs() < 0.01 && (a.y - b.y).abs() < 0.01
}

fn near_rect(a: Rect, b: Rect) -> bool {
    near(Point::new(a.x, a.y), Point::new(b.x, b.y))
        && near(Point::new(a.width, a.height), Point::new(b.width, b.height))
}

/// Two rows, a query and a status line in a window of 800 by 800, in the base theme: text 12 px
/// in lines of 18, gaps of 8, padding of 16. The picker is 560 wide, centred, an eighth of the
/// way down. Each text's origin is on its baseline, 12 px below the top of its line, and a
/// character is 7.2 px wide.
fn laid_out() -> Drawn {
    let theme = theme();
    let rows = vec![row("SYM000", false), row("SYM001", false)];
    let sources = sources();
    let view = View {
        tabs: &sources,
        pinned: 0,
        source: 0,
        query: "ab",
        rows: &rows,
        highlight: 0,
        top: 0,
        status: Some(Shown {
            label: "Failed",
            detail: "why".into(),
        }),
        aside: None,
    };
    draw(&view, surface(&theme, 800, 800))
}

#[test]
fn the_panel_tabs_and_field_follow_the_themes_lengths() {
    let drawn = laid_out();
    // Tabs and the field take 84 px, then 12 rows of 26, then the status line and its padding.
    let panel = Rect {
        x: 120.0,
        y: 100.0,
        width: 560.0,
        height: 84.0 + 12.0 * 26.0 + 42.0,
    };
    assert_eq!(drawn.hits.first(), Some(&(panel, Hit::Panel)));
    let tab = |index| {
        drawn
            .hits
            .iter()
            .find(|(_, hit)| *hit == Hit::Source(index))
            .map(|&(rect, _)| rect)
            .unwrap()
    };
    let first_tab = Rect {
        x: 136.0,
        y: 116.0,
        width: 12.0 * 7.2 + 16.0,
        height: 26.0,
    };
    assert!(near_rect(tab(0), first_tab), "{:?}", tab(0));
    assert!(
        (tab(1).x - (136.0 + first_tab.width)).abs() < 0.01,
        "side by side"
    );
    assert!(near(
        origin_of(&drawn, "test.catalog"),
        Point::new(144.0, 132.0)
    ));
    let field = Rect {
        x: 136.0,
        y: 150.0,
        width: 528.0,
        height: 26.0,
    };
    assert_eq!(fills(&drawn.commands, ColorToken::Surface3), [field]);
    assert!(near(origin_of(&drawn, "ab"), Point::new(144.0, 166.0)));
    let caret = fills(&drawn.commands, ColorToken::Text);
    let [caret] = caret.as_slice() else {
        panic!("one caret: {caret:?}");
    };
    let after_text = Rect {
        x: 144.0 + 2.0 * 7.2,
        y: 154.0,
        width: 1.0,
        height: 18.0,
    };
    assert!(near_rect(*caret, after_text), "{caret:?}");
}

#[test]
fn rows_and_the_status_line_follow_the_themes_lengths() {
    let drawn = laid_out();
    let second = Rect {
        x: 120.0,
        y: 184.0 + 26.0,
        width: 560.0,
        height: 26.0,
    };
    assert!(drawn.hits.contains(&(second, Hit::Row(1))));
    assert!(near(origin_of(&drawn, "SYM001"), Point::new(136.0, 226.0)));
    // The detail after the title, and the timeframes at the right edge, 664.
    let after_title = 136.0 + 6.0 * 7.2 + 8.0;
    assert!(near(
        origin_of(&drawn, "Test exchange"),
        Point::new(after_title, 200.0)
    ));
    let first_timeframe = 664.0 - 2.0 * (14.4 + 8.0) + 8.0;
    assert!(near(
        origin_of(&drawn, "1m"),
        Point::new(first_timeframe, 200.0)
    ));
    assert!(near(
        origin_of(&drawn, "5m"),
        Point::new(664.0 - 14.4, 200.0)
    ));
    assert!(near(origin_of(&drawn, "Failed"), Point::new(136.0, 512.0)));
    assert!(near(
        origin_of(&drawn, "why"),
        Point::new(after_title, 512.0)
    ));
}

/// The status line of [`laid_out`], with `label`, `detail` and `aside`.
fn status_line(label: &'static str, detail: &str, aside: Option<Aside>) -> Drawn {
    let theme = theme();
    let sources = sources();
    let view = View {
        tabs: &sources,
        pinned: 0,
        source: 0,
        query: "",
        rows: &[],
        highlight: 0,
        top: 0,
        status: Some(Shown {
            label,
            detail: detail.into(),
        }),
        aside,
    };
    draw(&view, surface(&theme, 800, 800))
}

/// The clip the commands draw `content` in.
fn clip_of(drawn: &Drawn, content: &str) -> Option<Rect> {
    clipped_texts(&drawn.commands, &|text| text == content)
        .into_iter()
        .find_map(|(_, clip)| clip)
}

#[test]
fn the_status_line_and_its_aside_follow_the_themes_lengths() {
    // The line's top is at 496, under 12 rows from 184; its text's baseline at 512. Inside the
    // padding it runs from 136 to 664. "Review" is 6 characters of 7.2 px, with 8 px each side.
    let drawn = status_line("Not allowed", "no key", Some(Aside::Review));
    let review = Rect {
        x: 664.0 - 43.2 - 8.0,
        y: 496.0,
        width: 43.2 + 16.0,
        height: 26.0,
    };
    let control = review_control(&drawn).unwrap();
    assert!(near_rect(control, review), "Review's control: {control:?}");
    assert!(
        near(
            origin_of(&drawn, "Review"),
            Point::new(review.x + 8.0, 512.0)
        ),
        "Review's label sits inside its control"
    );
    assert!(
        near(origin_of(&drawn, "Not allowed"), Point::new(136.0, 512.0)),
        "the label starts the line"
    );
    // The words start a gap after the 11 characters of the label, and are clipped a gap
    // before the control.
    let start = 136.0 + 11.0 * 7.2 + 8.0;
    assert!(
        near(origin_of(&drawn, "no key"), Point::new(start, 512.0)),
        "the words follow the label"
    );
    let clip = clip_of(&drawn, "no key").unwrap();
    let expected = Rect {
        x: start,
        y: 496.0,
        width: review.x - 8.0 - start,
        height: 26.0,
    };
    assert!(near_rect(clip, expected), "the words' clip: {clip:?}");

    let drawn = status_line("Not allowed", "no key", Some(Aside::Restart));
    let restart_at = 664.0 - 16.0 * 7.2 - 8.0;
    assert!(
        near(
            origin_of(&drawn, "Restart to apply"),
            Point::new(restart_at + 8.0, 512.0)
        ),
        "Restart to apply ends at the line's right edge"
    );
    let clip = clip_of(&drawn, "no key").unwrap();
    assert!(
        near(
            Point::new(clip.width, 0.0),
            Point::new(restart_at - 8.0 - start, 0.0)
        ),
        "the words' clip ends a gap before Restart to apply: {clip:?}"
    );

    let drawn = status_line("Not allowed", "no key", None);
    let clip = clip_of(&drawn, "no key").unwrap();
    assert!(
        near(Point::new(clip.width, 0.0), Point::new(664.0 - start, 0.0)),
        "without an aside the clip reaches the line's right edge: {clip:?}"
    );
}

#[test]
fn rows_fit_to_the_pixel() {
    let theme = theme();
    // At 400 px the picker starts at 50, its rows at 134, and it may reach 384, less the
    // status line's 42: 208 px, eight rows of 26.
    assert_eq!(rows_that_fit(&theme, PhysicalSize::new(800, 400)), 8);
    assert_eq!(rows_that_fit(&theme, PhysicalSize::new(800, 399)), 7);
}

#[test]
fn a_click_on_a_rows_edge_hits_the_row_it_starts() {
    let theme = theme();
    let rows = vec![row("SYM000", false), row("SYM001", false)];
    let view = View {
        tabs: &[],
        pinned: 0,
        source: 0,
        query: "",
        rows: &rows,
        highlight: 0,
        top: 0,
        status: None,
        aside: None,
    };
    let drawn = draw(&view, surface(&theme, 800, 800));
    assert_eq!(
        drawn.hit(Point::new(120.0, 210.0)),
        Some(Hit::Row(1)),
        "its top left"
    );
    assert_eq!(drawn.hit(Point::new(679.9, 209.9)), Some(Hit::Row(0)));
    assert_eq!(
        drawn.hit(Point::new(680.0, 200.0)),
        None,
        "past the right edge"
    );
    assert_eq!(
        drawn.hit(Point::new(119.9, 200.0)),
        None,
        "before the left edge"
    );
}

/// One row with a long title and a status with a long detail, in a window 151 px wide, whose
/// picker's inside is 87 px: 9 characters of the search field, 5 of the title beside its
/// timeframes, and none of the detail.
fn narrow() -> Drawn {
    let theme = theme();
    let rows = vec![row("ABCDEFGHIJKLMNOP", false)];
    let view = View {
        tabs: &[],
        pinned: 0,
        source: 0,
        query: "0123456789",
        rows: &rows,
        highlight: 0,
        top: 0,
        status: Some(Shown {
            label: "Failed",
            detail: "abcdefghijklmnop".into(),
        }),
        aside: None,
    };
    draw(&view, surface(&theme, 151, 800))
}

#[test]
fn a_narrow_picker_cuts_what_doesnt_fit() {
    let drawn = narrow();
    let texts: Vec<String> = texts(&drawn.commands)
        .into_iter()
        .map(|(content, _, _)| content)
        .collect();
    assert_eq!(
        texts,
        [
            "\u{2026}23456789",
            "1m",
            "5m",
            "ABCD\u{2026}",
            "Failed",
            "abc\u{2026}",
        ],
        "no room for the entry's detail"
    );
}

#[test]
fn a_tab_that_just_fits_is_drawn() {
    let theme = theme();
    // Ten characters are 72 px, and a tab 88 with its gaps: the inside of a picker in a window
    // 152 px wide.
    let sources = tabs_of(&["abcdefghij", "k"]);
    let view = View {
        tabs: &sources,
        pinned: 0,
        source: 0,
        query: "",
        rows: &[],
        highlight: 0,
        top: 0,
        status: None,
        aside: None,
    };
    let drawn = draw(&view, surface(&theme, 152, 800));
    let tabs: Vec<Hit> = drawn
        .hits
        .iter()
        .map(|&(_, hit)| hit)
        .filter(|hit| matches!(hit, Hit::Source(_)))
        .collect();
    assert_eq!(tabs, [Hit::Source(0)]);
}

#[test]
fn the_track_spans_the_tabs_and_the_panel_is_outlined() {
    let drawn = laid_out();
    let tab_width = 12.0 * 7.2 + 16.0;
    let track = fills(&drawn.commands, ColorToken::Track);
    let [track] = track.as_slice() else {
        panic!("one track: {track:?}");
    };
    let both = Rect {
        x: 136.0,
        y: 116.0,
        width: tab_width + 10.0 * 7.2 + 16.0,
        height: 26.0,
    };
    assert!(near_rect(*track, both), "{track:?}");
    let outline = drawn.commands.iter().find_map(|command| {
        let Command::Polyline { stroke, points } = command else {
            return None;
        };
        (stroke.color == Paint::Token(ColorToken::Border)).then_some(points.clone())
    });
    let (left, top, right, bottom) = (120.0, 100.0, 680.0, 100.0 + 84.0 + 12.0 * 26.0 + 42.0);
    assert_eq!(
        outline,
        Some(vec![
            Point::new(left, top),
            Point::new(right, top),
            Point::new(right, bottom),
            Point::new(left, bottom),
            Point::new(left, top),
        ])
    );
    // Below the last row is the picker, not the row.
    assert_eq!(drawn.hit(Point::new(130.0, 236.0)), Some(Hit::Panel));
    assert_eq!(drawn.hit(Point::new(130.0, 235.9)), Some(Hit::Row(1)));
}

#[test]
fn only_the_chosen_timeframe_of_the_highlighted_row_stands_out() {
    let theme = theme();
    let drawn = three_rows(&theme);
    let ones: Vec<_> = texts(&drawn.commands)
        .into_iter()
        .filter(|(content, _, _)| content == "1m")
        .map(|(_, color, weight)| (color, weight))
        .collect();
    assert_eq!(ones, [(ColorToken::TextMuted, WeightToken::Text); 3]);
}

#[test]
fn the_field_has_the_focus_ring_and_rows_have_rules_between() {
    let drawn = laid_out();
    let polylines: Vec<(ColorToken, LengthToken, usize)> = drawn
        .commands
        .iter()
        .filter_map(|command| {
            let Command::Polyline { stroke, points } = command else {
                return None;
            };
            let (Paint::Token(color), Length::Token(width)) = (stroke.color, stroke.width) else {
                return None;
            };
            Some((color, width, points.len()))
        })
        .collect();
    assert!(polylines.contains(&(ColorToken::Focus, LengthToken::FocusWidth, 5)));
    let rules: Vec<_> = polylines
        .iter()
        .filter(|(color, _, _)| *color == ColorToken::ListRule)
        .collect();
    assert_eq!(
        rules,
        [&(ColorToken::ListRule, LengthToken::ThinLineWidth, 2)],
        "one rule between two rows"
    );
    // Across the inside of the picker, where the second row starts.
    let rule = drawn.commands.iter().find_map(|command| {
        let Command::Polyline { stroke, points } = command else {
            return None;
        };
        (stroke.color == Paint::Token(ColorToken::ListRule)).then_some(points.clone())
    });
    assert_eq!(
        rule,
        Some(vec![Point::new(136.0, 210.0), Point::new(664.0, 210.0)])
    );
}

#[test]
fn the_tab_strip_moves_to_show_the_chosen_tab() {
    assert_eq!(first_tab(&[50.0, 50.0, 50.0], 0, 100.0), 0);
    assert_eq!(first_tab(&[50.0, 50.0, 50.0], 1, 100.0), 0, "both fit");
    assert_eq!(first_tab(&[50.0, 50.0, 50.0], 2, 100.0), 1);
    assert_eq!(
        first_tab(&[50.0, 50.0, 50.0], 2, 99.0),
        2,
        "only the chosen one"
    );
    assert_eq!(first_tab(&[50.0, 50.0, 50.0], 2, 150.0), 0, "all three");
    assert_eq!(first_tab(&[50.0], 3, 100.0), 0, "no such tab");

    let theme = theme();
    let names: Vec<String> = (0..20).map(|n| format!("source.number-{n}")).collect();
    let sources: Vec<Tab> = names
        .iter()
        .map(|name| Tab::new(false, name.clone()))
        .collect();
    let view = View {
        tabs: &sources,
        pinned: 0,
        source: 19,
        query: "",
        rows: &[],
        highlight: 0,
        top: 0,
        status: None,
        aside: None,
    };
    let drawn = draw(&view, surface(&theme, 800, 800));
    let shown: Vec<usize> = drawn
        .hits
        .iter()
        .filter_map(|&(_, hit)| match hit {
            Hit::Source(index) => Some(index),
            Hit::Panel | Hit::Row(_) | Hit::Review => None,
        })
        .collect();
    assert_eq!(shown.last(), Some(&19), "the chosen tab, last: {shown:?}");
    assert!(shown.first() > Some(&0), "the first ones scrolled out");
}

/// A status line that says the source isn't allowed something, with `detail` after it and
/// `aside` at its end, in a window 400 px wide.
fn not_allowed(theme: &Theme, detail: &str, aside: Option<Aside>) -> Drawn {
    let sources = sources();
    let view = View {
        tabs: &sources,
        pinned: 0,
        source: 0,
        query: "",
        rows: &[],
        highlight: 0,
        top: 0,
        status: Some(Shown {
            label: "Not allowed",
            detail: detail.into(),
        }),
        aside,
    };
    draw(&view, surface(theme, 400, 800))
}

/// Each text that `matches`, with the clip it's drawn in, if any.
fn clipped_texts(
    commands: &[Command],
    matches: &dyn Fn(&str) -> bool,
) -> Vec<(String, Option<Rect>)> {
    let mut found = Vec::new();
    for command in commands {
        match command {
            Command::Text { content, .. } if matches(content) => {
                found.push((content.clone(), None));
            }
            Command::Clip { rect, commands, .. } => {
                for (content, _) in clipped_texts(commands, matches) {
                    found.push((content, Some(*rect)));
                }
            }
            Command::Text { .. }
            | Command::FillRects { .. }
            | Command::FillTriangles { .. }
            | Command::Segments { .. }
            | Command::Polyline { .. }
            | Command::StrokeRects { .. } => {}
        }
    }
    found
}

/// The rectangle a click on Review hits in `drawn`.
fn review_control(drawn: &Drawn) -> Option<Rect> {
    drawn
        .hits
        .iter()
        .find(|(_, hit)| *hit == Hit::Review)
        .map(|&(rect, _)| rect)
}

#[test]
fn the_review_control_stands_apart_from_the_sources_words() {
    let theme = theme();
    let drawn = not_allowed(
        &theme,
        "a long message from the source about its key",
        Some(Aside::Review),
    );
    let review = texts(&drawn.commands)
        .into_iter()
        .find(|(content, _, _)| content == "Review");
    assert_eq!(
        review.map(|(_, color, weight)| (color, weight)),
        Some((ColorToken::Accent, WeightToken::Strong)),
        "Review is in the accent colour, strong"
    );
    let control = review_control(&drawn).unwrap();
    let message = clipped_texts(&drawn.commands, &|content| content.starts_with("a long"));
    let [(content, Some(clip))] = message.as_slice() else {
        panic!("the message, once, in a clip: {message:?}");
    };
    assert!(content.ends_with('\u{2026}'), "cut to make room: {content}");
    assert!(
        clip.x + clip.width <= control.x,
        "the clip {clip:?} ends before the control {control:?}"
    );
    assert_eq!(
        drawn.hit(Point::new(clip.x + 1.0, control.y + 1.0)),
        Some(Hit::Panel),
        "the message isn't a control"
    );

    let without = not_allowed(&theme, "a message", None);
    assert_eq!(
        review_control(&without),
        None,
        "no Review control without the aside"
    );
    assert!(
        texts(&without.commands)
            .iter()
            .all(|(content, _, _)| content != "Review"),
        "no Review label without the aside"
    );
}

#[test]
fn a_message_of_wide_characters_cant_draw_over_review() {
    let theme = theme();
    // Full-width letters are about twice as wide as the estimate, and an override reverses the
    // run, so only the clip keeps the message off the control.
    let wide = format!("\u{202E}{}", "\u{FF37}".repeat(50));
    let drawn = not_allowed(&theme, &wide, Some(Aside::Review));
    let control = review_control(&drawn).unwrap();
    let message = clipped_texts(&drawn.commands, &|content| content.contains('\u{FF37}'));
    assert!(!message.is_empty(), "the message is drawn");
    for (content, clip) in &message {
        let clip = clip.unwrap_or_else(|| panic!("{content} is drawn outside a clip"));
        assert!(
            clip.x + clip.width <= control.x,
            "the clip {clip:?} ends before the control {control:?}"
        );
    }
}

#[test]
fn restart_to_apply_takes_reviews_place_and_isnt_a_control() {
    let theme = theme();
    let drawn = not_allowed(&theme, "no key", Some(Aside::Restart));
    let restart = texts(&drawn.commands)
        .into_iter()
        .find(|(content, _, _)| content == "Restart to apply");
    assert_eq!(
        restart.map(|(_, color, weight)| (color, weight)),
        Some((ColorToken::TextMuted, WeightToken::Text)),
        "Restart to apply is muted text"
    );
    assert_eq!(
        review_control(&drawn),
        None,
        "no Review control with Restart to apply"
    );
    assert!(
        texts(&drawn.commands)
            .iter()
            .all(|(content, _, _)| content != "Review"),
        "no Review label with Restart to apply"
    );
}

#[test]
fn only_pinned_tabs_carry_the_pin_mark() {
    let theme = theme();
    let sources = sources();
    let marks = |pinned| {
        let view = View {
            tabs: &sources,
            pinned,
            source: 0,
            query: "",
            rows: &[],
            highlight: 0,
            top: 0,
            status: None,
            aside: None,
        };
        fills(
            &draw(&view, surface(&theme, 800, 800)).commands,
            ColorToken::Accent,
        )
    };
    assert!(marks(0).is_empty());
    let one = marks(1);
    let [mark] = one.as_slice() else {
        panic!("one mark: {one:?}");
    };
    let drawn = draw(
        &View {
            tabs: &sources,
            pinned: 1,
            source: 0,
            query: "",
            rows: &[],
            highlight: 0,
            top: 0,
            status: None,
            aside: None,
        },
        surface(&theme, 800, 800),
    );
    let (tab, _) = drawn
        .hits
        .iter()
        .find(|(_, hit)| *hit == Hit::Source(0))
        .unwrap();
    let side = theme.length(LengthToken::SmallSpace);
    assert!(near(
        Point::new(mark.width, mark.height),
        Point::new(side, side)
    ));
    let inset = theme.length(LengthToken::ThinLineWidth) * 2.0;
    assert!(
        near(
            Point::new(mark.x + mark.width, mark.y),
            Point::new(tab.x + tab.width - inset, tab.y + inset)
        ),
        "the mark sits two thin lines in from the tab's top right corner: {mark:?} in {tab:?}"
    );
    assert_eq!(marks(2).len(), 2);
}
