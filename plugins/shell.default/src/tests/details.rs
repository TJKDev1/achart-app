//! Unit tests covering exact layout geometry, widget trees, context menus, surface drawing and
//! focus/popover edge cases in `shell.default`.

use std::collections::BTreeMap;

use achart_sdk::Shell;
use achart_sdk::commands::MenuContext;
use achart_sdk::core::{ChartId, WindowId};
use achart_sdk::draw::input::{
    Button, Input, Key, KeyEvent, KeyState, Modifiers, NamedKey, PointerAction, TextEvent,
};
use achart_sdk::draw::theme::{ColorToken, LengthToken, Lengths};
use achart_sdk::draw::{Command, Point, Rect};
use achart_sdk::panel::{Cursor, Event};
use achart_sdk::shell::{
    Installed, InstalledCommand, Item, KeyboardTarget, ShellInput, WindowPanel,
};
use achart_sdk::view::LinkGroup;
use achart_ui::{MenuItem, Widget};

use super::{
    FixedMeasure, Recorded, Recorder, click, near, pointer_event, sample_chart, sample_view, send,
    setup_context_shell, single_chart_view, two_chart_view,
};
use crate::chrome::{
    Message, Readout, Tab, dock_header_tree, draw_strip, link_label, panel_title, readout_item,
    toolbar_tree, top_bar_tree,
};
use crate::context::{self, ContextMenu, MenuView};
use crate::layout::{
    DockGeometry, Geometry, Metrics, Strip, Wanted, contains, local_point, text_width,
    to_window_rect,
};
use crate::state::{LayoutState, StateError};
use crate::surface::{Env, StripEdge, SurfaceCollector};
use crate::{Workstation, build};

fn custom_lengths() -> Lengths {
    let mut lengths = Lengths::base();
    lengths.set_length(LengthToken::TextSm, 11.0);
    lengths.set_length(LengthToken::TextMd, 13.0);
    lengths.set_length(LengthToken::TextXl, 18.0);
    lengths.set_length(LengthToken::SmallSpace, 4.0);
    lengths.set_length(LengthToken::MediumSpace, 8.0);
    lengths.set_length(LengthToken::LargeSpace, 16.0);
    lengths.set_length(LengthToken::ThinLineWidth, 2.0);
    lengths
}

fn near_pt(a: Point, b: Point) -> bool {
    near(a.x, b.x) && near(a.y, b.y)
}

fn near_rect(a: Rect, b: Rect) -> bool {
    near(a.x, b.x) && near(a.y, b.y) && near(a.width, b.width) && near(a.height, b.height)
}

fn key_event(key: Key, state: KeyState) -> Event {
    Event::Input(Input::Key(KeyEvent {
        unmodified: key.clone(),
        key,
        state,
        modifiers: Modifiers::NONE,
    }))
}

fn rect(x: f32, y: f32, width: f32, height: f32) -> Rect {
    Rect {
        x,
        y,
        width,
        height,
    }
}

fn text_origins(commands: &[Command]) -> Vec<(&str, Point)> {
    commands
        .iter()
        .filter_map(|cmd| match cmd {
            Command::Text {
                content, origin, ..
            } => Some((content.as_str(), *origin)),
            Command::FillRects { .. }
            | Command::FillTriangles { .. }
            | Command::Segments { .. }
            | Command::Polyline { .. }
            | Command::StrokeRects { .. }
            | Command::Clip { .. } => None,
        })
        .collect()
}

fn first_segments(commands: &[Command]) -> Vec<[Point; 2]> {
    commands
        .iter()
        .filter_map(|cmd| match cmd {
            Command::Segments { segments, .. } => segments.first().copied(),
            Command::FillRects { .. }
            | Command::FillTriangles { .. }
            | Command::Polyline { .. }
            | Command::StrokeRects { .. }
            | Command::Text { .. }
            | Command::Clip { .. } => None,
        })
        .collect()
}

#[test]
fn state_error_display_and_active_panel_selection() {
    let errors = [
        StateError::UnknownHeader,
        StateError::UnsupportedVersion(2),
        StateError::UnknownFlags(0x80),
        StateError::CountOverflow,
        StateError::Truncated,
        StateError::TrailingBytes(3),
    ];
    for error in errors {
        assert!(!error.to_string().is_empty(), "{error:?} must format text");
    }
    let view = two_chart_view();
    let state = LayoutState {
        active_panel: BTreeMap::from([(WindowId(0), 12)]),
        ..LayoutState::default()
    };
    assert_eq!(state.active_panel_in(&view).map(|p| p.node), Some(12));
    let unknown = LayoutState {
        active_panel: BTreeMap::from([(WindowId(0), 99)]),
        ..LayoutState::default()
    };
    assert_eq!(unknown.active_panel_in(&view).map(|p| p.node), Some(11));
}

