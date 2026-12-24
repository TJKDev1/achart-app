use std::collections::BTreeSet;
use std::ffi::OsString;
use std::fs;
use std::ops::RangeInclusive;
use std::path::{Path, PathBuf};

use achart_core::{Setting, Settings};
use achart_host::settings_schema::{
    Choice, Field, FieldKind, Group, GroupRole, Importance, Preset, SettingsSchema, Slider, When,
};

use crate::config::{LintConfig, PluginExceptions};
use crate::rules::{
    MAX_HELP_WORDS, MAX_IMPLICIT_SLIDER_STEPS, MAX_LABEL_WORDS, MAX_PRIMARY_FIELDS, Violation,
    lint_schema,
};
use crate::{
    Args, check_plugins_dir, collect_modules, lint_modules, lint_wasm_bytes, parse_args, run,
};

struct TempDir(PathBuf);

impl TempDir {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "achart-schema-lint-test-{name}-{}",
            std::process::id()
        ));
        drop(fs::remove_dir_all(&dir));
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }

    fn join(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        drop(fs::remove_dir_all(&self.0));
    }
}

fn field(name: &str, label: &str, kind: FieldKind) -> Field {
    Field {
        name: name.into(),
        label: label.into(),
        kind,
        importance: Importance::Secondary,
        help: String::new(),
        when: None,
        local: false,
        aliases: Vec::new(),
        keywords: Vec::new(),
    }
}

fn primary(mut field: Field) -> Field {
    field.importance = Importance::Primary;
    field
}

fn int_field(name: &str, label: &str, range: RangeInclusive<i64>, step: u64, unit: &str) -> Field {
    let (min, max) = (*range.start(), *range.end());
    field(
        name,
        label,
        FieldKind::Int {
            default: min,
            min,
            max,
            step,
            slider: None,
            unit: unit.into(),
        },
    )
}

fn f64_field(name: &str, label: &str, range: RangeInclusive<f64>, step: f64, unit: &str) -> Field {
    let (min, max) = (*range.start(), *range.end());
    field(
        name,
        label,
        FieldKind::F64 {
            default: min,
            min,
            max,
            step,
            slider: None,
            unit: unit.into(),
        },
    )
}

fn with_int_slider(mut field: Field, range: RangeInclusive<i64>) -> Field {
    if let FieldKind::Int { slider, .. } = &mut field.kind {
        *slider = Some(Slider {
            min: *range.start(),
            max: *range.end(),
        });
    }
    field
}

fn with_f64_slider(mut field: Field, range: RangeInclusive<f64>) -> Field {
    if let FieldKind::F64 { slider, .. } = &mut field.kind {
        *slider = Some(Slider {
            min: *range.start(),
            max: *range.end(),
        });
    }
    field
}

fn bool_field(name: &str, label: &str) -> Field {
    field(name, label, FieldKind::Bool { default: false })
}

fn colour_field(name: &str, label: &str) -> Field {
    field(
        name,
        label,
        FieldKind::Colour {
            default: "{color.line}".into(),
        },
    )
}

fn choice_field(name: &str, label: &str, options: &[(&str, &str)]) -> Field {
    let default = options.first().map_or("", |&(value, _)| value).into();
    let options = options
        .iter()
        .map(|&(value, text)| Choice {
            value: value.into(),
            label: text.into(),
        })
        .collect();
    field(name, label, FieldKind::Choice { default, options })
}

fn primary_int_fields(count: usize) -> Vec<Field> {
    (1..=count)
        .map(|i| {
            primary(int_field(
                &format!("p{i}"),
                &format!("Period {i}"),
                1..=100,
                1,
                "bars",
            ))
        })
        .collect()
}

fn schema_with(groups: Vec<Group>) -> SettingsSchema {
    SettingsSchema {
        groups,
        ..SettingsSchema::default()
    }
}

fn inputs_group(label: &str, fields: Vec<Field>) -> Group {
    Group {
        label: label.into(),
        role: GroupRole::Inputs,
        fields,
    }
}

