use std::collections::BTreeSet;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};

use achart_draw::Color;
use achart_draw::theme::{BuiltIn, Layer, Mode, Modes, Theme, ThemeFile};

use crate::cvd::{CvdKind, fifth_root, oklab_distance, simulate};
use crate::rules::{
    COLOURFUL_CHROMA, MIN_CVD_DISTANCE, Violation, below_cvd_distance, check_clear_signal_cvd,
    check_clear_signal_rows, check_file, check_folder, check_lines_apart, check_lines_on_the_chart,
    check_red_up_swap, check_resolved_theme, closer_than, exceeds_neutral_chroma, hue_distance,
    list_toml_stems, modes_for, over, stack_label, within_teal_band,
};
use crate::{parse_args, run};

const ABOUT: &str = r#"
about.name = "Sample"
about.author = "AChart"
about.version = "1.0"
about.license = "CC0-1.0"
about.description = "Sample theme."
"#;

struct TempDir(PathBuf);

impl TempDir {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "achart-theme-check-test-{name}-{}",
            std::process::id()
        ));
        drop(fs::remove_dir_all(&dir));
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        drop(fs::remove_dir_all(&self.0));
    }
}

fn bundled_themes_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .unwrap()
        .join("assets")
        .join("themes")
}

fn theme_from_toml(text: &str, mode: Mode) -> Theme {
    let mut file = ThemeFile::parse("test", text).unwrap();
    file.layer.trusted = true;
    Theme::from_layers(mode, vec![file.layer])
}

fn assert_has(violations: &[Violation], case: &str, expected: &str) {
    assert!(
        violations
            .iter()
            .any(|violation| violation.message.contains(expected)),
        "{case}: expected {expected:?} in {violations:?}"
    );
}

#[test]
fn cvd_simulation_matches_machado_reference_and_preserves_low_neutrals() {
    let cases = [
        (
            "warm orange protanopia",
            Color::rgb(200, 100, 50),
            CvdKind::Protanopia,
            Color::rgb(128, 114, 44),
        ),
        (
            "warm orange deuteranopia",
            Color::rgb(200, 100, 50),
            CvdKind::Deuteranopia,
            Color::rgb(152, 137, 48),
        ),
        (
            "warm orange tritanopia",
            Color::rgb(200, 100, 50),
            CvdKind::Tritanopia,
            Color::rgb(219, 79, 89),
        ),
        (
            "cool blue with linear red protanopia",
            Color::rgb(8, 128, 220),
            CvdKind::Protanopia,
            Color::rgb(80, 135, 224),
        ),
        (
            "cool blue with linear red deuteranopia",
            Color::rgb(8, 128, 220),
            CvdKind::Deuteranopia,
            Color::rgb(42, 118, 218),
        ),
        (
            "cool blue with linear red tritanopia",
            Color::rgb(8, 128, 220),
            CvdKind::Tritanopia,
            Color::rgb(0, 150, 163),
        ),
        (
            "linear-segment dark neutral",
            Color::rgb(5, 5, 5),
            CvdKind::Protanopia,
            Color::rgb(5, 5, 5),
        ),
    ];
    for (case, input, kind, expected) in cases {
        assert_eq!(simulate(input, kind), expected, "{case}");
    }
}

#[test]
fn cvd_distance_distinguishes_clear_signal_and_flags_red_green() {
    let blue_up = Color::rgb(0x00, 0x72, 0xB2);
    let orange_down = Color::rgb(0xC2, 0x55, 0x00);
    for kind in CvdKind::ALL {
        let distance = oklab_distance(simulate(blue_up, kind), simulate(orange_down, kind));
        assert!(
            distance >= MIN_CVD_DISTANCE,
            "blue/orange should survive {}: {distance:.3}",
            kind.name()
        );
    }

    let green = Color::rgb(0x05, 0x6F, 0x4E);
    let red = Color::rgb(0xB6, 0x1E, 0x36);
    let deuteranopia_distance = oklab_distance(
        simulate(green, CvdKind::Deuteranopia),
        simulate(red, CvdKind::Deuteranopia),
    );
    assert!(
        deuteranopia_distance < MIN_CVD_DISTANCE,
        "red/green should fail deuteranopia threshold: {deuteranopia_distance:.3}"
    );
}