#[test]
fn metrics_derive_exact_dimensions_from_theme_tokens() {
    let lengths = custom_lengths();
    let metrics = Metrics::of(&lengths, &FixedMeasure);
    let widest = text_width("Window", 13.0, &FixedMeasure);
    assert!(near(widest, 6.0 * 13.0 * 0.55));
    assert!(near(metrics.readout_size, 32.0));
    assert!(near(metrics.line_md, 13.0));
    assert!(near(metrics.line_sm, 11.0));
    assert!(near(metrics.line_readout, 32.0));
    assert!(near(metrics.top_bar_h, 13.0 + 16.0 + 2.0));
    assert!(near(metrics.toolbar_w, widest + 16.0 + 8.0 + 2.0));
    assert!(near(metrics.dock_w, 260.0));
    assert!(near(metrics.min_chart_w, 208.0));
}

#[test]
fn geometry_places_top_bar_and_toolbar_from_non_zero_origin() {
    let metrics = Metrics::of(&custom_lengths(), &FixedMeasure);
    let geo = Geometry::compute(
        rect(10.0, 20.0, 1000.0, 600.0),
        &metrics,
        Wanted {
            toolbar: true,
            dock: true,
        },
    );
    let bar_h = metrics.top_bar_h;
    assert!(near_rect(geo.top_bar.rect, rect(10.0, 20.0, 1000.0, bar_h)));
    assert!(near_pt(geo.top_bar.origin, Point::new(18.0, 24.0)));
    assert!(near(geo.top_bar.width, 984.0));
    assert!(near(geo.top_bar.height, bar_h - 10.0));

    let tb = geo.toolbar.expect("toolbar visible");
    let body_y = 20.0 + bar_h;
    let body_h = 600.0 - bar_h;
    assert!(near_rect(
        tb.rect,
        rect(10.0, body_y, metrics.toolbar_w, body_h)
    ));
    assert!(near_pt(tb.origin, Point::new(14.0, body_y + 4.0)));
    assert!(near(tb.width, metrics.toolbar_w - 10.0));
    assert!(near(tb.height, body_h - 8.0));
}

#[test]
fn geometry_places_dock_and_charts_from_non_zero_origin() {
    let metrics = Metrics::of(&custom_lengths(), &FixedMeasure);
    let geo = Geometry::compute(
        rect(10.0, 20.0, 1000.0, 600.0),
        &metrics,
        Wanted {
            toolbar: true,
            dock: true,
        },
    );
    let bar_h = metrics.top_bar_h;
    let body_y = 20.0 + bar_h;
    let body_h = 600.0 - bar_h;
    let dock = geo.dock.expect("dock visible");
    let rem_x = 10.0 + metrics.toolbar_w;
    let rem_w = 1000.0 - metrics.toolbar_w;
    let dock_x = rem_x + rem_w - metrics.dock_w;
    assert!(near_rect(
        dock.frame,
        rect(dock_x, body_y, metrics.dock_w, body_h)
    ));
    assert!(near_rect(
        dock.header.rect,
        rect(dock_x + 2.0, body_y, metrics.dock_w - 2.0, bar_h)
    ));
    assert!(near_pt(
        dock.header.origin,
        Point::new(dock_x + 10.0, body_y + 4.0)
    ));
    assert!(near(dock.header.width, metrics.dock_w - 18.0));
    assert!(near(dock.header.height, bar_h - 10.0));
    assert!(near_rect(
        dock.panel,
        rect(
            dock_x + 2.0,
            body_y + bar_h,
            metrics.dock_w - 2.0,
            body_h - bar_h
        )
    ));
    assert!(near_rect(
        geo.charts,
        rect(rem_x, body_y, rem_w - metrics.dock_w, body_h)
    ));
}