fn style_group(label: &str, fields: Vec<Field>) -> Group {
    Group {
        label: label.into(),
        role: GroupRole::Style,
        fields,
    }
}

fn messages(violations: &[Violation]) -> Vec<String> {
    violations.iter().map(ToString::to_string).collect()
}

fn assert_has(found: &[String], subject: &str, expected: &str) {
    assert!(
        found
            .iter()
            .any(|msg| msg.contains(subject) && msg.contains(expected)),
        "expected message containing {subject:?} and {expected:?} in {found:?}"
    );
}

fn run_with(args: &[&Path]) -> (bool, String) {
    let os_args: Vec<OsString> = args
        .iter()
        .map(|path| path.as_os_str().to_owned())
        .collect();
    let mut out = Vec::new();
    let ok = run(&os_args, &mut out);
    (ok, String::from_utf8_lossy(&out).into_owned())
}

#[test]
fn empty_schema_passes_without_primary_fields_and_reports_stale_exceptions() {
    let empty = SettingsSchema::default();
    assert!(
        lint_schema("test.empty", &empty, &PluginExceptions::default()).is_empty(),
        "empty schema without exceptions passes"
    );

    let exceptions = PluginExceptions {
        unitless: BTreeSet::from(["ratio".into()]),
        primary_style: BTreeSet::from(["color".into()]),
    };
    let found = messages(&lint_schema("src.none", &empty, &exceptions));
    assert_eq!(found.len(), 2, "{found:?}");
    assert_has(&found, "ratio:", "unused `unitless`");
    assert_has(&found, "color:", "unused `primary_style`");
}

#[test]
fn primary_field_count_must_be_between_one_and_six() {
    let zero = schema_with(vec![inputs_group(
        "Inputs",
        vec![int_field("period", "Period", 1..=200, 1, "bars")],
    )]);
    let found = messages(&lint_schema(
        "ind.zero",
        &zero,
        &PluginExceptions::default(),
    ));
    assert_eq!(found.len(), 1, "{found:?}");
    assert_has(&found, "ind.zero:", "no primary field");

    let at_limit = schema_with(vec![inputs_group(
        "Inputs",
        primary_int_fields(MAX_PRIMARY_FIELDS),
    )]);
    assert!(
        lint_schema("ind.six", &at_limit, &PluginExceptions::default()).is_empty(),
        "{MAX_PRIMARY_FIELDS} primary fields are allowed"
    );

    let over_limit = schema_with(vec![inputs_group(
        "Inputs",
        primary_int_fields(MAX_PRIMARY_FIELDS + 1),
    )]);
    let found = messages(&lint_schema(
        "ind.seven",
        &over_limit,
        &PluginExceptions::default(),
    ));
    assert_eq!(found.len(), 1, "{found:?}");
    assert_has(
        &found,
        "ind.seven:",
        &format!("{} primary fields", MAX_PRIMARY_FIELDS + 1),
    );
}

#[test]
fn labels_enforce_word_limit_and_sentence_case() {
    let mut schema = schema_with(vec![inputs_group(
        "Bad Group",
        vec![
            primary(bool_field("long", "Bars at the start")),
            bool_field("title", "First Price"),
            bool_field("shout", "FAST"),
            bool_field("acronym_first", "EMA length"),
            bool_field("acronym_last", "Webhook URL"),
            bool_field("three_words", "Show average line"),
            bool_field("digit_bad", "1H"),
        ],
    )]);
    schema.presets.push(Preset {
        name: "fast".into(),
        label: "Fast Preset Too Long".into(),
        values: Settings::default(),
    });
    let found = messages(&lint_schema(
        "ind.case",
        &schema,
        &PluginExceptions::default(),
    ));
    assert_has(&found, "group label", "not sentence case");
    assert_has(&found, "long:", "4 words");
    assert_has(&found, "title:", "not sentence case");
    assert_has(&found, "shout:", "not sentence case");
    assert_has(&found, "digit_bad:", "not sentence case");
    assert_has(&found, "preset label", "4 words");
    assert!(
        !found.iter().any(|m| {
            m.contains("acronym_first:")
                || m.contains("acronym_last:")
                || m.contains("three_words:")
        }),
        "valid acronyms and {MAX_LABEL_WORDS}-word labels pass: {found:?}"
    );
}

