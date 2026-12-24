use achart_core::{ChartId, NodeId, Setting};
use achart_desktop::{Host, LayerTarget, LogicalSize, TargetScope, Variant};
use achart_draw::Paint;
use achart_draw::theme::{ColorToken, Lengths, Mode, Theme, ThemeFile};
use achart_host::settings_schema::{Choice, FieldKind};
use achart_ui::{
    Area, ButtonIcon, ButtonKind, CheckLook, FieldLook, Grid, Icon, Menu, MenuItem, MenuTrigger,
    RowEnd, TextStyle, Ui, Widget,
};

use super::super::appearance::{AppChoices, app_fields};
use super::super::catalog::{
    ChangedGroup, ChangedGroups, ChangedIn, ChangedRow, WhyEntry, WhySource,
};
use super::super::layout::{Layout, Shape};
use super::super::pages::Scopes;
use super::super::search::{Destination, SearchHit, SearchResults};
use super::super::views::{
    ChromeMessage, HeaderMode, NavItem, NavSection, REMOVE_BUTTON, RESET_PAGE, SCOPE_MENU,
    VIEW_SWITCH, WHY, app_tree, bar_tree, changed_tree, header_tree, more_tree, scopes_tree,
    search_tree, sidebar_tree, why_tree,
};
use super::super::{Action, EditTarget};
use super::{Fixture, drawn_text, field, near};
use crate::indicators::Indicator;
use crate::test_support::find_text_origin;

fn unwrap_column<'a>(widget: &'a Widget<'a, ChromeMessage>) -> &'a [Widget<'a, ChromeMessage>] {
    let Widget::Scroll(scroll) = widget else {
        panic!("expected Scroll, got {widget:?}");
    };
    let Widget::Stack(stack) = scroll.child.as_ref() else {
        panic!("expected Stack inside Scroll");
    };
    &stack.children
}

fn hit(name: &str, kind: FieldKind, value: Setting) -> SearchHit {
    SearchHit {
        page_name: "Page".into(),
        place: "This chart",
        group_label: "Group".into(),
        field: field(name, name, kind),
        value,
        held: true,
        columns: Vec::new(),
        edit_target: EditTarget::App { field: name.into() },
        destination: Destination::App,
    }
}

/// The controls of a search's results, in order.
fn controls<'a>(tree: &'a Widget<'a, ChromeMessage>) -> Vec<&'a Widget<'a, ChromeMessage>> {
    let [Widget::Grid(grid)] = unwrap_column(tree) else {
        panic!("expected one grid: {tree:?}");
    };
    let mut controls = Vec::new();
    for row in grid.children.chunks(grid.columns) {
        // A page's own row has where it applies there.
        if let Widget::Stack(stack) = &row[1] {
            controls.push(&stack.children[0]);
        }
    }
    controls
}

/// Whether each kind of control sends the value it shows.
fn send_shown(held: bool) -> Vec<bool> {
    let mut hits = all_kind_hits();
    let column = FieldKind::Column {
        default: "close".into(),
        types: Vec::new(),
    };
    hits.push(SearchHit {
        columns: vec!["close".into()],
        ..hit("column", column, Setting::Str("close".into()))
    });
    for hit in &mut hits {
        hit.held = held;
    }
    let results = SearchResults {
        hits,
        nearest: None,
    };
    let tree = search_tree(&results, 400.0, None);
    // A switch only changes, so it isn't one of them.
    let sends = controls(&tree).into_iter().filter_map(|control| {
        if let Widget::NumberField(field) = control {
            Some(field.sends_shown)
        } else if let Widget::Segmented(choices) | Widget::Dropdown(choices) = control {
            Some(choices.sends_shown)
        } else if let Widget::TextField(field) = control {
            Some(field.on_submit.is_some())
        } else if let Widget::SwatchField(field) = control {
            let press = field.on_press.as_ref();
            Some(matches!(
                press,
                Some(ChromeMessage::PickColour { held: false, .. })
            ))
        } else {
            None
        }
    });
    sends.collect()
}

#[test]
fn a_result_sends_the_value_it_shows_unless_its_place_holds_it() {
    assert_eq!(send_shown(true), [false; 8]);
    assert_eq!(send_shown(false), [true; 8]);
}