#[test]
fn geometry_enforces_exact_dock_and_toolbar_collapse_thresholds() {
    let metrics = Metrics::of(&custom_lengths(), &FixedMeasure);
    let flat = Geometry::compute(
        rect(0.0, 0.0, 1000.0, metrics.top_bar_h),
        &metrics,
        Wanted {
            toolbar: true,
            dock: true,
        },
    );
    assert!(flat.toolbar.is_none() && flat.dock.is_none());

    let dock_only = Wanted {
        toolbar: false,
        dock: true,
    };
    // 600 px width clamps dock to 600 / 3 = 200 (< dock_w 260).
    let clamped = Geometry::compute(rect(0.0, 0.0, 600.0, 400.0), &metrics, dock_only);
    assert!(near(clamped.dock.unwrap().frame.width, 200.0));

    // Exact dock minimum width (8 * 13 = 104 => area width 312 gives 104 dock, 208 charts).
    let at_min = Geometry::compute(rect(0.0, 0.0, 312.0, 400.0), &metrics, dock_only);
    assert!(at_min.dock.is_some());
    let below_min = Geometry::compute(rect(0.0, 0.0, 311.0, 400.0), &metrics, dock_only);
    assert!(below_min.dock.is_none());
}

#[test]
fn coordinate_helpers_handle_boundaries_and_translations() {
    let r = rect(10.0, 20.0, 30.0, 40.0);
    assert!(contains(r, Point::new(10.0, 20.0)));
    assert!(!contains(r, Point::new(40.0, 20.0)));
    assert!(!contains(r, Point::new(10.0, 60.0)));
    assert!(!contains(Rect { width: 0.0, ..r }, Point::new(10.0, 20.0)));
    assert!(!contains(Rect { height: 0.0, ..r }, Point::new(10.0, 20.0)));
    assert!(near_pt(
        local_point(Point::new(10.0, 20.0), Point::new(25.0, 50.0)),
        Point::new(15.0, 30.0)
    ));
    assert!(near_rect(
        to_window_rect(Point::new(10.0, 20.0), rect(3.0, 4.0, 5.0, 6.0)),
        rect(13.0, 24.0, 5.0, 6.0)
    ));
}

#[test]
fn surface_collector_emits_exact_dividers_and_regions() {
    let strip = Strip {
        rect: rect(10.0, 20.0, 100.0, 40.0),
        origin: Point::new(18.0, 24.0),
        width: 84.0,
        height: 30.0,
    };
    let sample_cmd = vec![Command::FillRects {
        color: ColorToken::Text.into(),
        rects: vec![],
    }];
    let mut collector = SurfaceCollector::default();
    collector.append_strip(strip, StripEdge::Bottom, 2.0, sample_cmd.clone());
    collector.append_strip(strip, StripEdge::Right, 2.0, sample_cmd.clone());
    let dock = DockGeometry {
        frame: rect(200.0, 50.0, 150.0, 300.0),
        header: strip,
        panel: rect(202.0, 90.0, 148.0, 260.0),
    };
    collector.append_dock_frame(dock, 2.0, sample_cmd);
    assert_eq!(collector.regions.len(), 3);
    let segments = first_segments(&collector.commands);
    assert_eq!(segments.len(), 4);
    assert!(near_pt(segments[0][0], Point::new(10.0, 59.0)));
    assert!(near_pt(segments[0][1], Point::new(110.0, 59.0)));
    assert!(near_pt(segments[1][0], Point::new(109.0, 20.0)));
    assert!(near_pt(segments[1][1], Point::new(109.0, 60.0)));
    assert!(near_pt(segments[2][0], Point::new(201.0, 50.0)));
    assert!(near_pt(segments[2][1], Point::new(201.0, 350.0)));
}

#[test]
fn draw_strip_omits_clip_when_empty_or_zero_sized() {
    let strip = Strip {
        rect: rect(10.0, 20.0, 100.0, 40.0),
        origin: Point::new(18.0, 24.0),
        width: 84.0,
        height: 30.0,
    };
    let sample_cmd = vec![Command::FillRects {
        color: ColorToken::Text.into(),
        rects: vec![],
    }];
    let edge = [Point::new(0.0, 0.0), Point::new(1.0, 0.0)];
    assert_eq!(draw_strip(strip, edge, vec![]).len(), 2);
    assert_eq!(
        draw_strip(
            Strip {
                width: 0.0,
                ..strip
            },
            edge,
            sample_cmd.clone()
        )
        .len(),
        2
    );
    assert_eq!(
        draw_strip(
            Strip {
                height: 0.0,
                ..strip
            },
            edge,
            sample_cmd.clone()
        )
        .len(),
        2
    );
    assert_eq!(draw_strip(strip, edge, sample_cmd).len(), 3);
}