#[test]
fn hue_distance_wraps_across_zero_and_enforces_strict_teal_boundary() {
    assert!((hue_distance(355.0, 5.0) - 10.0).abs() < 1e-9);
    assert!((hue_distance(5.0, 355.0) - 10.0).abs() < 1e-9);
    let teals = [212.0, 215.0];
    assert!(within_teal_band(202.1, teals));
    assert!(!within_teal_band(202.0, teals));
    assert!(within_teal_band(224.9, teals));
    assert!(!within_teal_band(225.0, teals));
}

#[test]
fn resolved_checks_catch_low_contrast_purple_teal_accent_and_live_hue() {
    let low_contrast = theme_from_toml(
        r##"
        knob.canvas = "#ffffff"
        knob.ink = "#cccccc"
        "##,
        Mode::Light,
    );
    let mut contrast_violations = Vec::new();
    check_resolved_theme(
        "low-contrast (light)",
        "graphite",
        &[],
        &low_contrast,
        &mut contrast_violations,
    );
    assert_has(&contrast_violations, "WCAG AA contrast", "LowContrast");

    let bad_hues = theme_from_toml(
        r##"
        color.accent = "#0072b2"
        color.series-4 = "oklch(0.55 0.14 300)"
        color.series-5 = "#0b7285"
        "##,
        Mode::Light,
    );
    let mut hue_violations = Vec::new();
    check_resolved_theme(
        "bad (light)",
        "graphite",
        &[],
        &bad_hues,
        &mut hue_violations,
    );
    assert_has(&hue_violations, "coloured accent", "not neutral");
    assert_has(&hue_violations, "purple series", "purple band");
    assert_has(&hue_violations, "brand teal series", "brand teal");
}

/// The violations of eight lines in `colours`.
fn line_violations(colours: [&str; 8]) -> Vec<String> {
    let text = (1..)
        .zip(colours)
        .map(|(number, colour)| format!("color.series-{number} = \"{colour}\""))
        .collect::<Vec<_>>()
        .join("\n");
    let mut violations = Vec::new();
    check_lines_apart(
        "lines",
        &theme_from_toml(&text, Mode::Dark),
        &mut violations,
    );
    violations.iter().map(ToString::to_string).collect()
}

#[test]
fn lines_that_share_a_chart_must_look_apart() {
    let apart = [
        "#f0cd52", "#e069a3", "#84f3df", "#969c3a", "#ffb877", "#c8808f", "#cdeba6", "#8f9a98",
    ];
    assert_eq!(line_violations(apart), Vec::<String>::new());

    // The first and the fourth are often on one chart.
    let mut fourth = apart;
    fourth[3] = apart[0];
    let found = line_violations(fourth).join("\n");
    assert!(
        found.contains("`color.series-1` and `color.series-4`"),
        "{found}"
    );
    assert!(found.contains("normal sight"), "{found}");

    // The first and the fifth rarely are, but the seventh and the eighth follow each other.
    let mut later = apart;
    later[4] = apart[0];
    let found = line_violations(later).join("\n");
    assert!(!found.contains("`color.series-1` and"), "{found}");
    let mut last = apart;
    last[7] = apart[6];
    let found = line_violations(last).join("\n");
    assert!(
        found.contains("`color.series-7` and `color.series-8`"),
        "{found}"
    );

    // Yellow and orange differ, but hardly for someone who doesn't see red and green apart.
    let mut warm = apart;
    warm[0] = "#8c6900";
    warm[1] = "#ad5010";
    let found = line_violations(warm).join("\n");
    assert!(
        found.contains("`color.series-1` and `color.series-2` are too close under deuteranopia"),
        "{found}"
    );
}