#[test]
fn labels_enforce_uniqueness_choices_and_forbidden_terms() {
    let mut schema = schema_with(vec![
        inputs_group(
            "Scope",
            vec![
                primary(bool_field("dup_a", "Length")),
                bool_field("dup_b", "length"),
                bool_field("jargon", "Layers height"),
                choice_field(
                    "mode",
                    "Mode",
                    &[
                        ("1h", "1 hour"),
                        ("dup", "1 Hour"),
                        ("bad", "Four Hours Long Extra"),
                    ],
                ),
            ],
        ),
        inputs_group("scope", vec![bool_field("other", "Other")]),
    ]);
    schema.presets = vec![
        Preset {
            name: "fast".into(),
            label: "Fast".into(),
            values: Settings::default(),
        },
        Preset {
            name: "quick".into(),
            label: "fast".into(),
            values: Settings::default(),
        },
    ];
    let found = messages(&lint_schema(
        "ind.labels",
        &schema,
        &PluginExceptions::default(),
    ));
    assert_has(&found, "group label", "forbidden engine term `scope`");
    assert_has(&found, "ind.labels:", "duplicate group label");
    assert_has(&found, "dup_b:", "duplicate label");
    assert_has(&found, "jargon:", "`layer`");
    assert_has(&found, "mode:", "choice label");
    assert_has(&found, "mode:", "duplicate choice label");
    assert_has(&found, "ind.labels:", "duplicate preset label");
}

#[test]
fn numeric_fields_require_units_unless_marked_unitless() {
    let schema = schema_with(vec![inputs_group(
        "Inputs",
        vec![
            primary(int_field("period", "Period", 1..=200, 1, "bars")),
            f64_field("level", "Overbought", 0.0..=100.0, 1.0, ""),
        ],
    )]);

    let without = lint_schema("ind.rsi", &schema, &PluginExceptions::default());
    assert_eq!(without.len(), 1, "{without:?}");
    assert_eq!(without[0].field.as_deref(), Some("level"));

    let mut exceptions = PluginExceptions::default();
    exceptions.unitless.insert("level".into());
    assert!(
        lint_schema("ind.rsi", &schema, &exceptions).is_empty(),
        "listed unitless field passes"
    );

    // A stale unitless entry on a field that already has a unit fails.
    exceptions.unitless.insert("period".into());
    let stale = messages(&lint_schema("ind.rsi", &schema, &exceptions));
    assert_eq!(stale.len(), 1, "{stale:?}");
    assert_has(&stale, "period:", "unused `unitless`");
}

#[test]
fn help_text_must_not_repeat_label_exceed_word_limit_or_use_jargon() {
    let mut repeat = primary(bool_field("repeat", "First price"));
    repeat.help = "The first price.".into();

    let mut too_long = bool_field("long_help", "Fast mode");
    too_long.help = vec!["word"; MAX_HELP_WORDS + 1].join(" ");

    let mut jargon = bool_field("jargon_help", "Update rate");
    jargon.help = "How often the nodes refresh".into();

    let mut exact_limit = bool_field("ok_help", "Live bars");
    exact_limit.help = vec!["word"; MAX_HELP_WORDS].join(" ");

    let schema = schema_with(vec![inputs_group(
        "Inputs",
        vec![repeat, too_long, jargon, exact_limit],
    )]);
    let found = messages(&lint_schema(
        "ind.help",
        &schema,
        &PluginExceptions::default(),
    ));
    assert_eq!(found.len(), 3, "{found:?}");
    assert_has(&found, "repeat:", "repeats label");
    assert_has(
        &found,
        "long_help:",
        &format!("{} words", MAX_HELP_WORDS + 1),
    );
    assert_has(&found, "jargon_help:", "`node`");
}

