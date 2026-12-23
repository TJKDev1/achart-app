use achart_desktop::{Cursor, LogicalSize, TrustMark};
use achart_draw::input::{
    Button, Input, Modifiers, NamedKey, PointerAction, PointerEvent, TextEvent, TouchEvent,
    TouchPhase, WheelDelta, WheelEvent,
};
use achart_draw::text::{Measure, Metrics};
use achart_draw::theme::{LengthToken, Mode, Theme, ThemeFile};
use achart_draw::{Command, Paint, Point, Rect};

use achart_ui::Widget;

use super::{
    COLOR_PRESETS, HEADING, MAX_PANEL_HEIGHT, MAX_PANEL_WIDTH, NARROW_EMS, SYMBOL_PRESETS,
    SetupOutcome, TrustMarkSetup, badge_size, compute_header_height, compute_layout, draw_header,
    local_input, measure_heading, to_cursor, translate_text_area,
};
use crate::test_support::{empty_folder, empty_host, find_text_origin, named_key_press};

fn click(point: Point) -> Input {
    Input::Pointer(PointerEvent {
        point,
        action: PointerAction::Pressed(Button::Primary),
        modifiers: Modifiers::NONE,
    })
}

fn release(point: Point) -> Input {
    Input::Pointer(PointerEvent {
        point,
        action: PointerAction::Released(Button::Primary),
        modifiers: Modifiers::NONE,
    })
}

/// Click target inside the rendered label's glyphs (nudged right and up from the text baseline).
fn point_of(commands: &[Command], label: &str) -> Point {
    find_text_origin(commands, label).map_or_else(
        || panic!("missing text {label:?}"),
        |origin| Point::new(origin.x + 2.0, origin.y - 2.0),
    )
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-4
}

fn tap(
    setup: &mut TrustMarkSetup,
    point: Point,
    theme: &Theme,
    size: LogicalSize<u32>,
    measure: &dyn Measure,
) -> SetupOutcome {
    // A segment acts on the press and a button on the release.
    let pressed = setup.input(&click(point), theme, size, measure);
    let released = setup.input(&release(point), theme, size, measure);
    SetupOutcome {
        saved: pressed.saved.or(released.saved),
        redraw: pressed.redraw || released.redraw,
    }
}

/// The groups of `setup`'s screen, in order.
fn sections(setup: &TrustMarkSetup, theme: &Theme) -> Vec<Widget<'static, super::Message>> {
    let Widget::Scroll(scroll) = setup.build_tree((500.0, 400.0), theme) else {
        panic!("a scroll area");
    };
    let Widget::Stack(column) = *scroll.child else {
        panic!("a column");
    };
    column.children
}

/// What `section` offers to pick from.
fn presets<'w>(
    section: &'w Widget<'static, super::Message>,
) -> &'w Widget<'static, super::Message> {
    let Widget::Stack(group) = section else {
        panic!("a group: {section:?}");
    };
    let Widget::Grid(row) = &group.children[1] else {
        panic!("a row under the name: {group:?}");
    };
    &row.children[0]
}

#[test]
fn a_symbol_of_the_users_own_marks_no_preset() {
    let mut setup = TrustMarkSetup::new();
    setup.symbol = "Z".into();
    let sections = sections(&setup, &Theme::new(Mode::Dark));
    let Widget::Segmented(symbols) = presets(&sections[0]) else {
        panic!("the symbols: {sections:?}");
    };
    assert_eq!(symbols.selected, SYMBOL_PRESETS.len());
}

#[test]
fn draws_live_badge_with_contrasting_ink() {
    let dir = empty_folder("trust-mark-badge");
    let host = empty_host(&dir);
    let theme = Theme::new(Mode::Dark);
    let mut setup = TrustMarkSetup::new();
    let drawn = setup.draw(&theme, LogicalSize::new(900, 700), host.measurer());
    let default_mark = TrustMark::new(SYMBOL_PRESETS[0], COLOR_PRESETS[0].1).unwrap();
    assert!(drawn.iter().any(|cmd| matches!(
        cmd,
        Command::FillTriangles { color, .. } if *color == Paint::Color(default_mark.color())
    )));
    assert!(drawn.iter().any(|cmd| matches!(
        cmd,
        Command::Text { content, color, .. }
            if content == default_mark.symbol() && *color == Paint::Color(default_mark.ink(&theme))
    )));
}