#[test]
fn lines_must_show_against_the_candles_and_the_chart() {
    let found = |text: &str| {
        let mut violations = Vec::new();
        check_lines_on_the_chart("lines", &theme_from_toml(text, Mode::Dark), &mut violations);
        violations
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join("\n")
    };
    let clear = (1..9)
        .map(|number| format!("color.series-{number} = \"#f0cd52\""))
        .collect::<Vec<_>>()
        .join("\n");
    let base = "color.background = \"#091619\"\ncolor.up = \"#56cf78\"\ncolor.down = \"#ff7980\"\n";
    assert_eq!(found(&format!("{base}{clear}")), "");

    let with_last = |colour: &str| {
        let lines = clear.replace(
            "color.series-8 = \"#f0cd52\"",
            &format!("color.series-8 = \"{colour}\""),
        );
        found(&format!("{base}{lines}"))
    };
    let up = with_last("#56cf78");
    assert!(
        up.contains("`color.series-8` is too close to `color.up`"),
        "{up}"
    );
    assert!(!up.contains("color.down"), "{up}");
    let down = with_last("#ff7980");
    assert!(
        down.contains("`color.series-8` is too close to `color.down`"),
        "{down}"
    );
    let faint = with_last("#5a6466");
    assert!(faint.contains("`color.series-8` is too faint"), "{faint}");
}

#[test]
fn only_low_light_and_clear_signal_may_have_close_lines() {
    let theme = theme_from_toml("color.series-2 = \"{color.series-1}\"", Mode::Dark);
    let is_reported = |name: &str, overlays: &[&str]| {
        let mut violations = Vec::new();
        check_resolved_theme("lines", name, overlays, &theme, &mut violations);
        violations.iter().any(|violation| {
            violation
                .to_string()
                .contains("too close under normal sight")
        })
    };
    assert!(is_reported("graphite", &[]));
    assert!(is_reported("terminal", &["red-up"]));
    assert!(!is_reported("low-light", &[]));
    assert!(!is_reported("graphite", &["clear-signal"]));
}

#[test]
fn series_checks_reject_detached_colours_and_changed_strokes() {
    let theme = theme_from_toml(
        r#"
        color.candle-up-body = "{color.down}"
        color.candle-up-border = "{color.down}"
        color.candle-up-wick = "{color.down}"
        color.candle-down-body = "{color.up}"
        color.candle-down-border = "{color.up}"
        color.candle-down-wick = "{color.up}"
        color.line = "{color.text}"
        width.thin = 2
        width.line = 1
        dash.series-1 = "4 2"
        "#,
        Mode::Dark,
    );
    let mut violations = Vec::new();
    check_resolved_theme("graphite (dark)", "graphite", &[], &theme, &mut violations);
    for token in [
        "color.candle-up-body",
        "color.candle-up-border",
        "color.candle-up-wick",
        "color.candle-down-body",
        "color.candle-down-border",
        "color.candle-down-wick",
        "color.line",
        "width.thin",
        "width.line",
        "dash.series-1",
    ] {
        assert_has(&violations, token, &format!("`{token}` must"));
    }
}

