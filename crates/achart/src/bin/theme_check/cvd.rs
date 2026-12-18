//! Colour vision deficiency (CVD) simulation for `DESIGN-SYSTEM.md` §8 checks.
//!
//! Uses Machado, Oliveira and Fernandes (2009) severity 1.0 linear-sRGB matrices for protanopia,
//! deuteranopia and tritanopia, then measures perceptual separation in `OKLab`.

use achart_draw::Color;

/// The three colour-vision deficiencies `DESIGN-SYSTEM.md` §8 tests Clear signal against.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CvdKind {
    /// Missing long-wavelength (L) cones.
    Protanopia,
    /// Missing medium-wavelength (M) cones.
    Deuteranopia,
    /// Missing short-wavelength (S) cones.
    Tritanopia,
}

impl CvdKind {
    /// All three deficiencies checked by §8.
    pub(crate) const ALL: [Self; 3] = [Self::Protanopia, Self::Deuteranopia, Self::Tritanopia];

    /// Short display name for diagnostics.
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Protanopia => "protanopia",
            Self::Deuteranopia => "deuteranopia",
            Self::Tritanopia => "tritanopia",
        }
    }

    /// Machado (2009) severity 1.0 simulation matrix in linear sRGB.
    const fn matrix(self) -> [[f64; 3]; 3] {
        match self {
            Self::Protanopia => [
                [0.152_286, 1.052_583, -0.204_868],
                [0.114_503, 0.786_281, 0.099_216],
                [-0.003_882, -0.048_116, 1.051_998],
            ],
            Self::Deuteranopia => [
                [0.367_322, 0.860_646, -0.227_968],
                [0.280_085, 0.672_501, 0.047_413],
                [-0.011_820, 0.042_940, 0.968_881],
            ],
            Self::Tritanopia => [
                [1.255_528, -0.076_749, -0.178_779],
                [-0.078_411, 0.930_809, 0.147_602],
                [0.004_733, 0.691_367, 0.303_900],
            ],
        }
    }
}

/// Simulates how `color` looks under `kind`, preserving alpha.
pub(crate) fn simulate(color: Color, kind: CvdKind) -> Color {
    let r = srgb_to_linear(color.r);
    let g = srgb_to_linear(color.g);
    let b = srgb_to_linear(color.b);
    let [row_r, row_g, row_b] = kind.matrix();
    Color {
        r: linear_to_srgb(row_r[0] * r + row_r[1] * g + row_r[2] * b),
        g: linear_to_srgb(row_g[0] * r + row_g[1] * g + row_g[2] * b),
        b: linear_to_srgb(row_b[0] * r + row_b[1] * g + row_b[2] * b),
        a: color.a,
    }
}

/// Euclidean distance between two colours in `OKLab` (ignoring alpha).
pub(crate) fn oklab_distance(first: Color, second: Color) -> f64 {
    let a = first.to_oklab();
    let b = second.to_oklab();
    let dl = b.lightness - a.lightness;
    let da = b.a - a.a;
    let db = b.b - a.b;
    (dl * dl + da * da + db * db).sqrt()
}

/// Converts an sRGB channel byte to linear light in `0.0..=1.0`.
///
/// `clippy.toml` bans `f64::powf` across the workspace for cross-platform determinism and this
/// crate does not add `libm`, so `x^2.4 = (x^(1/5))^12` is computed with Newton's method.
fn srgb_to_linear(channel: u8) -> f64 {
    let u = f64::from(channel) / 255.0;
    if u <= 0.04045 {
        u / 12.92
    } else {
        let root = fifth_root((u + 0.055) / 1.055);
        let root3 = root * root * root;
        let root6 = root3 * root3;
        root6 * root6
    }
}

/// Converts a linear light component (clamped to `0.0..=1.0`) back to an sRGB byte.
///
/// Computes `x^(1/2.4) = (x^(1/12))^5` without `f64::powf` for the same reason as
/// [`srgb_to_linear`].
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "clamped to 0.0..=1.0 before scaling to 0..=255 and rounding"
)]
fn linear_to_srgb(value: f64) -> u8 {
    let clamped = value.clamp(0.0, 1.0);
    let encoded = if clamped <= 0.003_130_8 {
        12.92 * clamped
    } else {
        let root = cube_root(clamped.sqrt().sqrt());
        let root2 = root * root;
        1.055 * (root2 * root2 * root) - 0.055
    };
    (encoded * 255.0).round() as u8
}

/// Positive real fifth root of `x` in `[0.04, 1.0]`. Starting at `x^(1/4)`, quadratic Newton
/// convergence reaches full 53-bit `f64` precision well before 16 iterations.
pub(crate) fn fifth_root(x: f64) -> f64 {
    let mut y = x.sqrt().sqrt();
    for _ in 0..16 {
        let y2 = y * y;
        y = (4.0 * y + x / (y2 * y2)) / 5.0;
    }
    y
}

/// Positive real cube root of `x` in `[0.23, 1.0]`. Starting at `x^(1/2)`, quadratic Newton
/// convergence reaches full 53-bit `f64` precision well before 16 iterations.
fn cube_root(x: f64) -> f64 {
    let mut y = x.sqrt();
    for _ in 0..16 {
        y = (2.0 * y + x / (y * y)) / 3.0;
    }
    y
}