fn test_int_and_f64_controls(rows: &[&Widget<'_, ChromeMessage>]) {
    let Widget::NumberField(int_nf) = rows[1] else {
        panic!("expected NumberField for int");
    };
    assert!((int_nf.value - 5.0).abs() < 1e-6);
    assert_eq!(int_nf.unit.as_ref(), "bars");
    let cb = int_nf.on_change.as_ref().unwrap();
    assert_eq!(
        cb.message(-10.0),
        ChromeMessage::set(EditTarget::App { field: "i".into() }, Setting::Int(1))
    );
    assert_eq!(
        cb.message(99.6),
        ChromeMessage::set(EditTarget::App { field: "i".into() }, Setting::Int(10))
    );

    let Widget::NumberField(f64_nf) = rows[2] else {
        panic!("expected NumberField for f64");
    };
    assert!((f64_nf.value - 1.5).abs() < 1e-6);
    assert_eq!(
        f64_nf.on_change.as_ref().unwrap().message(2.25),
        ChromeMessage::set(EditTarget::App { field: "f".into() }, Setting::F64(2.25))
    );
}

fn test_choice_and_style_controls(rows: &[&Widget<'_, ChromeMessage>]) {
    let Widget::Segmented(seg) = rows[3] else {
        panic!("expected Segmented for 2-4 choices");
    };
    assert_eq!(seg.selected, 1);
    assert_eq!(
        seg.on_select.as_ref().unwrap().message(0),
        ChromeMessage::set(
            EditTarget::App { field: "c2".into() },
            Setting::Str("a".into())
        )
    );
    assert!(matches!(rows[4], Widget::Dropdown(_)));

    let Widget::Segmented(line) = rows[5] else {
        panic!("expected Segmented for LineStyle");
    };
    assert_eq!(line.selected, 1);
    let line_labels: Vec<&str> = line.options.iter().map(AsRef::as_ref).collect();
    assert_eq!(line_labels, ["Solid", "Dashed", "Dotted"]);
    let line_cb = line.on_select.as_ref().unwrap();
    for (idx, expected) in [(0, "solid"), (1, "dashed"), (2, "dotted"), (9, "solid")] {
        assert_eq!(
            line_cb.message(idx),
            ChromeMessage::set(
                EditTarget::App { field: "ls".into() },
                Setting::Str(expected.into())
            )
        );
    }
}

fn choice_list(n: usize) -> Vec<Choice> {
    ["a", "b", "c", "d", "e"]
        .into_iter()
        .take(n)
        .map(|v| Choice {
            value: v.into(),
            label: v.to_uppercase(),
        })
        .collect()
}

fn all_kind_hits() -> Vec<SearchHit> {
    let int_kind = FieldKind::Int {
        default: 5,
        min: 1,
        max: 10,
        step: 1,
        unit: "bars".into(),
        slider: None,
    };
    let f64_kind = FieldKind::F64 {
        default: 1.5,
        min: 0.5,
        max: 5.0,
        step: 0.5,
        unit: "px".into(),
        slider: None,
    };
    let choices = |n| FieldKind::Choice {
        default: "a".into(),
        options: choice_list(n),
    };
    vec![
        hit("b", FieldKind::Bool { default: false }, Setting::Bool(true)),
        hit("i", int_kind, Setting::Int(5)),
        hit("f", f64_kind, Setting::F64(1.5)),
        hit("c2", choices(2), Setting::Str("b".into())),
        hit("c5", choices(5), Setting::Str("missing".into())),
        hit(
            "ls",
            FieldKind::LineStyle {
                default: "solid".into(),
            },
            Setting::Str("dashed".into()),
        ),
        hit(
            "col",
            FieldKind::Colour {
                default: "{color.up}".into(),
            },
            Setting::Str("{color.down}".into()),
        ),
        hit(
            "txt",
            FieldKind::Text {
                default: String::new(),
            },
            Setting::Str("hi".into()),
        ),
    ]
}

#[test]
fn search_tree_builds_live_controls_for_every_field_kind() {
    let tree = search_tree(
        &SearchResults {
            hits: all_kind_hits(),
            nearest: None,
        },
        400.0,
        None,
    );
    let rows = &controls(&tree)[..];
    assert_eq!(rows.len(), 8);

    let Widget::Checkbox(cb) = rows[0] else {
        panic!("expected Checkbox");
    };
    assert!(cb.checked && cb.look == CheckLook::Switch);
    assert_eq!(
        cb.on_toggle.as_ref().unwrap().message(false),
        ChromeMessage::set(EditTarget::App { field: "b".into() }, Setting::Bool(false))
    );
    test_int_and_f64_controls(rows);
    test_choice_and_style_controls(rows);
    check_typed_control(rows);

    let Widget::SwatchField(swatch) = rows[6] else {
        panic!("expected SwatchField");
    };
    assert_eq!(swatch.paint, Paint::Token(ColorToken::Down));
    assert_eq!((&*swatch.name, &*swatch.label), ("Down", "col"));
    let Some(ChromeMessage::PickColour {
        target,
        value,
        held: true,
        ..
    }) = &swatch.on_press
    else {
        panic!("expected PickColour");
    };
    assert_eq!(
        target,
        &EditTarget::App {
            field: "col".into()
        }
    );
    assert_eq!(value, "{color.down}");

    let Widget::TextField(tf) = rows[7] else {
        panic!("expected TextField");
    };
    assert_eq!(tf.text.as_ref(), "hi");
    assert_eq!(
        tf.on_change.as_ref().unwrap().message("next".into()),
        ChromeMessage::Draft {
            target: EditTarget::App {
                field: "txt".into(),
            },
            text: "next".into(),
            changed: true,
        },
        "typing changes nothing until Enter or Done"
    );
    assert!(tf.on_submit.is_none(), "nothing to commit yet");
}

#[test]
fn search_puts_each_pages_settings_under_its_name() {
    let average = Destination::Plugin("average".into());
    let named = |name: &str| {
        hit(
            name,
            FieldKind::Bool { default: false },
            Setting::Bool(true),
        )
    };
    let of_average = |name| SearchHit {
        page_name: "Average".into(),
        place: "All charts",
        destination: average.clone(),
        ..named(name)
    };
    let results = SearchResults {
        hits: vec![named("Show"), of_average("Smooth"), of_average("Fill")],
        nearest: None,
    };
    let tree = search_tree(&results, 400.0, None);
    let rows: Vec<_> = grid_rows(&tree)
        .into_iter()
        .map(|row| (row[0].clone(), row[1].clone()))
        .collect();
    let row = |name: &str, place: &str| (name.to_owned(), place.to_owned());
    assert_eq!(rows[0], row("Page", "This chart"));
    assert_eq!(rows[1].0, "Show");
    assert_eq!(rows[2], row("", ""), "between pages");
    assert_eq!(rows[3], row("Average", "All charts"));
    assert_eq!((rows[4].0.as_str(), rows[5].0.as_str()), ("Smooth", "Fill"));
    assert_eq!(rows.len(), 6);
    let buttons = grid_buttons(&tree);
    let opens: Vec<_> = buttons.iter().map(|open| open.on_press.clone()).collect();
    let pages = [Destination::App, average].map(|page| Some(ChromeMessage::Open(page)));
    assert_eq!(opens, pages);
    assert_ne!(buttons[0].key, buttons[1].key);
}

#[test]
fn a_search_with_no_results_offers_another() {
    let results = SearchResults {
        hits: Vec::new(),
        nearest: Some("Colour".into()),
    };
    let tree = search_tree(&results, 400.0, None);
    let [_, message, other] = unwrap_column(&tree) else {
        panic!("expected a message and a button: {tree:?}");
    };
    let [Widget::Fill, Widget::Text(message), Widget::Fill] = cells(message) else {
        panic!("expected it in the middle: {message:?}");
    };
    assert_eq!(message.content, "No settings match");
    let [Widget::Fill, Widget::Button(other), Widget::Fill] = cells(other) else {
        panic!("expected it in the middle: {other:?}");
    };
    assert_eq!(other.label, "Search \u{201c}Colour\u{201d}");
    let term = ChromeMessage::UseNearest("Colour".into());
    assert_eq!(other.on_press, Some(term));
}

#[test]
fn the_header_of_a_search_says_how_many_results_it_has() {
    let host = Fixture::new("views-search-header").host;
    let lengths = Lengths::from_theme(&Theme::new(Mode::Dark));
    for (count, words) in [(0, ""), (1, "1 result"), (12, "12 results")] {
        let sizes = (&lengths, host.measurer());
        let header = header_tree("Page", HeaderMode::Search(count), 600.0, sizes);
        let [_, Widget::Fill, Widget::Text(results)] = cells(&header) else {
            panic!("expected the results alone: {header:?}");
        };
        assert_eq!(results.content, words);
    }
}

#[test]
fn a_column_field_offers_the_columns_it_can_name() {
    let kind = FieldKind::Column {
        default: "close".into(),
        types: Vec::new(),
    };
    let results = |value: &str| SearchResults {
        hits: vec![SearchHit {
            columns: vec!["open".into(), "close".into()],
            ..hit("source", kind.clone(), Setting::Str(value.into()))
        }],
        nearest: None,
    };
    for (value, selected) in [("open", 0), ("close", 1), ("clo", 2)] {
        let tree = search_tree(&results(value), 400.0, None);
        let Widget::Dropdown(choices) = controls(&tree)[0] else {
            panic!("expected a dropdown");
        };
        assert_eq!(choices.options, ["open", "close"]);
        assert_eq!(choices.selected, selected, "{value}");
        assert_eq!(
            choices.on_select.as_ref().unwrap().message(1),
            ChromeMessage::set(
                EditTarget::App {
                    field: "source".into(),
                },
                Setting::Str("close".into())
            )
        );
    }
}

#[test]
fn a_column_field_with_no_columns_to_offer_is_typed() {
    let kind = FieldKind::Column {
        default: "close".into(),
        types: Vec::new(),
    };
    let results = SearchResults {
        hits: vec![hit("source", kind, Setting::Str("close".into()))],
        nearest: None,
    };
    let tree = search_tree(&results, 400.0, None);
    let Widget::TextField(input) = controls(&tree)[0] else {
        panic!("expected a text field");
    };
    assert_eq!(input.text, "close");
}

fn check_typed_control(rows: &[&Widget<'_, ChromeMessage>]) {
    let Widget::TextField(input) = rows[7] else {
        panic!("expected a text field");
    };
    let target = EditTarget::App {
        field: "txt".into(),
    };
    let text = "next".to_owned();
    assert_eq!(
        input.on_change.as_ref().unwrap().message(text.clone()),
        ChromeMessage::Draft {
            target: target.clone(),
            text: text.clone(),
            changed: true,
        }
    );
    let results = SearchResults {
        hits: all_kind_hits(),
        nearest: None,
    };
    let draft = (target.clone(), text.clone());
    let tree = search_tree(&results, 400.0, Some(&draft));
    let Widget::Stack(controls) = controls(&tree)[7] else {
        panic!("expected the field and Done");
    };
    let Widget::TextField(input) = &controls.children[0] else {
        panic!("expected draft");
    };
    let Widget::Button(done) = &controls.children[1] else {
        panic!("expected Done");
    };
    let submit = Some(ChromeMessage::set(target, Setting::Str(text)));
    assert_eq!(input.on_submit, submit);
    assert_eq!(done.on_press, submit);
}

/// The widgets of a row.
fn cells<'a>(tree: &'a Widget<'a, ChromeMessage>) -> &'a [Widget<'a, ChromeMessage>] {
    let Widget::Stack(row) = tree else {
        panic!("expected a row, got {tree:?}");
    };
    &row.children
}

#[test]
fn the_bar_holds_close_as_an_icon_and_quick_mode_leads_to_all_settings() {
    let full = bar_tree(false);
    let [title, Widget::Fill, Widget::Button(close)] = cells(&full) else {
        panic!("expected a title and Close: {full:?}");
    };
    assert!(matches!(title, Widget::Text(text) if text.content == "Settings"));
    assert_eq!(close.icon, ButtonIcon::Only(Icon::CLOSE));
    assert_eq!(close.on_press, Some(ChromeMessage::Act(Action::Close)));
    let quick = bar_tree(true);
    assert!(matches!(
        &cells(&quick)[2],
        Widget::Button(all) if all.on_press == Some(ChromeMessage::ExpandFull)
    ));
}

#[test]
fn an_indicators_header_keeps_its_title_whole_and_gives_way_beside_it() {
    let host = Fixture::new("views-narrow-header").host;
    let theme = Theme::new(Mode::Dark);
    let lengths = Lengths::from_theme(&theme);
    let views = ["Form", "Line", WHY].map(|view| (view.to_owned(), ChromeMessage::ClearSearch));
    let words = |title: &str, readers: &[&str], width: f32| {
        let indicator = Indicator {
            node: NodeId::from_index(3),
            plugin: "ind.ma".into(),
            name: title.into(),
            readers: readers.iter().map(|&reader| reader.to_owned()).collect(),
        };
        let mode = HeaderMode::Views {
            views: views.to_vec(),
            shown: 0,
            remove: Some((indicator, false)),
        };
        let header = header_tree(title, mode, width, (&lengths, host.measurer()));
        let area = Area {
            width,
            height: 100.0,
            focused: false,
        };
        let mut ui = Ui::new();
        ui.set_compact(true);
        let commands = ui.view(&header, area, &lengths, host.measurer()).commands;
        let drawn = drawn_text(&commands);
        let views = ui.rect_of(&header, VIEW_SWITCH, &lengths, host.measurer());
        let views = views.unwrap();
        assert!(views.x + views.width <= width, "{drawn:?} in {width}");
        if let Some(remove) = ui.rect_of(&header, REMOVE_BUTTON, &lengths, host.measurer()) {
            let clear = views.x - (remove.x + remove.width);
            assert!(clear >= 16.0, "{clear} in {width}");
        }
        drawn
    };
    let whole = ["EMA 10000", "Remove", "Form", "Line", WHY];
    let short = ["EMA 10000", "Remove", "Form", "Line", "Why?"];
    let without = ["EMA 10000", "Form", "Line", "Why?"];
    let mut seen: Vec<Vec<String>> = Vec::new();
    for width in (250u16..600).rev() {
        let drawn = words("EMA 10000", &[], f32::from(width));
        if seen.last() != Some(&drawn) {
            seen.push(drawn);
        }
    }
    assert_eq!(seen, [&whole[..], &short, &without]);

    // The smallest window Settings is useful in (`docs/SETTINGS.md` §3).
    let layout = Layout::compute(&theme, LogicalSize::new(560, 600), Shape::Full);
    let smallest = layout.header.width;
    assert_eq!(words("EMA 10000", &[], smallest), short);
    let with_reader = words("RSI 14", &["SMA 9"], smallest);
    let expected = ["RSI 14", "Remove with SMA 9", "Form", "Line", "Why?"];
    assert_eq!(with_reader, expected);
}

#[test]
fn an_indicators_header_removes_it_and_says_what_goes_along() {
    let host = Fixture::new("views-remove").host;
    let lengths = Lengths::from_theme(&Theme::new(Mode::Dark));
    let average = Indicator {
        node: NodeId::from_index(3),
        plugin: "ind.ma".into(),
        name: "EMA 20".into(),
        readers: vec!["SMA 9".into()],
    };
    // It has an outline only while the pointer or the focus is on it.
    for (is_on, kind) in [(false, ButtonKind::Quiet), (true, ButtonKind::Secondary)] {
        let mode = HeaderMode::Views {
            views: vec![("Form".to_owned(), ChromeMessage::ClearSearch)],
            shown: 0,
            remove: Some((average.clone(), is_on)),
        };
        let removable = header_tree("EMA 20", mode, 600.0, (&lengths, host.measurer()));
        let [Widget::Button(remove), Widget::Segmented(_)] = cells(&cells(&removable)[2]) else {
            panic!("expected Remove and the views: {removable:?}");
        };
        assert_eq!(remove.label, "Remove with SMA 9");
        assert_eq!(remove.kind, kind);
        let removes = Action::RemoveIndicator(NodeId::from_index(3));
        assert_eq!(remove.on_press, Some(ChromeMessage::Act(removes)));
    }
}

#[test]
fn a_pages_header_has_its_title_and_what_the_page_can_do() {
    let host = Fixture::new("views-header").host;
    let lengths = Lengths::from_theme(&Theme::new(Mode::Dark));
    let header = |mode| header_tree("Page", mode, 600.0, (&lengths, host.measurer()));
    let plain = header(HeaderMode::Plain);
    assert!(matches!(&cells(&plain)[0], Widget::Text(text) if text.content == "Page"));
    assert_eq!(cells(&plain).len(), 2, "the title and the room after it");

    let views = [
        ("Form".to_owned(), ChromeMessage::SetWhy(false)),
        ("Why this value?".to_owned(), ChromeMessage::SetWhy(true)),
    ];
    let subject = header(HeaderMode::Views {
        views: views.to_vec(),
        shown: 1,
        remove: None,
    });
    let Widget::Segmented(view) = &cells(&subject)[2] else {
        panic!("expected a view switch: {subject:?}");
    };
    assert_eq!((view.options.len(), view.selected), (2, 1));
    let on_select = view.on_select.as_ref().unwrap();
    assert_eq!(on_select.message(0), ChromeMessage::SetWhy(false));
    assert_eq!(on_select.message(1), ChromeMessage::SetWhy(true));

    let chart = ChartId(42);
    let changed = header(HeaderMode::Changed {
        only: Some(ChangedIn::AllCharts),
        resettable_chart: Some(chart),
    });
    let [_, _, Widget::Button(reset), Widget::Segmented(filter)] = cells(&changed) else {
        panic!("expected Reset chart and the filter: {changed:?}");
    };
    assert_eq!(
        reset.on_press,
        Some(ChromeMessage::Act(Action::ResetChart(chart)))
    );
    assert_eq!(filter.options, ["All", "This chart", "All charts"]);
    assert_eq!(filter.selected, 2);
    let picked = [0, 1, 2].map(|index| filter.on_select.as_ref().unwrap().message(index));
    let filters = [None, Some(ChangedIn::ThisChart), Some(ChangedIn::AllCharts)];
    assert_eq!(picked, filters.map(ChromeMessage::FilterChanged));
    let unchanged = header(HeaderMode::Changed {
        only: None,
        resettable_chart: None,
    });
    assert!(matches!(&cells(&unchanged)[2], Widget::Segmented(all) if all.selected == 0));
}

/// Whose values a page changes, at the first of two places, with a rule to choose.
fn sample_scopes() -> Scopes {
    Scopes {
        places: vec![
            ("This chart", ChromeMessage::SetWhy(false)),
            ("All charts", ChromeMessage::SetWhy(true)),
        ],
        place: "All charts",
        shown: 0,
        rules: vec![("BTC charts".to_owned(), ChromeMessage::ClearSearch)],
        rule: None,
        reset: None,
        name: "Candles".to_owned(),
    }
}

/// The row of `scopes` in `width`, with its text measured by `host`.
fn scopes_in(host: &Host, scopes: &Scopes, width: f32) -> Widget<'static, ChromeMessage> {
    let lengths = Lengths::from_theme(&Theme::new(Mode::Dark));
    scopes_tree(scopes, width, (&lengths, host.measurer()))
}

/// Room for any row of scopes.
const WIDE: f32 = 2000.0;

/// The widgets of a row of scopes, with those that stand side by side as one control on their own.
fn parts_in<'a>(row: &'a Widget<'a, ChromeMessage>) -> Vec<&'a Widget<'a, ChromeMessage>> {
    let mut parts = Vec::new();
    for cell in cells(row) {
        if let Widget::Stack(control) = cell {
            parts.extend(&control.children);
        } else {
            parts.push(cell);
        }
    }
    parts
}

/// The words in a row, each option of its switch on its own.
fn words_in(row: &Widget<'_, ChromeMessage>) -> Vec<String> {
    let mut words = Vec::new();
    for part in parts_in(row) {
        if let Widget::Text(text) = part {
            words.push(text.content.to_string());
        } else if let Widget::Button(button) = part {
            words.push(button.label.to_string());
        } else if let Widget::Segmented(places) = part {
            words.extend(places.options.iter().map(ToString::to_string));
        }
    }
    words
}

/// `scopes` with Reset showing.
fn with_reset(scopes: Scopes) -> Scopes {
    let target = LayerTarget {
        plugin: "chart.candles".into(),
        scope: TargetScope::Defaults,
        variant: Variant::All,
    };
    Scopes {
        reset: Some((scopes.name.clone(), target)),
        ..scopes
    }
}

/// `scopes` with the rule called `name` chosen.
fn on_rule(name: &str) -> Scopes {
    Scopes {
        rules: vec![(name.to_owned(), ChromeMessage::ClearSearch)],
        rule: Some(name.to_owned()),
        shown: 2,
        ..sample_scopes()
    }
}

/// The words of the row of `unset` in each width of `widths`, from the widest, less those the same
/// as in the width before. Every word is whole, on one line and inside the row.
fn words_by_width(host: &Host, unset: &Scopes, widths: std::ops::Range<u16>) -> Vec<Vec<String>> {
    let set = with_reset(unset.clone());
    let lengths = Lengths::from_theme(&Theme::new(Mode::Dark));
    let mut seen: Vec<Vec<String>> = Vec::new();
    for width in widths.rev().map(f32::from) {
        let row = scopes_in(host, &set, width);
        let words = words_in(&row);
        // Reset takes its room before it shows, so what's beside it stays as it is.
        let mut without = words.clone();
        without.retain(|word| !word.starts_with("Reset"));
        assert_eq!(words_in(&scopes_in(host, unset, width)), without);

        let area = Area {
            width,
            height: 100.0,
            focused: false,
        };
        let mut ui = Ui::new();
        let frame = ui.view(&row, area, &lengths, host.measurer());
        let lines = drawn_text(&frame.commands);
        for word in &words {
            assert!(lines.contains(word), "{word} wraps in {width}: {lines:?}");
        }
        let reset = ui.rect_of(&row, RESET_PAGE, &lengths, host.measurer());
        let reset = reset.unwrap();
        assert!(
            reset.x + reset.width <= width,
            "clipped in {width}: {words:?}"
        );
        if seen.last() != Some(&words) {
            seen.push(words);
        }
    }
    seen
}

#[test]
fn a_narrow_row_of_scopes_leaves_words_out_and_never_wraps() {
    let host = Fixture::new("scopes-narrow").host;
    let seen = words_by_width(&host, &sample_scopes(), 270..900);
    let steps: [&[&str]; 3] = [
        &["Change for", "This chart", "All charts", "Reset Candles"],
        &["Change for", "This chart", "All charts", "Reset"],
        &["This chart", "All charts", "Reset"],
    ];
    assert_eq!(seen, steps);

    let long = Scopes {
        name: "Volume weighted average price bands".to_owned(),
        ..sample_scopes()
    };
    let row = scopes_in(&host, &long, 700.0);
    assert_eq!(words_in(&row), ["Change for", "This chart", "All charts"]);
}

#[test]
fn a_long_rule_is_cut_once_nothing_else_can_go() {
    let host = Fixture::new("scopes-long-rule").host;
    let seen = words_by_width(&host, &on_rule("1000PEPEUSDT 15m charts"), 330..1000);
    let places = ["This chart", "All charts"];
    let whole = |words: &Vec<String>| words.contains(&"1000PEPEUSDT 15m charts".to_owned());
    // The words around it go first, as beside a short one.
    assert!(seen[..3].iter().all(whole) && !seen[3..].iter().any(whole));
    assert_eq!(seen[2][..2], places);
    let last = seen.last().unwrap();
    assert_eq!(last[..2], places);
    assert!(
        last[2].starts_with("100") && last[2].ends_with('\u{2026}'),
        "{last:?}"
    );
    // One character at a time.
    let lengths: Vec<_> = seen[3..]
        .iter()
        .map(|words| words[2].chars().count())
        .collect();
    assert!(
        lengths.windows(2).all(|pair| pair[1] + 1 == pair[0]),
        "{lengths:?}"
    );
}

#[test]
fn a_chosen_rule_fits_the_smallest_window_settings_is_useful_in() {
    // `docs/SETTINGS.md` §3 names it.
    const SMALLEST: u32 = 560;
    let host = Fixture::new("scopes-smallest").host;
    let theme = Theme::new(Mode::Dark);
    let layout = Layout::compute(&theme, LogicalSize::new(SMALLEST, 600), Shape::Full);
    let row = layout.scopes.width;
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a row's width is a small whole number"
    )]
    let widths = row as u16..row as u16 + 1;
    let seen = words_by_width(&host, &on_rule("1000PEPEUSDT 15m charts"), widths);
    assert_eq!(seen.len(), 1);
    assert!(seen[0][2].starts_with("1000PEPE") && seen[0].contains(&"Reset".to_owned()));
}