#[test]
fn preset_clicks_update_mark_and_confirm_returns_it() {
    let dir = empty_folder("trust-mark-presets");
    let host = empty_host(&dir);
    let measure = host.measurer();
    let theme = Theme::new(Mode::Dark);
    let size = LogicalSize::new(900, 700);
    let mut setup = TrustMarkSetup::new();
    let initial = setup.draw(&theme, size, measure);

    let star_pt = point_of(&initial, SYMBOL_PRESETS[3]);
    assert!(tap(&mut setup, star_pt, &theme, size, measure).redraw);
    let crimson_pt = point_of(&initial, COLOR_PRESETS[1].0);
    assert!(tap(&mut setup, crimson_pt, &theme, size, measure).redraw);
    let expected = TrustMark::new(SYMBOL_PRESETS[3], COLOR_PRESETS[1].1).unwrap();
    assert_eq!(setup.current_mark().unwrap(), expected);

    let sections = sections(&setup, &theme);
    let Widget::Segmented(symbols) = presets(&sections[0]) else {
        panic!("the symbols: {sections:?}");
    };
    assert_eq!(symbols.selected, 3);
    let Widget::Grid(colours) = presets(&sections[1]) else {
        panic!("the colours: {sections:?}");
    };
    let ticked: Vec<bool> = colours
        .children
        .iter()
        .map(|tile| matches!(tile, Widget::SwatchTile(tile) if tile.tick.is_some()))
        .collect();
    let only_crimson: Vec<bool> = (0..COLOR_PRESETS.len()).map(|index| index == 1).collect();
    assert_eq!(ticked, only_crimson);

    // Escape must not bypass or confirm first-start setup.
    assert!(
        setup
            .input(&named_key_press(NamedKey::Escape), &theme, size, measure)
            .saved
            .is_none(),
        "Escape cannot confirm or dismiss setup"
    );

    let valid_draw = setup.draw(&theme, size, measure);
    let save_pt = point_of(&valid_draw, "Save trust mark");
    let confirmed = tap(&mut setup, save_pt, &theme, size, measure);
    assert_eq!(confirmed.saved, Some(expected));
    assert_eq!(setup.cursor(), Cursor::Hand);
}

#[test]
fn invalid_colour_disables_confirm_and_shows_short_warning() {
    let dir = empty_folder("trust-mark-invalid-colour");
    let host = empty_host(&dir);
    let measure = host.measurer();
    let theme = Theme::new(Mode::Dark);
    let size = LogicalSize::new(900, 700);
    let mut setup = TrustMarkSetup::new();
    let initial = setup.draw(&theme, size, measure);

    // Click directly on the rendered `#0B7285` text inside the Colour field, then commit `!`.
    let colour_field = point_of(&initial, "#0B7285");
    drop(tap(&mut setup, colour_field, &theme, size, measure));
    drop(setup.draw(&theme, size, measure));
    assert!(setup.text_area().is_some(), "Colour field holds IME focus");
    drop(setup.text(&TextEvent::Commit("!".into()), &theme, measure));

    let invalid_draw = setup.draw(&theme, size, measure);
    assert!(
        find_text_origin(&invalid_draw, "Invalid colour").is_some(),
        "short UI warning replaces verbose parse error"
    );
    assert!(
        setup
            .input(&named_key_press(NamedKey::Enter), &theme, size, measure)
            .saved
            .is_none(),
        "Enter cannot confirm an invalid mark"
    );
    let save_pt = point_of(&invalid_draw, "Save trust mark");
    assert!(
        tap(&mut setup, save_pt, &theme, size, measure)
            .saved
            .is_none()
    );

    // Picking a valid swatch clears the validation warning; save failures render "Couldn't save"
    // and clear once the user edits again.
    let swatch_pt = point_of(&invalid_draw, COLOR_PRESETS[0].0);
    drop(tap(&mut setup, swatch_pt, &theme, size, measure));
    setup.set_save_failed();
    let with_err = setup.draw(&theme, size, measure);
    assert!(find_text_origin(&with_err, "Couldn't save").is_some());
    drop(tap(&mut setup, swatch_pt, &theme, size, measure));
    let cleared = setup.draw(&theme, size, measure);
    assert!(
        find_text_origin(&cleared, "Couldn't save").is_none(),
        "editing clears a prior save error"
    );
}

