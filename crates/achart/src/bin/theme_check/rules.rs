//! Design-system rules checked across every bundled theme, overlay and preset (#7).

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

use achart_desktop::{
    Appearance, BundledThemes, ModeSetting, ThemeFiles, ThemeOptions, ThemeStack,
};
use achart_draw::theme::{
    ColorToken, DashToken, FontToken, LengthToken, Mode, Modes, Theme, ThemeFile, Token,
};
use achart_draw::{Color, Font, Paint};

use crate::cvd::{CvdKind, oklab_distance, simulate};

const ACHART: &str = "achart";
const GRAPHITE: &str = "graphite";
const STONE: &str = "stone";
const SWISS: &str = "swiss";
const PRINT: &str = "print";
const LOW_LIGHT: &str = "low-light";
const TERMINAL: &str = "terminal";

const CLEAR_SIGNAL: &str = "clear-signal";
const RED_UP: &str = "red-up";
const PROJECTOR: &str = "projector";

/// Bundled themes shipped in `assets/themes/` (`DESIGN-SYSTEM.md` §2).
const BUNDLED_THEMES: &[&str] = &[ACHART, GRAPHITE, STONE, SWISS, PRINT, LOW_LIGHT, TERMINAL];

/// Bundled overlays and presets shipped in `assets/themes/` (`DESIGN-SYSTEM.md` §2).
const BUNDLED_OVERLAYS: &[&str] = &[CLEAR_SIGNAL, RED_UP, PROJECTOR];

/// Overlay stacks tested on top of every bundled theme in every mode it supports.
const OVERLAY_STACKS: &[&[&str]] = &[
    &[CLEAR_SIGNAL],
    &[RED_UP],
    &[PROJECTOR],
    &[CLEAR_SIGNAL, RED_UP],
    &[CLEAR_SIGNAL, PROJECTOR],
];

/// Chroma strictly above this counts as colourful (`DESIGN-SYSTEM.md` §8).
pub(crate) const COLOURFUL_CHROMA: f64 = 0.04;

/// Lower bound of the forbidden purple/violet/indigo/magenta OKLCH hue band (`DESIGN-SYSTEM.md` §8).
const PURPLE_MIN_HUE: f64 = 250.0;
/// Upper bound of the forbidden purple/violet/indigo/magenta OKLCH hue band (`DESIGN-SYSTEM.md` §8).
const PURPLE_MAX_HUE: f64 = 340.0;

/// Minimum circular hue gap in degrees from either brand teal (`DESIGN-SYSTEM.md` §6, §8).
const MIN_TEAL_HUE_GAP: f64 = 10.0;

/// Minimum `OKLab` distance between Clear signal's up and down colours under simulated CVD.
pub(crate) const MIN_CVD_DISTANCE: f64 = 0.14;
/// The least `OKLab` distance between two lines that often share a chart.
pub(crate) const MIN_LINE_DISTANCE: f64 = 0.12;
/// The same distance as someone with a common kind of colour blindness sees it.
pub(crate) const MIN_CVD_LINE_DISTANCE: f64 = 0.07;
/// The least `OKLab` distance between a line and a candle.
pub(crate) const MIN_CANDLE_DISTANCE: f64 = 0.05;
/// The least contrast of a line with the chart, since the legend writes values in its colour.
pub(crate) const MIN_LINE_CONTRAST: f64 = 4.5;
/// How many lines a chart often has at once.
const COMMON_LINES: usize = 4;
/// The lines' colours, in the order the app gives them out.
const SERIES: [ColorToken; 8] = [
    ColorToken::Series1,
    ColorToken::Series2,
    ColorToken::Series3,
    ColorToken::Series4,
    ColorToken::Series5,
    ColorToken::Series6,
    ColorToken::Series7,
    ColorToken::Series8,
];

/// Maximum sRGB channel byte in Low light (60% of 255, `DESIGN-SYSTEM.md` §2).
const LOW_LIGHT_MAX_CHANNEL: u8 = 153;