#[test]
fn a_row_gives_way_only_when_it_has_to() {
    let host = Fixture::new("scopes-exact").host;
    // Sizes that no two sums or products share.
    let text = "space.small = 5\nspace.medium = 9\nwidth.focus = 3\n";
    let theme = ThemeFile::parse("sizes", text).unwrap();
    let lengths = Lengths::from_theme(&theme.theme(Mode::Dark).unwrap());
    let scopes = with_reset(sample_scopes());
    let sizes = (&lengths, host.measurer());
    let is_whole = |width: f32| {
        let row = scopes_tree(&scopes, width, sizes);
        words_in(&row).contains(&"Reset Candles".to_owned())
    };
    let least = (300u16..900).map(f32::from).find(|&width| is_whole(width));
    let area = Area {
        width: least.unwrap(),
        height: 100.0,
        focused: false,
    };
    let (row, mut ui) = (scopes_tree(&scopes, area.width, sizes), Ui::new());
    drop(ui.view(&row, area, &lengths, host.measurer()));
    let mut place = |key| ui.rect_of(&row, key, &lengths, host.measurer()).unwrap();
    let (menu, reset) = (place(SCOPE_MENU), place(RESET_PAGE));
    // What is left between the two, besides the gap on each side of it.
    let spare = reset.x - (menu.x + menu.width) - 18.0;
    // The pixel it keeps for rounding, and less than the next width would leave.
    assert!((0.99..2.01).contains(&spare), "{spare} spare in {area:?}");
}