#[test]
fn readout_item_checks_content_and_minimum_area_boundaries() {
    let metrics = Metrics::of(&custom_lengths(), &FixedMeasure);
    let area = rect(20.0, 30.0, 300.0, 200.0);
    let empty = sample_chart(1, "", "", None);
    assert!(readout_item(&empty, area, &metrics, &FixedMeasure).is_none());
    let sym_only = sample_chart(1, "BTC", "", None);
    let sym_readout =
        readout_item(&sym_only, area, &metrics, &FixedMeasure).expect("symbol-only readout");
    assert!(near_pt(
        sym_readout.legend,
        Point::new(16.0, 8.0 + metrics.line_sm + 4.0)
    ));
    let Item::Drawing { commands, .. } = sym_readout.item else {
        panic!("expected drawing");
    };
    let Command::Clip {
        commands: inner, ..
    } = &commands[0]
    else {
        panic!("expected clipped readout");
    };
    assert_eq!(
        text_origins(inner).len(),
        1,
        "empty timeframe draws nothing"
    );
    let price_only = sample_chart(1, "", "", Some("99"));
    let price_readout =
        readout_item(&price_only, area, &metrics, &FixedMeasure).expect("price-only readout");
    assert!(near_pt(
        price_readout.legend,
        Point::new(16.0, 8.0 + metrics.line_readout + 4.0)
    ));

    let min_area = rect(20.0, 30.0, 4.0 * metrics.space_lg, 3.0 * metrics.space_lg);
    let full = sample_chart(1, "BTC", "1h", Some("94,200"));
    assert!(readout_item(&full, min_area, &metrics, &FixedMeasure).is_some());
    let narrow = Rect {
        width: min_area.width - 0.5,
        ..min_area
    };
    assert!(readout_item(&full, narrow, &metrics, &FixedMeasure).is_none());
    let short = Rect {
        height: min_area.height - 0.5,
        ..min_area
    };
    assert!(readout_item(&full, short, &metrics, &FixedMeasure).is_none());
}

#[test]
fn readout_item_places_symbol_timeframe_and_price_at_exact_baselines() {
    let metrics = Metrics::of(&custom_lengths(), &FixedMeasure);
    let area = rect(20.0, 30.0, 300.0, 200.0);
    let chart = sample_chart(1, "BTC", "1h", Some("94,200"));
    let Some(Readout {
        item: Item::Drawing { commands, .. },
        legend,
    }) = readout_item(&chart, area, &metrics, &FixedMeasure)
    else {
        panic!("expected readout drawing");
    };
    let below_price = 8.0 + metrics.line_sm + 4.0 + metrics.line_readout + 4.0;
    assert!(
        near_pt(legend, Point::new(16.0, below_price)),
        "the legend starts below the price, in line with it, from the area's corner"
    );
    let Command::Clip {
        commands: inner, ..
    } = &commands[0]
    else {
        panic!("expected clipped readout");
    };
    let origins = text_origins(inner);
    let sym_w = text_width("BTC", metrics.text_sm, &FixedMeasure);
    let left = 20.0 + 16.0;
    let y0 = 30.0 + 8.0;
    let sym_base = y0 + metrics.line_sm * 0.8;
    let price_base = (y0 + metrics.line_sm + 4.0) + metrics.line_readout * 0.8;
    assert_eq!(origins.len(), 3);
    assert_eq!(origins[0].0, "BTC");
    assert!(near_pt(origins[0].1, Point::new(left, sym_base)));
    assert_eq!(origins[1].0, "1h");
    assert!(near_pt(
        origins[1].1,
        Point::new(left + sym_w + 8.0, sym_base)
    ));
    assert_eq!(origins[2].0, "94,200");
    assert!(near_pt(origins[2].1, Point::new(left, price_base)));
}