/// Lower bound of `color.live`'s expected blue OKLCH hue band (`DESIGN-SYSTEM.md` §3).
const LIVE_MIN_HUE: f64 = 225.0;
/// Upper bound of `color.live`'s expected blue OKLCH hue band (`DESIGN-SYSTEM.md` §3).
const LIVE_MAX_HUE: f64 = 249.0;

/// Brand teal colours reserved for the logo (`DESIGN-SYSTEM.md` §6).
const BRAND_TEALS: [Color; 2] = [Color::rgb(0x0B, 0x72, 0x85), Color::rgb(0x2E, 0xB5, 0xCC)];

/// The least contrast of what tells a control's state (`DESIGN-SYSTEM.md` §3).
const MIN_CONTROL_CONTRAST: f64 = 3.0;
/// The least contrast of the label of a button that is on with the button's fill (WCAG AA).
const MIN_TEXT_CONTRAST: f64 = 4.5;

/// Minimum `OKLab` distance between the fills of a button that is on and a hovered one.
const MIN_FILL_DISTANCE: f64 = 0.02;

/// The step of `shell.default`'s bars on the ladder of surfaces (`DESIGN-SYSTEM.md` §3).
const CHROME_STEP: u8 = 1;

/// One design-system rule violation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Violation {
    /// Theme file or stack combination that failed.
    pub(crate) target: String,
    /// Short explanation of what failed.
    pub(crate) message: String,
}

impl Violation {
    fn new(target: &str, message: impl Into<String>) -> Self {
        Self {
            target: target.to_owned(),
            message: message.into(),
        }
    }
}

impl fmt::Display for Violation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.target, self.message)
    }
}

/// Checks every bundled theme, overlay and preset in `folder` against `DESIGN-SYSTEM.md` §8.
pub(crate) fn check_folder(folder: &Path) -> Result<Vec<Violation>, String> {
    let mut violations = Vec::new();
    let files_on_disk = list_toml_stems(folder)?;
    let expected: BTreeSet<&str> = BUNDLED_THEMES
        .iter()
        .chain(BUNDLED_OVERLAYS)
        .copied()
        .collect();
    for name in &expected {
        if !files_on_disk.contains(*name) {
            violations.push(Violation::new(
                name,
                format!("missing bundled theme file `{name}.toml`"),
            ));
        }
    }
    for name in &files_on_disk {
        if !expected.contains(name.as_str()) {
            violations.push(Violation::new(
                name,
                "unexpected .toml file in themes folder; add it to BUNDLED_THEMES or \
                 BUNDLED_OVERLAYS in rules.rs",
            ));
        }
    }
    let parsed = parse_all(folder, &files_on_disk, &mut violations);
    if !violations.is_empty() {
        return Ok(violations);
    }
    check_stacks(folder, &parsed, &mut violations);
    Ok(violations)
}

/// Parses every `.toml` file in `names` and runs file-level checks.
fn parse_all(
    folder: &Path,
    names: &BTreeSet<String>,
    violations: &mut Vec<Violation>,
) -> BTreeMap<String, ThemeFile> {
    let mut parsed = BTreeMap::new();
    for name in names {
        let path = folder.join(format!("{name}.toml"));
        let text = match fs::read_to_string(&path) {
            Ok(text) => text,
            Err(error) => {
                violations.push(Violation::new(
                    name,
                    format!("couldn't read {}: {error}", path.display()),
                ));
                continue;
            }
        };
        match ThemeFile::parse(name, &text) {
            Ok(file) => {
                check_file(name, &file, violations);
                parsed.insert(name.clone(), file);
            }
            Err(error) => violations.push(Violation::new(name, format!("parse error: {error}"))),
        }
    }
    parsed
}