#[test]
fn the_row_of_scopes_holds_places_rules_and_what_resets_them() {
    let host = Fixture::new("scopes-row").host;
    let row = scopes_in(&host, &sample_scopes(), WIDE);
    let [
        _,
        Widget::Segmented(places),
        Widget::Menu(rules),
        Widget::Fill,
    ] = parts_in(&row)[..]
    else {
        panic!("expected places and a menu: {row:?}");
    };
    assert_eq!((places.selected, places.options.len()), (0, 2));
    let is_chevron = |rules: &Menu<'_, ChromeMessage>| {
        matches!(
            &rules.trigger,
            MenuTrigger::Button { label, kind: ButtonKind::Quiet } if label.is_empty()
        )
    };
    assert!(is_chevron(rules));
    assert!(matches!(
        &rules.items[..],
        [MenuItem::Action(rule)] if rule.on_select == Some(ChromeMessage::ClearSearch)
    ));

    // A chosen rule is one of the places, so it looks as chosen as they do.
    let set = with_reset(on_rule("BTC charts"));
    let row = scopes_in(&host, &set, WIDE);
    let [
        _,
        Widget::Segmented(places),
        Widget::Menu(rules),
        Widget::Fill,
        Widget::Button(reset),
    ] = parts_in(&row)[..]
    else {
        panic!("expected Reset at the right: {row:?}");
    };
    assert_eq!(places.options, ["This chart", "All charts", "BTC charts"]);
    assert_eq!(places.selected, 2);
    let on_select = places.on_select.as_ref().unwrap();
    assert_eq!(on_select.message(1), ChromeMessage::SetWhy(true));
    assert_eq!(
        on_select.message(2),
        ChromeMessage::ClearSearch,
        "the rule's"
    );
    assert!(is_chevron(rules));
    assert_eq!(reset.label, "Reset Candles");
    let (_, target) = set.reset.clone().unwrap();
    let resets = ChromeMessage::Act(Action::ResetLayer(target));
    assert_eq!(reset.on_press, Some(resets));
}