#[test]
fn when_dependency_must_be_in_the_same_group() {
    let toggle = primary(bool_field("bands", "Show bands"));
    let mut same_group = f64_field("width", "Band width", 0.5..=5.0, 0.1, "sigma");
    same_group.when = Some(When {
        field: "bands".into(),
        values: vec![Setting::Bool(true)],
    });
    let mut other_group = f64_field("offset", "Band offset", 0.0..=5.0, 0.1, "sigma");
    other_group.when = Some(When {
        field: "bands".into(),
        values: vec![Setting::Bool(true)],
    });

    let schema = schema_with(vec![
        inputs_group("Bands", vec![toggle, same_group]),
        inputs_group("Extra", vec![other_group]),
    ]);
    let found = messages(&lint_schema(
        "ind.bb",
        &schema,
        &PluginExceptions::default(),
    ));
    assert_eq!(found.len(), 1, "{found:?}");
    assert_has(&found, "offset:", "another group");
}

#[test]
fn wide_numeric_ranges_require_a_slider_range() {
    // At step 2, 0..=2 * MAX_IMPLICIT_SLIDER_STEPS is exact; one more step requires a slider.
    let exact_max = i64::from(MAX_IMPLICIT_SLIDER_STEPS) * 2;
    let exact_f64_max = f64::from(MAX_IMPLICIT_SLIDER_STEPS) * 0.5;

    let schema = schema_with(vec![inputs_group(
        "Inputs",
        vec![
            primary(int_field(
                "exact_int",
                "Exact int",
                0..=exact_max,
                2,
                "bars",
            )),
            int_field("wide_int", "Wide int", 0..=exact_max + 2, 2, "bars"),
            int_field("zero_step", "Zero step", 0..=10, 0, "bars"),
            with_int_slider(
                int_field(
                    "slider_int",
                    "Slider int",
                    1..=i64::from(u32::MAX),
                    1,
                    "bars",
                ),
                2..=200,
            ),
            f64_field(
                "exact_f64",
                "Exact float",
                100.0..=100.0 + exact_f64_max,
                0.5,
                "%",
            ),
            f64_field(
                "wide_f64",
                "Wide float",
                100.0..=100.0 + exact_f64_max + 1.0,
                0.5,
                "%",
            ),
            f64_field("open_f64", "Open float", 0.0..=f64::INFINITY, 1.0, "%"),
            f64_field("neg_open", "Neg open", f64::NEG_INFINITY..=10.0, 1.0, "%"),
            f64_field("bad_step", "Bad step", 0.0..=10.0, 0.0, "%"),
            with_f64_slider(
                f64_field("slider_f64", "Slider float", 0.0..=f64::INFINITY, 1.0, "%"),
                0.0..=100.0,
            ),
        ],
    )]);
    let found = messages(&lint_schema(
        "ind.slider",
        &schema,
        &PluginExceptions::default(),
    ));
    assert_eq!(found.len(), 6, "{found:?}");
    assert_has(&found, "wide_int:", "spans more than");
    assert_has(&found, "zero_step:", "step must be positive");
    assert_has(&found, "wide_f64:", "spans more than");
    assert_has(&found, "open_f64:", "not finite");
    assert_has(&found, "neg_open:", "not finite");
    assert_has(&found, "bad_step:", "step must be positive");
}