#[test]
fn a_chosen_button_must_stand_out_from_the_bar_and_a_hovered_one() {
    let messages = |name: &str, text: &str| -> String {
        let mut violations = Vec::new();
        let theme = theme_from_toml(text, Mode::Dark);
        check_resolved_theme(name, name, &[], &theme, &mut violations);
        let messages = violations.into_iter().map(|violation| violation.message);
        messages.collect::<Vec<_>>().join("\n")
    };
    let faint = "sets a button that is on apart by";
    let alike = "`color.palette-selected-row` looks like `color.hover`";
    let themed = messages("graphite", "");
    assert!(
        !themed.contains(faint) && !themed.contains(alike),
        "{themed}"
    );
    // One colour is too faint in each way to show it, and the others' colours don't matter.
    for (text, token) in [
        (
            r#"color.selected-row-mark = "{color.surface-2}""#,
            "color.selected-row-mark",
        ),
        (
            r#"width.selected-option-underline = 2
            color.selected-option-underline = "{color.surface-2}""#,
            "color.selected-option-underline",
        ),
        (
            r##"width.selected-row-mark = 0
            color.selected-option-edge = "#00000000""##,
            "color.selected-option-edge",
        ),
    ] {
        let found = messages("graphite", text);
        assert!(found.contains(&format!("`{token}` {faint}")), "{found}");
        assert_eq!(found.matches(faint).count(), 1, "{found}");
    }
    // Clear of the bar, but not of a button that hover fills nearly as bright.
    let bright = r#"color.hover = "alpha({color.text}, 0.7)""#;
    assert!(messages("graphite", bright).contains(faint));

    // Clear of the bar and of a hovered button, but not of its own fill.
    let filled = r#"color.palette-selected-row = "{color.selected-row-mark}"
        color.palette-text = "{color.surface-1}""#;
    assert!(messages("graphite", filled).contains(faint));

    // The label of a chosen button is the palette's, which its fill is made for, not an option's.
    let unread = "`color.palette-text` has";
    let options = r#"color.selected-option = "{color.accent}"
        color.selected-option-text = "{color.on-accent}""#;
    assert!(!messages("graphite", options).contains(unread));
    let dim = r#"color.palette-text = "{color.palette-selected-row}""#;
    assert!(messages("graphite", dim).contains(unread));
    let outlined = r#"width.selected-row-mark = 0
        color.selected-option-text = "{color.selected-option}""#;
    assert!(messages("graphite", outlined).contains("`color.selected-option-text` has"));

    let hovered = r#"color.palette-selected-row = "{color.hover}""#;
    for (name, is_checked) in [("achart", true), ("swiss", true), ("graphite", false)] {
        assert_eq!(
            messages(name, hovered).contains(alike),
            is_checked,
            "{name}"
        );
    }
}

#[test]
fn a_wash_is_blended_over_what_is_under_it() {
    let half = Color {
        a: 51,
        ..Color::rgb(255, 0, 100)
    };
    // A fifth of the front and four fifths of the back.
    assert_eq!(over(half, Color::rgb(0, 100, 200)), Color::rgb(51, 80, 180));
}

#[test]
fn volume_must_be_the_candles_colours_muted() {
    let violations_with = |up: &str| {
        let text = format!(
            "color.volume-up = \"{up}\"\ncolor.volume-down = \"alpha({{color.down}}, 0.3)\"\n"
        );
        let theme = theme_from_toml(&text, Mode::Dark);
        let mut violations = Vec::new();
        check_resolved_theme("graphite (dark)", "graphite", &[], &theme, &mut violations);
        violations
    };
    let bad = [
        ("opaque", "{color.up}"),
        ("invisible", "alpha({color.up}, 0)"),
        ("the other direction", "alpha({color.down}, 0.3)"),
    ];
    for (case, up) in bad {
        assert_has(&violations_with(up), case, "`color.volume-up` must be");
    }
    let muted = violations_with("alpha({color.up}, 0.3)");
    assert!(
        !muted.iter().any(|one| one.to_string().contains("volume")),
        "{muted:?}"
    );
}

#[test]
fn prints_two_volume_inks_must_differ() {
    let differ = |down: &str| {
        let text = format!(
            "color.volume-up = \"alpha({{color.text}}, 0.2)\"\ncolor.volume-down = \"{down}\"\n"
        );
        let theme = theme_from_toml(&text, Mode::Light);
        let mut violations = Vec::new();
        check_resolved_theme("print", "print", &[], &theme, &mut violations);
        !violations
            .iter()
            .any(|one| one.message.contains("`color.volume-down` must differ"))
    };
    assert!(!differ("alpha({color.text}, 0.2)"), "the same ink");
    assert!(differ("alpha({color.text}, 0.45)"));
}

#[test]
fn stone_and_print_require_hollow_up_bodies() {
    let theme = theme_from_toml("", Mode::Light);
    for name in ["stone", "print"] {
        let mut violations = Vec::new();
        check_resolved_theme(name, name, &[], &theme, &mut violations);
        assert_has(&violations, name, "`color.candle-up-body` must be hollow");
    }
}