#[test]
fn chrome_helpers_and_empty_view_trees_use_fallback_labels_and_disable_actions() {
    assert_eq!(Tab::from_index(0), Tab::All);
    assert_eq!(Tab::from_index(1), Tab::Chart(0));
    assert_eq!(Tab::from_index(2), Tab::Chart(1));
    assert_eq!(link_label(LinkGroup(1)), "Link B");
    assert_eq!(link_label(LinkGroup(9)), "Link");
    let unnamed = WindowPanel {
        node: 1,
        plugin: "panel.x".into(),
        title: String::new(),
    };
    assert_eq!(panel_title(&unnamed), "panel.x");

    let empty_view = sample_view(0, vec![], vec![], KeyboardTarget::Shell);
    let Widget::Stack(tool) = toolbar_tree(&empty_view) else {
        panic!("expected stack");
    };
    assert!(matches!(&tool.children[1], Widget::Button(b) if b.on_press.is_none()));
    assert!(matches!(&tool.children[3], Widget::Button(b) if b.on_press.is_none()));

    let Widget::Stack(top) = top_bar_tree(
        &empty_view,
        &LayoutState::default(),
        &Installed::default(),
        &[],
    ) else {
        panic!("expected stack");
    };
    assert!(matches!(&top.children[0], Widget::Button(b) if b.label == "Open"));
    assert!(matches!(&top.children[1], Widget::Menu(m) if m.label == "Timeframe"));

    let one_panel_view = sample_view(0, vec![], vec![unnamed.clone()], KeyboardTarget::Shell);
    let Widget::Stack(dock_one) = dock_header_tree(&one_panel_view, &unnamed) else {
        panic!("expected dock stack");
    };
    assert!(matches!(&dock_one.children[0], Widget::Text(t) if t.content == "panel.x"));
}

#[test]
fn chrome_trees_show_tabs_link_and_menu_actions_for_populated_windows() {
    let mut one_chart = single_chart_view(None);
    one_chart.charts[0].link = Some(LinkGroup(1));
    let Widget::Stack(top_one) = top_bar_tree(
        &one_chart,
        &LayoutState::default(),
        &Installed::default(),
        &[],
    ) else {
        panic!("expected stack");
    };
    assert!(
        !top_one
            .children
            .iter()
            .any(|w| matches!(w, Widget::Segmented(_))),
        "single chart omits tabs"
    );
    assert!(matches!(&top_one.children[0], Widget::Button(b) if b.label == "BTCUSDT"));
    assert!(matches!(&top_one.children[1], Widget::Menu(m) if m.label == "1h"));
    assert!(matches!(&top_one.children[2], Widget::Menu(m) if m.label == "Link B"));
    let Widget::Menu(layout_one) = &top_one.children[4] else {
        panic!("expected layout menu on single-chart window");
    };
    assert!(layout_one.items.iter().any(
        |i| matches!(i, MenuItem::Action(a) if a.label == "Close chart" && a.on_select.is_none())
    ));

    let two_view = two_chart_view();
    let state = LayoutState {
        isolated: BTreeMap::from([(WindowId(0), ChartId(2))]),
        ..LayoutState::default()
    };
    let Widget::Stack(top_two) =
        top_bar_tree(&two_view, &state, &Installed::default(), &[WindowId(1)])
    else {
        panic!("expected stack");
    };
    assert!(matches!(&top_two.children[1], Widget::Segmented(s) if s.selected == 2));
    let Widget::Menu(layout_m) = &top_two.children[5] else {
        panic!("expected layout menu");
    };
    assert!(layout_m.items.iter().any(
        |i| matches!(i, MenuItem::Action(a) if a.label == "Close chart" && a.on_select.is_some())
    ));
    assert!(
        layout_m
            .items
            .iter()
            .any(|i| matches!(i, MenuItem::Action(a) if a.label == "Hide panels"))
    );
    assert!(
        layout_m
            .items
            .iter()
            .any(|i| matches!(i, MenuItem::Action(a) if a.label == "To window 2"))
    );
    let Widget::Stack(dock_two) = dock_header_tree(&two_view, &two_view.panels[1]) else {
        panic!("expected dock stack");
    };
    assert!(matches!(&dock_two.children[0], Widget::Segmented(s) if s.selected == 1));
}

/// A command of `plugin`, or the app's with `None`, titled as its `id`, in no menu.
fn installed_command(plugin: Option<&str>, id: &str, on: Option<bool>) -> InstalledCommand {
    InstalledCommand {
        plugin: plugin.map(Into::into),
        id: id.into(),
        title: id.into(),
        chords: Vec::new(),
        menus: Vec::new(),
        on,
    }
}

#[test]
fn context_menu_marks_a_toggle_that_is_on() {
    let command = |id: &str, on: Option<bool>| InstalledCommand {
        menus: vec![MenuContext::Chart],
        ..installed_command(Some("tool.cross"), id, on)
    };
    let installed = Installed {
        panels: Vec::new(),
        commands: vec![
            command("On", Some(true)),
            command("Off", Some(false)),
            command("Plain", None),
        ],
    };
    let rows = context::entries(&installed, &single_chart_view(None), ChartId(1));
    let labels: Vec<&str> = rows.iter().take(3).map(|row| row.label.as_str()).collect();
    assert_eq!(labels, ["\u{2713} On", "Off", "Plain"]);
}