#[test]
fn the_button_under_a_form_counts_what_it_shows() {
    for (shown, label, icon) in [
        (false, "More settings (6)", Icon::CHEVRON_RIGHT),
        (true, "Fewer settings", Icon::CHEVRON_DOWN),
    ] {
        let Widget::Button(more) = more_tree(6, shown) else {
            panic!("a button");
        };
        assert_eq!(more.label, label);
        assert_eq!(more.icon, ButtonIcon::Before(icon));
        assert_eq!(more.on_press, Some(ChromeMessage::ShowMore(!shown)));
    }
}

#[test]
fn the_search_field_has_its_button_while_there_is_text() {
    let empty = sidebar_tree("", "Search", &[], 300.0);
    let [Widget::TextField(search)] = cells(&cells(&empty)[0]) else {
        panic!("nothing to clear: {empty:?}");
    };
    assert_eq!(
        (&*search.placeholder, search.look),
        ("Search", FieldLook::Search)
    );
    let typed = sidebar_tree("que", "Search", &[], 300.0);
    let [Widget::TextField(search), Widget::Button(clear)] = cells(&cells(&typed)[0]) else {
        panic!("expected the field and a button that clears it: {typed:?}");
    };
    assert_eq!(search.text, "que");
    assert_eq!(clear.icon, ButtonIcon::Only(Icon::CLOSE));
    assert_eq!(clear.on_press, Some(ChromeMessage::ClearSearch));
}