#[test]
fn standard_live_hue_check_catches_non_blue_and_achromatic_marks() {
    // Built-in `color-blind` sets `color.live` to hue 198°, outside 225°..=249°.
    let non_blue_live = Theme::from_layers(Mode::Dark, BuiltIn::ColorBlind.layers());
    let mut live_violations = Vec::new();
    check_resolved_theme(
        "non-blue-live (dark)",
        "graphite",
        &[],
        &non_blue_live,
        &mut live_violations,
    );
    assert_has(&live_violations, "non-blue live mark", "225°..=249°");

    let grey_live = theme_from_toml("color.live = \"oklch(0.35 0 0)\"\n", Mode::Light);
    let mut grey_violations = Vec::new();
    check_resolved_theme(
        "grey-live (light)",
        "graphite",
        &[],
        &grey_live,
        &mut grey_violations,
    );
    assert_has(&grey_violations, "achromatic live mark", "225°..=249°");
}

#[test]
fn clear_signal_and_red_up_checks_catch_cvd_collapse_and_unswapped_colours() {
    let red_green = theme_from_toml(
        r##"
        color.up = "#056f4e"
        color.down = "#b61e36"
        "##,
        Mode::Light,
    );
    let mut cvd_violations = Vec::new();
    check_clear_signal_cvd("bad + clear-signal", &red_green, &mut cvd_violations);
    assert_has(&cvd_violations, "deuteranopia collapse", "deuteranopia");

    let half_swapped = theme_from_toml(
        r##"
        color.up = "#b61e36"
        color.down = "#b61e36"
        "##,
        Mode::Light,
    );
    let mut same_violations = Vec::new();
    check_red_up_swap(
        "graphite",
        Mode::Light,
        &red_green,
        &red_green,
        &mut same_violations,
    );
    assert_has(&same_violations, "neither swapped", "did not swap");

    let mut half_violations = Vec::new();
    check_red_up_swap(
        "graphite",
        Mode::Light,
        &red_green,
        &half_swapped,
        &mut half_violations,
    );
    assert_has(&half_violations, "only up swapped", "did not swap");
}

#[test]
fn a_selected_rows_own_colours_must_follow_red_up_and_clear_signal() {
    let theme = |up: &str, down: &str, row_up: &str, row_down: &str| {
        let text = format!(
            "color.up = \"{up}\"\ncolor.down = \"{down}\"\n\
             color.selected-row-up = \"{row_up}\"\ncolor.selected-row-down = \"{row_down}\"\n"
        );
        theme_from_toml(&text, Mode::Light)
    };
    let (green, red) = ("#0b7a4a", "#c62828");
    let base = theme(green, red, "#3dd68c", "#ff7a75");
    let swap = |overlaid: &Theme| {
        let mut violations = Vec::new();
        check_red_up_swap("swiss", Mode::Light, &base, overlaid, &mut violations);
        violations
    };
    assert!(swap(&theme(red, green, "#ff7a75", "#3dd68c")).is_empty());
    for (row_up, row_down) in [("#3dd68c", "#ff7a75"), ("#ff7a75", "#ff7a75")] {
        let stuck = swap(&theme(red, green, row_up, row_down));
        assert_has(&stuck, "a fixed row", "`color.selected-row-up`");
    }

    let blue = |row_up: &str, row_down: &str| {
        let overlaid = theme("#0069a6", "#b44d00", row_up, row_down);
        let mut violations = Vec::new();
        check_clear_signal_rows("swiss", Mode::Light, &base, &overlaid, &mut violations);
        violations
    };
    assert!(blue("#528dbc", "#ca7950").is_empty());
    assert_has(&blue("#3dd68c", "#ca7950"), "up", "selected-row-up");
    assert_has(&blue("#528dbc", "#ff7a75"), "down", "selected-row-down");
}

