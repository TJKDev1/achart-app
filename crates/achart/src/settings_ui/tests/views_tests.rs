use achart_core::{ChartId, Setting};
use achart_draw::Paint;
use achart_draw::theme::ColorToken;
use achart_host::settings_schema::{Choice, FieldKind};
use achart_ui::{ButtonIcon, CheckLook, Icon, RowEnd, TextStyle, Widget};

use super::super::EditTarget;
use super::super::appearance::{AppChoices, app_fields};
use super::super::catalog::{ChangedGroups, ChangedRow, WhyEntry, WhySource};
use super::super::search::{Destination, SearchHit, SearchResults};
use super::super::views::{
    ChromeMessage, HeaderMode, NavItem, NavSection, app_tree, bar_tree, changed_tree,
    colour_picker_tree, header_tree, search_tree, sidebar_tree, why_tree,
};
use super::field;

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
        group_label: "Group".into(),
        field: field(name, name, kind),
        value,
        value_text: "val".into(),
        columns: Vec::new(),
        edit_target: EditTarget::App { field: name.into() },
        destination: Destination::App,
    }
}

fn control_of<'a>(row: &'a Widget<'a, ChromeMessage>) -> &'a Widget<'a, ChromeMessage> {
    let Widget::Stack(stack) = row else {
        panic!("expected row Stack");
    };
    &stack.children[2]
}