#[test]
fn the_navigation_lists_pages_under_headings_with_counts_at_the_right() {
    let item = |label: &str, count, active| NavItem {
        label: label.into(),
        count,
        // A number takes the dot's place.
        changed: label != "Volume",
        muted: label == "Volume",
        active,
        message: ChromeMessage::UseNearest(label.into()),
    };
    let sections = [
        NavSection {
            heading: None,
            items: vec![item("Changed", Some(3), false)],
        },
        NavSection {
            heading: Some("This chart"),
            items: Vec::new(),
        },
        NavSection {
            heading: Some("All charts"),
            items: vec![item("Candles", None, false), item("Volume", None, true)],
        },
    ];
    let tree = sidebar_tree("", "Search", &sections, 300.0);
    let [_, nav] = cells(&tree) else {
        panic!("expected a search field and the pages: {tree:?}");
    };
    let [Widget::List(changed), space, heading, Widget::List(plugins)] = unwrap_column(nav) else {
        panic!("a section with no pages shows no heading: {nav:?}");
    };
    assert!(matches!(
        &cells(heading)[1],
        Widget::Text(text) if text.content == "All charts" && text.style == TextStyle::SmallStrong
    ));
    assert!(cells(space).is_empty(), "room above the heading");
    assert_eq!((changed.shown, changed.selected), (1, None));
    assert_eq!(changed.rows.parts(0).end, [RowEnd::Text("3".into())]);
    assert_eq!((plugins.shown, plugins.selected), (2, Some(1)));
    assert_eq!(plugins.rows.len(), 2);
    assert_eq!(plugins.rows.row(1), "Volume");
    assert_eq!(plugins.rows.parts(0).end, [RowEnd::Dot(true)]);
    assert_eq!(plugins.rows.parts(1).end, []);
    assert_eq!(
        [0, 1].map(|row| plugins.rows.parts(row).muted),
        [false, true]
    );
    assert_ne!(changed.key, plugins.key);
    assert_eq!(
        plugins.on_select.as_ref().unwrap().message(0),
        ChromeMessage::UseNearest("Candles".into())
    );
}