#[test]
fn primary_style_fields_require_config_exception() {
    let schema = schema_with(vec![style_group(
        "Style",
        vec![
            primary(colour_field("color", "Colour")),
            colour_field("border", "Border"),
        ],
    )]);
    let without = lint_schema("chart.line", &schema, &PluginExceptions::default());
    assert_eq!(without.len(), 1, "{without:?}");
    assert_eq!(without[0].field.as_deref(), Some("color"));

    let mut exceptions = PluginExceptions::default();
    exceptions.primary_style.insert("color".into());
    assert!(
        lint_schema("chart.line", &schema, &exceptions).is_empty(),
        "allowed primary style passes"
    );

    exceptions.primary_style.insert("border".into());
    let stale = messages(&lint_schema("chart.line", &schema, &exceptions));
    assert_eq!(stale.len(), 1, "{stale:?}");
    assert_has(&stale, "border:", "unused `primary_style`");
}

#[test]
fn config_parser_reads_valid_toml() {
    let text = r#"
        # Comment
        ["src.sample"]
        unitless = ["start", "volume",] # inline comment

        [chart_demo]
        primary_style = ["color#1"]
        unitless = []
    "#;
    let config = LintConfig::parse(text).unwrap();
    assert_eq!(
        config.plugins().collect::<Vec<_>>(),
        vec!["chart_demo", "src.sample"]
    );
    let sample = config.exceptions_for("src.sample").unwrap();
    assert_eq!(
        sample.unitless,
        BTreeSet::from(["start".to_owned(), "volume".to_owned()])
    );
    assert!(sample.primary_style.is_empty());
    let demo = config.exceptions_for("chart_demo").unwrap();
    assert_eq!(demo.primary_style, BTreeSet::from(["color#1".to_owned()]));
}

#[test]
fn config_parser_rejects_bad_headers() {
    let cases = [
        ("before section", "unitless = [\"a\"]", "before any plugin"),
        ("unclosed header", "[\"a\"\n", "end with `]`"),
        ("empty id", "[\"\"]\n", "empty plugin id"),
        (
            "duplicate section",
            "[\"a\"]\n[\"a\"]\n",
            "duplicate section",
        ),
    ];
    for (case, input, expected) in cases {
        let error = LintConfig::parse(input).unwrap_err().to_string();
        assert!(
            error.contains(expected),
            "{case}: {expected:?} in {error:?}"
        );
    }
}

#[test]
fn config_parser_rejects_bad_lists() {
    let cases = [
        ("unknown key", "unknown = [\"x\"]", "unknown key"),
        (
            "non-list value",
            "unitless = \"x\"",
            "bracketed string list",
        ),
        (
            "duplicate field",
            "unitless = [\"x\", \"x\"]",
            "duplicate field",
        ),
        (
            "duplicate key",
            "unitless = [\"x\"]\nunitless = [\"y\"]",
            "duplicate key",
        ),
        (
            "duplicate empty key",
            "unitless = []\nunitless = []",
            "duplicate key",
        ),
        ("empty field name", "unitless = [\"\"]", "empty field name"),
        ("unquoted item", "unitless = [unquoted]", "double-quoted"),
        ("leading comma", "unitless = [,\"a\"]", "double-quoted"),
        (
            "double comma",
            "unitless = [\"a\",, \"b\"]",
            "double-quoted",
        ),
        ("lone comma", "unitless = [,]", "double-quoted"),
        (
            "escaped quote",
            "unitless = [\"a\\\"b\"]",
            "unexpected quote",
        ),
        ("backslash", "unitless = [\"a\\\\b\"]", "unexpected quote"),
        ("missing equals", "not_assignment", "expected `key"),
    ];
    for (case, body, expected) in cases {
        let error = LintConfig::parse(&format!("[\"a\"]\n{body}\n"))
            .unwrap_err()
            .to_string();
        assert!(
            error.contains(expected),
            "{case}: {expected:?} in {error:?}"
        );
    }
}