#[test]
fn context_menu_layout_and_item_place_rows_at_exact_coordinates() {
    let lengths = custom_lengths();
    let metrics = Metrics::of(&lengths, &FixedMeasure);
    let single = single_chart_view(None);
    assert!(
        !context::entries(&Installed::default(), &single, ChartId(1))
            .iter()
            .any(|e| e.label == "Close chart")
    );
    let two = two_chart_view();
    let rows = context::entries(&Installed::default(), &two, ChartId(1));
    assert!(rows.iter().any(|e| e.label == "Close chart"));

    let bounds = rect(10.0, 20.0, 500.0, 400.0);
    let menu = ContextMenu::open(ChartId(1), Point::new(490.0, 390.0));
    let placed = context::layout(&menu, &rows, bounds, &metrics, &FixedMeasure);
    let row_h = metrics.line_md + 8.0;
    let widest = rows
        .iter()
        .map(|e| text_width(&e.label, metrics.text_md, &FixedMeasure))
        .fold(8.0 * metrics.text_md, f32::max);
    let expected_w = widest + 16.0;
    let expected_h = 3.0 * row_h + 8.0;
    assert!(near_rect(
        placed.bounds,
        rect(
            510.0 - expected_w,
            420.0 - expected_h,
            expected_w,
            expected_h
        )
    ));
    assert!(near(placed.rows[0].y, placed.bounds.y + 4.0));
    assert!(near(placed.rows[1].y, placed.bounds.y + 4.0 + row_h));

    let ctx = MenuView {
        installed: &Installed::default(),
        view: &two,
        bounds,
        metrics: &metrics,
        env: Env {
            lengths: &lengths,
            measure: &FixedMeasure,
        },
    };
    let Item::Drawing { commands, .. } = context::item(&menu, &ctx) else {
        panic!("expected drawing");
    };
    let origins = text_origins(&commands);
    assert!(near_pt(
        origins[0].1,
        Point::new(
            placed.rows[0].x + 8.0,
            placed.rows[0].y + 4.0 + metrics.line_md * 0.8
        )
    ));
}

#[test]
fn context_menu_input_ignores_non_escape_keys_and_deduplicates_hover() {
    let lengths = custom_lengths();
    let metrics = Metrics::of(&lengths, &FixedMeasure);
    let two = two_chart_view();
    let bounds = rect(10.0, 20.0, 500.0, 400.0);
    let menu = ContextMenu::open(ChartId(1), Point::new(100.0, 100.0));
    let rows = context::entries(&Installed::default(), &two, ChartId(1));
    let placed = context::layout(&menu, &rows, bounds, &metrics, &FixedMeasure);
    let ctx = MenuView {
        installed: &Installed::default(),
        view: &two,
        bounds,
        metrics: &metrics,
        env: Env {
            lengths: &lengths,
            measure: &FixedMeasure,
        },
    };
    let mut open = Some(menu);
    let released_esc = key_event(Key::Named(NamedKey::Escape), KeyState::Released);
    assert!(context::handle_input(&mut open, &released_esc, &ctx).is_none());
    let non_esc = key_event(Key::Character("a".into()), KeyState::Pressed);
    assert!(context::handle_input(&mut open, &non_esc, &ctx).is_none());

    let first_pt = Point::new(placed.rows[0].x + 5.0, placed.rows[0].y + 5.0);
    let first = context::handle_input(
        &mut open,
        &pointer_event(PointerAction::Moved, first_pt),
        &ctx,
    )
    .unwrap();
    assert!(first.handled.redraw);
    let repeat = context::handle_input(
        &mut open,
        &pointer_event(PointerAction::Moved, first_pt),
        &ctx,
    )
    .unwrap();
    assert!(!repeat.handled.redraw);
    let outside = context::handle_input(
        &mut open,
        &pointer_event(PointerAction::Moved, Point::new(0.0, 0.0)),
        &ctx,
    )
    .unwrap();
    assert_eq!(outside.handled.cursor, Cursor::Arrow);
}