#[test]
fn file_checks_validate_metadata_modes_tokens_and_preset_knobs() {
    let valid_dark =
        ThemeFile::parse("low-light", &format!("{ABOUT}\nmodes = \"dark\"\n")).unwrap();
    let mut ok_violations = Vec::new();
    check_file("low-light", &valid_dark, &mut ok_violations);
    assert!(ok_violations.is_empty(), "{ok_violations:?}");

    let valid_both = ThemeFile::parse("graphite", ABOUT).unwrap();
    check_file("graphite", &valid_both, &mut ok_violations);
    assert!(ok_violations.is_empty(), "{ok_violations:?}");

    let cases = [
        (
            "missing about & dark mode",
            "low-light",
            "color.up = \"#056f4e\"\n".to_owned(),
            vec!["about.name", "modes = \"dark\""],
        ),
        (
            "preset with non-knob token",
            "projector",
            format!("{ABOUT}\ncolor.up = \"#056f4e\"\n"),
            vec!["non-knob token", "sets no knobs"],
        ),
        (
            "unknown token name",
            "graphite",
            format!("{ABOUT}\ncolor.not-a-token = \"#ffffff\"\n"),
            vec!["unknown token"],
        ),
    ];
    for (case, name, source, expected_list) in cases {
        let file = ThemeFile::parse(name, &source).unwrap();
        let mut violations = Vec::new();
        check_file(name, &file, &mut violations);
        for expected in expected_list {
            assert_has(&violations, case, expected);
        }
    }
}

#[test]
fn low_light_and_terminal_specific_checks_catch_regressions() {
    let bright_blue = theme_from_toml(
        r##"
        knob.ink = "#ffffff"
        color.up = "#0055ff"
        "##,
        Mode::Dark,
    );
    let mut low_light_violations = Vec::new();
    check_resolved_theme(
        "low-light (dark)",
        "low-light",
        &[],
        &bright_blue,
        &mut low_light_violations,
    );
    assert_has(
        &low_light_violations,
        "over 60% brightness",
        "60% brightness",
    );
    assert_has(&low_light_violations, "blue channel", "blue light");

    let default_dark = Theme::from_layers(Mode::Dark, vec![Layer::new("terminal")]);
    let mut terminal_violations = Vec::new();
    check_resolved_theme(
        "terminal (dark)",
        "terminal",
        &[],
        &default_dark,
        &mut terminal_violations,
    );
    assert_has(&terminal_violations, "non-mono font", "font.ui");
    assert_has(&terminal_violations, "non-zero radius", "0 radius");
}

#[test]
fn helpers_list_only_toml_files_resolve_modes_and_format_labels() {
    let dir = TempDir::new("stems");
    fs::write(dir.path().join("a.toml"), b"").unwrap();
    fs::write(dir.path().join("ignore.txt"), b"").unwrap();
    fs::create_dir(dir.path().join("folder.toml")).unwrap();
    assert_eq!(
        list_toml_stems(dir.path()).unwrap(),
        BTreeSet::from(["a".to_owned()])
    );

    let light_only = ThemeFile {
        modes: Some(Modes::Light),
        ..ThemeFile::default()
    };
    let dark_only = ThemeFile {
        modes: Some(Modes::Dark),
        ..ThemeFile::default()
    };
    let both = ThemeFile {
        modes: Some(Modes::Both),
        ..ThemeFile::default()
    };
    assert_eq!(modes_for(Some(&light_only)), vec![Mode::Light]);
    assert_eq!(modes_for(Some(&dark_only)), vec![Mode::Dark]);
    assert_eq!(modes_for(Some(&both)), vec![Mode::Light, Mode::Dark]);
    assert_eq!(modes_for(None), vec![Mode::Light, Mode::Dark]);

    assert_eq!(
        stack_label("graphite", &[], Mode::Light),
        "graphite (light)"
    );
    assert_eq!(
        stack_label("achart", &["clear-signal", "red-up"], Mode::Dark),
        "achart + clear-signal + red-up (dark)"
    );
}

