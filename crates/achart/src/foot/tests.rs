use achart_desktop::LogicalSize;
use achart_draw::theme::{ColorToken, Mode, Theme, WeightToken};
use achart_draw::{Command, Rect};

use super::{Foot, height};
use crate::picker::draw::Surface;
use crate::test_support::HalfEm;

fn foot(theme: &Theme, width: u32) -> Foot<'_> {
    Foot {
        surface: Surface {
            theme,
            size: LogicalSize::new(width, 600),
        },
        above: 0.0,
        measure: &HalfEm,
    }
}

/// What a line of `text` says in `room`. A character of the base theme's text is 6 wide.
fn said(text: &str, room: f32) -> String {
    let theme = Theme::new(Mode::Dark);
    let line = foot(&theme, 800).line(text, WeightToken::Text, room);
    let row = Rect {
        x: 0.0,
        y: 0.0,
        width: room,
        height: 40.0,
    };
    let Command::Text { content, .. } = line.draw(0.0, row, ColorToken::Text) else {
        panic!("a line draws its text");
    };
    content
}

#[test]
fn a_line_that_fits_is_whole_and_a_longer_one_ends_in_an_ellipsis() {
    assert_eq!(said("Undone", 36.0), "Undone", "to the pixel");
    assert_eq!(said("Undone", 35.0), "Undo\u{2026}");
    assert_eq!(said("Red up on", 30.0), "Red\u{2026}", "no space before it");
}

#[test]
fn a_cut_never_ends_in_two_ellipses_or_splits_a_character() {
    assert_eq!(said("Wait\u{2026} more", 40.0), "Wait\u{2026}");
    assert_eq!(said("Cafe\u{301}s are open", 30.0), "Cafe\u{301}\u{2026}");
    assert_eq!(said("Caf\u{65}\u{301}s", 24.0), "Caf\u{2026}");
}

#[test]
fn no_room_leaves_the_ellipsis_alone() {
    for room in [5.0, 0.0, -20.0] {
        assert_eq!(said("Undone", room), "\u{2026}");
    }
    assert_eq!(said("", 0.0), "");
}

#[test]
fn a_panel_stays_inside_the_window_and_the_designs_width() {
    let theme = Theme::new(Mode::Dark);
    for (window, widest) in [(800, 640.0), (672, 640.0), (300, 268.0), (20, 0.0)] {
        let got = foot(&theme, window).widest();
        assert!((got - widest).abs() < 0.01, "{window}: {got}");
    }
    assert!((height(&theme) - 40.0).abs() < 0.01);
    let raised = Foot {
        above: 21.4,
        ..foot(&theme, 801)
    };
    let place = raised.place(100.0);
    // 600, less 40 high, 16 of margin and 21.4 above, to the nearest pixel.
    let want = Rect {
        x: 351.0,
        y: 523.0,
        width: 100.0,
        height: 40.0,
    };
    assert_eq!(place, want);
}