/// Checks a parsed theme file's `about.*` metadata, token names/values, mode constraints and
/// preset-only knobs.
pub(crate) fn check_file(name: &str, file: &ThemeFile, violations: &mut Vec<Violation>) {
    let about = &file.layer.about;
    for (field, value) in [
        ("about.name", about.name.as_deref()),
        ("about.author", about.author.as_deref()),
        ("about.version", about.version.as_deref()),
        ("about.license", about.license.as_deref()),
        ("about.description", about.description.as_deref()),
    ] {
        if value.is_none_or(|text| text.trim().is_empty()) {
            violations.push(Violation::new(name, format!("missing or empty `{field}`")));
        }
    }
    for skipped in &file.layer.skipped {
        violations.push(Violation::new(
            name,
            format!("unknown token name `{skipped}`"),
        ));
    }
    for renamed in &file.layer.renamed {
        violations.push(Violation::new(
            name,
            format!("uses old token name `{renamed}`"),
        ));
    }
    for (token, raw) in &file.layer.bad_values {
        violations.push(Violation::new(
            name,
            format!("invalid value `{raw}` for `{}`", token.name()),
        ));
    }
    if matches!(name, LOW_LIGHT | TERMINAL) && file.modes != Some(Modes::Dark) {
        violations.push(Violation::new(
            name,
            "dark-only theme must set `modes = \"dark\"`",
        ));
    }
    if name == PROJECTOR {
        check_knobs_only(name, file, violations);
    }
}

/// Ensures a preset file sets only `knob.*` tokens across shared and mode sections.
fn check_knobs_only(name: &str, file: &ThemeFile, violations: &mut Vec<Violation>) {
    let all_tokens = file
        .layer
        .values
        .keys()
        .chain(file.layer.light.keys())
        .chain(file.layer.dark.keys());
    let mut saw_knob = false;
    for token in all_tokens {
        if matches!(token, Token::Knob(_)) {
            saw_knob = true;
        } else {
            violations.push(Violation::new(
                name,
                format!("preset sets non-knob token `{}`", token.name()),
            ));
        }
    }
    if !saw_knob {
        violations.push(Violation::new(name, "preset sets no knobs"));
    }
}

/// Builds and checks every bundled theme alone and under every overlay stack in every mode.
fn check_stacks(
    folder: &Path,
    parsed: &BTreeMap<String, ThemeFile>,
    violations: &mut Vec<Violation>,
) {
    // Point user/workspace paths at a non-existent folder so local machine files never interfere.
    let isolated = PathBuf::from("__theme_check_isolated__");
    let files = ThemeFiles::beside(&isolated.join("preferences.toml"), None)
        .with_bundled(BundledThemes::with_default(folder, ACHART));

    for &theme_name in BUNDLED_THEMES {
        for mode in modes_for(parsed.get(theme_name)) {
            let base = check_one(&files, theme_name, &[], mode, violations);
            for &overlays in OVERLAY_STACKS {
                let overlaid = check_one(&files, theme_name, overlays, mode, violations);
                if overlays == [RED_UP] {
                    check_red_up_swap(theme_name, mode, &base, &overlaid, violations);
                }
                if overlays == [CLEAR_SIGNAL] {
                    check_clear_signal_rows(theme_name, mode, &base, &overlaid, violations);
                }
            }
        }
    }
}

/// Builds one `(theme_name, overlays, mode)` stack and checks every §8 rule on it.
fn check_one(
    files: &ThemeFiles,
    theme_name: &str,
    overlays: &[&str],
    mode: Mode,
    violations: &mut Vec<Violation>,
) -> Theme {
    let target = stack_label(theme_name, overlays, mode);
    let appearance = Appearance {
        theme: theme_name.to_owned(),
        overlays: overlays.iter().map(|&name| name.to_owned()).collect(),
        mode: match mode {
            Mode::Light => ModeSetting::Light,
            Mode::Dark => ModeSetting::Dark,
        },
    };
    let stack = ThemeStack::build(&appearance, files, ThemeOptions::default());
    for problem in stack.problems() {
        violations.push(Violation::new(&target, format!("stack problem: {problem}")));
    }
    let theme = stack.theme();
    check_resolved_theme(&target, theme_name, overlays, &theme, violations);
    theme
}