#[test]
fn top_bar_button_and_steady_popover_preserve_keyboard_target() {
    let lengths = custom_lengths();
    let mut shell: Workstation<Recorder> = Workstation::default();
    shell
        .view(&single_chart_view(None), &lengths, &FixedMeasure)
        .unwrap();
    let top_bar = shell.windows.get(&WindowId(0)).unwrap().geometry.top_bar;
    let open_pt = Point::new(top_bar.origin.x + 8.0, top_bar.origin.y + 8.0);
    let pressed = send(
        &mut shell,
        pointer_event(PointerAction::Pressed(Button::Primary), open_pt),
        &lengths,
    );
    assert!(pressed.used, "non-menu top-bar press is used");
    assert!(
        !shell
            .actions
            .calls
            .iter()
            .any(|c| matches!(c, Recorded::KeyboardTarget(..))),
        "non-menu button press must not switch keyboard target"
    );

    let tf_pt = Point::new(
        top_bar.origin.x + text_width("BTCUSDT", 13.0, &FixedMeasure) + 32.0,
        top_bar.origin.y + 8.0,
    );
    click(&mut shell, tf_pt, &lengths);
    shell.actions.calls.clear();
    let moved = send(
        &mut shell,
        pointer_event(PointerAction::Moved, Point::new(500.0, 500.0)),
        &lengths,
    );
    assert!(moved.used, "open popover keeps pointer events used");
    assert!(
        shell.actions.calls.is_empty(),
        "steady open popover must not re-send KeyboardTarget"
    );
}

#[test]
fn top_bar_popover_manages_keyboard_focus_and_dismisses_on_escape_or_outside_click() {
    let lengths = custom_lengths();
    let mut shell: Workstation<Recorder> = Workstation::default();
    let view = single_chart_view(None);
    shell.view(&view, &lengths, &FixedMeasure).unwrap();

    let top_bar = shell.windows.get(&WindowId(0)).unwrap().geometry.top_bar;
    let tf_pt = Point::new(
        top_bar.origin.x + text_width("BTCUSDT", 13.0, &FixedMeasure) + 32.0,
        top_bar.origin.y + 8.0,
    );
    click(&mut shell, tf_pt, &lengths);
    assert!(shell.actions.calls.contains(&Recorded::KeyboardTarget(
        WindowId(0),
        KeyboardTarget::Shell
    )));
    let has_pop = |items: &[Item]| {
        items
            .iter()
            .any(|i| matches!(i, Item::Drawing { step: 2, .. }))
    };
    assert!(!has_pop(
        &shell.view(&view, &lengths, &FixedMeasure).unwrap().items
    ));
    let focused_view = sample_view(0, view.charts.clone(), vec![], KeyboardTarget::Shell);
    assert!(has_pop(
        &shell
            .view(&focused_view, &lengths, &FixedMeasure)
            .unwrap()
            .items
    ));

    let esc = key_event(Key::Named(NamedKey::Escape), KeyState::Pressed);
    let dismissed = send(&mut shell, esc, &lengths);
    assert!(dismissed.used && dismissed.redraw);
    assert_eq!(
        shell.actions.calls.last(),
        Some(&Recorded::KeyboardTarget(
            WindowId(0),
            KeyboardTarget::Chart(ChartId(1))
        ))
    );
    shell.actions.calls.clear();
    let tab = send(
        &mut shell,
        key_event(Key::Named(NamedKey::Tab), KeyState::Pressed),
        &lengths,
    );
    assert!(!tab.used && !tab.redraw && shell.actions.calls.is_empty());

    click(&mut shell, tf_pt, &lengths);
    let outside = pointer_event(
        PointerAction::Pressed(Button::Primary),
        Point::new(500.0, 500.0),
    );
    let closed = send(&mut shell, outside, &lengths);
    assert!(closed.used && closed.redraw);
}

