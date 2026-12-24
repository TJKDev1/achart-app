//! The steps that a market's prices and sizes are multiples of.

use achart_plugin_account_view::numbers::{exact, needed_decimals, sure_decimals, with_decimals};

/// The most steps a price or a size may have, which is also the most the paper account takes. An
/// `f64` holds every whole number up to there.
pub(crate) const MOST: i128 = 9_000_000_000_000_000;

/// A step, such as 0.1 or 0.00000001.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Step {
    /// How many of them make 1, if that is a whole number.
    per_one: Option<f64>,
    size: f64,
    /// How many decimals it has, if the broker gave it.
    decimals: Option<u8>,
}

impl Step {
    /// The step `size`. Without one, a number keeps all the decimals that are sure of it.
    #[must_use]
    pub fn new(size: Option<f64>) -> Self {
        let decimals = size.map(needed_decimals);
        let size = size.unwrap_or(1e-12);
        let per_one = (1.0 / size).round();
        let is_whole = (per_one * size - 1.0).abs() < 1e-6;
        Self {
            per_one: is_whole.then_some(per_one),
            size,
            decimals,
        }
    }

    /// How large one is.
    #[must_use]
    pub fn size(self) -> f64 {
        self.size
    }

    /// The step of an amount with so many `decimals`.
    #[must_use]
    pub fn of_decimals(decimals: u8) -> Self {
        Self::new(format!("1e-{decimals}").parse().ok())
    }

    /// The step to count numbers as large as `value` in. It is this one, unless the broker gave none.
    pub(crate) fn at(self, value: f64) -> Self {
        if self.is_known() {
            self
        } else {
            Self::of_decimals(sure_decimals(value))
        }
    }

    /// Whether the broker gave it.
    pub(crate) fn is_known(self) -> bool {
        self.decimals.is_some()
    }

    /// A price that is on a step, with its decimals.
    #[must_use]
    pub fn write_price(self, price: f64) -> String {
        match self.decimals {
            Some(decimals) => with_decimals(price, decimals, decimals),
            None => exact(price, 0),
        }
    }

    /// A size that is on a step, with at least 4 decimals, or the step's if it has fewer.
    #[must_use]
    pub fn write_size(self, size: f64) -> String {
        match self.decimals {
            Some(decimals) => with_decimals(size, decimals.min(4), decimals),
            None => exact(size, 4),
        }
    }

    /// What `count` of them make. Dividing gives the `f64` nearest to the decimal number, which
    /// multiplying by 0.1 doesn't.
    fn times(self, count: f64) -> f64 {
        match self.per_one {
            Some(per_one) => count / per_one,
            None => count * self.size,
        }
    }

    /// What `count` of them make.
    pub(crate) fn of(self, count: i128) -> f64 {
        self.times(count.to_string().parse().unwrap_or(f64::NAN))
    }

    /// The whole number of them that is nearest to `value`. From 2^52 on two of them can make the same
    /// `f64`. The broker reads that as the larger one, and so does this.
    fn nearest_count(self, value: f64) -> f64 {
        let about = match self.per_one {
            Some(per_one) => value * per_one,
            None => value / self.size,
        };
        let about = about.round();
        // With 16 digits that is off by one here and there.
        let off = |count: &f64| (self.times(*count) - value).abs();
        let near = [2.0, 1.0, 0.0, -1.0].map(|more| about + more).into_iter();
        let nearest = near.min_by(|one, other| off(one).total_cmp(&off(other)));
        nearest.unwrap_or(about)
    }

    /// How far from a step `value` may be to be on it, since an `f64` that was worked out is a hair
    /// off.
    fn hair(self, value: f64) -> f64 {
        (value * 4.0 * f64::EPSILON).min(self.size / 8.0)
    }

    /// How many of them `value` is, or `None` if it is between two.
    pub(crate) fn count(self, value: f64) -> Option<i128> {
        let count = self.nearest_count(value);
        let is_on_one = (self.times(count) - value).abs() <= self.hair(value);
        whole(count).filter(|_| is_on_one)
    }

    /// The nearest multiple.
    #[must_use]
    pub fn nearest(self, value: f64) -> f64 {
        let step = self.at(value);
        step.times(step.nearest_count(value))
    }

    /// The nearest multiple that isn't more.
    #[must_use]
    pub fn down(self, value: f64) -> f64 {
        let step = self.at(value);
        let count = step.nearest_count(value);
        let is_more = step.times(count) > value + step.hair(value);
        step.times(if is_more { count - 1.0 } else { count })
    }

    /// The nearest multiple that isn't less.
    #[must_use]
    pub fn up(self, value: f64) -> f64 {
        let step = self.at(value);
        let count = step.nearest_count(value);
        let is_less = step.times(count) < value - step.hair(value);
        step.times(if is_less { count + 1.0 } else { count })
    }
}

/// `value` as a whole number, or `None` if it is no number.
pub(crate) fn whole(value: f64) -> Option<i128> {
    format!("{value:.0}").parse().ok()
}