/// Checks every §8 and §3 invariant on a resolved [`Theme`].
///
/// WCAG AA contrast (4.5:1 text and 3:1 chart lines/controls across every surface step),
/// surface-ladder spacing, host-only live/paper mark separation and dropped values are enforced
/// by `theme.warnings()` in `achart-draw`.
pub(crate) fn check_resolved_theme(
    target: &str,
    theme_name: &str,
    overlays: &[&str],
    theme: &Theme,
    violations: &mut Vec<Violation>,
) {
    for warning in theme.warnings() {
        violations.push(Violation::new(
            target,
            format!("engine warning: {warning:?}"),
        ));
    }
    check_neutral_accent(target, theme, violations);
    check_forbidden_hues(target, theme, violations);
    check_series(target, theme_name, overlays, theme, violations);
    check_chosen_button(target, theme_name, theme, violations);

    let has_clear_signal = overlays.contains(&CLEAR_SIGNAL);
    if has_clear_signal {
        check_clear_signal_cvd(target, theme, violations);
    } else if theme_name != LOW_LIGHT {
        // Low light and Clear signal have close lines of their own (#180).
        check_lines_apart(target, theme, violations);
        check_lines_on_the_chart(target, theme, violations);
    }
    match theme_name {
        LOW_LIGHT => {
            if !has_clear_signal {
                check_low_light_limits(target, theme, violations);
            }
        }
        TERMINAL => {
            if !has_clear_signal {
                check_standard_live_hue(target, theme, violations);
            }
            check_terminal_tokens(target, theme, violations);
        }
        _ => {
            if !has_clear_signal {
                check_standard_live_hue(target, theme, violations);
            }
        }
    }
}

/// Checks that a button that is on in the top bar or the rail, as `shell.default` draws it
/// (`plugins/shell.default/src/look.rs`), can't be taken for one under the pointer: its mark, its
/// underline or its outline stands 3 to 1 against its own fill, the bar and a hovered button, and
/// where the approved design sets the fills, those differ as well. Its label and icon are readable
/// on its fill.
fn check_chosen_button(
    target: &str,
    theme_name: &str,
    theme: &Theme,
    violations: &mut Vec<Violation>,
) {
    let color = |token| theme.paint(Paint::Token(token), CHROME_STEP);
    let bar = color(ColorToken::Surface1);
    let hovered = over(color(ColorToken::Hover), bar);
    let is_drawn = |width| theme.length(width) > 0.0;
    let (fill, sign, ink) = if is_drawn(LengthToken::SelectedOptionUnderlineWidth) {
        (
            ColorToken::PaletteSelectedRow,
            ColorToken::SelectedOptionUnderline,
            ColorToken::PaletteText,
        )
    } else if is_drawn(LengthToken::SelectedRowMarkWidth) {
        (
            ColorToken::PaletteSelectedRow,
            ColorToken::SelectedRowMark,
            ColorToken::PaletteText,
        )
    } else {
        (
            ColorToken::SelectedOption,
            ColorToken::SelectedOptionEdge,
            ColorToken::SelectedOptionText,
        )
    };
    let filled = over(color(fill), bar);
    // The sign is drawn over the fill.
    let drawn = over(color(sign), filled);
    let contrast = [filled, bar, hovered]
        .map(|back| drawn.contrast(back))
        .into_iter()
        .fold(f64::INFINITY, f64::min);
    if closer_than(contrast, MIN_CONTROL_CONTRAST) {
        violations.push(Violation::new(
            target,
            format!(
                "`{}` sets a button that is on apart by {contrast:.2}, less than \
                 {MIN_CONTROL_CONTRAST}",
                sign.name()
            ),
        ));
    }
    let label = over(color(ink), filled).contrast(filled);
    if closer_than(label, MIN_TEXT_CONTRAST) {
        violations.push(Violation::new(
            target,
            format!(
                "`{}` has {label:.2} on `{}` over the bar, less than {MIN_TEXT_CONTRAST}",
                ink.name(),
                fill.name()
            ),
        ));
    }
    let distance = oklab_distance(filled, hovered);
    if matches!(theme_name, ACHART | SWISS) && closer_than(distance, MIN_FILL_DISTANCE) {
        violations.push(Violation::new(
            target,
            format!(
                "`{}` looks like `color.hover` (OKLab {distance:.3} < {MIN_FILL_DISTANCE})",
                fill.name()
            ),
        ));
    }
}