#[test]
fn header_and_badge_geometry_match_theme_metrics() {
    let dir = empty_folder("trust-mark-header-geom");
    let host = empty_host(&dir);
    let measure = host.measurer();
    let theme = Theme::new(Mode::Dark);
    let size = theme.length(LengthToken::TextLg);
    let pad = theme.length(LengthToken::SmallSpace);
    let gap = theme.length(LengthToken::MediumSpace);

    let wide_mark = TrustMark::new("WWWW", COLOR_PRESETS[0].1).unwrap();
    let sym = measure_heading(wide_mark.symbol(), size, measure);
    let heading = measure_heading(HEADING, size, measure);
    assert!(sym.advance > size && sym.ascent > 0.0 && heading.height() > 0.0);

    let (badge_w, badge_h) = badge_size(&sym, size, pad);
    assert!(near(badge_h, sym.height().max(size) + pad));
    assert!(near(badge_w, sym.advance + 2.0 * pad));
    let one = measure_heading(SYMBOL_PRESETS[0], size, measure);
    let (width, height) = badge_size(&one, size, pad);
    assert!(near(width, height), "a square for one symbol");
    assert!(near(
        compute_header_height(Some(&wide_mark), &theme, measure),
        badge_h.max(heading.height())
    ));
    assert!(
        near(compute_header_height(None, &theme, measure), height),
        "the badge keeps its room"
    );

    let origin = Point::new(40.0, 60.0);
    let mut commands = Vec::new();
    draw_header(origin, Some(&wide_mark), &theme, measure, &mut commands);
    let Command::FillTriangles { triangles, .. } = &commands[0] else {
        panic!("the badge first: {commands:?}");
    };
    let points = triangles.as_flattened();
    let right = points.iter().map(|point| point.x).fold(0.0, f32::max);
    let bottom = points.iter().map(|point| point.y).fold(0.0, f32::max);
    assert!(near(right, origin.x + badge_w) && near(bottom, origin.y + badge_h));
    let expected_sym = Point::new(
        origin.x + (badge_w - sym.advance) / 2.0,
        origin.y + (badge_h - sym.height()) / 2.0 + sym.ascent,
    );
    assert!(matches!(
        &commands[1],
        Command::Text { origin: p, content, .. }
            if content == "WWWW" && near(p.x, expected_sym.x) && near(p.y, expected_sym.y)
    ));
    let expected_heading = Point::new(
        origin.x + badge_w + gap,
        origin.y + (badge_h - heading.height()) / 2.0 + heading.ascent,
    );
    assert!(matches!(
        &commands[2],
        Command::Text { origin: p, content, .. }
            if content == HEADING && near(p.x, expected_heading.x) && near(p.y, expected_heading.y)
    ));
}

#[test]
fn the_panel_is_as_high_as_what_it_holds() {
    let dir = empty_folder("trust-mark-height");
    let host = empty_host(&dir);
    let theme = Theme::new(Mode::Dark);
    let mut setup = TrustMarkSetup::new();
    let size = LogicalSize::new(900, 700);
    let drawn = setup.draw(&theme, size, host.measurer());
    let height = setup.layout.panel.height;
    assert!(height < MAX_PANEL_HEIGHT - 100.0, "no empty half: {height}");
    let save = find_text_origin(&drawn, "Save trust mark").unwrap();
    let foot = setup.layout.panel.y + height;
    assert!(
        (20.0..40.0).contains(&(foot - save.y)),
        "Save ends the panel"
    );
    // The labels line up with the header, whose badge starts at the panel's margin.
    let symbol = find_text_origin(&drawn, "Symbol").unwrap();
    let left = setup.layout.header_origin.x;
    assert!((symbol.x - left).abs() < 0.5, "{} for {left}", symbol.x);
    setup.color_text.push('!');
    let warned = setup.draw(&theme, size, host.measurer());
    let warning = find_text_origin(&warned, "Invalid colour").unwrap();
    let still = find_text_origin(&warned, "Save trust mark").unwrap();
    assert_eq!(still, save, "nothing moves while a colour is typed");
    assert!((warning.y - still.y).abs() < 1.0, "on Save's line");
}