#[test]
fn the_appearance_page_puts_a_dot_label_and_control_in_columns() {
    let folder = crate::test_support::empty_folder("settings-appearance-grid");
    let path = folder.join("preferences.toml");
    std::fs::write(&path, "version = 1\n\n[app]\nmode = \"dark\"\n").unwrap();
    let preferences = achart_desktop::Preferences::open(&path).unwrap();
    let tree = app_tree(app_fields(&preferences, &AppChoices::default()), 400.0);
    // As in a plugin's form: the main settings, then under a heading each other group, with a line
    // between them.
    let [Widget::Grid(grid), Widget::Stack(others)] = unwrap_column(&tree) else {
        panic!("expected the main settings, then the others: {tree:?}");
    };
    let rows = |grid: &Grid<'_, ChromeMessage>| -> Vec<(String, String)> {
        assert_eq!(grid.columns, 3);
        let rows = grid.children.chunks(3);
        rows.map(|row| (words(&row[0]), words(&row[1]))).collect()
    };
    // The main labels are larger, and the others are not.
    let label = |grid: &Grid<'_, ChromeMessage>, row: usize| {
        let Widget::Text(text) = &grid.children[row * 3 + 1] else {
            panic!("a label: {grid:?}");
        };
        text.style
    };
    assert_eq!([label(grid, 0), label(grid, 1)], [TextStyle::Lead; 2]);
    let row = |dot: &str, label: &str| (dot.to_owned(), label.to_owned());
    let main = [
        row("(Light or dark, changed)", "Light or dark"),
        row("", "Theme"),
    ];
    assert_eq!(rows(grid), main);
    let [
        Widget::Grid(adjustments),
        Widget::Grid(line),
        Widget::Grid(plugins),
    ] = &others.children[..]
    else {
        panic!("expected two groups: {others:?}");
    };
    assert!(matches!(&line.children[1], Widget::Divider), "{line:?}");
    assert_eq!(label(adjustments, 0), TextStyle::SmallStrong, "a heading");
    assert_eq!(label(adjustments, 1), TextStyle::Body);
    let labels = ["Adjustments", "Clear signal", "Red up", "Projector"];
    assert_eq!(rows(adjustments), labels.map(|label| row("", label)));
    let labels = ["Plugins", "Confirm removals"];
    assert_eq!(rows(plugins), labels.map(|label| row("", label)));
    let Widget::Segmented(mode) = &cells(&grid.children[2])[0] else {
        panic!("expected the modes side by side");
    };
    assert_eq!(mode.selected, 2, "dark");
}

/// The text of `widget`, a button's label in brackets.
fn words(widget: &Widget<'_, ChromeMessage>) -> String {
    if let Widget::Text(text) = widget {
        text.content.to_string()
    } else if let Widget::Button(button) = widget {
        format!("[{}]", button.label)
    } else if let Widget::Dot(dot) = widget {
        format!("({})", dot.label)
    } else if let Widget::Stack(stack) = widget {
        stack.children.iter().map(words).collect()
    } else {
        String::new()
    }
}

/// The words of each row of the page's one grid.
fn grid_rows(tree: &Widget<'_, ChromeMessage>) -> Vec<Vec<String>> {
    let [Widget::Grid(grid)] = unwrap_column(tree) else {
        panic!("expected one grid: {tree:?}");
    };
    let rows = grid.children.chunks(grid.columns);
    rows.map(|row| row.iter().map(words).collect()).collect()
}

/// The buttons of the page's one grid, in order.
fn grid_buttons<'a>(
    tree: &'a Widget<'a, ChromeMessage>,
) -> Vec<&'a achart_ui::Button<'a, ChromeMessage>> {
    let [Widget::Grid(grid)] = unwrap_column(tree) else {
        panic!("expected one grid: {tree:?}");
    };
    let mut buttons = Vec::new();
    for cell in &grid.children {
        let Widget::Stack(stack) = cell else {
            continue;
        };
        for widget in &stack.children {
            if let Widget::Button(button) = widget {
                buttons.push(button);
            }
        }
    }
    buttons
}

fn app_field(field: &str) -> EditTarget {
    EditTarget::App {
        field: field.into(),
    }
}