fn test_int_and_f64_controls(rows: &[Widget<'_, ChromeMessage>]) {
    let Widget::NumberField(int_nf) = control_of(&rows[1]) else {
        panic!("expected NumberField for int");
    };
    assert!((int_nf.value - 5.0).abs() < 1e-6);
    assert_eq!(int_nf.unit.as_ref(), "bars");
    let cb = int_nf.on_change.as_ref().unwrap();
    assert_eq!(
        cb.message(-10.0),
        ChromeMessage::EditSearch {
            target: EditTarget::App { field: "i".into() },
            value: Setting::Int(1),
        }
    );
    assert_eq!(
        cb.message(99.6),
        ChromeMessage::EditSearch {
            target: EditTarget::App { field: "i".into() },
            value: Setting::Int(10),
        }
    );

    let Widget::NumberField(f64_nf) = control_of(&rows[2]) else {
        panic!("expected NumberField for f64");
    };
    assert!((f64_nf.value - 1.5).abs() < 1e-6);
    assert_eq!(
        f64_nf.on_change.as_ref().unwrap().message(2.25),
        ChromeMessage::EditSearch {
            target: EditTarget::App { field: "f".into() },
            value: Setting::F64(2.25),
        }
    );
}

fn test_choice_and_style_controls(rows: &[Widget<'_, ChromeMessage>]) {
    let Widget::Segmented(seg) = control_of(&rows[3]) else {
        panic!("expected Segmented for 2-4 choices");
    };
    assert_eq!(seg.selected, 1);
    assert_eq!(
        seg.on_select.as_ref().unwrap().message(0),
        ChromeMessage::EditSearch {
            target: EditTarget::App { field: "c2".into() },
            value: Setting::Str("a".into()),
        }
    );
    assert!(matches!(control_of(&rows[4]), Widget::Dropdown(_)));

    let Widget::Segmented(line) = control_of(&rows[5]) else {
        panic!("expected Segmented for LineStyle");
    };
    assert_eq!(line.selected, 1);
    let line_labels: Vec<&str> = line.options.iter().map(AsRef::as_ref).collect();
    assert_eq!(line_labels, ["Solid", "Dashed", "Dotted"]);
    let line_cb = line.on_select.as_ref().unwrap();
    for (idx, expected) in [(0, "solid"), (1, "dashed"), (2, "dotted"), (9, "solid")] {
        assert_eq!(
            line_cb.message(idx),
            ChromeMessage::EditSearch {
                target: EditTarget::App { field: "ls".into() },
                value: Setting::Str(expected.into()),
            }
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
    let rows = unwrap_column(&tree);
    assert_eq!(rows.len(), 8);

    let Widget::Checkbox(cb) = control_of(&rows[0]) else {
        panic!("expected Checkbox");
    };
    assert!(cb.checked && cb.look == CheckLook::Switch);
    assert_eq!(
        cb.on_toggle.as_ref().unwrap().message(false),
        ChromeMessage::EditSearch {
            target: EditTarget::App { field: "b".into() },
            value: Setting::Bool(false),
        }
    );
    test_int_and_f64_controls(rows);
    test_choice_and_style_controls(rows);
    check_typed_control(rows);

    let Widget::Swatch(swatch) = control_of(&rows[6]) else {
        panic!("expected Swatch");
    };
    assert_eq!(swatch.paint, Paint::Token(ColorToken::Down));
    assert_eq!(
        swatch.on_press,
        Some(ChromeMessage::PickSearchColour {
            target: EditTarget::App {
                field: "col".into(),
            },
        })
    );

    let Widget::TextField(tf) = control_of(&rows[7]) else {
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
        },
        "typing changes nothing until Enter or Done"
    );
    assert!(tf.on_submit.is_none(), "nothing to commit yet");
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
        let Widget::Dropdown(choices) = control_of(&unwrap_column(&tree)[0]) else {
            panic!("expected a dropdown");
        };
        assert_eq!(choices.options, ["open", "close"]);
        assert_eq!(choices.selected, selected, "{value}");
        assert_eq!(
            choices.on_select.as_ref().unwrap().message(1),
            ChromeMessage::EditSearch {
                target: EditTarget::App {
                    field: "source".into(),
                },
                value: Setting::Str("close".into()),
            }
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
    let Widget::TextField(input) = control_of(&unwrap_column(&tree)[0]) else {
        panic!("expected a text field");
    };
    assert_eq!(input.text, "close");
}

fn check_typed_control(rows: &[Widget<'_, ChromeMessage>]) {
    let Widget::TextField(input) = control_of(&rows[7]) else {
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
            text: text.clone()
        }
    );
    let results = SearchResults {
        hits: all_kind_hits(),
        nearest: None,
    };
    let draft = (target.clone(), text.clone());
    let tree = search_tree(&results, 400.0, Some(&draft));
    let Widget::Stack(controls) = control_of(&unwrap_column(&tree)[7]) else {
        panic!("expected the field and Done");
    };
    let Widget::TextField(input) = &controls.children[0] else {
        panic!("expected draft");
    };
    let Widget::Button(done) = &controls.children[1] else {
        panic!("expected Done");
    };
    let submit = Some(ChromeMessage::EditSearch {
        target,
        value: Setting::Str(text),
    });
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
    assert_eq!(close.on_press, Some(ChromeMessage::Close));
    let quick = bar_tree(true);
    assert!(matches!(
        &cells(&quick)[2],
        Widget::Button(all) if all.on_press == Some(ChromeMessage::ExpandFull)
    ));
}

#[test]
fn a_pages_header_has_its_title_and_what_the_page_can_do() {
    let header = |mode| header_tree("Page".into(), mode);
    let plain = header(HeaderMode::Plain);
    assert!(matches!(&cells(&plain)[0], Widget::Text(text) if text.content == "Page"));
    assert_eq!(cells(&plain).len(), 2, "the title and the room after it");

    let subject = header(HeaderMode::Subject { why: true });
    let Widget::Segmented(view) = &cells(&subject)[2] else {
        panic!("expected a view switch: {subject:?}");
    };
    assert_eq!(view.selected, 1);
    let on_select = view.on_select.as_ref().unwrap();
    assert_eq!(on_select.message(0), ChromeMessage::SetWhy(false));
    assert_eq!(on_select.message(1), ChromeMessage::SetWhy(true));

    let chart = ChartId(42);
    let changed = header(HeaderMode::Changed {
        resettable_chart: Some(chart),
    });
    assert!(matches!(
        &cells(&changed)[2],
        Widget::Button(reset) if reset.on_press == Some(ChromeMessage::ResetChart(chart))
    ));
    let unchanged = header(HeaderMode::Changed {
        resettable_chart: None,
    });
    assert_eq!(cells(&unchanged).len(), 2);
    let search = header(HeaderMode::Search);
    assert!(matches!(
        &cells(&search)[2],
        Widget::Button(clear) if clear.on_press == Some(ChromeMessage::ClearSearch)
    ));
}

#[test]
fn the_navigation_lists_pages_under_headings_with_counts_at_the_right() {
    let item = |label: &str, count, active| NavItem {
        label: label.into(),
        count,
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
    let tree = sidebar_tree("que", &sections, 300.0);
    let [Widget::TextField(search), nav] = cells(&tree) else {
        panic!("expected a search field and the pages: {tree:?}");
    };
    assert_eq!(search.text, "que");
    let [Widget::List(changed), heading, Widget::List(plugins)] = unwrap_column(nav) else {
        panic!("a section with no pages shows no heading: {nav:?}");
    };
    assert!(matches!(
        &cells(heading)[0],
        Widget::Text(text) if text.content == "All charts"
    ));
    assert_eq!((changed.shown, changed.selected), (1, None));
    assert_eq!(changed.rows.parts(0).end, [RowEnd::Text("3".into())]);
    assert_eq!((plugins.shown, plugins.selected), (2, Some(1)));
    assert_eq!(plugins.rows.len(), 2);
    assert_eq!(plugins.rows.row(1), "Volume");
    assert_eq!(plugins.rows.parts(1).end, []);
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
    let [Widget::Grid(grid)] = unwrap_column(&tree) else {
        panic!("expected one grid: {tree:?}");
    };
    assert_eq!(grid.columns, 3);
    let words = |widget: &Widget<'_, ChromeMessage>| match widget {
        Widget::Text(text) => text.content.to_string(),
        _ => String::new(),
    };
    let rows: Vec<_> = grid
        .children
        .chunks(3)
        .map(|row| (words(&row[0]), words(&row[1])))
        .collect();
    let rows: Vec<_> = rows
        .iter()
        .map(|(dot, label)| (dot.as_str(), label.as_str()))
        .collect();
    assert_eq!(
        rows,
        [
            ("\u{2022}", "Light or dark"),
            ("", "Theme"),
            ("", ""),
            ("", "Adjustments"),
            ("", "Clear signal"),
            ("", "Red up"),
            ("", "Projector"),
        ]
    );
    let Widget::Segmented(mode) = &cells(&grid.children[2])[0] else {
        panic!("expected the modes side by side");
    };
    assert_eq!(mode.selected, 2, "dark");
}

#[test]
fn changed_why_and_colour_picker_trees_emit_expected_widgets() {
    let changed = changed_tree(
        &ChangedGroups {
            this_chart: vec![ChangedRow {
                owner_name: "Sample".into(),
                field_label: "History".into(),
                value_text: "200 bars".into(),
                scope_note: Some("BTC".into()),
                reset: EditTarget::App { field: "a".into() },
            }],
            all_charts: Vec::new(),
            app: vec![ChangedRow {
                owner_name: "App".into(),
                field_label: "Mode".into(),
                value_text: "Dark".into(),
                scope_note: None,
                reset: EditTarget::App { field: "b".into() },
            }],
        },
        400.0,
    );
    assert_eq!(unwrap_column(&changed).len(), 4);

    let empty_why = why_tree(&[], 400.0);
    assert_eq!(unwrap_column(&empty_why).len(), 1);
    let non_empty_why = why_tree(
        &[WhyEntry {
            field_label: "History".into(),
            resolved_value: "200 bars".into(),
            sources: vec![
                WhySource {
                    label: "This chart".into(),
                    value_text: "200 bars".into(),
                    winner: true,
                },
                WhySource {
                    label: "Default".into(),
                    value_text: "500 bars".into(),
                    winner: false,
                },
            ],
        }],
        400.0,
    );
    let why_items = unwrap_column(&non_empty_why);
    assert!(matches!(&why_items[1], Widget::Text(t) if t.style == TextStyle::Body));
    assert!(matches!(&why_items[2], Widget::Text(t) if t.style == TextStyle::Muted));

    let picker = colour_picker_tree("Up", "{color.up}", 400.0);
    assert!(unwrap_column(&picker).len() >= 13);
}