#[test]
fn a_field_goes_under_its_presets_only_where_they_dont_fit_side_by_side() {
    let theme = Theme::new(Mode::Dark);
    let setup = TrustMarkSetup::new();
    let columns = |width: f32| {
        let Widget::Scroll(scroll) = setup.build_tree((width, 400.0), &theme) else {
            panic!("a scroll area");
        };
        let Widget::Stack(sections) = *scroll.child else {
            panic!("a column");
        };
        let Widget::Stack(symbols) = &sections.children[0] else {
            panic!("the symbols: {sections:?}");
        };
        let Widget::Grid(row) = &symbols.children[1] else {
            panic!("a row under the name: {symbols:?}");
        };
        row.columns
    };
    let least = NARROW_EMS * theme.length(LengthToken::TextMd);
    assert_eq!(columns(least), 2, "just room for both");
    assert_eq!(columns(least - 1.0), 1);
}

#[test]
fn every_choice_shows_in_a_narrow_window() {
    let dir = empty_folder("trust-mark-narrow");
    let host = empty_host(&dir);
    let theme = Theme::new(Mode::Dark);
    let mut setup = TrustMarkSetup::new();
    for width in [900, 480, 320] {
        let size = LogicalSize::new(width, 700);
        let drawn = setup.draw(&theme, size, host.measurer());
        let panel = setup.layout.panel;
        let names = COLOR_PRESETS.map(|(name, _)| name);
        for label in SYMBOL_PRESETS.into_iter().skip(1).chain(names) {
            let at = find_text_origin(&drawn, label).unwrap();
            let right = panel.x + panel.width;
            assert!(at.x > panel.x && at.x + 13.0 < right, "{label} at {width}");
        }
        for (right, room) in right_edges(&drawn) {
            assert!(right <= room, "{right} is cut at {room}, {width} wide");
        }
    }
}

/// How far right each fill and outline in a clip of `commands` goes, and how wide its clip is.
fn right_edges(commands: &[Command]) -> Vec<(f32, f32)> {
    let clips = commands.iter().filter_map(|command| {
        let Command::Clip { rect, commands, .. } = command else {
            return None;
        };
        Some((rect.width, commands))
    });
    clips
        .flat_map(|(room, inside)| {
            let own = inside.iter().flat_map(|command| match command {
                Command::FillRects { rects, .. } | Command::StrokeRects { rects, .. } => {
                    rects.iter().map(|rect| rect.x + rect.width).collect()
                }
                Command::Polyline { points, .. } => points.iter().map(|point| point.x).collect(),
                Command::FillTriangles { triangles, .. } => triangles
                    .as_flattened()
                    .iter()
                    .map(|point| point.x)
                    .collect(),
                Command::Segments { .. }
                | Command::Text { .. }
                | Command::Shadow { .. }
                | Command::Clip { .. } => Vec::new(),
            });
            let mut edges: Vec<_> = own.map(|right| (right, room)).collect();
            edges.extend(right_edges(inside));
            edges
        })
        .collect()
}

#[test]
fn a_badge_is_square_until_its_symbol_is_long() {
    let symbol = |advance| Metrics {
        advance,
        ascent: 10.0,
        descent: 2.0,
        boundaries: Vec::new(),
    };
    // Text of 15 with 4 around it is 19 high, and a badge from 28.5 wide keeps that height.
    for (advance, expected) in [
        (5.0, (19.0, 19.0)),
        (12.0, (20.0, 20.0)),
        (20.4, (28.4, 28.4)),
        (20.5, (28.5, 19.0)),
        (40.0, (48.0, 19.0)),
    ] {
        let (width, height) = badge_size(&symbol(advance), 15.0, 4.0);
        assert!(
            near(width, expected.0) && near(height, expected.1),
            "{advance}: {width} by {height}"
        );
    }
}