#[test]
fn changed_lists_each_value_beside_its_default_and_where_it_is_set() {
    let row = |label: &str, value: &str, default: &str, place: &str| ChangedRow {
        label: label.into(),
        value: value.into(),
        default: default.into(),
        place: place.into(),
        applies: ChangedIn::ThisChart,
        reset: (label != "Style").then(|| app_field(label)),
    };
    let groups = ChangedGroups(vec![
        ChangedGroup {
            name: "Appearance".into(),
            page: Destination::App,
            rows: vec![row("Light or dark", "Dark", "System", "App")],
        },
        ChangedGroup {
            name: "EMA 50".into(),
            page: Destination::Plugin("ind.ma".into()),
            rows: vec![
                row("Length", "50 bars", "20 bars", "This chart"),
                row("Type", "SMA", "EMA", "BTC charts"),
                row("Style", "Dotted", "Solid", "Preset \"Slow\""),
            ],
        },
    ]);
    let tree = changed_tree(&groups, 400.0);
    assert_eq!(
        grid_rows(&tree),
        [
            ["Appearance", "", "", "", ""],
            ["Light or dark", "Dark", "Default System", "App", "[Reset]"],
            ["EMA 50", "", "", "", ""],
            [
                "Length",
                "50 bars",
                "Default 20 bars",
                "This chart",
                "[Reset]"
            ],
            ["Type", "SMA", "Default EMA", "BTC charts", "[Reset]"],
            ["Style", "Dotted", "Default Solid", "Preset \"Slow\"", ""],
        ]
    );
    let resets = grid_buttons(&tree);
    let targets: Vec<_> = resets
        .iter()
        .map(|button| button.on_press.clone())
        .collect();
    let expected = ["Light or dark", "Length", "Type"];
    assert_eq!(
        targets,
        expected.map(|label| Some(ChromeMessage::reset(app_field(label))))
    );
    assert_ne!(resets[0].key, resets[1].key);
    assert_ne!(resets[1].key, resets[2].key);

    let empty = changed_tree(&ChangedGroups::default(), 400.0);
    assert!(matches!(
        unwrap_column(&empty),
        [Widget::Text(text)] if text.content == "No changed settings"
    ));
}

/// Length, which this chart sets over your default, and Type at its default.
fn why_length_and_type() -> [WhyEntry; 2] {
    let source = |place: &str, value: &str, reset: Option<&str>| WhySource {
        place: place.into(),
        value: value.into(),
        reset: reset.map(app_field),
    };
    [
        WhyEntry {
            field: "length".into(),
            label: "Length".into(),
            winner: source("This chart", "50 bars", Some("top")),
            covered: vec![
                source("All charts", "30 bars", Some("below")),
                source("Default", "20 bars", None),
            ],
        },
        WhyEntry {
            field: "type".into(),
            label: "Type".into(),
            winner: source("Default", "EMA", None),
            covered: Vec::new(),
        },
    ]
}

#[test]
fn every_row_of_why_is_as_tall_with_and_without_its_chevron() {
    let fx = Fixture::new("settings-why-rows");
    let theme = Theme::new(Mode::Dark);
    let (lengths, measure) = (Lengths::from_theme(&theme), fx.host.measurer());
    let mut entries = why_length_and_type().to_vec();
    entries.push(WhyEntry {
        label: "Source".into(),
        ..entries[1].clone()
    });
    let area = Area {
        width: 560.0,
        height: 500.0,
        focused: false,
    };
    // Open, Length has rows of what it covers, one with a Reset and one without.
    for open in [None, Some("length")] {
        let tree = why_tree(&entries, open, 500.0);
        let commands = Ui::new().view(&tree, area, &lengths, measure).commands;
        let y = |text: &str| find_text_origin(&commands, text).expect(text).y;
        let mut rows = vec![y("Length")];
        if open.is_some() {
            rows.extend([y("30 bars"), y("20 bars")]);
        }
        rows.extend([y("Type"), y("Source")]);
        let mut steps = rows.windows(2).map(|pair| pair[1] - pair[0]);
        assert!(steps.all(|step| near(step, 40.0)), "{rows:?}");
    }

    // Nor do the columns move when no row opens.
    let columns = |entries: &[WhyEntry]| {
        let tree = why_tree(entries, None, 500.0);
        let commands = Ui::new().view(&tree, area, &lengths, measure).commands;
        ["Value", "Set by"].map(|text| find_text_origin(&commands, text).unwrap().x)
    };
    entries[0].winner.place = "Default".into();
    let with = columns(&entries);
    entries[0].covered.clear();
    let without = columns(&entries);
    let moved = with.iter().zip(without).map(|(a, b)| (a - b).abs());
    assert!(moved.fold(0.0, f32::max) < 3.0, "{with:?}, {without:?}");
}

#[test]
fn why_opens_a_row_to_the_values_it_covers() {
    let entries = why_length_and_type();
    let closed = why_tree(&entries, None, 400.0);
    assert_eq!(
        grid_rows(&closed),
        [
            ["Setting", "Value", "Set by", ""],
            ["Length", "50 bars", "This chart", "[Details]"],
            ["Type", "EMA", "Default", ""],
        ]
    );
    let [details] = grid_buttons(&closed)[..] else {
        panic!("only a row that covers others opens");
    };
    assert_eq!(details.icon, ButtonIcon::Only(Icon::CHEVRON_RIGHT));
    let press = |field: Option<&str>| ChromeMessage::OpenWhy(field.map(str::to_owned));
    assert_eq!(details.on_press, Some(press(Some("length"))));

    let open = why_tree(&entries, Some("length"), 400.0);
    assert_eq!(
        grid_rows(&open),
        [
            ["Setting", "Value", "Set by", ""],
            ["Length", "50 bars", "This chart", "[Reset][Details]"],
            ["", "30 bars", "All charts", "[Reset]"],
            ["", "20 bars", "Default", ""],
            ["Type", "EMA", "Default", ""],
        ]
    );
    let [top, details, below] = grid_buttons(&open)[..] else {
        panic!("a Reset for each value set, and Details");
    };
    assert_eq!(top.on_press, Some(ChromeMessage::reset(app_field("top"))));
    assert_eq!(
        below.on_press,
        Some(ChromeMessage::reset(app_field("below")))
    );
    assert_ne!(top.key, below.key);
    assert_eq!(details.icon, ButtonIcon::Only(Icon::CHEVRON_DOWN));
    assert_eq!(details.on_press, Some(press(None)));

    let empty = why_tree(&[], None, 400.0);
    assert!(matches!(unwrap_column(&empty), [Widget::Text(_)]));
}