#[test]
fn argument_parsing_and_module_collection_validate_inputs() {
    let os = |items: &[&str]| items.iter().map(OsString::from).collect::<Vec<_>>();
    assert_eq!(
        parse_args(&os(&[
            "--plugins-dir",
            "plugins",
            "cfg.toml",
            "a.wasm",
            "b"
        ])),
        Ok(Args {
            config: PathBuf::from("cfg.toml"),
            plugins_dir: Some(PathBuf::from("plugins")),
            inputs: vec![PathBuf::from("a.wasm"), PathBuf::from("b")],
        })
    );
    assert!(parse_args(&os(&[])).is_err(), "missing args");
    assert!(parse_args(&os(&["cfg.toml"])).is_err(), "missing inputs");
    assert!(
        parse_args(&os(&["--bad", "cfg.toml", "a.wasm"])).is_err(),
        "unknown flag"
    );
    assert!(
        parse_args(&os(&[
            "--plugins-dir",
            "p",
            "--plugins-dir",
            "q",
            "cfg.toml",
            "a.wasm"
        ]))
        .is_err(),
        "duplicate --plugins-dir"
    );

    let dir = TempDir::new("collect");
    let root = dir.path().to_path_buf();
    assert!(
        collect_modules(std::slice::from_ref(&root)).is_err(),
        "empty dir"
    );
    assert!(
        collect_modules(&[dir.join("missing.wasm")]).is_err(),
        "missing path"
    );
    fs::write(dir.join("ignore.txt"), b"x").unwrap();
    fs::write(dir.join("b.wasm"), b"b").unwrap();
    fs::write(dir.join("a.wasm"), b"a").unwrap();
    let found = collect_modules(&[root, dir.join("a.wasm")]).unwrap();
    assert_eq!(found, vec![dir.join("a.wasm"), dir.join("b.wasm")]);
}

#[test]
fn bad_wasm_bytes_fail_with_manifest_error() {
    let error = lint_wasm_bytes(b"not wasm", &LintConfig::default()).unwrap_err();
    assert!(error.contains("invalid manifest"), "{error}");
}

#[test]
fn config_plugin_with_no_module_is_reported() {
    let config = LintConfig::parse("[\"missing.plugin\"]\nunitless = [\"x\"]\n").unwrap();
    let dir = TempDir::new("unused-plugin");
    // Any valid bundled plugin suffices to exercise lint_modules' seen-plugin tracking.
    let wasm = achart_host_wasmtime::build_plugin!("achart-plugin-src-kraken").unwrap();
    let path = dir.join("src.kraken.wasm");
    fs::write(&path, &wasm).unwrap();
    let found = messages(&lint_modules(&[path], &config, None));
    assert_has(&found, "missing.plugin:", "wasn't checked");
}

#[test]
fn plugins_dir_reports_missing_modules_and_unreadable_folder() {
    let dir = TempDir::new("plugins-dir");
    fs::create_dir_all(dir.join("src.alpha")).unwrap();
    fs::write(dir.join("src.alpha/Cargo.toml"), b"[package]\n").unwrap();
    fs::create_dir_all(dir.join("src.beta")).unwrap();
    fs::write(dir.join("src.beta/Cargo.toml"), b"[package]\n").unwrap();
    fs::create_dir_all(dir.join("notes")).unwrap();
    // One that says it has no module yet, which needn't be there.
    fs::create_dir_all(dir.join("src.gamma")).unwrap();
    let no_module = b"[package]\n[package.metadata.achart]\nmodule = false\n";
    fs::write(dir.join("src.gamma/Cargo.toml"), no_module).unwrap();

    let seen = BTreeSet::from(["src.alpha".to_owned()]);
    let missing = check_plugins_dir(dir.path(), &seen);
    assert_eq!(missing.len(), 1, "{missing:?}");
    assert_eq!(missing[0].plugin, "src.beta");

    let unreadable = check_plugins_dir(&dir.join("absent"), &seen);
    assert_eq!(unreadable.len(), 1, "{unreadable:?}");
    assert!(unreadable[0].message.contains("couldn't list"));
}