#[test]
fn layout_is_centred_and_clamped() {
    // A ring of the base's 2 px would hide a sum where a product belongs.
    let file = ThemeFile::parse("ring", "width.focus = 3").unwrap();
    let theme = file.theme(Mode::Dark).unwrap();
    let margin = theme.length(LengthToken::LargeSpace);
    let gap = theme.length(LengthToken::LargeSpace);

    let ring = 2.0 * theme.length(LengthToken::FocusWidth);

    let tall = LogicalSize::new(1000, 800);
    let most = compute_layout(&theme, tall, 30.0, f32::INFINITY);
    assert!(near(most.panel.width, MAX_PANEL_WIDTH));
    assert!(near(most.panel.height, MAX_PANEL_HEIGHT));
    assert!(near(most.panel.x, (1000.0 - MAX_PANEL_WIDTH) / 2.0));
    assert!(near(most.panel.y, (800.0 - MAX_PANEL_HEIGHT) / 2.0));

    let fitted = compute_layout(&theme, tall, 30.0, 200.0);
    assert!(near(fitted.body.height, 200.0), "as high as its content");
    let foot = fitted.panel.y + fitted.panel.height;
    assert!(near(fitted.body.y + 200.0 - ring, foot - margin));
    assert!(near(fitted.panel.y + foot, 800.0), "centred");
    assert!(near(fitted.header_origin.x, fitted.panel.x + margin));
    assert!(near(fitted.header_origin.y, fitted.panel.y + margin));
    // Inside the room for its focus ring, the body lines up with the header.
    assert!(near(fitted.body.x + ring, fitted.header_origin.x));
    assert!(near(
        fitted.body.y + ring,
        fitted.header_origin.y + 30.0 + gap
    ));
    let inner = MAX_PANEL_WIDTH - 2.0 * margin;
    assert!(near(fitted.body.width - 2.0 * ring, inner));

    let narrow = compute_layout(&theme, LogicalSize::new(300, 240), 20.0, 900.0);
    assert!(near(narrow.panel.width, 300.0 - 2.0 * margin));
    assert!(near(narrow.panel.height, 240.0 - 2.0 * margin));
}

#[test]
fn coordinate_and_cursor_helpers_match_exactly() {
    let p = Point::new(40.0, 60.0);
    assert!(matches!(
        local_input(&click(p), 10.0, 25.0),
        Input::Pointer(e) if e.point == Point::new(30.0, 35.0)
    ));
    let wheel = Input::Wheel(WheelEvent {
        point: p,
        delta: WheelDelta::Lines { x: 0.0, y: 1.0 },
        modifiers: Modifiers::NONE,
    });
    assert!(matches!(
        local_input(&wheel, 10.0, 25.0),
        Input::Wheel(e) if e.point == Point::new(30.0, 35.0)
    ));
    let touch = Input::Touch(TouchEvent {
        finger: 1,
        phase: TouchPhase::Started,
        point: p,
    });
    assert!(matches!(
        local_input(&touch, 10.0, 25.0),
        Input::Touch(e) if e.point == Point::new(30.0, 35.0)
    ));
    let rect = Rect {
        x: 2.0,
        y: 3.0,
        width: 10.0,
        height: 12.0,
    };
    let area = translate_text_area(
        achart_ui::TextArea {
            field: rect,
            caret: rect,
        },
        5.0,
        7.0,
    );
    assert!(near(area.field.x, 7.0) && near(area.caret.y, 10.0));
    for (ui, desk) in [
        (achart_ui::Cursor::Arrow, Cursor::Arrow),
        (achart_ui::Cursor::Hand, Cursor::Hand),
        (achart_ui::Cursor::Text, Cursor::Text),
        (achart_ui::Cursor::ResizeLeftRight, Cursor::ResizeLeftRight),
    ] {
        assert_eq!(to_cursor(ui), desk);
    }
}