#[test]
fn dock_header_close_button_and_pointer_zone_leave_work() {
    let lengths = custom_lengths();
    let mut shell: Workstation<Recorder> = Workstation::default();
    let two = two_chart_view();
    shell.view(&two, &lengths, &FixedMeasure).unwrap();

    let dock = shell
        .windows
        .get(&WindowId(0))
        .unwrap()
        .geometry
        .dock
        .unwrap();
    let close_pt = Point::new(
        dock.header.origin.x + dock.header.width - 8.0,
        dock.header.origin.y + 8.0,
    );
    click(&mut shell, close_pt, &lengths);
    assert!(shell.actions.calls.contains(&Recorded::ClosePanel(11)));

    let top_bar = shell.windows.get(&WindowId(0)).unwrap().geometry.top_bar;
    let btn = Point::new(top_bar.origin.x + 8.0, top_bar.origin.y + 8.0);
    let _ = send(
        &mut shell,
        pointer_event(PointerAction::Moved, btn),
        &lengths,
    );
    let left_top = send(
        &mut shell,
        pointer_event(PointerAction::Moved, Point::new(500.0, 500.0)),
        &lengths,
    );
    assert!(left_top.redraw);
    let still_empty = send(
        &mut shell,
        pointer_event(PointerAction::Moved, Point::new(510.0, 500.0)),
        &lengths,
    );
    assert!(!still_empty.redraw);
    let blank_top = Point::new(
        top_bar.origin.x + top_bar.width * 0.5,
        top_bar.origin.y + 8.0,
    );
    let _ = send(
        &mut shell,
        pointer_event(PointerAction::Moved, blank_top),
        &lengths,
    );
    let no_hover_leave = send(
        &mut shell,
        pointer_event(PointerAction::Moved, Point::new(500.0, 500.0)),
        &lengths,
    );
    assert!(!no_hover_leave.redraw);
}

#[test]
fn open_guard_chart_removal_zero_size_and_build_persistence_edges() {
    let lengths = custom_lengths();
    let mut shell: Workstation<Recorder> = Workstation::default();
    shell
        .installed(Installed {
            panels: vec![],
            commands: vec![
                installed_command(Some("other"), "open", None),
                installed_command(None, "other", None),
            ],
        })
        .unwrap();
    shell
        .view(&single_chart_view(None), &lengths, &FixedMeasure)
        .unwrap();
    shell.apply_message(WindowId(0), Message::OpenSource);
    assert!(matches!(
        shell.actions.calls.last(),
        Some(Recorded::OpenPalette { .. })
    ));
    shell.actions.calls.clear();
    shell.apply_message(WindowId(0), Message::CloseChart);
    assert!(shell.actions.calls.is_empty(), "never closes last chart");

    let two = two_chart_view();
    shell.view(&two, &lengths, &FixedMeasure).unwrap();
    shell.apply_message(WindowId(0), Message::SelectTab(Tab::Chart(1)));
    shell.remove_chart(WindowId(0), ChartId(1));
    assert_eq!(shell.state.isolated.get(&WindowId(0)), Some(&ChartId(2)));

    shell.state.show_panels = false;
    let hidden_dock = shell.view(&two, &lengths, &FixedMeasure).unwrap();
    assert!(
        !hidden_dock
            .items
            .iter()
            .any(|i| matches!(i, Item::Panel { .. }))
    );
    for (w, h) in [(0.0, 400.0), (400.0, 0.0)] {
        let mut tiny = two.clone();
        tiny.content.width = w;
        tiny.content.height = h;
        let viewed = shell.view(&tiny, &lengths, &FixedMeasure).unwrap();
        assert!(
            !viewed
                .items
                .iter()
                .any(|i| matches!(i, Item::Charts { .. } | Item::Panel { .. }))
        );
    }
}

#[test]
fn save_before_view_build_and_reopened_menu_after_focus_loss() {
    let lengths = custom_lengths();
    let pre = LayoutState {
        show_toolbar: false,
        isolated: BTreeMap::from([(WindowId(9), ChartId(3))]),
        ..LayoutState::default()
    };
    let fresh: Workstation<Recorder> = Workstation::with_actions(pre.clone(), Recorder::default());
    let encoded = fresh.save().unwrap();
    assert_eq!(LayoutState::decode(&encoded).unwrap(), pre);
    assert!(!build(Some(&encoded)).unwrap().state.show_toolbar);
    assert!(build(Some(b"bad")).is_err());

    let (mut ctx_shell, _, _) = setup_context_shell(&lengths);
    ctx_shell.actions.calls.clear();
    let _ = send(&mut ctx_shell, Event::Text(TextEvent::FocusLost), &lengths);
    let reopen = ShellInput {
        window: WindowId(0),
        event: pointer_event(
            PointerAction::Pressed(Button::Secondary),
            Point::new(100.0, 100.0),
        ),
        chart: Some(ChartId(1)),
    };
    ctx_shell.input(&reopen, &lengths, &FixedMeasure).unwrap();
    assert_eq!(
        ctx_shell.actions.calls.last(),
        Some(&Recorded::KeyboardTarget(
            WindowId(0),
            KeyboardTarget::Shell
        ))
    );
}