/// `front` laid over the opaque `back`.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a blend of two bytes lies from 0 to 255 and is rounded"
)]
pub(crate) fn over(front: Color, back: Color) -> Color {
    let opacity = f64::from(front.a) / 255.0;
    let blend = |front: u8, back: u8| {
        (f64::from(front) * opacity + f64::from(back) * (1.0 - opacity)).round() as u8
    };
    Color::rgb(
        blend(front.r, back.r),
        blend(front.g, back.g),
        blend(front.b, back.b),
    )
}

/// Checks the defaults that `chart.candles`, `chart.line` and `chart.volume` draw after overlays change the roles.
fn check_series(
    target: &str,
    theme_name: &str,
    overlays: &[&str],
    theme: &Theme,
    violations: &mut Vec<Violation>,
) {
    // Print shows direction by fill alone, even under Red up.
    let (up, down) = if theme_name == PRINT {
        (ColorToken::Text, ColorToken::Text)
    } else {
        (ColorToken::Up, ColorToken::Down)
    };
    for (token, role) in [
        (ColorToken::CandleUpBody, up),
        (ColorToken::CandleUpBorder, up),
        (ColorToken::CandleUpWick, up),
        (ColorToken::CandleDownBody, down),
        (ColorToken::CandleDownBorder, down),
        (ColorToken::CandleDownWick, down),
        (ColorToken::Line, ColorToken::Series1),
    ] {
        let color = theme.color(token);
        if token == ColorToken::CandleUpBody && matches!(theme_name, STONE | PRINT) {
            if color.a != 0 {
                violations.push(Violation::new(
                    target,
                    "`color.candle-up-body` must be hollow",
                ));
            }
        } else if color != theme.color(role) {
            violations.push(Violation::new(
                target,
                format!("`{}` must match `{}`", token.name(), role.name()),
            ));
        }
    }

    check_volume(target, (up, down), theme, violations);

    let (thin, line) = if overlays.contains(&PROJECTOR) {
        (1.5_f32, 3.0_f32)
    } else {
        (1.0, 2.0)
    };
    for (token, expected) in [
        (LengthToken::ThinLineWidth, thin),
        (LengthToken::LineWidth, line),
    ] {
        let px = theme.length(token);
        if px.to_bits() != expected.to_bits() {
            violations.push(Violation::new(
                target,
                format!("`{}` must be {expected} px (got {px})", token.name()),
            ));
        }
    }
    if !theme.dash(DashToken::Series1.into()).is_solid() {
        violations.push(Violation::new(target, "`dash.series-1` must be solid"));
    }
}

/// Checks that the bars of `chart.volume` are the `up` and `down` roles of the candles, muted,
/// and differ from each other, which Print's one ink doesn't ensure.
fn check_volume(
    target: &str,
    (up, down): (ColorToken, ColorToken),
    theme: &Theme,
    violations: &mut Vec<Violation>,
) {
    for (token, role) in [(ColorToken::VolumeUp, up), (ColorToken::VolumeDown, down)] {
        let color = theme.color(token);
        let role_color = theme.color(role);
        let muted = color.a != 0 && color.a < role_color.a;
        let opaque = Color {
            a: role_color.a,
            ..color
        };
        if !muted || opaque != role_color {
            violations.push(Violation::new(
                target,
                format!("`{}` must be a muted `{}`", token.name(), role.name()),
            ));
        }
    }
    if theme.color(ColorToken::VolumeUp) == theme.color(ColorToken::VolumeDown) {
        violations.push(Violation::new(
            target,
            "`color.volume-up` and `color.volume-down` must differ",
        ));
    }
}

/// Yields every visible resolved `(token, color)` across steps `0..=Theme::TOP_STEP`.
fn visible_colours(theme: &Theme) -> impl Iterator<Item = (ColorToken, Color)> + '_ {
    ColorToken::ALL.into_iter().flat_map(move |token| {
        (0..=Theme::TOP_STEP).filter_map(move |step| {
            let color = theme.paint(Paint::Token(token), step);
            (color.a != 0).then_some((token, color))
        })
    })
}

