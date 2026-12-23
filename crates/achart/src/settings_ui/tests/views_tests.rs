use achart_core::{ChartId, NodeId, Setting};
use achart_desktop::{LayerTarget, Subject, TargetScope, Variant};
use achart_draw::Paint;
use achart_draw::theme::ColorToken;
use achart_host::View;
use achart_host::settings_schema::{Choice, FieldKind};
use achart_ui::{ButtonKind, CheckLook, TextStyle, Widget};

use super::super::catalog::{ChangedGroups, ChangedRow, ChartSubject, WhyEntry, WhySource};
use super::super::search::{Destination, SearchHit, SearchResults};
use super::super::views::{
    ChromeMessage, HeaderMode, PluginEntry, SidebarData, changed_tree, colour_picker_tree,
    header_tree, search_tree, sidebar_tree, why_tree,
};
use super::super::{EditTarget, Page};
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
        hit(
            "custom-theme",
            FieldKind::Text {
                default: String::new(),
            },
            Setting::Str(String::new()),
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
    assert_eq!(rows.len(), 9);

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
    check_file_control(rows);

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

fn check_file_control(rows: &[Widget<'_, ChromeMessage>]) {
    let Widget::TextField(input) = control_of(&rows[8]) else {
        panic!("expected custom theme input");
    };
    assert!(
        input.on_submit.is_none(),
        "Enter must not reset a bundled theme"
    );
    let target = EditTarget::App {
        field: "custom-theme".into(),
    };
    let text = "dark-ocean".to_owned();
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
    let Widget::Stack(controls) = control_of(&unwrap_column(&tree)[8]) else {
        panic!("expected file input and Done");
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

#[test]
fn header_and_sidebar_trees_reflect_active_state() {
    let chart = ChartId(42);
    let Widget::Stack(quick_row) = header_tree(HeaderMode::Quick) else {
        panic!("expected header row");
    };
    assert_eq!(quick_row.children.len(), 3);

    let Widget::Stack(subject_row) = header_tree(HeaderMode::Subject { why: true }) else {
        panic!("expected subject header");
    };
    let Widget::Segmented(seg) = &subject_row.children[0] else {
        panic!("expected view switch");
    };
    assert_eq!(seg.selected, 1);
    assert_eq!(
        seg.on_select.as_ref().unwrap().message(0),
        ChromeMessage::SetWhy(false)
    );
    assert_eq!(
        seg.on_select.as_ref().unwrap().message(1),
        ChromeMessage::SetWhy(true)
    );

    let Widget::Stack(changed_with_chart) = header_tree(HeaderMode::Changed {
        resettable_chart: Some(chart),
    }) else {
        panic!("expected changed header");
    };
    assert!(matches!(
        &changed_with_chart.children[1],
        Widget::Button(b) if b.on_press == Some(ChromeMessage::ResetChart(chart))
    ));
    let Widget::Stack(changed_without) = header_tree(HeaderMode::Changed {
        resettable_chart: None,
    }) else {
        panic!("expected changed header");
    };
    assert_eq!(changed_without.children.len(), 3);
}

fn button_kind(widget: &Widget<'_, ChromeMessage>, label: &str) -> ButtonKind {
    unwrap_column(widget)
        .iter()
        .find_map(|w| {
            if let Widget::Button(b) = w
                && b.label.as_ref() == label
            {
                Some(b.kind)
            } else {
                None
            }
        })
        .unwrap_or_else(|| panic!("missing button {label:?}"))
}

#[test]
fn sidebar_tree_marks_active_entries_only_when_not_searching() {
    let sample_subject = Subject::Node(NodeId::from_index(0));
    let subjects = [ChartSubject {
        subject: sample_subject,
        plugin: "src.sample".into(),
        name: "Sample".into(),
    }];
    let plugins = [PluginEntry {
        id: "chart.candles".into(),
        name: "Candles".into(),
    }];
    let plugin_page = Page::Plugin("chart.candles".into());
    let subject_page = Page::Subject {
        subject: sample_subject,
        target: LayerTarget {
            plugin: "src.sample".into(),
            scope: TargetScope::Defaults,
            variant: Variant::All,
        },
        view: View::Full,
    };
    let build = |query, changed_count, page| {
        sidebar_tree(&SidebarData {
            query,
            changed_count,
            page,
            subjects: &subjects,
            plugins: &plugins,
            height: 400.0,
        })
    };

    let active_plugin = build("", 2, &plugin_page);
    assert_eq!(
        button_kind(&active_plugin, "Changed (2)"),
        ButtonKind::Quiet
    );
    assert_eq!(button_kind(&active_plugin, "Sample"), ButtonKind::Quiet);
    assert_eq!(button_kind(&active_plugin, "Candles"), ButtonKind::Primary);
    assert_eq!(
        button_kind(&build("mode", 0, &plugin_page), "Candles"),
        ButtonKind::Quiet
    );
    assert_eq!(
        button_kind(&build("", 0, &subject_page), "Sample"),
        ButtonKind::Primary
    );
    assert_eq!(
        button_kind(&build("mode", 0, &subject_page), "Sample"),
        ButtonKind::Quiet
    );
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

    let empty_why = why_tree("Sample", &[], 400.0);
    assert_eq!(unwrap_column(&empty_why).len(), 2);
    let non_empty_why = why_tree(
        "Sample",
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
    assert!(matches!(&why_items[2], Widget::Text(t) if t.style == TextStyle::Body));
    assert!(matches!(&why_items[3], Widget::Text(t) if t.style == TextStyle::Muted));

    let picker = colour_picker_tree("Up", "{color.up}", 400.0);
    assert!(unwrap_column(&picker).len() >= 13);
}