#[test]
fn cli_and_folder_check_report_bad_args_missing_files_and_parse_errors() {
    let os = |items: &[&str]| items.iter().map(OsString::from).collect::<Vec<_>>();
    assert_eq!(parse_args(&os(&["themes"])), Ok(PathBuf::from("themes")));
    assert!(parse_args(&os(&[])).is_err());
    assert!(parse_args(&os(&["--flag"])).is_err());
    assert!(parse_args(&os(&["a", "b"])).is_err());

    let dir = TempDir::new("bad-folder");
    fs::write(dir.path().join("extra.toml"), "not valid toml\n").unwrap();
    let folder_violations = check_folder(dir.path()).unwrap();
    assert_has(
        &folder_violations,
        "missing themes",
        "missing bundled theme file",
    );
    assert_has(
        &folder_violations,
        "unexpected file",
        "unexpected .toml file",
    );
    assert_has(&folder_violations, "parse failure", "parse error");

    let mut out = Vec::new();
    assert!(!run(&[dir.path().as_os_str().to_owned()], &mut out));
    assert!(String::from_utf8_lossy(&out).contains("parse error"));

    out.clear();
    let absent = dir.path().join("absent");
    assert!(!run(&[absent.into_os_string()], &mut out));
    assert!(String::from_utf8_lossy(&out).contains("couldn't list"));
}

#[test]
fn fifth_root_returns_positive_real_root_and_threshold_boundaries_are_strict() {
    assert!(closer_than(0.119, 0.12) && !closer_than(0.12, 0.12));
    assert!((fifth_root(0.5) - 0.870_550_563_296_124_1).abs() < 1e-12);
    assert!(!exceeds_neutral_chroma(COLOURFUL_CHROMA));
    assert!(exceeds_neutral_chroma(COLOURFUL_CHROMA + 1e-6));
    assert!(!below_cvd_distance(MIN_CVD_DISTANCE));
    assert!(below_cvd_distance(MIN_CVD_DISTANCE - 1e-6));
}

#[test]
fn low_light_boundary_allows_exact_60_percent_channel_and_rejects_above() {
    let at_limit = theme_from_toml("color.accent = \"#999999\"\n", Mode::Dark);
    let mut at_violations = Vec::new();
    check_resolved_theme(
        "low-light (dark)",
        "low-light",
        &[],
        &at_limit,
        &mut at_violations,
    );
    assert!(
        !at_violations
            .iter()
            .any(|v| v.message.contains("`color.accent` exceeds 60% brightness")),
        "channel 153 (#99) must not trigger 60% brightness violation: {at_violations:?}"
    );

    let above_limit = theme_from_toml("color.accent = \"#9a9a9a\"\n", Mode::Dark);
    let mut above_violations = Vec::new();
    check_resolved_theme(
        "low-light (dark)",
        "low-light",
        &[],
        &above_limit,
        &mut above_violations,
    );
    assert_has(
        &above_violations,
        "channel 154 (#9a)",
        "`color.accent` exceeds 60% brightness",
    );
}

#[test]
fn check_folder_runs_stack_checks_on_valid_files_and_catches_stack_violations() {
    let dir = TempDir::new("stack-violation");
    for entry in fs::read_dir(bundled_themes_dir()).unwrap() {
        let entry = entry.unwrap();
        let path = entry.path();
        if path.extension().and_then(|ext| ext.to_str()) == Some("toml") {
            let mut text = fs::read_to_string(&path).unwrap();
            if path.file_stem().and_then(|stem| stem.to_str()) == Some("graphite") {
                text.push_str("\ncolor.accent = \"#0072b2\"\n");
            }
            fs::write(dir.path().join(entry.file_name()), text).unwrap();
        }
    }
    let violations = check_folder(dir.path()).unwrap();
    assert_has(&violations, "stack check on folder", "not neutral");
}

#[test]
fn every_bundled_theme_and_overlay_passes_design_system_checks() {
    let mut out = Vec::new();
    let ok = run(&[bundled_themes_dir().into_os_string()], &mut out);
    let text = String::from_utf8_lossy(&out);
    assert!(ok, "theme checks failed:\n{text}");
    assert!(text.is_empty(), "expected no diagnostics, got:\n{text}");
}