/// Whether `chroma` exceeds the neutral-accent cap ([`COLOURFUL_CHROMA`]).
pub(crate) fn exceeds_neutral_chroma(chroma: f64) -> bool {
    chroma > COLOURFUL_CHROMA
}

/// Verifies `color.accent` stays neutral (`DESIGN-SYSTEM.md` §3).
fn check_neutral_accent(target: &str, theme: &Theme, violations: &mut Vec<Violation>) {
    let accent_chroma = theme.color(ColorToken::Accent).to_oklab().to_oklch().chroma;
    if exceeds_neutral_chroma(accent_chroma) {
        violations.push(Violation::new(
            target,
            format!(
                "color.accent is not neutral (OKLCH chroma {accent_chroma:.3} > {COLOURFUL_CHROMA})"
            ),
        ));
    }
}

/// Checks the purple ban and brand-teal exclusion across every visible colour token.
fn check_forbidden_hues(target: &str, theme: &Theme, violations: &mut Vec<Violation>) {
    let teal_hues: [f64; 2] = BRAND_TEALS.map(|color| color.to_oklab().to_oklch().hue);
    let mut reported_purple = BTreeSet::new();
    let mut reported_teal = BTreeSet::new();
    for (token, color) in visible_colours(theme) {
        let lch = color.to_oklab().to_oklch();
        if lch.chroma <= COLOURFUL_CHROMA {
            continue;
        }
        if (PURPLE_MIN_HUE..=PURPLE_MAX_HUE).contains(&lch.hue) && reported_purple.insert(token) {
            violations.push(Violation::new(
                target,
                format!(
                    "`{}` enters forbidden purple band (chroma {:.3}, hue {:.1}°)",
                    token.name(),
                    lch.chroma,
                    lch.hue
                ),
            ));
        }
        if within_teal_band(lch.hue, teal_hues) && reported_teal.insert(token) {
            violations.push(Violation::new(
                target,
                format!(
                    "`{}` lies within {MIN_TEAL_HUE_GAP}° of brand teal (chroma {:.3}, hue {:.1}°)",
                    token.name(),
                    lch.chroma,
                    lch.hue
                ),
            ));
        }
    }
}

/// Whether `hue` comes strictly within [`MIN_TEAL_HUE_GAP`] of either brand teal hue.
pub(crate) fn within_teal_band(hue: f64, teal_hues: [f64; 2]) -> bool {
    teal_hues
        .iter()
        .any(|&teal| hue_distance(hue, teal) < MIN_TEAL_HUE_GAP)
}

/// Verifies `color.live` stays inside the 225°–249° blue band on standard themes.
fn check_standard_live_hue(target: &str, theme: &Theme, violations: &mut Vec<Violation>) {
    let lch = theme.color(ColorToken::Live).to_oklab().to_oklch();
    if lch.chroma <= COLOURFUL_CHROMA || !(LIVE_MIN_HUE..=LIVE_MAX_HUE).contains(&lch.hue) {
        violations.push(Violation::new(
            target,
            format!(
                "`color.live` must be a blue in {LIVE_MIN_HUE}°..={LIVE_MAX_HUE}° (got chroma \
                 {:.3}, hue {:.1}°)",
                lch.chroma, lch.hue
            ),
        ));
    }
}

/// Whether simulated `OKLab` separation `distance` falls strictly below [`MIN_CVD_DISTANCE`].
pub(crate) fn below_cvd_distance(distance: f64) -> bool {
    distance < MIN_CVD_DISTANCE
}

/// Verifies Clear signal's up and down colours stay apart under protanopia, deuteranopia and
/// tritanopia.
pub(crate) fn check_clear_signal_cvd(target: &str, theme: &Theme, violations: &mut Vec<Violation>) {
    let pairs = [
        ("color.up/color.down", ColorToken::Up, ColorToken::Down),
        (
            "color.up-text/color.down-text",
            ColorToken::UpText,
            ColorToken::DownText,
        ),
    ];
    for (label, up_token, down_token) in pairs {
        let up = theme.color(up_token);
        let down = theme.color(down_token);
        for kind in CvdKind::ALL {
            let distance = oklab_distance(simulate(up, kind), simulate(down, kind));
            if below_cvd_distance(distance) {
                violations.push(Violation::new(
                    target,
                    format!(
                        "{label} too close under {} (OKLab {distance:.3} < {MIN_CVD_DISTANCE})",
                        kind.name()
                    ),
                ));
            }
        }
    }
}