#[test]
fn run_reports_cli_config_and_violation_errors() {
    let dir = TempDir::new("run-errors");
    let empty_dir = dir.join("empty");
    let missing_cfg = dir.join("missing.toml");
    let bad_cfg = dir.join("bad.toml");
    let ok_cfg = dir.join("ok.toml");
    let bad_wasm = dir.join("broken.wasm");
    fs::create_dir_all(&empty_dir).unwrap();
    fs::write(&bad_cfg, "not_a_section\n").unwrap();
    fs::write(&ok_cfg, "").unwrap();
    fs::write(&bad_wasm, b"not wasm").unwrap();

    let cases: [(&str, Vec<&Path>, &str); 5] = [
        ("missing args", vec![], "usage:"),
        (
            "unreadable config",
            vec![&missing_cfg, dir.path()],
            "couldn't read",
        ),
        ("malformed config", vec![&bad_cfg, dir.path()], "line 1:"),
        (
            "empty input dir",
            vec![&ok_cfg, &empty_dir],
            "no .wasm modules",
        ),
        ("invalid wasm", vec![&ok_cfg, &bad_wasm], "invalid manifest"),
    ];
    for (case, args, expected) in cases {
        let (ok, output) = run_with(&args);
        assert!(!ok, "{case}: expected failure");
        assert!(
            output.contains(expected),
            "{case}: expected {expected:?} in {output:?}"
        );
    }
}

/// The id of each first-party plugin with its wasm build.
fn built_plugins() -> [(&'static str, Vec<u8>); 11] {
    [
        (
            "src.sample",
            achart_host_wasmtime::build_plugin!("achart-plugin-src-sample").unwrap(),
        ),
        (
            "src.kraken",
            achart_host_wasmtime::build_plugin!("achart-plugin-src-kraken").unwrap(),
        ),
        (
            "chart.candles",
            achart_host_wasmtime::build_plugin!("achart-plugin-chart-candles").unwrap(),
        ),
        (
            "chart.line",
            achart_host_wasmtime::build_plugin!("achart-plugin-chart-line").unwrap(),
        ),
        (
            "chart.volume",
            achart_host_wasmtime::build_plugin!("achart-plugin-chart-volume").unwrap(),
        ),
        (
            "chart.oscillator",
            achart_host_wasmtime::build_plugin!("achart-plugin-chart-oscillator").unwrap(),
        ),
        (
            "ind.ma",
            achart_host_wasmtime::build_plugin!("achart-plugin-ind-ma").unwrap(),
        ),
        (
            "ind.rsi",
            achart_host_wasmtime::build_plugin!("achart-plugin-ind-rsi").unwrap(),
        ),
        (
            "shell.default",
            achart_host_wasmtime::build_plugin!("achart-plugin-shell-default").unwrap(),
        ),
        (
            "tool.trendline",
            achart_host_wasmtime::build_plugin!("achart-plugin-tool-trendline").unwrap(),
        ),
        (
            "panel.watchlist",
            achart_host_wasmtime::build_plugin!("achart-plugin-panel-watchlist").unwrap(),
        ),
    ]
}

#[test]
fn every_first_party_plugin_passes_the_schema_lint() {
    let repo_root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .unwrap();
    let plugins_dir = repo_root.join("plugins");
    let config_path = plugins_dir.join("schema-lint.toml");

    let dir = TempDir::new("bundled");
    // `--plugins-dir plugins` checks this list against `plugins/*/Cargo.toml`, so adding a new
    // plugin crate fails here on purpose until it is added below.
    let built = built_plugins();
    for (id, wasm) in built {
        fs::write(dir.join(&format!("{id}.wasm")), wasm).unwrap();
    }

    let args = vec![
        OsString::from("--plugins-dir"),
        plugins_dir.into_os_string(),
        config_path.into_os_string(),
        dir.path().as_os_str().to_owned(),
    ];
    let mut output = Vec::new();
    let ok = run(&args, &mut output);
    let text = String::from_utf8_lossy(&output);
    assert!(ok, "schema lint failed:\n{text}");
    assert!(text.is_empty(), "expected no diagnostics, got:\n{text}");
}
