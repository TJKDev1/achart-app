//! A measurer that needs no font.

use achart_sdk::draw::text::{Boundary, Measure, Metrics, Run};

/// Measures every character as half the size wide, as a fixed-width font would.
#[derive(Clone, Copy, Debug)]
pub(crate) struct HalfEm;

impl Measure for HalfEm {
    fn measure(&self, run: &Run<'_>) -> Metrics {
        let width = run.size / 2.0;
        let mut x = 0.0;
        let mut boundaries = Vec::new();
        for (offset, _) in run.content.char_indices() {
            boundaries.push(Boundary { offset, x });
            x += width;
        }
        boundaries.push(Boundary {
            offset: run.content.len(),
            x,
        });
        Metrics {
            advance: x,
            ascent: run.size * 0.75,
            descent: run.size * 0.25,
            boundaries,
        }
    }
}