/// Whether `distance`, or a contrast, falls strictly below `least`.
pub(crate) fn closer_than(distance: f64, least: f64) -> bool {
    distance < least
}

/// Verifies each line differs from the next in the theme's order, and the first
/// [`COMMON_LINES`] from each other, also under protanopia, deuteranopia and tritanopia.
pub(crate) fn check_lines_apart(target: &str, theme: &Theme, violations: &mut Vec<Violation>) {
    for (index, &first) in SERIES.iter().enumerate() {
        for (other, &second) in SERIES.iter().enumerate().skip(index + 1) {
            if other != index + 1 && other >= COMMON_LINES {
                continue;
            }
            let (a, b) = (theme.color(first), theme.color(second));
            let seen = std::iter::once(("normal sight", oklab_distance(a, b), MIN_LINE_DISTANCE))
                .chain(CvdKind::ALL.into_iter().map(|kind| {
                    let distance = oklab_distance(simulate(a, kind), simulate(b, kind));
                    (kind.name(), distance, MIN_CVD_LINE_DISTANCE)
                }));
            for (sight, distance, least) in seen {
                if closer_than(distance, least) {
                    violations.push(Violation::new(
                        target,
                        format!(
                            "`{}` and `{}` are too close under {sight} (OKLab {distance:.3} < {least})",
                            first.name(),
                            second.name()
                        ),
                    ));
                }
            }
        }
    }
}

/// Verifies each line differs from the candles it crosses, and that its values can be read in the
/// legend, on the chart's background.
pub(crate) fn check_lines_on_the_chart(
    target: &str,
    theme: &Theme,
    violations: &mut Vec<Violation>,
) {
    for series in SERIES {
        let line = theme.color(series);
        for candle in [ColorToken::Up, ColorToken::Down] {
            let distance = oklab_distance(line, theme.color(candle));
            if closer_than(distance, MIN_CANDLE_DISTANCE) {
                violations.push(Violation::new(
                    target,
                    format!(
                        "`{}` is too close to `{}` (OKLab {distance:.3} < {MIN_CANDLE_DISTANCE})",
                        series.name(),
                        candle.name()
                    ),
                ));
            }
        }
        let contrast = line.contrast(theme.color(ColorToken::Background));
        if closer_than(contrast, MIN_LINE_CONTRAST) {
            violations.push(Violation::new(
                target,
                format!(
                    "`{}` is too faint for its values in the legend ({contrast:.2}:1 < {MIN_LINE_CONTRAST}:1)",
                    series.name()
                ),
            ));
        }
    }
}

/// Verifies Low light stays dim (<= 60% channel brightness) and avoids blue light.
fn check_low_light_limits(target: &str, theme: &Theme, violations: &mut Vec<Violation>) {
    let mut reported_bright = BTreeSet::new();
    let mut reported_blue = BTreeSet::new();
    for (token, color) in visible_colours(theme) {
        let peak = color.r.max(color.g).max(color.b);
        if peak > LOW_LIGHT_MAX_CHANNEL && reported_bright.insert(token) {
            violations.push(Violation::new(
                target,
                format!(
                    "`{}` exceeds 60% brightness (max channel {peak} > {LOW_LIGHT_MAX_CHANNEL})",
                    token.name()
                ),
            ));
        }
        if color.b > color.r && reported_blue.insert(token) {
            violations.push(Violation::new(
                target,
                format!(
                    "`{}` carries blue light (rgb {}, {}, {})",
                    token.name(),
                    color.r,
                    color.g,
                    color.b
                ),
            ));
        }
    }
}

/// Verifies Terminal uses monospace UI text and zero corner radius.
fn check_terminal_tokens(target: &str, theme: &Theme, violations: &mut Vec<Violation>) {
    if theme.families(&Font::Token(FontToken::Ui)) != theme.families(&Font::Token(FontToken::Mono))
    {
        violations.push(Violation::new(
            target,
            "Terminal must set `font.ui` to `{font.mono}`",
        ));
    }
    for radius in [
        LengthToken::SmallRadius,
        LengthToken::MediumRadius,
        LengthToken::LargeRadius,
    ] {
        let px = theme.length(radius);
        if px > 0.0 {
            violations.push(Violation::new(
                target,
                format!(
                    "Terminal must have 0 radius for `{}` (got {px})",
                    radius.name()
                ),
            ));
        }
    }
}

/// Verifies Red up swaps `color.up` and `color.down` on `base`, and a selected row's two.
pub(crate) fn check_red_up_swap(
    theme_name: &str,
    mode: Mode,
    base: &Theme,
    overlaid: &Theme,
    violations: &mut Vec<Violation>,
) {
    let target = stack_label(theme_name, &[RED_UP], mode);
    for (up, down) in [
        (ColorToken::Up, ColorToken::Down),
        (ColorToken::SelectedRowUp, ColorToken::SelectedRowDown),
    ] {
        if overlaid.color(up) != base.color(down) || overlaid.color(down) != base.color(up) {
            let (up, down) = (up.name(), down.name());
            violations.push(Violation::new(
                &target,
                format!("red-up did not swap `{up}` and `{down}`"),
            ));
        }
    }
}

/// Verifies Clear signal changes a selected row's rising and falling colours, also on a theme that
/// sets its own.
pub(crate) fn check_clear_signal_rows(
    theme_name: &str,
    mode: Mode,
    base: &Theme,
    overlaid: &Theme,
    violations: &mut Vec<Violation>,
) {
    let target = stack_label(theme_name, &[CLEAR_SIGNAL], mode);
    for token in [ColorToken::SelectedRowUp, ColorToken::SelectedRowDown] {
        if overlaid.color(token) == base.color(token) {
            violations.push(Violation::new(
                &target,
                format!("clear-signal did not change `{}`", token.name()),
            ));
        }
    }
}

/// Returns the modes a parsed theme file supports.
pub(crate) fn modes_for(file: Option<&ThemeFile>) -> Vec<Mode> {
    match file.and_then(|entry| entry.modes) {
        Some(Modes::Light) => vec![Mode::Light],
        Some(Modes::Dark) => vec![Mode::Dark],
        Some(Modes::Both) | None => Mode::ALL.to_vec(),
    }
}

/// Formats `theme [+ overlay ...] (mode)` for diagnostics.
pub(crate) fn stack_label(theme: &str, overlays: &[&str], mode: Mode) -> String {
    let mode_name = match mode {
        Mode::Light => "light",
        Mode::Dark => "dark",
    };
    if overlays.is_empty() {
        format!("{theme} ({mode_name})")
    } else {
        format!("{theme} + {} ({mode_name})", overlays.join(" + "))
    }
}

/// Shortest angular distance between two hue angles in degrees.
pub(crate) fn hue_distance(first: f64, second: f64) -> f64 {
    let diff = (first - second).rem_euclid(360.0);
    diff.min(360.0 - diff)
}

/// Lists sorted file stems of every `.toml` file directly inside `folder`.
pub(crate) fn list_toml_stems(folder: &Path) -> Result<BTreeSet<String>, String> {
    let entries = fs::read_dir(folder)
        .map_err(|error| format!("couldn't list {}: {error}", folder.display()))?;
    let mut stems = BTreeSet::new();
    for entry in entries {
        let entry =
            entry.map_err(|error| format!("couldn't read {}: {error}", folder.display()))?;
        let path = entry.path();
        if path.is_file() && path.extension().is_some_and(|ext| ext == "toml") {
            let stem = path
                .file_stem()
                .and_then(|raw| raw.to_str())
                .ok_or_else(|| format!("non-UTF-8 theme file {}", path.display()))?;
            stems.insert(stem.to_owned());
        }
    }
    Ok(stems)
}
